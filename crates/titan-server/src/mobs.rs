//! Creatures: pigs, cows, sheep and chickens that appear on grass near players,
//! wander about, run when hit and drop meat when they die; and zombies, which
//! appear in the dark (underground, or outside at night), chase players and hit them.
//!
//! Creatures have a position and a velocity: gravity pulls them down, a hit
//! knocks them back, and they step up one block as they walk. Nothing is saved:
//! they appear again as players explore.

use std::sync::{Arc, Mutex};

use titan_protocol::packets::play::{DamageEvent, DataEntry, SetEntityData, EntityEvent, EntityPositionSync, EntitySound, HurtAnimation, MoveEntityPosRot, RemoveEntities, RotateHead, SpawnMob, sound_source};
use uuid::Uuid;

use crate::players::frame;
use crate::pathfind;
use crate::physics;
use crate::state::Shared;

pub mod copper;
mod gear;
mod freeze;
pub mod hive;
mod jobs;
pub mod leads;
mod habits;
mod lure;
mod seats;
pub mod script;
mod spawner;
pub(crate) mod touch;
mod allay;
mod breath;
mod breeding;
mod breeze;
mod camel;
mod foes;
mod lance;
mod cube;
mod dolphin;
mod parrot;
mod callers;
mod quirks;
mod rabbit;
pub mod raiding;
mod repute;
pub(crate) mod trial;
mod voice;
mod warden;
mod sniffing;
mod ways;
use gear::{Piece, gear_packet, weapon_bonus};
pub use leads::Used;

/// Animals farther than this from every player are removed.
/// Beyond this a creature nobody is near goes at once (as in the game).
const DESPAWN_DISTANCE: f64 = 128.0;
/// A monster that is a baby stays one (animals grow up; a baby zombie never does).
const ALWAYS_A_BABY: u32 = u32::MAX;
/// The harm of a blow from a creature with no figure of its own, and the ticks between blows.
const HIT_DAMAGE: f32 = 3.0;
const HIT_EVERY: u32 = 20;
/// Where a creeper's swelling is in its entity data, how long its fuse is, and how strong it is.
const CREEPER_SWELL: u8 = 16;
const CREEPER_FUSE: u32 = 30;
const CREEPER_POWER: f32 = 3.0;
/// Where a creeper's entity data says it is charged, and the `look` of one that is.
const CREEPER_CHARGED: u8 = 17;
const CHARGED: i32 = 1;
/// Where an animal's "is a baby" is in its entity data; how long love, growing up and resting last.
const BABY: u8 = 16;
/// Where a zombie villager shows it is being cured (shaking) in its entity data.
const ZOMBIE_VILLAGER_CONVERTING: u8 = 20;
/// Where a slime's or magma cube's size is in its entity data (after the "is a baby"
/// they now share with animals), and the size made.
const SLIME_SIZE: u8 = 18;
/// Whether a ghast's mouth is open, and how far a shulker has opened, in their entity data.
const GHAST_CHARGING: u8 = 16;
const SHULKER_PEEK: u8 = 17;
/// A shulker's colour (0 to 15; 16, the default, for none).
const SHULKER_COLOUR: u8 = 18;
/// The equipment slot a saddle goes in, and where a horse's flags are (tamed is 2).
const SADDLE_SLOT: u8 = 7;
/// The body's equipment slot (a happy ghast's harness).
const BODY_SLOT: u8 = 6;
const HORSE_FLAGS: u8 = 18;
const HORSE_TAME: u8 = 2;
/// Where the block an enderman carries is in its entity data.
const ENDERMAN_CARRIED: u8 = 16;
/// Where a bee's flags are (angry 2, stung 4, carrying nectar 8).
const BEE_FLAGS: u8 = 18;
const BEE_NECTAR: u8 = 8;
/// Where a wolf's or cat's flags are (sitting 1, tamed 4).
const TAMABLE_FLAGS: u8 = 18;
/// A wolf's head on one side, begging.
const WOLF_INTERESTED: u8 = 20;
const TAMABLE_SITTING: u8 = 1;
const TAMABLE_TAME: u8 = 4;
/// Where a sheep's wool (its colour, and 0x10 once shorn) is kept in its entity data.
const SHEEP_WOOL: u8 = 18;
/// A collar's colour until it is dyed (the game's red).
const RED: u8 = 14;
/// Where a pig's or strider's burst of speed is kept in its entity data.
const BOOST_TIME: u8 = 18;
/// The wither's health, the ticks it gathers its strength before it first
/// strikes, and where its shield's countdown is in its entity data.
const WITHER_HEALTH: f32 = 300.0;
const WITHER_CHARGE: u16 = 220;
const WITHER_INVULNERABLE: u8 = 19;
/// The game's poses a warden takes (its `Pose` numbers).
const POSE_ROARING: u8 = 11;
const POSE_SNIFFING: u8 = 12;
const POSE_EMERGING: u8 = 13;
const POSE_DIGGING: u8 = 14;
/// What each of the wither's three heads looks at (an entity id, 0 for nothing): the middle one, then the sides.
const WITHER_TARGETS: [u8; 3] = [16, 17, 18];
/// Ticks without sleep before phantoms come (three days).
const INSOMNIA: u32 = 72_000;
const LOVE_TICKS: u32 = 600;
const GROW_TICKS: u32 = 24_000;
const REST_TICKS: u32 = 6_000;
/// Ticks a creature cannot be hurt again after a hit (half a second).
const HURT_TICKS: u32 = 10;
/// How long a neutral creature stays angry (twenty to forty seconds in the game).
const ANGRY_TICKS: u32 = 600;
/// How high over the ground ghasts and blazes float.
const HOVER: i32 = 4;
/// Ticks a dead animal lies there before vanishing.
const DEATH_TICKS: u32 = 20;
/// Furthest a player can hit from.
pub const ATTACK_REACH: f64 = 6.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Pig,
    Cow,
    Sheep,
    Chicken,
    Zombie,
    Spider,
    Creeper,
    Skeleton,
    /// Those that live in villages: they come with the place, not out of the wild.
    Villager,
    IronGolem,
    Cat,
    Horse,
    /// Those that guard or haunt structures.
    Vindicator,
    Evoker,
    Pillager,
    Witch,
    Drowned,
    Guardian,
    ElderGuardian,
    Allay,
    /// What spawners make.
    CaveSpider,
    Silverfish,
    /// The nether's.
    ZombifiedPiglin,
    Piglin,
    Hoglin,
    Ghast,
    MagmaCube,
    Blaze,
    WitherSkeleton,
    Enderman,
    /// Flies over players who have not slept for three nights.
    Phantom,
    /// Walks on the nether's lava.
    Strider,
    /// Sits in an end city's walls and shoots bullets that lift you.
    Shulker,
    ZombieVillager,
    Husk,
    Frostbite,
    Stray,
    Bogged,
    Parched,
    Slime,
    SulfurCube,
    ZombieNautilus,
    ZombieHorse,
    SkeletonHorse,
    Rabbit,
    Wolf,
    Fox,
    Donkey,
    Mule,
    Llama,
    Goat,
    PolarBear,
    Parrot,
    Panda,
    Ocelot,
    Frog,
    Turtle,
    Mooshroom,
    Camel,
    Armadillo,
    Axolotl,
    Squid,
    GlowSquid,
    Cod,
    Salmon,
    TropicalFish,
    Pufferfish,
    Dolphin,
    Nautilus,
    Bat,
    /// The trial chambers' wind spirit: it hops about and shoots wind charges.
    Breeze,
    /// The boss called up with soul sand and wither skeleton skulls.
    Wither,
    /// What an ancient city's shriekers call up: blind, terribly strong, it
    /// hunts by sound and goes back underground when left alone.
    Warden,
    /// Flies from its nest to flowers and back, filling the nest with honey.
    Bee,
    /// The raids' great beast.
    Ravager,
    /// What an evoker calls up: small, flying through walls, short-lived.
    Vex,
    /// An illager of illusions and arrows.
    Illusioner,
    /// The pale garden's: still while watched, it cannot be hurt; breaking its heart ends it.
    Creaking,
    PiglinBrute,
    Endermite,
    Zoglin,
    SnowGolem,
    Tadpole,
    Sniffer,
    HappyGhast,
    CopperGolem,
    CamelHusk,
    WanderingTrader,
    TraderLlama,
    Giant,
    /// A player-shaped stand that wears equipment; only by command.
    Mannequin,
}

/// One creature (or spawner, as `<creature>_spawner`) a chunk's structures come with: where, and its name.
pub type StructureCreature = ((i32, i32, i32), String);

/// The entity type number of a creature, by the game's name for it.
pub fn entity_type_of(name: &str) -> Option<i32> {
    Kind::of_structure(name).map(Kind::entity_type)
}

/// The game's name of a creature, by its entity type number.
pub fn entity_name_of(id: i32) -> Option<&'static str> {
    ALL_KINDS.iter().find(|k| k.entity_type() == id).map(|k| k.name())
}

/// A villager a zombie killed, to rise as a zombie villager: its id, where, its job and trades, its look, its name.
type Infected = (i32, (f64, f64, f64), Option<Box<crate::trades::Trader>>, i32, Option<Box<repute::Dealings>>, Option<String>, Option<Vec<u8>>);

/// A bell that was rung with raiders about: a quarter second on it hums if one is within 32
/// blocks, and two seconds after that all within 48 show through walls (`BellBlockEntity`).
struct Bell {
    pos: (i32, i32, i32),
    since: u32,
    hums: bool,
    round: Vec<i32>,
}

fn bells_hum(shared: &Shared, bells: &mut Vec<Bell>, list: &mut [Mob]) {
    bells.retain_mut(|b| {
        b.since += 1;
        let at = (f64::from(b.pos.0) + 0.5, f64::from(b.pos.1) + 0.5, f64::from(b.pos.2) + 0.5);
        let within = |m: &Mob, far: f64| b.round.contains(&m.id) && m.dead == 0 && (m.pos.0 - at.0).powi(2) + (m.pos.1 - at.1).powi(2) + (m.pos.2 - at.2).powi(2) < far * far;
        // (Somebody may come within earshot while it still swings.)
        if !b.hums {
            if b.since >= 5 && list.iter().any(|m| within(m, 32.0)) {
                b.hums = true;
                b.since = 0;
                crate::redstone::sound(shared, "block.bell.resonate", b.pos, 1.0, 1.0);
            }
            return b.since < 50;
        }
        if b.since < 40 {
            return true;
        }
        for m in list.iter_mut().filter(|m| within(m, 48.0)) {
            m.glow = 60;
            shared.players.broadcast_near(frame(&SetEntityData { entity_id: m.id, entries: vec![DataEntry::Byte(0, flags(m))] }), cell(m.pos.0), cell(m.pos.2));
        }
        false
    });
}

/// Everyone riding a creature, the one who steers first.
fn riders_of(m: &Mob) -> Vec<i32> {
    m.rider.iter().chain(m.passengers.iter()).map(|r| r.1).chain(m.props.iter().copied()).collect()
}

/// A zombie villager just cured: where, its job and trades, its look, and who cured it.
struct CuredVillager {
    was: Kept,
    trader: Option<Box<crate::trades::Trader>>,
    curer: Option<Uuid>,
    dealings: Option<Box<repute::Dealings>>,
}

/// A slime or magma cube that splits as it dies: its kind, where, the size of the small ones, how many.
type Split = (Kind, (f64, f64, f64), u8, u32);

/// Which of the game's spawn counts a creature is in (each has its own limit).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Category {
    Monster,
    Creature,
    /// Squid, dolphins and nautili.
    Water,
    /// Fish.
    Fish,
    /// Glow squid, deep down.
    Underground,
    Axolotl,
    /// Bats.
    Ambient,
}

/// Every kind of creature (for looking them up by their entity type).
/// The names of every kind of creature.
pub fn kind_names() -> Vec<&'static str> {
    ALL_KINDS.iter().map(|k| k.name()).collect()
}

const ALL_KINDS: [Kind; 90] = [Kind::PiglinBrute, Kind::Endermite, Kind::Zoglin, Kind::SnowGolem, Kind::Tadpole, Kind::Sniffer, Kind::HappyGhast, Kind::CopperGolem, Kind::CamelHusk, Kind::WanderingTrader, Kind::TraderLlama, Kind::Giant, Kind::Pig, Kind::Cow, Kind::Sheep, Kind::Chicken, Kind::Zombie, Kind::Spider, Kind::Creeper, Kind::Skeleton, Kind::Villager, Kind::IronGolem, Kind::Cat, Kind::Horse, Kind::Vindicator, Kind::Evoker, Kind::Pillager, Kind::Witch, Kind::Drowned, Kind::Guardian, Kind::ElderGuardian, Kind::Allay, Kind::CaveSpider, Kind::Silverfish, Kind::ZombifiedPiglin, Kind::Piglin, Kind::Hoglin, Kind::Ghast, Kind::MagmaCube, Kind::Blaze, Kind::WitherSkeleton, Kind::Enderman, Kind::Phantom, Kind::Strider, Kind::Shulker, Kind::ZombieVillager, Kind::Husk, Kind::Frostbite, Kind::Stray, Kind::Bogged, Kind::Parched, Kind::Slime, Kind::SulfurCube, Kind::ZombieNautilus, Kind::ZombieHorse, Kind::SkeletonHorse, Kind::Rabbit, Kind::Wolf, Kind::Fox, Kind::Donkey, Kind::Mule, Kind::Llama, Kind::Goat, Kind::PolarBear, Kind::Parrot, Kind::Panda, Kind::Ocelot, Kind::Frog, Kind::Turtle, Kind::Mooshroom, Kind::Camel, Kind::Armadillo, Kind::Axolotl, Kind::Squid, Kind::GlowSquid, Kind::Cod, Kind::Salmon, Kind::TropicalFish, Kind::Pufferfish, Kind::Dolphin, Kind::Nautilus, Kind::Bat, Kind::Breeze, Kind::Wither, Kind::Warden, Kind::Bee, Kind::Ravager, Kind::Vex, Kind::Illusioner, Kind::Creaking];

/// A creature as the debug overlays want it: the cells it has left to walk (last first), and
/// for a bee, the hive it knows.
pub struct Overlaid {
    pub id: i32,
    pub path: Vec<(i32, i32, i32)>,
    pub bee: Option<Option<(i32, i32, i32)>>,
    pub kind: &'static str,
    pub pos: (f64, f64, f64),
    pub size: (f64, f64),
    pub health: (f32, f32),
    /// What it is about, by the names the game has for such things.
    pub goals: Vec<&'static str>,
    /// The player it is after.
    pub prey: Option<Uuid>,
    /// A villager's job and experience; its bed, workstation and bell; the food it carries.
    pub job: Option<(&'static str, i32)>,
    pub places: [Option<(i32, i32, i32)>; 3],
    pub food: u8,
}

/// What the game gives each kind of creature to start with (`data/mob_attributes.txt`,
/// taken from the game's own tables).
#[derive(Clone, Copy, Default)]
struct Attr {
    health: f32,
    /// Its movement speed as the game counts it (see [`pace`]).
    speed: f64,
    /// How far off it notices what it hunts.
    follow: f64,
    /// How much of a blow's push it shrugs off, from none (0) to all (1).
    resist: f64,
    /// How hard its blows are and how much armour it is born with, before what it holds and wears.
    attack: f64,
    armor: f64,
    width: f64,
    height: f64,
    /// How high its eyes are.
    eye: f64,
    /// Fire and lava do it no harm.
    fireproof: bool,
    /// How high it steps without jumping, how hard it jumps, and its gravity.
    step: f64,
    jump: f64,
    gravity: f64,
}

fn attrs() -> &'static [Attr] {
    static TABLE: std::sync::OnceLock<Vec<Attr>> = std::sync::OnceLock::new();
    TABLE.get_or_init(|| {
        let mut table = vec![Attr { health: 20.0, speed: 0.25, follow: 16.0, width: 0.6, height: 1.8, eye: 1.6, step: 0.6, jump: 0.42, gravity: 0.08, ..Default::default() }; 129];
        for line in include_str!("../data/mob_attributes.txt").lines().filter(|l| !l.starts_with('#')) {
            let p: Vec<&str> = line.split_whitespace().collect();
            let Some(kind) = p.first().and_then(|name| Kind::of_structure(name)) else { continue };
            let num = |i: usize| p.get(i).and_then(|v| v.parse::<f64>().ok()).unwrap_or(0.0);
            table[kind as usize] = Attr { health: num(1) as f32, speed: num(3), follow: num(4), resist: num(5), attack: num(2), armor: num(6), width: num(8), height: num(9), eye: num(10), fireproof: num(11) > 0.0, step: 0.6, jump: 0.42, gravity: 0.08 };
        }
        // How each steps, jumps and falls (the game's step height, jump strength and gravity).
        for line in include_str!("../data/mob_physics.txt").lines().filter(|l| !l.starts_with('#')) {
            let p: Vec<&str> = line.split_whitespace().collect();
            let Some(kind) = p.first().and_then(|name| Kind::of_structure(name)) else { continue };
            let num = |i: usize, or: f64| p.get(i).and_then(|v| v.parse::<f64>().ok()).unwrap_or(or);
            let a = &mut table[kind as usize];
            (a.step, a.jump, a.gravity) = (num(1, 0.6), num(2, 0.42), num(3, 0.08));
        }
        table
    })
}

/// What a creature is about as it walks, which sets how fast it goes.
#[derive(Clone, Copy, PartialEq)]
enum Gait {
    Stroll,
    Chase,
    Panic,
}

/// How far a creature walks in a tick. The game pushes a walking creature by
/// its speed squared (its speed is both how hard it tries and how much of
/// that reaches the ground), and the ground takes 45% of its pace away each
/// tick, which settles at 2.16 times the speed squared: a zombie's 0.23 is
/// 0.114 blocks a tick, a spider's 0.3 is 0.19. What it is doing scales the
/// speed first, by the factor the game's own goals for that creature use.
/// What a creeper that goes off leaves of the effects it is under (`Creeper.spawnLingeringCloud`).
fn leaves_cloud(shared: &Shared, m: &mut Mob) {
    let under = std::mem::take(&mut m.view.under);
    if !under.is_empty() {
        shared.clouds.leave(shared, m.pos, under);
    }
}

/// A creeper's fuse, as the game's SwellGoal and Creeper.tick have it: once its
/// target is within three blocks it stops and swells, a tick at a time, as long
/// as the target stays within seven and in sight; otherwise the swelling goes
/// back down a tick at a time. Thirty ticks of it and it explodes (returns true).
fn creeper_swell(shared: &Shared, m: &mut Mob, target: Option<(f64, f64, f64)>) -> bool {
    let d2 = |p: (f64, f64, f64)| (p.0 - m.pos.0).powi(2) + (p.1 - m.pos.1).powi(2) + (p.2 - m.pos.2).powi(2);
    // One set alight goes off whoever is near.
    let lit = m.marks.has(LIT);
    let swelling = lit || m.view.swell_dir > 0 || target.is_some_and(|p| d2(p) < 9.0);
    let dir: i8 = match target {
        _ if !swelling => -1,
        _ if lit => 1,
        Some(p) if d2(p) <= 49.0 && in_sight(shared, (m.pos.0, m.pos.1 + m.kind.attr().eye, m.pos.2), (p.0, p.1 + 1.62, p.2)) => 1,
        _ => -1,
    };
    if swelling {
        // It stands where it is while it swells.
        m.target = None;
        m.path.clear();
    }
    if dir != m.view.swell_dir {
        m.view.swell_dir = dir;
        shared.players.broadcast_near(frame(&SetEntityData { entity_id: m.id, entries: vec![DataEntry::Int(CREEPER_SWELL, i32::from(dir))] }), cell(m.pos.0), cell(m.pos.2));
    }
    if dir > 0 && m.fuse == 0 {
        crate::vibrations::emit(shared, "prime_fuse", m.pos, crate::vibrations::Who::Creature(m.id));
        if let Some(sound) = crate::sounds::id("entity.creeper.primed") {
            shared.players.broadcast_near(frame(&EntitySound { sound, source: sound_source::HOSTILE, entity_id: m.id, volume: 1.0, pitch: 0.5 }), cell(m.pos.0), cell(m.pos.2));
        }
    }
    m.fuse = if dir > 0 { m.fuse + 1 } else { m.fuse.saturating_sub(1) };
    m.fuse >= m.fuse_len
}

/// Where a spellcaster's spell is in its entity data: none, vexes, fangs.
const ILLAGER_SPELL: u8 = 17;

/// An illusioner's spells (`Illusioner`'s two goals): it makes itself unseen for a minute,
/// which the game shows as four false images of it, and where the place is hard enough it blinds whoever it is after
/// for twenty seconds, once for each new one it goes after. True while it is casting (it holds its fire).
fn illusioner_casts(shared: &Shared, m: &mut Mob, prey: Uuid, ticks: i64) -> bool {
    const DISAPPEAR: u8 = 4;
    const BLINDNESS: u8 = 5;
    let spell = |m: &Mob, which: u8| shared.players.broadcast_near(frame(&SetEntityData { entity_id: m.id, entries: vec![DataEntry::Byte(ILLAGER_SPELL, which)] }), cell(m.pos.0), cell(m.pos.2));
    let sound = |m: &Mob, name: &str| {
        if let Some(sound) = crate::sounds::id(name) {
            shared.players.broadcast_near(frame(&EntitySound { sound, source: sound_source::HOSTILE, entity_id: m.id, volume: 1.0, pitch: 1.0 }), cell(m.pos.0), cell(m.pos.2));
        }
    };
    if m.view.casting > 0 {
        m.view.casting -= 1;
        if m.view.warmup > 0 {
            m.view.warmup -= 1;
            if m.view.warmup == 0 {
                if m.view.spell == DISAPPEAR {
                    m.view.under.retain(|e| e.id != crate::effects::id::INVISIBILITY);
                    m.view.under.push(crate::effects::Effect { id: crate::effects::id::INVISIBILITY, amplifier: 0, ticks: 1200, how: 0 });
                    shared.players.broadcast_near(frame(&SetEntityData { entity_id: m.id, entries: vec![DataEntry::Byte(0, flags(m))] }), cell(m.pos.0), cell(m.pos.2));
                } else {
                    shared.players.give_effect(prey, crate::effects::Effect { id: crate::effects::id::BLINDNESS, amplifier: 0, ticks: 400, how: 0 });
                }
                sound(m, "entity.illusioner.cast_spell");
            }
        }
        if m.view.casting == 0 {
            spell(m, 0);
        }
        // It stands while it casts.
        m.target = None;
        m.path.clear();
        return true;
    }
    let unseen = m.view.under.iter().any(|e| e.id == crate::effects::id::INVISIBILITY);
    let (which, name) = if ticks >= m.view.next_vexes && !unseen {
        m.view.next_vexes = ticks + 340;
        (DISAPPEAR, "entity.illusioner.prepare_mirror")
    // (Where the place is harder than Normal at its plainest: on Hard, or on Normal where players have long lived.)
    } else if ticks >= m.view.next_fangs && m.view.blinded != Some(prey) && crate::dwell::hard_at(shared, m.pos.0, m.pos.2) > 2.0 {
        m.view.next_fangs = ticks + 180;
        m.view.blinded = Some(prey);
        (BLINDNESS, "entity.illusioner.prepare_blindness")
    } else {
        return false;
    };
    (m.view.spell, m.view.casting, m.view.warmup) = (which, 20, 20);
    spell(m, which);
    sound(m, name);
    true
}

/// An evoker's spells, as the game's are: with a target, it calls up three vexes
/// every seventeen seconds (less likely the more vexes are near, the game's
/// `nextInt(8) + 1 > vexes`), else sends fangs every five; each spell is a second
/// in the making (arms raised, standing still) and its fangs come in a line of
/// sixteen at a target three or more blocks off, or in two rings round it if nearer.
#[allow(clippy::too_many_arguments)]
fn evoker_casts(shared: &Shared, m: &mut Mob, p: (f64, f64, f64), ticks: i64, vexes: usize, summons: &mut Vec<(Kind, (f64, f64, f64))>, fangs: &mut Vec<Fang>, rng: &mut Rng) {
    const VEXES: u8 = 1;
    const FANGS: u8 = 2;
    let spell = |m: &Mob, which: u8| shared.players.broadcast_near(frame(&SetEntityData { entity_id: m.id, entries: vec![DataEntry::Byte(ILLAGER_SPELL, which)] }), cell(m.pos.0), cell(m.pos.2));
    let sound = |m: &Mob, name: &str| {
        if let Some(sound) = crate::sounds::id(name) {
            shared.players.broadcast_near(frame(&EntitySound { sound, source: sound_source::HOSTILE, entity_id: m.id, volume: 1.0, pitch: 1.0 }), cell(m.pos.0), cell(m.pos.2));
        }
    };
    m.yaw = (-(p.0 - m.pos.0)).atan2(p.2 - m.pos.2).to_degrees() as f32;
    let v = &mut m.view;
    if v.casting > 0 {
        v.casting -= 1;
        if v.warmup > 0 {
            v.warmup -= 1;
            if v.warmup == 0 {
                let which = v.spell;
                match which {
                    VEXES => {
                        for _ in 0..3 {
                            let at = (m.pos.0.floor() - 2.0 + (rng.next() % 5) as f64 + 0.5, m.pos.1.floor() + 1.0, m.pos.2.floor() - 2.0 + (rng.next() % 5) as f64 + 0.5);
                            summons.push((Kind::Vex, at));
                        }
                    }
                    _ => {
                        let low = p.1.min(m.pos.1);
                        let high = p.1.max(m.pos.1) + 1.0;
                        let toward = (p.2 - m.pos.2).atan2(p.0 - m.pos.0);
                        let mut place = |x: f64, z: f64, delay: i32| {
                            // Down from the higher of the two to ground with a top to stand on.
                            let mut y = high.floor() as i32;
                            while y >= low.floor() as i32 - 1 {
                                if top(shared, cell(x), y - 1, cell(z)) >= 16 {
                                    let here = top(shared, cell(x), y, cell(z));
                                    let lift = if here == 0 || here == 255 { 0.0 } else { f64::from(here) / 16.0 };
                                    fangs.push(Fang { core: crate::things::Core::new(shared, (x, f64::from(y) + lift, z), (0.0, 0.0, 0.0)), warmup: delay, life: 0, owner: m.id });
                                    return;
                                }
                                y -= 1;
                            }
                        };
                        if (p.0 - m.pos.0).powi(2) + (p.1 - m.pos.1).powi(2) + (p.2 - m.pos.2).powi(2) < 9.0 {
                            for i in 0..5 {
                                let a = toward + f64::from(i) * std::f64::consts::PI * 0.4;
                                place(m.pos.0 + a.cos() * 1.5, m.pos.2 + a.sin() * 1.5, 0);
                            }
                            for i in 0..8 {
                                let a = toward + f64::from(i) * std::f64::consts::PI * 2.0 / 8.0 + 1.256_637_1;
                                place(m.pos.0 + a.cos() * 2.5, m.pos.2 + a.sin() * 2.5, 3);
                            }
                        } else {
                            for i in 0..16 {
                                let reach = 1.25 * f64::from(i + 1);
                                place(m.pos.0 + toward.cos() * reach, m.pos.2 + toward.sin() * reach, i);
                            }
                        }
                    }
                }
                sound(m, "entity.evoker.cast_spell");
            }
        }
        if m.view.casting == 0 {
            spell(m, 0);
        }
        // It stands while it casts.
        m.target = None;
        m.path.clear();
        return;
    }
    let (spell_id, casting, interval, name) = if ticks >= v.next_vexes && (rng.next() % 8) as usize + 1 > vexes {
        (VEXES, 100, 340, "entity.evoker.prepare_summon")
    } else if ticks >= v.next_fangs {
        (FANGS, 40, 100, "entity.evoker.prepare_attack")
    } else {
        return;
    };
    v.spell = spell_id;
    v.casting = casting;
    v.warmup = 20;
    if spell_id == VEXES {
        v.next_vexes = ticks + interval;
    } else {
        v.next_fangs = ticks + interval;
    }
    spell(m, spell_id);
    sound(m, name);
}

/// The nearest soul fire, soul torch, soul lantern or lit soul campfire within eight
/// blocks across and four up or down, nearest first (the game's piglin repellents).
fn repellent_near(shared: &Shared, pos: (f64, f64, f64), repels: fn(&Shared, u16, &str) -> bool) -> Option<(f64, f64, f64)> {
    let (x, y, z) = (cell(pos.0), cell(pos.1), cell(pos.2));
    let blocks = shared.world.blocks();
    let mut best: Option<((i32, i32, i32), i32)> = None;
    for dx in -8..=8 {
        for dy in -4..=4 {
            for dz in -8..=8 {
                let at = (x + dx, y + dy, z + dz);
                let Some(state) = shared.world.block_at_resident(at.0, at.1, at.2) else { continue };
                let name = blocks.name_of(state);
                let far = dx.abs() + dy.abs() + dz.abs();
                if best.is_none_or(|b| far < b.1) && repels(shared, state, name) {
                    best = Some((at, far));
                }
            }
        }
    }
    best.map(|(at, _)| (f64::from(at.0) + 0.5, f64::from(at.1), f64::from(at.2) + 0.5))
}

/// What piglins cannot stand (the game's `piglin_repellents`): soul fire, however it burns.
fn piglins_shun(shared: &Shared, state: u16, name: &str) -> bool {
    matches!(name, "soul_fire" | "soul_torch" | "soul_wall_torch" | "soul_lantern") || (name == "soul_campfire" && shared.world.blocks().property(state, "lit") == Some("true"))
}

/// What piglins love (the game's `piglin_loved` tag): gold, and things of gold.
fn piglin_loves(name: &str) -> bool {
    name.starts_with("golden_")
        || matches!(
            name,
            "gold_ingot" | "gold_block" | "gilded_blackstone" | "light_weighted_pressure_plate" | "bell" | "clock" | "glistering_melon_slice" | "enchanted_golden_apple" | "raw_gold" | "raw_gold_block" | "gold_ore" | "deepslate_gold_ore" | "nether_gold_ore"
        )
}

/// Where a witch's "drinking" and a pillager's "loading its crossbow" are in their entity data.
const WITCH_DRINKING: u8 = 17;
/// A piglin charging its crossbow.
const PIGLIN_LOADING: u8 = 18;
/// A guardian's data: whether it is swimming somewhere (spikes in), and whom its laser is on.
const GUARDIAN_MOVING: u8 = 16;
const GUARDIAN_TARGET: u8 = 17;
const PILLAGER_LOADING: u8 = 17;

/// A witch drinks what it needs, as the game's does: water breathing under water,
/// fire resistance when burning, healing now and then when hurt, swiftness half
/// the time when its target is more than eleven blocks off. Drinking takes 32
/// ticks, during which it stands still and throws nothing.
fn witch_drinks(shared: &Shared, m: &mut Mob, ticks: i64, rng: &mut Rng) {
    const WATER_BREATHING: u8 = 1;
    const FIRE_RESISTANCE: u8 = 2;
    const HEALING: u8 = 3;
    const SWIFTNESS: u8 = 4;
    let flag = |m: &Mob, on: bool| shared.players.broadcast_near(frame(&SetEntityData { entity_id: m.id, entries: vec![DataEntry::Bool(WITCH_DRINKING, on)] }), cell(m.pos.0), cell(m.pos.2));
    if m.view.fireproof_until > ticks && m.burning > 0 {
        m.burning = 0;
        shared.players.broadcast_near(frame(&SetEntityData { entity_id: m.id, entries: vec![DataEntry::Byte(0, flags(m))] }), cell(m.pos.0), cell(m.pos.2));
    }
    m.view.swift = m.view.swift_until > ticks;
    if m.view.drinking > 0 {
        m.view.drinking -= 1;
        m.target = None;
        m.path.clear();
        if m.view.drinking == 0 {
            match m.view.drink {
                HEALING => m.health = (m.health + 4.0).min(m.most_health()),
                SWIFTNESS => m.view.swift_until = ticks + 3600,
                FIRE_RESISTANCE => m.view.fireproof_until = ticks + 3600,
                _ => {}
            }
            flag(m, false);
        }
        return;
    }
    let far_target = m.hunting && m.target.is_some_and(|(tx, tz)| (tx - m.pos.0).powi(2) + (tz - m.pos.2).powi(2) > 121.0);
    let drink = if rng.unit() < 0.15 && water_at(shared, cell(m.pos.0), cell(m.pos.1 + m.kind.attr().eye), cell(m.pos.2)) {
        Some(WATER_BREATHING)
    } else if rng.unit() < 0.15 && m.burning > 0 && m.view.fireproof_until <= ticks {
        Some(FIRE_RESISTANCE)
    } else if rng.unit() < 0.05 && m.health < m.most_health() {
        Some(HEALING)
    } else if rng.unit() < 0.5 && far_target && m.view.swift_until <= ticks {
        Some(SWIFTNESS)
    } else {
        None
    };
    if let Some(drink) = drink {
        m.view.drink = drink;
        m.view.drinking = 32;
        flag(m, true);
        if let Some(sound) = crate::sounds::id("entity.witch.drink") {
            shared.players.broadcast_near(frame(&EntitySound { sound, source: sound_source::HOSTILE, entity_id: m.id, volume: 1.0, pitch: 0.8 + rng.unit() as f32 * 0.4 }), cell(m.pos.0), cell(m.pos.2));
        }
    }
}

/// A pillager after its target at `p`, as the game's RangedCrossbowAttackGoal has it:
/// it comes on (at half pace with its crossbow loaded) until within eight blocks with
/// the target seen for a quarter of a second, stands and loads for 25 ticks, holds it
/// loaded for one to two seconds, then looses as soon as it can see its target.
fn crossbowman(shared: &Shared, m: &mut Mob, p: (f64, f64, f64), sound_name: &str, rng: &mut Rng) {
    const UNLOADED: u8 = 0;
    const LOADING: u8 = 1;
    const LOADED: u8 = 2;
    const READY: u8 = 3;
    let seen = in_sight(shared, (m.pos.0, m.pos.1 + m.kind.attr().eye, m.pos.2), (p.0, p.1 + 1.62, p.2));
    let d2 = (p.0 - m.pos.0).powi(2) + (p.1 - m.pos.1).powi(2) + (p.2 - m.pos.2).powi(2);
    let v = &mut m.view;
    if seen != (v.see_time > 0) {
        v.see_time = 0;
    }
    v.see_time += if seen { 1 } else { -1 };
    let must_move = (d2 > 64.0 || v.see_time < 5) && v.attack_delay == 0;
    if must_move {
        // On towards it, working out the way every one to two seconds.
        v.speed_mod = Some(if v.crossbow == UNLOADED { 1.0 } else { 0.5 });
        if v.path_delay == 0 {
            v.path_delay = 20 + (rng.next() % 21) as u16;
            m.repath = 0;
        } else {
            v.path_delay -= 1;
        }
    } else {
        v.path_delay = 0;
        m.target = None;
        m.path.clear();
    }
    // A piglin's "charging its crossbow" is a place further on than a pillager's.
    let loading = if m.kind == Kind::Piglin { PIGLIN_LOADING } else { PILLAGER_LOADING };
    let flags = |m: &Mob, on: bool| shared.players.broadcast_near(frame(&SetEntityData { entity_id: m.id, entries: vec![DataEntry::Bool(loading, on), DataEntry::Byte(LIVING_FLAGS, u8::from(on))] }), cell(m.pos.0), cell(m.pos.2));
    let takes = gear::loading_time(shared, m);
    let v = &mut m.view;
    match v.crossbow {
        UNLOADED if !must_move => {
            v.crossbow = LOADING;
            v.loading = 0;
            flags(m, true);
        }
        LOADING => {
            v.loading += 1;
            if v.loading >= takes {
                v.crossbow = LOADED;
                v.attack_delay = 20 + (rng.next() % 20) as u16;
                flags(m, false);
            }
        }
        LOADED => {
            v.attack_delay -= 1;
            if v.attack_delay == 0 {
                v.crossbow = READY;
            }
        }
        READY if seen => {
            v.crossbow = UNLOADED;
            m.yaw = (-(p.0 - m.pos.0)).atan2(p.2 - m.pos.2).to_degrees() as f32;
            let from = (m.pos.0, m.pos.1 + m.kind.attr().eye - 0.1, m.pos.2);
            shared.mobs.shots().push(gear::Shot { by: m.id, from, at: (p.0, p.1 + 0.6, p.2), weapon: m.held().map(Piece::stack).unwrap_or_default(), effect: None });
            if let Some(sound) = crate::sounds::id(sound_name) {
                shared.players.broadcast_near(frame(&EntitySound { sound, source: sound_source::HOSTILE, entity_id: m.id, volume: 1.0, pitch: 1.0 }), cell(m.pos.0), cell(m.pos.2));
            }
        }
        _ => {}
    }
}

/// Whether a creature shoots with a bow (the game's RangedBowAttackGoal).
fn bow_user(kind: Kind) -> bool {
    matches!(kind, Kind::Skeleton | Kind::Stray | Kind::Bogged | Kind::Parched | Kind::Illusioner)
}

/// An archer after its target at `p`, as the game's RangedBowAttackGoal has it:
/// it comes on until it has seen its target for a second within fifteen blocks,
/// then stands and circles it (changing which way now and then, backing off when
/// near), draws for a second and looses, and waits two seconds (one on hard; the
/// bogged and the parched longer) before drawing again.
fn archer(shared: &Shared, m: &mut Mob, p: (f64, f64, f64), sound_name: &str, rng: &mut Rng) {
    let speed = m.speed();
    let v = &mut m.view;
    let eye = (m.pos.0, m.pos.1 + m.kind.attr().eye, m.pos.2);
    let seen = in_sight(shared, eye, (p.0, p.1 + 1.62, p.2));
    let d2 = (p.0 - m.pos.0).powi(2) + (p.1 - m.pos.1).powi(2) + (p.2 - m.pos.2).powi(2);
    let radius2 = 15.0f64 * 15.0;
    if seen != (v.see_time > 0) {
        v.see_time = 0;
    }
    v.see_time += if seen { 1 } else { -1 };
    if d2 > radius2 || v.see_time < 20 {
        // On towards it (the hunt's own path).
        v.strafing = None;
    } else {
        m.target = None;
        m.path.clear();
        v.strafing = Some(v.strafing.map_or(0, |t| t + 1));
    }
    if v.strafing.is_some_and(|t| t >= 20) {
        if rng.unit() < 0.3 {
            v.strafe_cw = !v.strafe_cw;
        }
        if rng.unit() < 0.3 {
            v.strafe_back = !v.strafe_back;
        }
        v.strafing = Some(0);
    }
    if v.strafing.is_some() {
        if d2 > radius2 * 0.75 {
            v.strafe_back = false;
        } else if d2 < radius2 * 0.25 {
            v.strafe_back = true;
        }
        // (At a quarter of its pace, `MoveControl.strafe`; where the next step is no ground to stand
        // on it goes straight on instead.)
        let (side, on, pace) = (if v.strafe_cw { 0.5 } else { -0.5 }, if v.strafe_back { -0.5 } else { 0.5 }, speed * 0.25);
        let (sin, cos) = f64::from(m.yaw).to_radians().sin_cos();
        let (x, y, z) = (cell(m.pos.0 + (on * cos - side * sin) * pace), cell(m.pos.1), cell(m.pos.2 + (side * cos + on * sin) * pace));
        let walkable = passable(shared, x, y, z) && firm(shared, x, y - 1, z);
        v.strafe = Some(if walkable { (side, on, pace) } else { (0.0, 1.0, pace) });
        // It faces its target as it circles.
        m.yaw = (-(p.0 - m.pos.0)).atan2(p.2 - m.pos.2).to_degrees() as f32;
    }
    let show_bow = |m: &Mob, up: bool| shared.players.broadcast_near(frame(&SetEntityData { entity_id: m.id, entries: vec![DataEntry::Byte(LIVING_FLAGS, u8::from(up))] }), cell(m.pos.0), cell(m.pos.2));
    let v = &mut m.view;
    if v.drawing > 0 {
        v.drawing += 1;
        if !seen && v.see_time < -60 {
            v.drawing = 0;
            show_bow(m, false);
        } else if seen && v.drawing > 20 {
            v.drawing = 0;
            let hard = shared.rules.difficulty() == 3;
            v.attack_time = match (m.kind, hard) {
                (Kind::Bogged | Kind::Parched, true) => 50,
                (Kind::Bogged | Kind::Parched, false) => 70,
                (_, true) => 20,
                _ => 40,
            };
            show_bow(m, false);
            let from = (m.pos.0, m.pos.1 + m.kind.attr().eye - 0.1, m.pos.2);
            // A stray's arrows slow, a bogged's poison, a parched's weaken.
            let effect = match m.kind {
                Kind::Stray => Some(crate::effects::Effect { id: crate::effects::id::SLOWNESS, amplifier: 0, ticks: 600, how: 0 }),
                Kind::Bogged => Some(crate::effects::Effect { id: crate::effects::id::POISON, amplifier: 0, ticks: 80, how: 0 }),
                Kind::Parched => Some(crate::effects::Effect { id: crate::effects::id::WEAKNESS, amplifier: 0, ticks: 600, how: 0 }),
                _ => None,
            };
            shared.mobs.shots().push(gear::Shot { by: m.id, from, at: (p.0, p.1 + 0.6, p.2), weapon: m.held().map(Piece::stack).unwrap_or_default(), effect });
            if let Some(sound) = crate::sounds::id(sound_name) {
                shared.players.broadcast_near(frame(&EntitySound { sound, source: sound_source::HOSTILE, entity_id: m.id, volume: 1.0, pitch: 1.0 }), cell(m.pos.0), cell(m.pos.2));
            }
        }
    } else {
        v.attack_time -= 1;
        if v.attack_time <= 0 && v.see_time >= -60 {
            v.drawing = 1;
            show_bow(m, true);
        }
    }
}

/// What an animal is going after, for how hurried it is about it.
#[derive(Clone, Copy, PartialEq)]
enum Goal {
    Tempt,
    Breed,
    Parent,
}

/// The speed modifier each animal's goals use in the game (its `registerGoals`).
fn goal_speed(kind: Kind, goal: Goal) -> f64 {
    match (goal, kind) {
        (Goal::Tempt | Goal::Parent, Kind::Camel | Kind::CamelHusk) => 2.5,
        (Goal::Tempt, Kind::Strider) => 1.4,
        (Goal::Tempt, Kind::Cow | Kind::Mooshroom | Kind::Llama | Kind::TraderLlama | Kind::Bee | Kind::Horse | Kind::Donkey | Kind::Mule | Kind::ZombieHorse | Kind::Goat | Kind::Armadillo | Kind::Frog | Kind::Sniffer | Kind::HappyGhast) => 1.25,
        (Goal::Tempt, Kind::Pig) => 1.2,
        (Goal::Tempt, Kind::Sheep | Kind::Turtle) => 1.1,
        (Goal::Tempt, Kind::Cat | Kind::Ocelot) => 0.6,
        (Goal::Tempt, _) => 1.0,
        (Goal::Breed, Kind::Rabbit | Kind::Cat | Kind::Ocelot) => 0.8,
        (Goal::Breed | Goal::Parent, Kind::Hoglin) => 0.6,
        (Goal::Breed, _) => 1.0,
        (Goal::Parent, Kind::Cow | Kind::Mooshroom | Kind::Fox | Kind::Panda | Kind::PolarBear | Kind::Bee | Kind::Goat | Kind::Armadillo) => 1.25,
        (Goal::Parent, Kind::Horse | Kind::Donkey | Kind::Mule | Kind::Llama | Kind::TraderLlama | Kind::SkeletonHorse | Kind::ZombieHorse | Kind::Strider) => 1.0,
        (Goal::Parent, _) => 1.1,
    }
}

/// How far off a creature looks at a player (its LookAtPlayerGoal's range).
fn look_range(kind: Kind) -> f64 {
    match kind {
        Kind::Rabbit | Kind::Cat | Kind::Ocelot => 10.0,
        Kind::Fox => 24.0,
        Kind::Cow | Kind::Mooshroom | Kind::Pig | Kind::Sheep | Kind::Chicken | Kind::Horse | Kind::Donkey | Kind::Mule | Kind::Llama | Kind::TraderLlama | Kind::Panda | Kind::PolarBear => 6.0,
        _ => 8.0,
    }
}

/// How fast it goes on land at so many times its speed, by its own way of moving: those
/// at home in water are slow out of it, and a turtle more so.
fn afoot(m: &Mob, factor: f64) -> f64 {
    let speed = match m.kind {
        Kind::Frog => m.speed() * 0.1,
        // (On land it does nothing at more than 0.15 of its speed.)
        Kind::Axolotl => return m.speed() * 0.15 * 0.5,
        Kind::Slime | Kind::MagmaCube | Kind::SulfurCube => 0.2 + 0.1 * f64::from(m.size.max(1)),
        // The game halves a turtle's speed each tick (to no less than 0.06) and then takes it
        // an eighth of the way to the speed it is after: this is where that settles.
        Kind::Turtle => return (0.0525 + 0.125 * factor * m.speed()).max(factor * m.speed() / 4.5),
        _ => m.speed(),
    };
    // A baby monster is half as fast again.
    let young = match m.kind {
        _ if m.baby != ALWAYS_A_BABY => 1.0,
        Kind::Piglin => 1.2,
        Kind::Zoglin => 1.0,
        _ => 1.5,
    };
    // Swiftness (a witch's own potion) is a fifth faster.
    speed * factor * young * if m.view.swift { 1.2 } else { 1.0 }
}

/// The speed the game's MoveControl gives a creature (`setSpeed`): its movement
/// speed, times how hurried it is (the factor its goals use).
fn gait_speed(m: &Mob, gait: Gait) -> f64 {
    let factor = match (gait, m.kind) {
        (Gait::Stroll, Kind::Creeper | Kind::Spider | Kind::CaveSpider | Kind::Cat | Kind::Ocelot) => 0.8,
        (Gait::Stroll, Kind::Villager) => 0.5,
        (Gait::Stroll, Kind::WanderingTrader) => 0.35,
        (Gait::Stroll, Kind::IronGolem | Kind::Pillager | Kind::Vindicator | Kind::Evoker | Kind::Illusioner | Kind::Piglin | Kind::PiglinBrute | Kind::Rabbit) => 0.6,
        (Gait::Stroll, Kind::Ravager | Kind::Hoglin | Kind::Zoglin) => 0.4,
        (Gait::Stroll, Kind::Horse | Kind::Donkey | Kind::Mule | Kind::Llama | Kind::TraderLlama | Kind::ZombieHorse | Kind::SkeletonHorse) => 0.7,
        (Gait::Stroll, Kind::Camel | Kind::CamelHusk) => 2.0,
        (Gait::Stroll, Kind::Warden) => 0.5,
        (Gait::Stroll, Kind::Creaking) => 0.3,
        (Gait::Stroll, _) => 1.0,
        (Gait::Chase, Kind::WitherSkeleton | Kind::Fox | Kind::Panda | Kind::Warden) => 1.2,
        (Gait::Chase, Kind::Rabbit) => 1.4,
        // A cat steals up on its prey, and dashes for the last four blocks.
        (Gait::Chase, Kind::Cat | Kind::Ocelot) => match m.target.map(|t| (t.0 - m.pos.0).powi(2) + (t.1 - m.pos.2).powi(2)) {
            Some(d) if d < 16.0 => 1.33,
            Some(d) if d < 225.0 => 0.6,
            _ => 0.8,
        },
        (Gait::Chase, Kind::PolarBear) => 1.25,
        (Gait::Chase, Kind::Villager) => 0.5,
        // A ravager speeds up to 0.35 from its 0.3 with a target.
        (Gait::Chase, Kind::Ravager) => 0.35 / 0.3,
        (Gait::Chase, _) => 1.0,
        (Gait::Panic, Kind::Cow | Kind::Mooshroom | Kind::Goat | Kind::Panda | Kind::PolarBear | Kind::Armadillo | Kind::Sniffer | Kind::Frog | Kind::TraderLlama) => 2.0,
        (Gait::Panic, Kind::Fox) => 2.2,
        (Gait::Panic, Kind::Rabbit) => 2.2,
        (Gait::Panic, Kind::Chicken) => 1.4,
        (Gait::Panic, Kind::Wolf | Kind::Cat | Kind::CopperGolem) => 1.5,
        (Gait::Panic, Kind::Strider) => 1.65,
        (Gait::Panic, Kind::Camel | Kind::CamelHusk) => 4.0,
        (Gait::Panic, Kind::Horse | Kind::Donkey | Kind::Mule | Kind::Llama | Kind::SkeletonHorse | Kind::ZombieHorse | Kind::Turtle) => 1.2,
        (Gait::Panic, Kind::Villager) => 0.75,
        (Gait::Panic, Kind::WanderingTrader) => 0.5,
        (Gait::Panic, _) => 1.25,
    };
    // Those whose speed is for swimming, flying or hopping go about on land at a plain walk.
    let speed = match m.kind {
        Kind::Breeze | Kind::Giant | Kind::Guardian | Kind::ElderGuardian | Kind::Wither | Kind::Allay | Kind::Ghast | Kind::HappyGhast | Kind::Shulker => 0.2,
        // An enderman after someone runs half as fast again.
        Kind::Enderman if gait == Gait::Chase => 0.45,
        _ => return afoot(m, factor),
    };
    speed * factor * if m.view.swift { 1.2 } else { 1.0 }
}

/// How a monster fights.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Style {
    /// Walks up and hits, this hard.
    Melee(f32),
    /// Keeps its distance and shoots arrows, with this sound.
    Arrows(&'static str),
    /// Keeps its distance and hurts from afar: damage, ticks between, reach, sound.
    Spell(f32, u32, f64, &'static str),
    Explodes,
}

impl Kind {
    #[cfg(test)]
    const ANIMALS: [Kind; 4] = [Kind::Pig, Kind::Cow, Kind::Sheep, Kind::Chicken];

    /// The game keeps it however far players go (its `removeWhenFarAway` is false): people,
    /// golems and every animal but cats and ocelots, which wander off untamed, hoglins,
    /// axolotls, and fish and squid.
    fn kept_when_far(self) -> bool {
        matches!(
            self,
            Kind::Pig | Kind::Cow | Kind::Sheep | Kind::Chicken | Kind::Wolf | Kind::PolarBear | Kind::Rabbit | Kind::Fox | Kind::Horse | Kind::Donkey | Kind::Mule | Kind::SkeletonHorse | Kind::Llama | Kind::Goat | Kind::Parrot | Kind::Panda | Kind::Frog | Kind::Turtle | Kind::Mooshroom | Kind::Camel | Kind::Armadillo | Kind::Bee | Kind::Sniffer | Kind::Strider | Kind::HappyGhast
                | Kind::Villager | Kind::WanderingTrader | Kind::TraderLlama | Kind::IronGolem | Kind::SnowGolem | Kind::CopperGolem | Kind::Shulker | Kind::Allay | Kind::Warden | Kind::ElderGuardian | Kind::Wither
        )
    }

    /// It counts toward no limit of how many creatures there may be (the game's `MISC`).
    fn uncounted(self) -> bool {
        matches!(self, Kind::Villager | Kind::IronGolem | Kind::SnowGolem | Kind::CopperGolem)
    }

    /// How far from every player it is gone at once, if it is not kept.
    fn despawns_at(self) -> f64 {
        if self.category() == Category::Fish { 64.0 } else { DESPAWN_DISTANCE }
    }

    /// The game's name for it (as [`of_structure`](Self::of_structure) reads it).
    fn name(self) -> &'static str {
        match self {
            Kind::Pig => "pig",
            Kind::Cow => "cow",
            Kind::Sheep => "sheep",
            Kind::Chicken => "chicken",
            Kind::Zombie => "zombie",
            Kind::Spider => "spider",
            Kind::Creeper => "creeper",
            Kind::Skeleton => "skeleton",
            Kind::Villager => "villager",
            Kind::IronGolem => "iron_golem",
            Kind::Cat => "cat",
            Kind::Horse => "horse",
            Kind::Vindicator => "vindicator",
            Kind::Evoker => "evoker",
            Kind::Pillager => "pillager",
            Kind::Witch => "witch",
            Kind::Drowned => "drowned",
            Kind::Guardian => "guardian",
            Kind::ElderGuardian => "elder_guardian",
            Kind::Allay => "allay",
            Kind::CaveSpider => "cave_spider",
            Kind::Silverfish => "silverfish",
            Kind::ZombifiedPiglin => "zombified_piglin",
            Kind::Piglin => "piglin",
            Kind::Hoglin => "hoglin",
            Kind::Ghast => "ghast",
            Kind::MagmaCube => "magma_cube",
            Kind::Blaze => "blaze",
            Kind::WitherSkeleton => "wither_skeleton",
            Kind::Enderman => "enderman",
            Kind::Phantom => "phantom",
            Kind::Strider => "strider",
            Kind::Shulker => "shulker",
            Kind::ZombieVillager => "zombie_villager",
            Kind::Husk => "husk",
            Kind::Frostbite => "frostbite",
            Kind::Stray => "stray",
            Kind::Bogged => "bogged",
            Kind::Parched => "parched",
            Kind::Slime => "slime",
            Kind::SulfurCube => "sulfur_cube",
            Kind::ZombieNautilus => "zombie_nautilus",
            Kind::ZombieHorse => "zombie_horse",
            Kind::SkeletonHorse => "skeleton_horse",
            Kind::Rabbit => "rabbit",
            Kind::Wolf => "wolf",
            Kind::Fox => "fox",
            Kind::Donkey => "donkey",
            Kind::Mule => "mule",
            Kind::Llama => "llama",
            Kind::Goat => "goat",
            Kind::PolarBear => "polar_bear",
            Kind::Parrot => "parrot",
            Kind::Panda => "panda",
            Kind::Ocelot => "ocelot",
            Kind::Frog => "frog",
            Kind::Turtle => "turtle",
            Kind::Mooshroom => "mooshroom",
            Kind::Camel => "camel",
            Kind::Armadillo => "armadillo",
            Kind::Axolotl => "axolotl",
            Kind::Squid => "squid",
            Kind::GlowSquid => "glow_squid",
            Kind::Cod => "cod",
            Kind::Salmon => "salmon",
            Kind::TropicalFish => "tropical_fish",
            Kind::Pufferfish => "pufferfish",
            Kind::Dolphin => "dolphin",
            Kind::Nautilus => "nautilus",
            Kind::Bat => "bat",
            Kind::Breeze => "breeze",
            Kind::Wither => "wither",
            Kind::Warden => "warden",
            Kind::Bee => "bee",
            Kind::Ravager => "ravager",
            Kind::Vex => "vex",
            Kind::Illusioner => "illusioner",
            Kind::Creaking => "creaking",
            Kind::PiglinBrute => "piglin_brute",
            Kind::Endermite => "endermite",
            Kind::Zoglin => "zoglin",
            Kind::SnowGolem => "snow_golem",
            Kind::Tadpole => "tadpole",
            Kind::Sniffer => "sniffer",
            Kind::HappyGhast => "happy_ghast",
            Kind::CopperGolem => "copper_golem",
            Kind::CamelHusk => "camel_husk",
            Kind::WanderingTrader => "wandering_trader",
            Kind::TraderLlama => "trader_llama",
            Kind::Giant => "giant",
            Kind::Mannequin => "mannequin",
        }
    }

    /// How it fights, if it is a monster.
    fn style(self) -> Style {
        match self {
            Kind::Rabbit => Style::Melee(8.0),
            Kind::Skeleton => Style::Arrows("entity.skeleton.shoot"),
            Kind::Pillager => Style::Arrows("item.crossbow.shoot"),
            Kind::Creeper => Style::Explodes,
            Kind::Evoker => Style::Spell(6.0, 100, 12.0, "entity.evoker.cast_spell"),
            Kind::Witch => Style::Spell(4.0, 60, 10.0, "entity.witch.throw"),
            Kind::Guardian => Style::Spell(6.0, 80, 14.0, "entity.guardian.attack"),
            Kind::ElderGuardian => Style::Spell(8.0, 80, 14.0, "entity.elder_guardian.curse"),
            Kind::Spider | Kind::CaveSpider => Style::Melee(2.0),
            Kind::Silverfish => Style::Melee(1.0),
            // Their own strength; the weapon they hold adds to it (see `weapon_bonus`).
            Kind::Vindicator | Kind::ZombifiedPiglin | Kind::Piglin => Style::Melee(5.0),
            Kind::WitherSkeleton => Style::Melee(4.0),
            Kind::Hoglin | Kind::Zoglin => Style::Melee(6.0),
            Kind::PiglinBrute => Style::Melee(7.0),
            Kind::Endermite => Style::Melee(2.0),
            Kind::MagmaCube => Style::Melee(4.0),
            Kind::Enderman => Style::Melee(7.0),
            Kind::Ghast => Style::Spell(6.0, 60, 32.0, "entity.ghast.shoot"),
            Kind::Blaze => Style::Spell(5.0, 100, 16.0, "entity.blaze.shoot"),
            Kind::Shulker => Style::Spell(4.0, 40, 16.0, "entity.shulker.shoot"),
            Kind::Breeze => Style::Spell(1.0, 40, 16.0, "entity.breeze.shoot"),
            // Its middle head fires every two seconds within twenty blocks (the game's RangedAttackGoal).
            Kind::Wither => Style::Spell(8.0, 40, 20.0, "entity.wither.shoot"),
            Kind::Warden => Style::Melee(30.0),
            Kind::Bee => Style::Melee(2.0),
            Kind::Ravager => Style::Melee(12.0),
            Kind::Vex => Style::Melee(4.0),
            Kind::Illusioner => Style::Arrows("entity.illusioner.cast_spell"),
            Kind::Creaking => Style::Melee(3.0),
            Kind::Phantom => Style::Melee(6.0),
            Kind::ZombieVillager => Style::Melee(3.0),
            Kind::Husk => Style::Melee(3.0),
            Kind::Frostbite => Style::Melee(3.0),
            Kind::Stray => Style::Arrows("entity.stray.shoot"),
            Kind::Bogged => Style::Arrows("entity.bogged.shoot"),
            Kind::Parched => Style::Arrows("entity.skeleton.shoot"),
            Kind::Slime => Style::Melee(4.0),
            Kind::ZombieNautilus => Style::Melee(3.0),
            Kind::Wolf => Style::Melee(4.0),
            Kind::PolarBear | Kind::Panda => Style::Melee(6.0),
            _ => Style::Melee(HIT_DAMAGE),
        }
    }

    /// The kind a structure's creature is, by the game's name for it.
    fn of_structure(name: &str) -> Option<Self> {
        Some(match name {
            "villager" => Kind::Villager,
            "iron_golem" => Kind::IronGolem,
            "cat" => Kind::Cat,
            "horse" => Kind::Horse,
            "sheep" => Kind::Sheep,
            "cow" => Kind::Cow,
            "pig" => Kind::Pig,
            "zombie" => Kind::Zombie,
            "chicken" => Kind::Chicken,
            "creeper" => Kind::Creeper,
            "skeleton" => Kind::Skeleton,
            "spider" => Kind::Spider,
            "vindicator" => Kind::Vindicator,
            "evoker" => Kind::Evoker,
            "pillager" => Kind::Pillager,
            "witch" => Kind::Witch,
            "drowned" => Kind::Drowned,
            "guardian" => Kind::Guardian,
            "elder_guardian" => Kind::ElderGuardian,
            "allay" => Kind::Allay,
            "cave_spider" => Kind::CaveSpider,
            // The trial chambers' poisonous skeleton is the bogged.
            "poison_skeleton" => Kind::Bogged,
            "baby_zombie" => Kind::Zombie,
            "silverfish" => Kind::Silverfish,
            "zombified_piglin" => Kind::ZombifiedPiglin,
            "piglin" => Kind::Piglin,
            "hoglin" => Kind::Hoglin,
            "ghast" => Kind::Ghast,
            "magma_cube" => Kind::MagmaCube,
            "blaze" => Kind::Blaze,
            "wither_skeleton" => Kind::WitherSkeleton,
            "enderman" => Kind::Enderman,
            "phantom" => Kind::Phantom,
            "strider" => Kind::Strider,
            "shulker" => Kind::Shulker,
            "zombie_villager" => Kind::ZombieVillager,
            "husk" => Kind::Husk,
            "frostbite" => Kind::Frostbite,
            "stray" => Kind::Stray,
            "bogged" => Kind::Bogged,
            "parched" => Kind::Parched,
            "slime" => Kind::Slime,
            "sulfur_cube" => Kind::SulfurCube,
            "zombie_nautilus" => Kind::ZombieNautilus,
            "zombie_horse" => Kind::ZombieHorse,
            "skeleton_horse" => Kind::SkeletonHorse,
            "rabbit" => Kind::Rabbit,
            "wolf" => Kind::Wolf,
            "fox" => Kind::Fox,
            "donkey" => Kind::Donkey,
            "mule" => Kind::Mule,
            "llama" => Kind::Llama,
            "goat" => Kind::Goat,
            "polar_bear" => Kind::PolarBear,
            "parrot" => Kind::Parrot,
            "panda" => Kind::Panda,
            "ocelot" => Kind::Ocelot,
            "frog" => Kind::Frog,
            "turtle" => Kind::Turtle,
            "mooshroom" => Kind::Mooshroom,
            "camel" => Kind::Camel,
            "armadillo" => Kind::Armadillo,
            "axolotl" => Kind::Axolotl,
            "squid" => Kind::Squid,
            "glow_squid" => Kind::GlowSquid,
            "cod" => Kind::Cod,
            "salmon" => Kind::Salmon,
            "tropical_fish" => Kind::TropicalFish,
            "pufferfish" => Kind::Pufferfish,
            "dolphin" => Kind::Dolphin,
            "nautilus" => Kind::Nautilus,
            "bat" => Kind::Bat,
            "breeze" => Kind::Breeze,
            "wither" => Kind::Wither,
            "warden" => Kind::Warden,
            "bee" => Kind::Bee,
            "ravager" => Kind::Ravager,
            "vex" => Kind::Vex,
            "illusioner" => Kind::Illusioner,
            "creaking" => Kind::Creaking,
            "piglin_brute" => Kind::PiglinBrute,
            "endermite" => Kind::Endermite,
            "zoglin" => Kind::Zoglin,
            "snow_golem" => Kind::SnowGolem,
            "tadpole" => Kind::Tadpole,
            "sniffer" => Kind::Sniffer,
            "happy_ghast" => Kind::HappyGhast,
            "copper_golem" => Kind::CopperGolem,
            "camel_husk" => Kind::CamelHusk,
            "wandering_trader" => Kind::WanderingTrader,
            "trader_llama" => Kind::TraderLlama,
            "giant" => Kind::Giant,
            "mannequin" => Kind::Mannequin,
            _ => return None,
        })
    }

    fn attr(self) -> &'static Attr {
        &attrs()[self as usize]
    }

    /// Takes no harm from falling: it flies, floats down or lands on its feet (`#fall_damage_immune`).
    fn falls_softly(self) -> bool {
        self.flies() || matches!(self, Kind::Chicken | Kind::Cat | Kind::Ocelot | Kind::IronGolem | Kind::SnowGolem | Kind::CopperGolem | Kind::Bat | Kind::Bee | Kind::Parrot | Kind::Vex | Kind::Allay | Kind::Shulker | Kind::MagmaCube | Kind::Breeze | Kind::Creaking)
    }

    /// How far it falls unharmed, how much of the harm past that it feels, and what it takes off.
    fn falls(self) -> (f64, f64, f32) {
        match self {
            Kind::Horse | Kind::Donkey | Kind::Mule | Kind::Llama | Kind::TraderLlama | Kind::Camel | Kind::CamelHusk | Kind::SkeletonHorse | Kind::ZombieHorse => (6.0, 0.5, 0.0),
            Kind::Fox => (5.0, 1.0, 0.0),
            Kind::Frog => (3.0, 1.0, 5.0),
            Kind::Goat => (3.0, 1.0, 10.0),
            _ => (3.0, 1.0, 0.0),
        }
    }

    /// Goes for its prey without having to see it.
    fn senses_unseen(self) -> bool {
        matches!(self, Kind::Warden | Kind::Wither | Kind::Phantom | Kind::Vex | Kind::Slime | Kind::MagmaCube)
    }

    fn hostile(self) -> bool {
        matches!(self, Kind::PiglinBrute | Kind::Endermite | Kind::Zoglin) || matches!(self, Kind::Zombie | Kind::Spider | Kind::Creeper | Kind::Skeleton | Kind::Vindicator | Kind::Evoker | Kind::Pillager | Kind::Witch | Kind::Drowned | Kind::Guardian | Kind::ElderGuardian | Kind::CaveSpider | Kind::Silverfish | Kind::Piglin | Kind::Hoglin | Kind::Ghast | Kind::MagmaCube | Kind::Blaze | Kind::WitherSkeleton | Kind::Phantom | Kind::Shulker | Kind::Breeze | Kind::Wither | Kind::Warden | Kind::Ravager | Kind::Vex | Kind::Illusioner | Kind::Creaking | Kind::ZombieVillager | Kind::Husk | Kind::Frostbite | Kind::Stray | Kind::Bogged | Kind::Parched | Kind::Slime | Kind::ZombieNautilus)
    }

    /// Leaves players be until one hurts it (or, for zombified piglins, one of its kind near it).
    fn neutral(self) -> bool {
        matches!(self, Kind::ZombifiedPiglin | Kind::Enderman | Kind::Bee | Kind::Wolf | Kind::PolarBear)
    }

    /// Floats in the air instead of walking (and falling).
    fn flies(self) -> bool {
        matches!(self, Kind::Ghast | Kind::Blaze | Kind::Phantom | Kind::Wither | Kind::HappyGhast)
    }

    /// Not carried along by currents (`isPushedByFluid`).
    fn swims_free(self) -> bool {
        matches!(self, Kind::Turtle | Kind::Axolotl) || matches!(self.category(), Category::Water | Category::Fish | Category::Underground)
    }

    /// Takes part in raids, and goes for villagers and iron golems.
    fn raider(self) -> bool {
        matches!(self, Kind::Pillager | Kind::Vindicator | Kind::Evoker | Kind::Witch | Kind::Ravager | Kind::Illusioner | Kind::Vex)
    }

    /// A boss: it never wanders off, and has a bar at the top of the screen.
    fn boss(self) -> bool {
        matches!(self, Kind::Wither)
    }

    /// Lives in water: swims there, and flops about out of it.
    fn swims(self) -> bool {
        matches!(self, Kind::ZombieNautilus | Kind::Squid | Kind::GlowSquid | Kind::Cod | Kind::Salmon | Kind::TropicalFish | Kind::Pufferfish | Kind::Dolphin | Kind::Nautilus | Kind::Tadpole)
    }

    /// At home both in water and on land.
    fn amphibious(self) -> bool {
        matches!(self, Kind::Drowned | Kind::Guardian | Kind::ElderGuardian | Kind::Frog | Kind::Turtle | Kind::Axolotl)
    }

    /// Gets about by hopping (slimes and the like).
    fn hops(self) -> bool {
        matches!(self, Kind::MagmaCube | Kind::Slime | Kind::SulfurCube)
    }

    fn category(self) -> Category {
        match self {
            Kind::Squid | Kind::Dolphin | Kind::Nautilus => Category::Water,
            Kind::Cod | Kind::Salmon | Kind::TropicalFish | Kind::Pufferfish => Category::Fish,
            Kind::GlowSquid => Category::Underground,
            Kind::Axolotl => Category::Axolotl,
            Kind::Bat => Category::Ambient,
            Kind::Wolf | Kind::PolarBear | Kind::Bee => Category::Creature,
            kind if kind.hostile() || kind.neutral() || matches!(kind, Kind::SulfurCube | Kind::ZombieHorse | Kind::CamelHusk | Kind::Giant) => Category::Monster,
            _ => Category::Creature,
        }
    }

    /// Can carry a rider.
    fn rideable(self) -> bool {
        matches!(self, Kind::Nautilus | Kind::ZombieNautilus | Kind::Pig | Kind::Strider | Kind::Camel | Kind::CamelHusk | Kind::HappyGhast) || self.tamed_by_riding()
    }

    /// Horses and their kin: tamed by riding them until they take to it.
    fn tamed_by_riding(self) -> bool {
        matches!(self, Kind::Horse | Kind::Donkey | Kind::Mule | Kind::SkeletonHorse | Kind::ZombieHorse)
    }

    fn saddle_sound(self) -> &'static str {
        match self {
            Kind::Pig => "entity.pig.saddle",
            Kind::Strider => "entity.strider.saddle",
            Kind::Camel | Kind::CamelHusk => "entity.camel.saddle",
            Kind::HappyGhast => "entity.happy_ghast.equip",
            _ => "entity.horse.saddle",
        }
    }

    /// Burns in sunlight.
    fn undead_burns(self) -> bool {
        matches!(self, Kind::Zombie | Kind::Skeleton | Kind::Phantom | Kind::Drowned | Kind::ZombieVillager | Kind::Frostbite | Kind::Stray | Kind::Bogged)
    }


    /// The id in the entity type registry.
    fn entity_type(self) -> i32 {
        match self {
            Kind::Pig => 103,
            Kind::Cow => 30,
            Kind::Sheep => 116,
            Kind::Chicken => 26,
            Kind::Zombie => 156,
            Kind::Spider => 129,
            Kind::Creeper => 32,
            Kind::Skeleton => 120,
            Kind::Villager => 145,
            Kind::IronGolem => 73,
            Kind::Cat => 21,
            Kind::Horse => 68,
            Kind::Vindicator => 146,
            Kind::Evoker => 47,
            Kind::Pillager => 106,
            Kind::Witch => 150,
            Kind::Drowned => 39,
            Kind::Guardian => 65,
            Kind::ElderGuardian => 41,
            Kind::Allay => 2,
            Kind::CaveSpider => 22,
            Kind::Silverfish => 119,
            Kind::ZombifiedPiglin => 160,
            Kind::Piglin => 104,
            Kind::Hoglin => 66,
            Kind::Ghast => 59,
            Kind::MagmaCube => 83,
            Kind::Blaze => 14,
            Kind::WitherSkeleton => 152,
            Kind::Enderman => 42,
            Kind::Phantom => 102,
            Kind::Strider => 134,
            Kind::Shulker => 117,
            Kind::ZombieVillager => 159,
            Kind::Husk => 69,
            Kind::Frostbite => 57,
            Kind::Stray => 133,
            Kind::Bogged => 16,
            Kind::Parched => 100,
            Kind::Slime => 122,
            Kind::SulfurCube => 135,
            Kind::ZombieNautilus => 158,
            Kind::ZombieHorse => 157,
            Kind::SkeletonHorse => 121,
            Kind::Rabbit => 113,
            Kind::Wolf => 154,
            Kind::Fox => 55,
            Kind::Donkey => 37,
            Kind::Mule => 90,
            Kind::Llama => 81,
            Kind::Goat => 64,
            Kind::PolarBear => 107,
            Kind::Parrot => 101,
            Kind::Panda => 99,
            Kind::Ocelot => 94,
            Kind::Frog => 56,
            Kind::Turtle => 143,
            Kind::Mooshroom => 89,
            Kind::Camel => 19,
            Kind::Armadillo => 4,
            Kind::Axolotl => 7,
            Kind::Squid => 132,
            Kind::GlowSquid => 63,
            Kind::Cod => 27,
            Kind::Salmon => 115,
            Kind::TropicalFish => 142,
            Kind::Pufferfish => 112,
            Kind::Dolphin => 36,
            Kind::Nautilus => 91,
            Kind::Bat => 10,
            Kind::Breeze => 17,
            Kind::Wither => 151,
            Kind::Warden => 148,
            Kind::Bee => 11,
            Kind::Ravager => 114,
            Kind::Vex => 144,
            Kind::Illusioner => 71,
            Kind::Creaking => 31,
            Kind::PiglinBrute => 105,
            Kind::Endermite => 43,
            Kind::Zoglin => 155,
            Kind::SnowGolem => 126,
            Kind::Tadpole => 136,
            Kind::Sniffer => 124,
            Kind::HappyGhast => 60,
            Kind::CopperGolem => 28,
            Kind::CamelHusk => 20,
            Kind::WanderingTrader => 147,
            Kind::TraderLlama => 140,
            Kind::Giant => 61,
            Kind::Mannequin => 86,
        }
    }

    /// Experience for killing it: animals give a little, zombies five.
    /// The sound it makes now and then.
    fn ambient(self) -> &'static str {
        match self {
            Kind::Pig => "entity.pig.ambient",
            Kind::Cow => "entity.cow.ambient",
            Kind::Sheep => "entity.sheep.ambient",
            Kind::Chicken => "entity.chicken.ambient",
            Kind::Zombie => "entity.zombie.ambient",
            Kind::Spider => "entity.spider.ambient",
            // Creepers make no sound until it is too late; this only names their cries of pain.
            Kind::Creeper => "entity.creeper.ambient",
            Kind::Skeleton => "entity.skeleton.ambient",
            Kind::Villager => "entity.villager.ambient",
            // A golem is quiet; this only names its cries of pain.
            Kind::IronGolem => "entity.iron_golem.ambient",
            Kind::Cat => "entity.cat.ambient",
            Kind::Horse => "entity.horse.ambient",
            Kind::Vindicator => "entity.vindicator.ambient",
            Kind::Evoker => "entity.evoker.ambient",
            Kind::Pillager => "entity.pillager.ambient",
            Kind::Witch => "entity.witch.ambient",
            Kind::Drowned => "entity.drowned.ambient",
            Kind::Guardian => "entity.guardian.ambient",
            Kind::ElderGuardian => "entity.elder_guardian.ambient",
            Kind::Allay => "entity.allay.ambient_without_item",
            Kind::CaveSpider => "entity.spider.ambient",
            Kind::Silverfish => "entity.silverfish.ambient",
            Kind::ZombifiedPiglin => "entity.zombified_piglin.ambient",
            Kind::Piglin => "entity.piglin.ambient",
            Kind::Hoglin => "entity.hoglin.ambient",
            Kind::Ghast => "entity.ghast.ambient",
            // Magma cubes only squish; this names their cries of pain.
            Kind::MagmaCube => "entity.magma_cube.ambient",
            Kind::Blaze => "entity.blaze.ambient",
            Kind::WitherSkeleton => "entity.wither_skeleton.ambient",
            Kind::Enderman => "entity.enderman.ambient",
            Kind::Phantom => "entity.phantom.ambient",
            Kind::Strider => "entity.strider.ambient",
            Kind::Shulker => "entity.shulker.ambient",
            Kind::ZombieVillager => "entity.zombie_villager.ambient",
            Kind::Husk => "entity.husk.ambient",
            Kind::Frostbite => "entity.frostbite.ambient",
            Kind::Stray => "entity.stray.ambient",
            Kind::Bogged => "entity.bogged.ambient",
            Kind::Parched => "entity.parched.ambient",
            Kind::Slime => "entity.slime.ambient",
            Kind::SulfurCube => "entity.sulfur_cube.ambient",
            Kind::ZombieNautilus => "entity.zombie_nautilus.ambient",
            Kind::ZombieHorse => "entity.zombie_horse.ambient",
            Kind::SkeletonHorse => "entity.skeleton_horse.ambient",
            Kind::Rabbit => "entity.rabbit.ambient",
            Kind::Wolf => "entity.wolf.ambient",
            Kind::Fox => "entity.fox.ambient",
            Kind::Donkey => "entity.donkey.ambient",
            Kind::Mule => "entity.mule.ambient",
            Kind::Llama => "entity.llama.ambient",
            Kind::Goat => "entity.goat.ambient",
            Kind::PolarBear => "entity.polar_bear.ambient",
            Kind::Parrot => "entity.parrot.ambient",
            Kind::Panda => "entity.panda.ambient",
            Kind::Ocelot => "entity.ocelot.ambient",
            Kind::Frog => "entity.frog.ambient",
            Kind::Turtle => "entity.turtle.ambient_land",
            Kind::Mooshroom => "entity.cow.ambient",
            Kind::Camel => "entity.camel.ambient",
            Kind::Armadillo => "entity.armadillo.ambient",
            Kind::Axolotl => "entity.axolotl.idle_air",
            Kind::Squid => "entity.squid.ambient",
            Kind::GlowSquid => "entity.glow_squid.ambient",
            Kind::Cod => "entity.cod.ambient",
            Kind::Salmon => "entity.salmon.ambient",
            Kind::TropicalFish => "entity.tropical_fish.ambient",
            Kind::Pufferfish => "entity.puffer_fish.ambient",
            Kind::Dolphin => "entity.dolphin.ambient",
            Kind::Nautilus => "entity.nautilus.ambient",
            Kind::Bat => "entity.bat.ambient",
            Kind::Breeze => "entity.breeze.idle_ground",
            Kind::Wither => "entity.wither.ambient",
            Kind::Warden => "entity.warden.ambient",
            Kind::Bee => "entity.bee.loop",
            Kind::Ravager => "entity.ravager.ambient",
            Kind::Vex => "entity.vex.ambient",
            Kind::Illusioner => "entity.illusioner.ambient",
            Kind::Creaking => "entity.creaking.ambient",
            Kind::PiglinBrute => "entity.piglin_brute.ambient",
            Kind::Endermite => "entity.endermite.ambient",
            Kind::Zoglin => "entity.zoglin.ambient",
            Kind::SnowGolem => "entity.snow_golem.ambient",
            Kind::Tadpole => "entity.tadpole.hurt",
            Kind::Sniffer => "entity.sniffer.idle",
            Kind::HappyGhast => "entity.happy_ghast.ambient",
            Kind::CopperGolem => "entity.copper_golem.step",
            Kind::CamelHusk => "entity.camel_husk.ambient",
            Kind::WanderingTrader => "entity.wandering_trader.ambient",
            Kind::TraderLlama => "entity.llama.ambient",
            Kind::Giant => "entity.zombie.ambient",
            Kind::Mannequin => "entity.generic.ambient",
        }
    }

    fn health(self) -> f32 {
        // The game's own figure, but for horses and llamas, which it gives a health of their own each.
        let given = self.attr().health;
        if given > 0.0 && given != 53.0 && self != Kind::Wither {
            return given;
        }
        match self {
            Kind::Pig | Kind::Cow => 10.0,
            Kind::Sheep => 8.0,
            Kind::Chicken => 4.0,
            Kind::Zombie | Kind::Creeper | Kind::Skeleton => 20.0,
            Kind::Spider => 16.0,
            Kind::Villager => 20.0,
            Kind::IronGolem => 100.0,
            Kind::Cat => 10.0,
            Kind::Horse => 22.0,
            Kind::Vindicator | Kind::Evoker | Kind::Pillager => 24.0,
            Kind::Witch => 26.0,
            Kind::Drowned | Kind::Allay => 20.0,
            Kind::Guardian => 30.0,
            Kind::ElderGuardian => 80.0,
            Kind::CaveSpider => 12.0,
            Kind::Silverfish => 8.0,
            Kind::ZombifiedPiglin | Kind::Blaze | Kind::WitherSkeleton => 20.0,
            Kind::Piglin => 16.0,
            Kind::Hoglin | Kind::Enderman => 40.0,
            Kind::Ghast => 10.0,
            // The middle size of the three (see `set_size`).
            Kind::MagmaCube => 4.0,
            Kind::Phantom | Kind::Strider => 20.0,
            Kind::Shulker => 30.0,
            Kind::ZombieVillager => 20.0,
            Kind::Husk => 20.0,
            Kind::Frostbite => 24.0,
            Kind::Stray => 20.0,
            Kind::Bogged => 16.0,
            Kind::Parched => 16.0,
            Kind::Slime => 16.0,
            Kind::SulfurCube => 8.0,
            Kind::ZombieNautilus => 15.0,
            Kind::ZombieHorse => 25.0,
            Kind::SkeletonHorse => 15.0,
            Kind::Rabbit => 3.0,
            Kind::Wolf => 8.0,
            Kind::Fox => 10.0,
            Kind::Donkey => 22.0,
            Kind::Mule => 22.0,
            Kind::Llama => 22.0,
            Kind::Goat => 10.0,
            Kind::PolarBear => 30.0,
            Kind::Parrot => 6.0,
            Kind::Panda => 20.0,
            Kind::Ocelot => 10.0,
            Kind::Frog => 10.0,
            Kind::Turtle => 30.0,
            Kind::Mooshroom => 10.0,
            Kind::Camel => 32.0,
            Kind::Armadillo => 12.0,
            Kind::Axolotl => 14.0,
            Kind::Squid => 10.0,
            Kind::GlowSquid => 10.0,
            Kind::Cod => 3.0,
            Kind::Salmon => 3.0,
            Kind::TropicalFish => 3.0,
            Kind::Pufferfish => 3.0,
            Kind::Dolphin => 10.0,
            Kind::Nautilus => 15.0,
            Kind::Bat => 6.0,
            Kind::Breeze => 30.0,
            Kind::Wither => WITHER_HEALTH,
            Kind::Warden => 500.0,
            Kind::Bee => 10.0,
            Kind::Ravager => 100.0,
            Kind::Vex => 14.0,
            Kind::Illusioner => 32.0,
            Kind::Creaking => 1.0,
            Kind::PiglinBrute => 5e+01,
            Kind::Endermite => 8e+00,
            Kind::Zoglin => 4e+01,
            Kind::SnowGolem => 4e+00,
            Kind::Tadpole => 6e+00,
            Kind::Mannequin => 20.0,
            Kind::Sniffer => 1e+01,
            Kind::HappyGhast => 2e+01,
            Kind::CopperGolem => 1e+01,
            Kind::CamelHusk => 3e+01,
            Kind::WanderingTrader => 2e+01,
            Kind::TraderLlama => 2e+01,
            Kind::Giant => 1e+02,
        }
    }

    /// Whether this animal can be fed `food` (to breed it, or to grow a baby).
    fn eats(self, food: &str) -> bool {
        touch::eats(self, food)
    }

    /// Whether it is of a kind that grows up (the game's `AgeableMob`, and tadpoles).
    fn grows(self) -> bool {
        touch::food_tag(self).is_some() || matches!(self, Kind::Dolphin | Kind::Squid | Kind::GlowSquid | Kind::Parrot | Kind::PolarBear)
    }
}

/// Where a panda's flags are in its data, and the one for sitting.
const PANDA_FLAGS: u8 = 23;
const PANDA_SITS: u8 = 8;

/// What a mannequin alone has, as the game saves it (the fields of [`MANNEQUIN`] it was given).
type Mannequin = Option<Box<Vec<(String, crate::nbt::Tag)>>>;

const MANNEQUIN: [&str; 7] = ["profile", "hidden_layers", "main_hand", "pose", "immovable", "description", "hide_description"];
/// The poses a mannequin may be put in, and the game's numbers for them.
const MANNEQUIN_POSES: [(&str, i32); 5] = [("standing", 0), ("crouching", 5), ("swimming", 3), ("fall_flying", 1), ("sleeping", 2)];

/// What the game's `ServerEntity` keeps for a creature to tell players how it
/// moves, and where its head points (the game's `LookControl`).
#[derive(Default)]
struct View {
    /// The player it is after, and those plugins have it leave alone.
    quarry: Option<Uuid>,
    spares: Vec<Uuid>,
    /// What an armadillo, goat, llama, turtle or shulker has in mind (see `quirks`).
    quirk: quirks::Quirk,
    /// A rabbit after somebody's carrots.
    raid: rabbit::Raid,
    /// A raider's part in a raid.
    band: raiding::Band,
    /// Whom a villager is trading with, and for how many ticks more unless they are seen at it again.
    customer: Option<(Uuid, u8)>,
    /// How many ticks a wandering trader or its llama stays yet (none: a trader for good), and
    /// where it keeps about, once it has got there.
    leaves: u32,
    post: Option<((i32, i32, i32), bool)>,
    /// What a villager thinks of players, and its restocking.
    dealings: Option<Box<repute::Dealings>>,
    /// Whom a fox trusts: it does not run from them.
    trusts: Vec<Uuid>,
    /// The potion effects it is under that Titan has creatures feel.
    under: Vec<crate::effects::Effect>,
    /// The player who made it angry: it goes for nobody else.
    grudge: Option<Uuid>,
    /// The blow that last hurt it, before armour: while it still flinches only a harder one lands.
    last_blow: f32,
    /// The voice it was given, and how far it has walked.
    voice: Option<u8>,
    stride: crate::steps::Stride,
    /// A sulfur cube's fuse and the like.
    cube: cube::Cube,
    allay: allay::Allay,
    parrot: parrot::Parrot,
    dolphin: dolphin::Dolphin,
    /// What a fall that hurt it is put down to.
    landed_on: Option<&'static str>,
    /// The effects those near were last told swirl round it.
    swirls: crate::effects::Swirls,
    /// Ticks a fish has been out of water.
    dry: u16,
    /// What a breeze is at.
    gale: breeze::Gale,
    /// What a sniffer is at, and how a camel sits.
    nose: sniffing::Nose,
    hump: camel::Hump,
    /// The places a villager is after, and what it is at.
    seeker: Option<Box<jobs::Seeker>>,
    /// How many ticks of its breath one under water has used up.
    wanting: u16,
    /// The warden: a pose it holds still in (emerging, roaring, digging) and for how many
    /// ticks more; its sonic boom being charged (ticks left) and the wait before the next;
    /// and whom it is angry with.
    pose: Option<(u8, u8)>,
    sonic: u8,
    sonic_wait: u8,
    wrath: Option<Box<warden::Wrath>>,
    /// The wither's side heads: whom each is after (an entity id, 0 for nobody), the tick
    /// each looks again, and how many looks running each has had nobody; the middle
    /// head's target as last shown; and ticks before it breaks the blocks round it.
    heads: [i32; 2],
    head_next: [i64; 2],
    head_idle: [u8; 2],
    head_shown: i32,
    break_in: u8,
    /// A ravager roared this tick: the creatures near it are hurt and thrown once all have moved.
    roared: bool,
    /// A ravager: ticks of its bite, of being stunned (after a shield blocked it), and of its roar.
    bite: u8,
    stunned: u8,
    roar: u8,
    /// A bee: ticks before it may go into its hive again, whether it is going in now, and
    /// how many crops it has grown since it last took nectar.
    stay_out: u16,
    entering: bool,
    crops_grown: u8,
    /// A wolf begging (head on one side) at a player holding a bone or meat: ticks left.
    beg: u16,
    /// A wolf wet from water, to shake itself dry once out.
    wet: bool,
    /// A phantom's flight (the game's `Phantom`): the point it circles over, where it is
    /// making for, whether it is swooping, ticks to its next swoop, its speed, and its
    /// circling (angle, distance, height, which way round); and whether it had a target.
    anchor: Option<(i32, i32, i32)>,
    aim: (f64, f64, f64),
    swooping: bool,
    next_swoop: i32,
    wing_speed: f32,
    circle: Option<(f32, f32, f32, f32)>,
    had_target: bool,
    /// A guardian's laser: ticks into the attack (from -10), while it has one going.
    beam: Option<i32>,
    /// Whether a guardian is shown swimming somewhere.
    moving: bool,
    /// Players an elder guardian has cursed, and until when the curse holds.
    cursed: Vec<(Uuid, i64)>,
    /// When (in world ticks) a villager last lay down to sleep.
    slept: Option<i64>,
    /// Which way its head points, and how far up or down it looks.
    head: f32,
    pitch: f32,
    /// Ticks left looking at something; at a player (the nearest), or at a spot.
    gaze: u16,
    gaze_player: bool,
    gaze_at: (f64, f64, f64),
    /// Ticks since it was first sent, and since its exact position last was.
    tick: u32,
    teleport: u32,
    /// The angles last sent, as the game packs them in a byte.
    sent_yaw: u8,
    sent_pitch: u8,
    sent_head: u8,
    /// Whether it was on the ground when last sent, its movement last sent,
    /// and where it was a tick ago (its movement is the difference).
    ground: bool,
    sent_vel: (f64, f64, f64),
    last: (f64, f64, f64),
    started: bool,
    /// A mannequin's own state.
    mannequin: Mannequin,
    /// It walked into something last tick, for how many ticks running, and
    /// the ticks before it may jump again.
    bumped: bool,
    stuck: u8,
    jump_delay: u8,
    /// A spot it picked to go to (strolling, panicking), with its height.
    goal: Option<(f64, f64, f64)>,
    /// Where its quarry was when it last worked out the way to it.
    pathed_to: Option<(f64, f64, f64)>,
    /// How hurried it is about what it is going to (a goal's speed modifier), if not its usual gait.
    speed_mod: Option<f64>,
    /// Ticks it ignores food held out after losing interest; whether it was following some.
    calm: u16,
    tempted: bool,
    /// The player holding that food, as it last saw them.
    lure: lure::Lure,
    /// Its way was cut short so as not to come out into the sun.
    shaded: bool,
    /// What it gets up to of its own accord.
    habit: habits::Habit,
    /// What it rides (its entity id, and its id for good); and what it rode when it was put
    /// away, to be got on again.
    on: Option<(i32, Uuid)>,
    awaits: Option<Uuid>,
    /// Ticks it has been going to its mate (they breed after three seconds of it).
    courting: u16,
    /// What it is fleeing, while it is.
    flee: Option<Dread>,
    /// An archer (the game's RangedBowAttackGoal): ticks it has seen (or, below 0, not
    /// seen) its target, ticks to its next draw, ticks drawing, ticks circling (and
    /// which ways), and how it is moving while it circles.
    see_time: i32,
    attack_time: i32,
    drawing: u16,
    strafing: Option<u16>,
    strafe_cw: bool,
    strafe_back: bool,
    strafe: Option<(f64, f64, f64)>,
    /// Its charge with a spear, while it is at one.
    lance: Option<Box<lance::Lance>>,
    /// Which way a creeper's swelling goes: 1 up, -1 down.
    swell_dir: i8,
    /// A witch: ticks left drinking and what, until when it is swift and fireproof,
    /// and until when what it threw at its target lasts.
    drinking: u16,
    drink: u8,
    swift_until: i64,
    swift: bool,
    fireproof_until: i64,
    slowed_until: i64,
    poisoned_until: i64,
    weakened_until: i64,
    /// A pillager's crossbow: unloaded, loading, loaded, ready; ticks at it, ticks to its shot, ticks to its next path.
    crossbow: u8,
    loading: u16,
    attack_delay: u16,
    path_delay: u16,
    /// An evoker: the spell it is casting, ticks left casting and before it takes
    /// effect, and when it may next call vexes and send fangs.
    spell: u8,
    casting: u16,
    warmup: u16,
    next_vexes: i64,
    next_fangs: i64,
    /// An illusioner: whom it last blinded (it does not blind the same one twice running).
    blinded: Option<Uuid>,
    /// A piglin: whether what it admires is its to keep (not to barter), ticks it has
    /// tried to reach gold, and ticks it leaves gold alone after giving up.
    admire_keeps: bool,
    gold_time: u16,
    no_gold: u16,
    ways: ways::Ways,
    /// The lead it is on, and where it is led this tick.
    lead: Option<leads::Lead>,
    tow: Option<(f64, f64, f64)>,
    /// Soul fire near a piglin, which it keeps from.
    repellent: Option<(f64, f64, f64)>,
    /// The creature it is after, kept until it is gone, far off or long unseen; its id for good
    /// (where known), and whether it went for it because it was hurt by it.
    foe: Option<i32>,
    foe_uuid: Uuid,
    /// Ticks before a piglin may hunt again.
    hunted: Option<u32>,
    /// The hoglin a piglin keeps away from, there being too many of them, and for how long.
    shun: Option<(i32, u32)>,
    foe_hurt: bool,
    /// An enderman: ticks since its target changed, whether its target stares at it now,
    /// and ticks it has been far from its target unstared at.
    aggro_ago: u32,
    stared: bool,
    teleport_time: u32,
    /// A fox: ticks since it last ate or took something up, and whether it is going to something lying about.
    eaten: u16,
    fetching: bool,
    /// Ticks it has frozen (up to 140), and for one that turns in powder snow the ticks it has
    /// been in it, then those left.
    frozen: u8,
    chill: u16,
    /// A copper golem at a chest: ticks left of it, and what it does there (the game's number for it).
    at_chest: Option<(u16, u8)>,
}

struct Mob {
    view: View,
    /// The displays, stands and such that ride it.
    props: Vec<i32>,
    /// The name a name tag gave it, and a tamed wolf's or cat's collar colour.
    name: Option<String>,
    /// Its name as the game shows it (with colour or other looks), when it has any.
    name_text: Option<Vec<u8>>,
    collar: u8,
    /// What commands put on it.
    marks: Marks,
    id: i32,
    uuid: Uuid,
    kind: Kind,
    pos: (f64, f64, f64),
    /// Blocks per tick: falling, and being knocked back.
    vel: (f64, f64, f64),
    on_ground: bool,
    /// Ticks during which it cannot be hurt again.
    hurt: u32,
    /// Where viewers believe it is, and which way it faces.
    sent: (f64, f64, f64),
    sent_yaw: f32,
    /// Ticks until it next makes its noise.
    chatter: u32,
    /// The cells still to walk through on the way to its target, last first.
    path: Vec<(i32, i32, i32)>,
    /// Ticks until the path is worked out again.
    repath: u32,
    yaw: f32,
    health: f32,
    target: Option<(f64, f64)>,
    wait: u32,
    panic: u32,
    /// Ticks since death; 0 while alive.
    dead: u32,
    dirty: bool,
    /// Ticks until a zombie can hit again.
    cooldown: u32,
    /// Chasing a player right now.
    hunting: bool,
    /// A creeper's fuse: ticks since it began to swell, zero when it is calm.
    fuse: u32,
    /// Ticks the creeper swells before it goes off, and the radius of its blast.
    fuse_len: u32,
    power: f32,
    /// Ticks an animal that was fed stays looking for a mate.
    love: u32,
    /// Ticks until a baby is grown; zero for an adult.
    baby: u32,
    /// Ticks before an animal can be fed into love again.
    rest: u32,
    /// The chunk of the structure it belongs to, which keeps it when players go.
    home: Option<(i32, i32)>,
    /// A villager's job and offers.
    trader: Option<Box<crate::trades::Trader>>,
    /// A villager's kind, by the biome it lives in (its `villager_type`; 2 is plains).
    look: i32,
    /// Ticks a neutral creature stays angry after being hurt.
    angry: u32,
    /// Ticks a piglin has left looking over gold it was given, before it barters.
    admire: u32,
    /// A blaze's fireballs so far in this volley; whether a shulker is open; a ghast's mouth.
    burst: u8,
    /// The height a phantom circles over.
    high: f64,
    /// A slime's or magma cube's size (1, 2 or 4); 0 for other creatures.
    size: u8,
    /// What it holds and wears: equipment slot (0 main hand, 2 feet to 5 head) and item name.
    gear: Vec<Piece>,
    /// The player riding it, and whether it has a saddle and (a horse) is tamed.
    rider: Option<(Uuid, i32)>,
    saddled: bool,
    tamed: bool,
    /// How used to riders an untamed horse is: the more, the likelier it lets one stay.
    temper: u8,
    /// A newly made wither's ticks left gathering its strength (it cannot be hurt meanwhile).
    charge: u16,
    /// A sheep with its wool shorn off (until it eats grass); a bee carrying nectar home.
    sheared: bool,
    /// The player a tamed wolf or cat belongs to, and whether it has been told to sit.
    owner: Option<Uuid>,
    sitting: bool,
    /// The door a villager opened to go through, to shut once it is through.
    door: Option<(i32, i32, i32)>,
    /// The block an enderman carries.
    carried: Option<u16>,
    /// A bee's nest or hive.
    hive: Option<(i32, i32, i32)>,
    /// The creature this one rides, by its entity id (a skeleton on a spider, a baby zombie on a chicken).
    mount: Option<i32>,
    /// A villager's bed (its head half), workstation and meeting bell, as it found them.
    bed: Option<(i32, i32, i32)>,
    work: Option<(i32, i32, i32)>,
    meet: Option<(i32, i32, i32)>,
    /// A villager asleep in its bed.
    asleep: bool,
    /// Ticks before a copper golem looks for another chest.
    searched: u16,
    /// The food a villager has eaten, in the game's points (bread 4, a carrot, potato or beetroot 1).
    food: u8,
    /// Ticks a villager stays in hiding after hearing a bell; ticks before it may call up a golem again.
    hide: u16,
    gossip: u16,
    /// Riders after the first (a happy ghast carries four; the first steers).
    passengers: Vec<(Uuid, i32)>,
    /// Ticks of weakness left (a splash potion's); ticks left before a zombie villager is cured, and who cured it.
    weak: u32,
    curing: u32,
    curer: Option<Uuid>,
    /// What a copper golem carries between chests, and the chest it is making for.
    carry: Option<Vec<u8>>,
    chest: Option<(i32, i32, i32)>,
    /// What is in the chest a donkey, mule or llama carries, if it has one; an allay's or a villager's pockets.
    pack: Option<Vec<Vec<u8>>>,
    /// Ticks a raider goes on glowing after a bell rang.
    glow: u16,
    /// The player it is after, and for how many ticks it has lost sight of them.
    prey: Option<Uuid>,
    unseen: u16,
    /// Ticks it will go on burning.
    burning: u16,
    /// How far it has fallen since it last stood on something, and the harm landing did it.
    fall: f32,
    harm: f32,
    /// Ticks of a life with an end or a change coming: a tadpole growing, a piglin
    /// out of the nether, a wandering trader's visit, a sniffer between digs.
    timer: u32,
    /// Ticks since it last fought or was hurt: only a monster left idle wanders off.
    idle: u16,
}

/// A small random number generator; mobs only need something unpredictable-looking.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn unit(&mut self) -> f64 {
        (self.next() >> 11) as f64 / (1u64 << 53) as f64
    }
    fn range(&mut self, lo: f64, hi: f64) -> f64 {
        lo + (hi - lo) * self.unit()
    }
}

struct State {
    list: Vec<Mob>,
    rng: Rng,
    /// The chunks whose structures' creatures have been made (once each, ever).
    peopled: std::collections::HashSet<(i32, i32)>,
    /// Of those, the ones that had any: these are saved.
    settled: std::collections::HashSet<(i32, i32)>,
    /// Structure creatures nobody is near, by the chunk they belong to.
    away: std::collections::HashMap<(i32, i32), Vec<Kept>>,
    /// Spawners: what each makes and ticks until it next does.
    spawners: std::collections::HashMap<(i32, i32, i32), (Kind, u32)>,
    /// Trial spawners, with how far along their trial is.
    trials: std::collections::HashMap<(i32, i32, i32), trial::Trial>,
    /// Workstations a villager has taken.
    claimed: std::collections::HashSet<(i32, i32, i32)>,
    /// Ticks since each player last slept (phantoms come for those up three nights).
    awake: std::collections::HashMap<Uuid, u32>,
    /// The creatures of chunks' structures, worked out away from the tick (it
    /// can take a while), waiting to be put there; the chunks asked for.
    ready: std::collections::HashMap<(i32, i32), Vec<StructureCreature>>,
    asked: std::collections::HashSet<(i32, i32)>,
    /// Of those, the ones not handed out yet.
    queue: Vec<(i32, i32)>,
    /// The pale garden's creaking hearts, and the creaking each has called up.
    hearts: std::collections::HashMap<(i32, i32, i32), Option<i32>>,
    /// When each creaking heart may next bleed resin.
    resin_wait: std::collections::HashMap<(i32, i32, i32), i64>,
    /// Who fed each animal in love, for the advancement breeding earns.
    lovers: std::collections::HashMap<i32, Uuid>,
    /// Advancements earned while the creatures were locked: who, the trigger, the creature and its variety.
    earned: Vec<Earned>,
    /// Tamed animals that died this tick, for their owners to hear of.
    obituaries: Vec<Obituary>,
    /// The creature each player last fought (hit, or was hit by): what their wolves go for.
    foes: std::collections::HashMap<Uuid, i32>,
    /// Bells still swinging with raiders about.
    bells: Vec<Bell>,
    /// Beds villagers have taken (their head halves).
    beds: std::collections::HashSet<(i32, i32, i32)>,
    /// The wandering trader: ticks until the next may come, and the chance in a hundred that it does.
    visits: (u32, u32),
    /// Ticks until the next pillager patrol may set out.
    patrol: u32,
    /// Ticks until phantoms may come.
    phantoms: u32,
    callers: callers::Due,
    /// An evoker's fangs, rising out of the ground.
    fangs: Vec<Fang>,
    /// The knots of leads on fences.
    knots: leads::Knots,
}

/// An evoker's fang (the game's EvokerFangs): it waits its delay, snaps up, bites
/// whoever stands on it eight ticks later for six, and is gone a second after.
struct Fang {
    core: crate::things::Core,
    /// Ticks until it snaps (counting on below zero), and its life since.
    warmup: i32,
    life: u8,
    owner: i32,
}

crate::things::has_core!(Fang);

impl crate::things::Thing for Fang {
    fn core(&self) -> &crate::things::Core {
        &self.core
    }

    fn core_mut(&mut self) -> &mut crate::things::Core {
        &mut self.core
    }

    fn kind(&self) -> &'static str {
        "evoker_fangs"
    }

    fn size(&self) -> (f64, f64) {
        (0.5, 0.8)
    }

    fn owner(&self) -> (i32, Option<Uuid>) {
        (self.owner, None)
    }

    fn write(&self, _: &Shared, who: &crate::things::Names, f: &mut crate::things::Fields) {
        f.push(("Warmup".to_owned(), crate::nbt::Tag::Int(self.warmup)));
        if let Some(owner) = who.uuid(self.owner) {
            f.push(("Owner".to_owned(), crate::script::uuid_tag(owner)));
        }
    }

    fn read(&mut self, _: &Shared, who: &crate::things::Names, t: &crate::nbt::Tag) {
        self.warmup = crate::things::int(t, "Warmup").unwrap_or(0);
        self.owner = who.owner(t, "Owner").0;
    }

    fn looks(&self, _: &mut Vec<DataEntry>) -> u8 {
        0
    }
}

/// Knots of leads and an evoker's fangs, for commands.
impl crate::things::Keeper for Mobs {
    fn each(&self, f: &mut dyn FnMut(&mut dyn crate::things::Thing) -> bool) {
        let mut state = self.state();
        let State { knots, fangs, .. } = &mut *state;
        let _ = knots.at.values_mut().all(|k| f(k)) && fangs.iter_mut().all(|t| f(t));
    }

    fn take(&self, shared: &Shared, id: i32) -> bool {
        let mut state = self.state();
        let had = state.fangs.len();
        state.fangs.retain(|f| f.id != id);
        let gone = state.fangs.len() < had;
        drop(state);
        gone || self.cut_knot(shared, id)
    }

    fn make(&self, _: &Shared, kind: &'static str, core: crate::things::Core, set: &mut dyn FnMut(&mut dyn crate::things::Thing) -> bool) -> bool {
        match kind {
            "leash_knot" => self.state().knots.make(core, set),
            "evoker_fangs" => {
                let mut f = Fang { core, warmup: 0, life: 0, owner: 0 };
                if set(&mut f) {
                    self.state().fangs.push(f);
                }
            }
            _ => return false,
        }
        true
    }
}

/// A player killed a creature: statistics, scoreboards and advancements count it.
fn count_kill(shared: &Shared, by: Uuid, creature: &'static str, uuid: Uuid) {
    use crate::statistics::{custom, kind};
    shared.statistics.add(by, kind::CUSTOM, custom::MOB_KILLS, 1);
    if let Some(t) = entity_type_of(creature) {
        shared.statistics.add(by, kind::KILLED, t, 1);
    }
    crate::advancements::award(shared, by, "player_killed_entity", &crate::advancements::Event { entity: Some(creature), ..Default::default() });
    if let Some(name) = shared.players.name_of_uuid(by) {
        shared.scoreboard.count(&shared.players, &name, "totalKillCount", 1, false);
        shared.scoreboard.team_kill(&shared.players, &name, &uuid.to_string());
    }
}

/// The head a charged creeper's blast takes off one of this kind.
fn head_of(kind: Kind) -> Option<&'static str> {
    Some(match kind {
        Kind::Zombie => "zombie_head",
        Kind::Skeleton => "skeleton_skull",
        Kind::Creeper => "creeper_head",
        Kind::WitherSkeleton => "wither_skeleton_skull",
        Kind::Piglin => "piglin_head",
        _ => return None,
    })
}

/// An advancement a creature earned a player: who, the trigger, the creature, and its variety if it has them.
pub type Earned = (Uuid, &'static str, &'static str, Option<String>);

/// Something a player did with a creature: the trigger it sets off, the creature and its
/// variety, and the item it was done with.
pub struct Deed {
    pub who: Uuid,
    pub trigger: &'static str,
    pub creature: Option<&'static str>,
    pub variety: Option<String>,
    pub item: Option<&'static str>,
    /// Whether the creature was a baby.
    pub baby: bool,
    /// What rode along, if anything (a goat in a boat).
    pub passenger: Option<&'static str>,
}

/// What harmed a creature: the kind of harm (the game's damage type) and the creature
/// or player (by entity id) that dealt it, if any.
type Cause = (&'static str, Option<i32>);

/// A blow one creature takes in a tick: whom, how hard, from where, and its cause.
type Blow = (i32, f32, (f64, f64, f64), Cause);

/// A tamed animal that died: its owner, what to call it, and what killed it.
pub type Obituary = (Uuid, titan_protocol::text::TextPart, &'static str, Option<i32>);

/// The obituary of a creature that just died, if it was someone's pet (the game's
/// `TamableAnimal.die`): wolves, cats and parrots tell their owner.
fn obituary(m: &Mob, (cause, by): Cause) -> Option<Obituary> {
    use titan_protocol::text::TextPart;
    if !m.tamed || !matches!(m.kind, Kind::Wolf | Kind::Cat | Kind::Parrot) {
        return None;
    }
    let called = m.name.clone().map_or_else(|| TextPart::Key(format!("entity.minecraft.{}", m.kind.name())), TextPart::Plain);
    Some((m.owner?, called, cause, by))
}

/// What commands put on a creature: tags (`/tag`), and the switches of its NBT.
#[derive(Clone, Debug, PartialEq, Default)]
struct Marks {
    tags: Vec<String>,
    /// Bits of [`SWITCHES`], in order.
    set: u16,
    /// Its own movement speed, most health and scale, where not its kind's.
    speed: Option<f64>,
    most_health: Option<f64>,
    scale: Option<f64>,
    /// How hard a horse jumps, each its own way.
    jump: Option<f64>,
    /// Its own spawn reinforcements odds and tempt range, where not the default.
    reinforcements: Option<f64>,
    tempt: Option<f64>,
    /// Its own follow range, knockback resistance, attack damage and armour, where not its kind's.
    follow: Option<f64>,
    resist: Option<f64>,
    attack: Option<f64>,
    armor: Option<f64>,
    /// The other attributes it has its own of, by their numbers.
    more: Vec<(u8, f64)>,
}

/// The switches: their names in a creature's NBT.
const SWITCHES: [&str; 12] = ["NoAI", "Silent", "Invulnerable", "CustomNameVisible", "Glowing", "PersistenceRequired", "NoGravity", "CanPickUpLoot", "AgeLocked", "ignited", "IsScreamingGoat", "PlayerCreated"];
const NO_AI: u16 = 1;
/// An iron golem somebody built, which never goes for a player.
const PLAYER_MADE: u16 = 2048;
const SILENT: u16 = 2;
const INVULNERABLE: u16 = 4;
const NAME_SHOWN: u16 = 8;
const GLOWING: u16 = 16;
const STAYS: u16 = 32;
/// How long a trader's llama stays without its trader.
const LLAMA_STAYS: u32 = 47_999;
const NO_GRAVITY: u16 = 64;
const PICKS_UP: u16 = 128;
/// A baby that a golden dandelion keeps one, and a creeper set alight.
const AGE_LOCKED: u16 = 256;
const LIT: u16 = 512;
const SCREAMING: u16 = 1024;

/// What a kind of creature is born with of an attribute (none if it has no such attribute), as
/// the game's `DefaultAttributes` has them.
fn born_with(kind: Kind, id: u8) -> Option<f64> {
    static TABLE: std::sync::OnceLock<Vec<Vec<(u8, f64)>>> = std::sync::OnceLock::new();
    let table = TABLE.get_or_init(|| {
        // The first line is what every living thing has; the others say where one differs.
        let mut table = vec![Vec::new(); 130];
        for line in include_str!("../data/attributes_of.txt").lines().filter(|l| !l.starts_with('#')) {
            let mut words = line.split_whitespace();
            let place = match words.next() {
                Some("*") => 129,
                Some(name) => match Kind::of_structure(name) {
                    Some(kind) => kind as usize,
                    None => continue,
                },
                None => continue,
            };
            table[place] = words.filter_map(|w| w.split_once('=')).filter_map(|(n, v)| Some((crate::attributes::id_of(n)? as u8, v.parse().ok()?))).collect();
        }
        table
    });
    [kind as usize, 129].into_iter().find_map(|i| table[i].iter().find(|a| a.0 == id).map(|a| a.1))
}

/// The numbers of the attributes creatures go by here.
mod own {
    pub const AIR_DRAG: u8 = 0;
    pub const ARMOR_TOUGHNESS: u8 = 2;
    pub const ATTACK_KNOCKBACK: u8 = 4;
    pub const BOUNCINESS: u8 = 9;
    pub const BURNING_TIME: u8 = 10;
    pub const EXPLOSION_KNOCKBACK_RESISTANCE: u8 = 12;
    pub const FALL_DAMAGE: u8 = 14;
    pub const FRICTION: u8 = 17;
    pub const GRAVITY: u8 = 18;
    pub const MOVEMENT_EFFICIENCY: u8 = 25;
    pub const OXYGEN_BONUS: u8 = 28;
    pub const SAFE_FALL: u8 = 29;
    pub const STEP_HEIGHT: u8 = 33;
    pub const WATER_EFFICIENCY: u8 = 37;
    pub const WAYPOINT_TRANSMIT: u8 = 38;
}

impl Marks {
    /// One of the lesser attributes, where it has its own of it.
    fn own(&self, id: u8) -> Option<f64> {
        self.more.iter().find(|a| a.0 == id).map(|a| a.1)
    }

    /// How it moves, where that is changed.
    fn feel(&self) -> physics::Feel {
        let usual = physics::Feel::default();
        if self.more.is_empty() {
            return usual;
        }
        physics::Feel {
            bounce: self.own(own::BOUNCINESS).unwrap_or(usual.bounce),
            friction: self.own(own::FRICTION).unwrap_or(usual.friction),
            drag: self.own(own::AIR_DRAG).unwrap_or(usual.drag),
            wades: self.own(own::WATER_EFFICIENCY).unwrap_or(usual.wades),
            strides: self.own(own::MOVEMENT_EFFICIENCY).unwrap_or(usual.strides),
        }
    }

    /// These, without the attributes that are only what its kind has.
    fn beside(self, kind: Kind) -> Self {
        let attr = kind.attr();
        Self {
            speed: self.speed.filter(|v| (v - attr.speed).abs() > 1e-6),
            most_health: self.most_health.filter(|v| (v - f64::from(kind.health())).abs() > 1e-6),
            scale: self.scale.filter(|v| *v != 1.0),
            reinforcements: self.reinforcements.filter(|v| *v != 0.0),
            tempt: self.tempt.filter(|v| *v != 10.0),
            follow: self.follow.filter(|v| (v - attr.follow).abs() > 1e-6),
            resist: self.resist.filter(|v| (v - attr.resist).abs() > 1e-6),
            attack: self.attack.filter(|v| (v - attr.attack).abs() > 1e-6),
            armor: self.armor.filter(|v| (v - attr.armor).abs() > 1e-6),
            more: self.more.into_iter().filter(|(id, v)| (v - born_with(kind, *id).unwrap_or(f64::NAN)).abs() > 1e-6).collect(),
            ..self
        }
    }

    fn has(&self, switch: u16) -> bool {
        self.set & switch != 0
    }

    fn to_game(&self) -> Vec<(String, crate::nbt::Tag)> {
        use crate::nbt::Tag;
        let mut out: Vec<(String, Tag)> = SWITCHES.iter().enumerate().filter(|(i, _)| self.set & (1 << i) != 0).map(|(_, n)| ((*n).to_owned(), Tag::Byte(1))).collect();
        if !self.tags.is_empty() {
            out.push(("Tags".to_owned(), Tag::List(self.tags.iter().cloned().map(Tag::String).collect())));
        }
        let own: Vec<Tag> = [("movement_speed", self.speed), ("max_health", self.most_health), ("scale", self.scale), ("spawn_reinforcements", self.reinforcements), ("tempt_range", self.tempt), ("jump_strength", self.jump), ("follow_range", self.follow), ("knockback_resistance", self.resist), ("attack_damage", self.attack), ("armor", self.armor)].into_iter().chain(self.more.iter().map(|(id, v)| (crate::attributes::ALL[usize::from(*id)].name, Some(*v)))).filter_map(|(n, v)| Some(crate::nbt::compound([("id", Tag::String(format!("minecraft:{n}"))), ("base", Tag::Double(v?))]))).collect();
        if !own.is_empty() {
            out.push(("attributes".to_owned(), Tag::List(own)));
        }
        out
    }

    fn from_game(tag: &crate::nbt::Tag, kind: Kind) -> Self {
        use crate::nbt::Tag;
        let mut set: u16 = SWITCHES.iter().enumerate().filter(|(_, n)| tag.get(n).and_then(Tag::as_int).is_some_and(|v| v != 0)).map(|(i, _)| 1 << i).sum();
        // `Pillager.readAdditionalSaveData` always sets this; `AbstractPiglin`'s defaults it to true.
        let picked = match kind {
            Kind::Pillager => true,
            Kind::Piglin | Kind::PiglinBrute => tag.get("CanPickUpLoot").and_then(Tag::as_int).is_none_or(|v| v != 0),
            _ => tag.get("CanPickUpLoot").and_then(Tag::as_int).is_some_and(|v| v != 0),
        };
        set = if picked { set | PICKS_UP } else { set & !PICKS_UP };
        let tags = tag.get("Tags").and_then(Tag::as_list).unwrap_or(&[]).iter().filter_map(Tag::as_str).map(str::to_owned).collect();
        let own = |name: &str| tag.get("attributes").and_then(Tag::as_list).unwrap_or(&[]).iter().find(|a| a.get("id").and_then(Tag::as_str).is_some_and(|i| i.trim_start_matches("minecraft:") == name)).and_then(|a| a.get("base")).and_then(crate::script::snbt::number);
        // (The first ten have places of their own.)
        let more = tag.get("attributes").and_then(Tag::as_list).unwrap_or(&[]).iter().filter_map(|a| {
            let name = a.get("id")?.as_str()?.trim_start_matches("minecraft:");
            let id = crate::attributes::id_of(name).filter(|_| !script::KEPT_APART.contains(&name))? as u8;
            born_with(kind, id)?;
            let known = &crate::attributes::ALL[usize::from(id)];
            Some((id, crate::script::snbt::number(a.get("base")?)?.clamp(known.least, known.most)))
        }).collect();
        Self { more, tags, set, speed: own("movement_speed"), most_health: own("max_health"), scale: own("scale"), reinforcements: own("spawn_reinforcements"), tempt: own("tempt_range"), jump: own("jump_strength"), follow: own("follow_range"), resist: own("knockback_resistance"), attack: own("attack_damage"), armor: own("armor") }
    }
}

/// What a creature remembers besides: the effects on it, the note block an allay heard (and for
/// how much longer it takes things there), that a dolphin was fed, and how long one has been dry.
#[derive(Clone, Debug, PartialEq, Default)]
struct Mind {
    under: Vec<crate::effects::Effect>,
    /// The bell a villager meets at.
    meet: Option<(i32, i32, i32)>,
    /// Whom a warden is angry with, as the game keeps it.
    wrath: Option<crate::nbt::Tag>,
    note: Option<((i32, i32, i32), u16)>,
    fed: bool,
    dry: u16,
    /// A bee: its hive, how long it keeps out of it, and how long it has left once it has stung.
    hive: Option<(i32, i32, i32)>,
    out: u16,
    stung: u16,
    /// The voice it was given (see `voice`).
    voice: Option<u8>,
    mannequin: Mannequin,
    /// How long a sniffer rests yet and where it has dug, and since when a camel has sat or stood.
    nose: (u16, Vec<(i32, i32, i32)>),
    hump: i64,
    /// How long it is yet in love, and rests after having young.
    love: u32,
    rest: u32,
    /// A turtle's beach, and whether it (or a frog) has eggs to lay; whom a fox trusts.
    beach: Option<(i32, i32, i32)>,
    egg: bool,
    trusts: Vec<Uuid>,
    dealings: Option<Box<repute::Dealings>>,
    /// A raider's raid, and the wave it came with.
    raid: Option<(i32, i32)>,
    leaves: u32,
    post: Option<((i32, i32, i32), bool)>,
    /// How long a zombie villager's cure has yet to take, and who gave it.
    curing: u32,
    curer: Option<Uuid>,
    /// Which way it looks, a pet told to sit, how used to riders a horse is, how long it burns
    /// yet, a villager's food, a cube's size and the block an enderman holds.
    yaw: Option<f32>,
    sitting: bool,
    temper: u8,
    burning: u16,
    food: u8,
    size: Option<u8>,
    holds: Option<u16>,
    /// A creeper's fuse, in ticks, and how far its blast reaches.
    primed: Option<(i16, i8)>,
    /// Its name, where that is more than plain text.
    called: Option<Vec<u8>>,
    /// What it counts down or up, where the game keeps that (see `counts`).
    timer: u32,
    charge: u16,
    /// The horns a goat has lost, the side a shulker sits on, and whether an ocelot trusts players.
    horns: u8,
    face: u8,
    trusting: bool,
    /// Whether a vindicator was named Johnny, and how long a skeleton horse has been a trap.
    johnny: bool,
    trap: Option<u32>,
    /// The creature, boat or minecart it rode.
    on: Option<Uuid>,
}

/// What the game calls a kind's `timer` and its `charge`, for those it keeps.
fn counts(kind: Kind) -> (Option<&'static str>, Option<&'static str>) {
    let timer = match kind {
        Kind::Tadpole => Some("Age"),
        Kind::Piglin | Kind::PiglinBrute | Kind::Hoglin => Some("TimeInOverworld"),
        Kind::Endermite => Some("Lifetime"),
        Kind::Chicken => Some("EggLayTime"),
        _ => None,
    };
    let charge = match kind {
        Kind::Wither => Some("Invul"),
        Kind::Armadillo => Some("scute_time"),
        Kind::Vex => Some("life_ticks"),
        _ => None,
    };
    (timer, charge)
}

/// Pets that sit when told to.
fn told_to_sit(kind: Kind) -> bool {
    matches!(kind, Kind::Wolf | Kind::Cat | Kind::Parrot)
}

impl Mind {
    fn of(m: &Mob) -> Self {
        Self { under: m.view.under.clone(), meet: m.meet, wrath: m.view.wrath.as_ref().map(|w| w.to_game()), note: m.view.allay.note(), fed: m.view.dolphin.fed, dry: if m.kind == Kind::Dolphin { m.view.dry } else { 0 }, hive: m.hive, out: m.view.stay_out, stung: if m.kind == Kind::Bee { m.charge } else { 0 }, voice: m.view.voice, mannequin: m.view.mannequin.clone(), love: m.love, rest: m.rest, beach: m.view.quirk.home.filter(|_| m.kind == Kind::Turtle), egg: m.view.quirk.egg, trusts: m.view.trusts.clone(), dealings: m.view.dealings.clone(), raid: m.view.band.member, leaves: m.view.leaves, post: m.view.post, curing: m.curing, curer: m.curer, ..Self::body_of(m) }
    }

    fn body_of(m: &Mob) -> Self {
        let (timer, charge) = counts(m.kind);
        let quirk = &m.view.quirk;
        Self {
            nose: sniffing::kept(m),
            hump: m.view.hump.since,
            yaw: Some(m.yaw),
            sitting: m.sitting && told_to_sit(m.kind),
            temper: m.temper,
            burning: m.burning,
            food: if m.kind == Kind::Villager { m.food } else { 0 },
            size: Some(m.size).filter(|s| *s > 0),
            holds: m.carried,
            timer: timer.map_or(0, |_| m.timer),
            charge: charge.map_or(0, |_| m.charge),
            horns: quirk.horns_lost,
            face: quirk.face,
            trusting: quirk.trusting,
            johnny: m.view.habit.johnny,
            primed: (m.kind == Kind::Creeper).then(|| (m.fuse_len.min(i16::MAX as u32) as i16, m.power as i8)),
            called: m.name_text.clone(),
            trap: m.view.habit.trap,
            on: m.view.on.filter(|on| m.mount == Some(on.0)).map(|on| on.1).or(m.view.awaits),
            ..Self::default()
        }
    }

    fn put(self, m: &mut Mob) {
        m.view.under = self.under;
        m.view.voice = self.voice;
        sniffing::put(m, self.nose);
        m.view.hump.since = self.hump;
        m.view.mannequin = self.mannequin;
        m.meet = self.meet;
        m.view.wrath = self.wrath.as_ref().and_then(warden::Wrath::from_game);
        m.view.allay.set_note(self.note);
        m.view.dolphin.fed = self.fed;
        m.view.dry = self.dry;
        (m.love, m.rest, m.view.trusts) = (self.love, self.rest, self.trusts);
        (m.view.quirk.home, m.view.quirk.egg) = (self.beach, self.egg);
        m.view.dealings = self.dealings;
        m.view.band.member = self.raid;
        (m.view.leaves, m.view.post, m.curing, m.curer) = (self.leaves, self.post, self.curing, self.curer);
        if m.kind == Kind::Bee {
            (m.hive, m.view.stay_out, m.charge) = (self.hive, self.out, self.stung);
        }
        m.view.awaits = self.on;
        // (Its size is seen to where it is put back, for its health hangs on it.)
        m.yaw = self.yaw.unwrap_or(m.yaw);
        if told_to_sit(m.kind) {
            m.sitting = self.sitting;
        }
        (m.temper, m.burning, m.carried) = (self.temper, self.burning, self.holds);
        if m.kind == Kind::Villager {
            m.food = self.food;
        }
        (m.view.quirk.horns_lost, m.view.quirk.face, m.view.quirk.trusting) = (self.horns, self.face, self.trusting);
        (m.view.habit.johnny, m.view.habit.trap) = (self.johnny, self.trap);
        if let Some((fuse, reach)) = self.primed {
            (m.fuse_len, m.power) = (fuse.max(0) as u32, f32::from(reach));
        }
        m.name_text = self.called;
        let (timer, charge) = counts(m.kind);
        if timer.is_some() {
            m.timer = self.timer;
        }
        if charge.is_some() {
            m.charge = self.charge;
        }
    }

    fn called_tag(&self) -> Option<crate::nbt::Tag> {
        Some(crate::nbt::read_network(self.called.as_ref()?)?.0)
    }

    /// For `creatures.txt`: as the game writes it, and what the game does not keep beside it, in hex.
    fn to_text(&self, kind: Kind) -> String {
        use crate::nbt::Tag;
        if *self == Self::default() {
            return "-".to_owned();
        }
        let mut all = self.to_game(kind);
        all.push(("id".to_owned(), Tag::String(format!("minecraft:{}", kind.name()))));
        all.extend(self.yaw.map(|y| ("Rotation".to_owned(), Tag::List(vec![Tag::Float(y), Tag::Float(0.0)]))));
        all.extend(self.called_tag().map(|t| ("CustomName".to_owned(), t)));
        all.extend(self.voice.map(|v| ("titan:voice".to_owned(), Tag::Int(i32::from(v)))));
        all.extend(self.note.map(|((x, y, z), left)| ("titan:note".to_owned(), Tag::IntArray(vec![x, y, z, i32::from(left)]))));
        all.extend(self.on.map(|u| ("titan:on".to_owned(), crate::script::uuid_tag(u))));
        if self.stung > 0 {
            all.push(("titan:stung".to_owned(), Tag::Int(i32::from(self.stung))));
        }
        crate::nbt::write_root(&Tag::Compound(all)).iter().fold("n".to_owned(), |text, b| {
            use std::fmt::Write;
            let mut text = text;
            let _ = write!(text, "{b:02x}");
            text
        })
    }

    fn from_text(text: &str) -> Self {
        if let Some(hex) = text.strip_prefix('n') {
            use crate::nbt::Tag;
            let bytes: Vec<u8> = (0..hex.len()).step_by(2).filter_map(|i| u8::from_str_radix(hex.get(i..i + 2)?, 16).ok()).collect();
            let Ok(tag) = crate::nbt::read_root(&bytes) else { return Self::default() };
            let number = |key: &str| tag.get(key).and_then(Tag::as_int);
            let note = match tag.get("titan:note") {
                Some(Tag::IntArray(n)) if n.len() == 4 => Some(((n[0], n[1], n[2]), n[3].clamp(0, 65_535) as u16)),
                _ => None,
            };
            return Self { note, on: tag.get("titan:on").and_then(crate::script::uuid_of), voice: number("titan:voice").and_then(|v| u8::try_from(v).ok()), stung: number("titan:stung").map_or(0, |n| n.clamp(0, 65_535) as u16), ..Self::from_game(&tag) };
        }
        // As an older Titan wrote it.
        let mut parts = text.split('/');
        let numbers = |s: &str| s.split(',').filter_map(|v| v.parse::<i32>().ok()).collect::<Vec<_>>();
        let under = parts.next().unwrap_or("").split('+').filter_map(|e| match numbers(e)[..] {
            [id, amplifier, ticks] => Some(crate::effects::Effect { id: u8::try_from(id).ok()?, amplifier: amplifier as u8, ticks, how: 0 }),
            _ => None,
        }).collect();
        let note = parts.next().and_then(|n| match numbers(n)[..] {
            [x, y, z, left] => Some(((x, y, z), u16::try_from(left).ok()?)),
            _ => None,
        });
        Self { under, note, fed: parts.next() == Some("1"), dry: parts.next().and_then(|d| d.parse().ok()).unwrap_or(0), hive: parts.next().and_then(|h| match numbers(h)[..] {
            [x, y, z] => Some((x, y, z)),
            _ => None,
        }), out: parts.next().and_then(|d| d.parse().ok()).unwrap_or(0), stung: parts.next().and_then(|d| d.parse().ok()).unwrap_or(0), voice: parts.next().and_then(|v| v.parse().ok()), ..Self::default() }
    }

    /// As the game writes it; the memories of an allay's brain go in with whom it likes.
    fn to_game(&self, kind: Kind) -> Vec<(String, crate::nbt::Tag)> {
        use crate::nbt::Tag;
        let mut out = Vec::new();
        if !self.under.is_empty() {
            out.push(("active_effects".to_owned(), Tag::List(self.under.iter().filter_map(|e| e.to_nbt()).collect())));
        }
        if kind == Kind::Bee {
            out.extend(self.hive.map(|(x, y, z)| ("hive_pos".to_owned(), Tag::IntArray(vec![x, y, z]))));
            out.push(("CannotEnterHiveTicks".to_owned(), Tag::Int(i32::from(self.out))));
        }
        out.extend(self.mannequin.iter().flat_map(|f| f.iter().cloned()));
        if self.love > 0 {
            out.push(("InLove".to_owned(), Tag::Int(self.love as i32)));
        }
        if self.rest > 0 {
            out.push(("Age".to_owned(), Tag::Int(self.rest as i32)));
        }
        if kind == Kind::Turtle {
            out.extend(self.beach.map(|(x, y, z)| ("home_pos".to_owned(), Tag::IntArray(vec![x, y, z]))));
            out.push(("has_egg".to_owned(), Tag::Byte(i8::from(self.egg))));
        }
        if camel::is(kind) {
            out.push(("LastPoseTick".to_owned(), Tag::Long(self.hump)));
        }
        if kind == Kind::Sniffer && self.nose != Default::default() {
            out.push(("Brain".to_owned(), crate::nbt::compound([("memories", Tag::Compound(sniffing::memories(&self.nose)))])));
        }
        if kind == Kind::Frog && self.egg {
            let egg = crate::nbt::compound([("value", Tag::Compound(Vec::new()))]);
            out.push(("Brain".to_owned(), crate::nbt::compound([("memories", crate::nbt::compound([("minecraft:is_pregnant", egg)]))])));
        }
        if !self.trusts.is_empty() {
            out.push(("Trusted".to_owned(), Tag::List(self.trusts.iter().map(|u| u.as_u128()).map(|v| Tag::IntArray(vec![(v >> 96) as i32, (v >> 64) as i32, (v >> 32) as i32, v as i32])).collect())));
        }
        out.extend(self.dealings.iter().filter(|_| matches!(kind, Kind::Villager | Kind::ZombieVillager)).flat_map(|d| d.to_game()));
        raiding::to_game(self.raid, &mut out);
        out.extend(self.wrath.iter().filter(|_| kind == Kind::Warden).map(|w| ("anger".to_owned(), w.clone())));
        if kind == Kind::ZombieVillager && self.curing > 0 {
            out.push(("ConversionTime".to_owned(), Tag::Int(self.curing as i32)));
            out.extend(self.curer.map(|u| u.as_u128()).map(|v| ("ConversionPlayer".to_owned(), Tag::IntArray(vec![(v >> 96) as i32, (v >> 64) as i32, (v >> 32) as i32, v as i32]))));
        }
        if matches!(kind, Kind::WanderingTrader | Kind::TraderLlama) {
            out.push(("DespawnDelay".to_owned(), Tag::Int(self.leaves as i32)));
        }
        if let Some(((x, y, z), arrived)) = self.post {
            out.extend([("home_pos".to_owned(), Tag::IntArray(vec![x, y, z])), ("home_radius".to_owned(), Tag::Int(16))]);
            if !arrived {
                out.push(("wander_target".to_owned(), Tag::IntArray(vec![x, y, z])));
            }
        }
        if kind == Kind::Dolphin {
            out.push(("GotFish".to_owned(), Tag::Byte(i8::from(self.fed))));
            out.push(("Moistness".to_owned(), Tag::Int(2400 - i32::from(self.dry))));
        }
        self.body_to_game(kind, &mut out);
        out
    }

    fn body_to_game(&self, kind: Kind, out: &mut Vec<(String, crate::nbt::Tag)>) {
        use crate::nbt::Tag;
        let mut put = |key: &str, value: Tag| out.push((key.to_owned(), value));
        let yes = |on: bool| Tag::Byte(i8::from(on));
        if told_to_sit(kind) {
            put("Sitting", yes(self.sitting));
        }
        if kind.tamed_by_riding() {
            put("Temper", Tag::Int(i32::from(self.temper)));
        }
        if self.burning > 0 {
            put("Fire", Tag::Short(self.burning.min(i16::MAX as u16) as i16));
        }
        if kind == Kind::Villager {
            put("FoodLevel", Tag::Byte(self.food.min(127) as i8));
        }
        if let Some(size) = self.size {
            put("Size", Tag::Int(i32::from(size) - 1));
        }
        if let Some(block) = self.holds {
            put("carriedBlockState", crate::anvil::States::get().entry(block));
        }
        let (timer, charge) = counts(kind);
        if let Some(key) = timer {
            put(key, Tag::Int(self.timer as i32));
        }
        if let Some(key) = charge.filter(|_| self.charge > 0 || kind != Kind::Vex) {
            put(key, Tag::Int(i32::from(self.charge)));
        }
        match kind {
            Kind::Goat => {
                put("HasLeftHorn", yes(self.horns & 1 == 0));
                put("HasRightHorn", yes(self.horns & 2 == 0));
            }
            Kind::Shulker => put("AttachFace", Tag::Byte(self.face as i8)),
            Kind::Ocelot => put("Trusting", yes(self.trusting)),
            Kind::Vindicator if self.johnny => put("Johnny", yes(true)),
            Kind::Creeper => {
                let (fuse, reach) = self.primed.unwrap_or((CREEPER_FUSE as i16, CREEPER_POWER as i8));
                put("Fuse", Tag::Short(fuse));
                put("ExplosionRadius", Tag::Byte(reach));
            }
            Kind::SkeletonHorse => {
                put("SkeletonTrap", yes(self.trap.is_some()));
                put("SkeletonTrapTime", Tag::Int(self.trap.unwrap_or(0) as i32));
            }
            _ => {}
        }
    }

    fn from_game(tag: &crate::nbt::Tag) -> Self {
        use crate::nbt::Tag;
        let number = |key: &str| tag.get(key).and_then(crate::script::snbt::number);
        let memory = |name: &str| tag.get("Brain")?.get("memories")?.get(name)?.get("value").cloned();
        let note = memory("minecraft:liked_noteblock").and_then(|at| match at.get("pos")? {
            Tag::IntArray(p) if p.len() == 3 => Some((p[0], p[1], p[2])),
            _ => None,
        });
        let kind = tag.get("id").and_then(Tag::as_str).and_then(|id| Kind::of_structure(id.trim_start_matches("minecraft:")));
        let left = memory("minecraft:liked_noteblock_cooldown_ticks").as_ref().and_then(crate::script::snbt::number).map_or(0, |n| n as u16);
        Self {
            under: tag.get("active_effects").and_then(Tag::as_list).unwrap_or(&[]).iter().filter_map(crate::effects::Effect::from_nbt).collect(),
            wrath: tag.get("anger").filter(|_| kind == Some(Kind::Warden)).cloned(),
            meet: memory("minecraft:meeting_point").filter(|_| kind == Some(Kind::Villager)).and_then(|at| match at.get("pos")? {
                Tag::IntArray(p) if p.len() == 3 => Some((p[0], p[1], p[2])),
                _ => None,
            }),
            note: note.zip(Some(left).filter(|l| *l > 0)),
            fed: number("GotFish").is_some_and(|n| n != 0.0),
            hive: match tag.get("hive_pos") {
                Some(Tag::IntArray(p)) if p.len() == 3 => Some((p[0], p[1], p[2])),
                _ => None,
            },
            out: number("CannotEnterHiveTicks").map_or(0, |n| n.clamp(0.0, 60_000.0) as u16),
            // (How long it has left is not kept; a minute at most.)
            stung: if number("HasStung").is_some_and(|n| n != 0.0) { 600 } else { 0 },
            voice: voice::from_game(tag),
            nose: sniffing::from_game(tag),
            hump: number("LastPoseTick").map_or(0, |n| n as i64),
            love: number("InLove").map_or(0, |n| n.clamp(0.0, 1e9) as u32),
            rest: number("Age").filter(|_| kind != Some(Kind::Tadpole)).map_or(0, |n| n.clamp(0.0, 1e9) as u32),
            beach: match tag.get("home_pos") {
                Some(Tag::IntArray(p)) if p.len() == 3 && kind == Some(Kind::Turtle) => Some((p[0], p[1], p[2])),
                _ => None,
            },
            egg: number("has_egg").is_some_and(|n| n != 0.0) || memory("minecraft:is_pregnant").is_some(),
            trusts: tag.get("Trusted").and_then(Tag::as_list).unwrap_or(&[]).iter().filter_map(|t| match t {
                Tag::IntArray(v) if v.len() == 4 => Some(Uuid::from_u128(v.iter().fold(0u128, |a, &p| (a << 32) | u128::from(p as u32)))),
                _ => None,
            }).collect(),
            mannequin: mannequin_fields(tag),
            dealings: repute::Dealings::from_game(tag),
            raid: raiding::from_game(tag),
            curing: number("ConversionTime").map_or(0, |n| n.clamp(0.0, 1e9) as u32),
            curer: match tag.get("ConversionPlayer") {
                Some(Tag::IntArray(v)) if v.len() == 4 => Some(Uuid::from_u128(v.iter().fold(0u128, |a, &p| (a << 32) | u128::from(p as u32)))),
                _ => None,
            },
            leaves: number("DespawnDelay").map_or(if tag.get("id").and_then(Tag::as_str).is_some_and(|id| id.ends_with("trader_llama")) { LLAMA_STAYS } else { 0 }, |n| n.clamp(0.0, 1e9) as u32),
            post: match (tag.get("home_pos"), number("home_radius")) {
                (Some(Tag::IntArray(p)), Some(_)) if p.len() == 3 && tag.get("id").and_then(Tag::as_str).is_some_and(|id| id.ends_with("wandering_trader")) => Some(((p[0], p[1], p[2]), tag.get("wander_target").is_none())),
                _ => None,
            },
            dry: number("Moistness").map_or(0, |n| (2400.0 - n).clamp(0.0, 60_000.0) as u16),
            ..kind.map(|k| Self::body_from_game(tag, k)).unwrap_or_default()
        }
    }

    fn body_from_game(tag: &crate::nbt::Tag, kind: Kind) -> Self {
        use crate::nbt::Tag;
        let number = |key: &str| tag.get(key).and_then(crate::script::snbt::number);
        let yes = |key: &str| number(key).is_some_and(|n| n != 0.0);
        let count = |key: Option<&str>, most: f64| key.and_then(number).map_or(0.0, |n| n.clamp(0.0, most));
        let (timer, charge) = counts(kind);
        let horn = |key: &str| u8::from(kind == Kind::Goat && number(key) == Some(0.0));
        Self {
            yaw: tag.get("Rotation").and_then(Tag::as_list).and_then(|r| r.first()).and_then(crate::script::snbt::number).map(|y| y as f32).filter(|y| y.is_finite()),
            sitting: told_to_sit(kind) && yes("Sitting"),
            temper: number("Temper").map_or(0, |n| n.clamp(0.0, 100.0) as u8),
            burning: number("Fire").map_or(0, |n| n.clamp(0.0, 32_000.0) as u16),
            food: if kind == Kind::Villager { number("FoodLevel").map_or(0, |n| n.clamp(0.0, 127.0) as u8) } else { 0 },
            size: number("Size").filter(|_| matches!(kind, Kind::Slime | Kind::MagmaCube | Kind::SulfurCube)).map(|n| n.clamp(0.0, 126.0) as u8 + 1),
            holds: tag.get("carriedBlockState").filter(|_| kind == Kind::Enderman).map(|b| crate::anvil::States::get().lookup(b)).filter(|b| *b != 0),
            timer: count(timer, 1e9) as u32,
            charge: count(charge, 65_535.0) as u16,
            horns: horn("HasLeftHorn") | horn("HasRightHorn") << 1,
            face: number("AttachFace").filter(|_| kind == Kind::Shulker).map_or(0, |n| n.clamp(0.0, 5.0) as u8),
            trusting: kind == Kind::Ocelot && yes("Trusting"),
            johnny: kind == Kind::Vindicator && yes("Johnny"),
            primed: (kind == Kind::Creeper).then(|| (number("Fuse").map_or(CREEPER_FUSE as i16, |n| n as i16), number("ExplosionRadius").map_or(CREEPER_POWER as i8, |n| n as i8))),
            called: tag.get("CustomName").filter(|t| !matches!(t, Tag::String(_))).map(crate::nbt::write_network),
            trap: (kind == Kind::SkeletonHorse && yes("SkeletonTrap")).then(|| count(Some("SkeletonTrapTime"), 1e6) as u32),
            ..Self::default()
        }
    }
}

/// A mannequin told to stay put (`immovable`).
fn held_still(m: &Mob) -> bool {
    m.view.mannequin.as_ref().is_some_and(|f| f.iter().any(|(k, v)| k == "immovable" && crate::script::snbt::number(v).is_some_and(|n| n != 0.0)))
}

/// What a mannequin's NBT says of what it alone has.
fn mannequin_fields(tag: &crate::nbt::Tag) -> Mannequin {
    if tag.get("id").and_then(crate::nbt::Tag::as_str).is_none_or(|id| id.trim_start_matches("minecraft:") != "mannequin") {
        return None;
    }
    let own: Vec<_> = MANNEQUIN.iter().filter_map(|k| tag.get(k).map(|v| ((*k).to_owned(), v.clone()))).collect();
    (!own.is_empty()).then(|| Box::new(own))
}

/// Where the game keeps when a wandering trader may come, in the world folder.
const TRADER_FILE: &str = "data/minecraft/wandering_trader.dat";

/// A structure creature put away while nobody is near.
#[derive(Clone, Debug, PartialEq)]
struct Kept {
    kind: Kind,
    pos: (f64, f64, f64),
    health: f32,
    look: i32,
    trader: Option<Box<crate::trades::Trader>>,
    saddled: bool,
    /// A sheep's wool is shorn.
    sheared: bool,
    tamed: bool,
    owner: Option<Uuid>,
    /// A villager's bed and workstation; what it wears and holds (a harness's colour
    /// among them); what a copper golem carries; a baby's time left to grow.
    bed: Option<(i32, i32, i32)>,
    work: Option<(i32, i32, i32)>,
    gear: Vec<Piece>,
    carry: Option<Vec<u8>>,
    baby: u32,
    /// Its name from a name tag; a pet's collar colour.
    name: Option<String>,
    collar: u8,
    uuid: Uuid,
    marks: Marks,
    /// What the lead it is on is tied to.
    lead: Option<leads::End>,
    pack: Option<Vec<Vec<u8>>>,
    mind: Mind,
}

impl Kept {
    fn of(m: &Mob) -> Self {
        Self { lead: m.view.lead.as_ref().map(|l| l.to), kind: m.kind, pos: m.pos, health: m.health, look: m.look, trader: m.trader.clone(), saddled: m.saddled, sheared: m.sheared, tamed: m.tamed, owner: m.owner, bed: m.bed, work: m.work, gear: m.gear.clone(), carry: m.carry.clone(), baby: m.baby, name: m.name.clone(), collar: m.collar, uuid: m.uuid, marks: m.marks.clone(), pack: m.pack.clone(), mind: Mind::of(m) }
    }

    /// The creature as the game saves an entity.
    fn to_game(&self) -> crate::nbt::Tag {
        use crate::nbt::Tag;
        let int_uuid = |u: Uuid| {
            let v = u.as_u128();
            Tag::IntArray(vec![(v >> 96) as i32, (v >> 64) as i32, (v >> 32) as i32, v as i32])
        };
        // One kept by an older Titan has no id of its own: a steady one by its place.
        let bits = (self.pos.0.to_bits() ^ self.pos.1.to_bits().rotate_left(21) ^ self.pos.2.to_bits().rotate_left(42)) as u128;
        let uuid = if self.uuid.is_nil() { Uuid::from_u128((bits << 64 | u128::from(self.kind as u32)) & !(0xF000u128 << 64) | (0x4000u128 << 64)) } else { self.uuid };
        let mut tag = vec![
            ("id".to_owned(), Tag::String(format!("minecraft:{}", self.kind.name()))),
            ("Pos".to_owned(), Tag::List(vec![Tag::Double(self.pos.0), Tag::Double(self.pos.1), Tag::Double(self.pos.2)])),
            ("Motion".to_owned(), Tag::List(vec![Tag::Double(0.0); 3])),
            ("Rotation".to_owned(), Tag::List(vec![Tag::Float(self.mind.yaw.unwrap_or(0.0)), Tag::Float(0.0)])),
            ("UUID".to_owned(), int_uuid(uuid)),
            ("Health".to_owned(), Tag::Float(self.health)),
        ];
        tag.extend(self.marks.to_game());
        if let Some(lead) = self.lead {
            tag.push(("leash".to_owned(), lead.to_game()));
        }
        // Those Titan keeps, the game is to keep too.
        if !self.marks.has(STAYS) {
            tag.push(("PersistenceRequired".to_owned(), Tag::Byte(1)));
        }
        tag.extend(self.mind.called_tag().or_else(|| self.name.clone().map(Tag::String)).map(|name| ("CustomName".to_owned(), name)));
        if matches!(self.kind, Kind::Wolf | Kind::Cat) {
            tag.push(("CollarColor".to_owned(), Tag::Byte(self.collar as i8)));
        }
        if self.baby == ALWAYS_A_BABY {
            tag.push(("IsBaby".to_owned(), Tag::Byte(1)));
        } else if self.baby > 0 {
            tag.push(("Age".to_owned(), Tag::Int(-(self.baby.min(i32::MAX as u32) as i32))));
        }
        if let Some(owner) = self.owner.filter(|_| self.tamed) {
            tag.push(("Owner".to_owned(), int_uuid(owner)));
        }
        if self.kind.tamed_by_riding() {
            tag.push(("Tame".to_owned(), Tag::Byte(i8::from(self.tamed))));
        }
        if self.kind == Kind::WanderingTrader {
            tag.extend(self.trader.as_ref().map(|t| ("Offers".to_owned(), t.offers_to_game())));
        }
        if matches!(self.kind, Kind::Villager | Kind::ZombieVillager) {
            let (profession, level) = self.trader.as_ref().map_or((0, 1), |t| (t.profession, t.level));
            let name = |list: &[&str], i: usize| format!("minecraft:{}", list.get(i).copied().unwrap_or("none"));
            tag.push(("VillagerData".to_owned(), crate::nbt::compound([("type", Tag::String(name(&crate::trades::KINDS, self.look.max(0) as usize))), ("profession", Tag::String(name(&crate::trades::PROFESSIONS, usize::from(profession)))), ("level", Tag::Int(i32::from(level)))])));
            if let Some(trader) = &self.trader {
                tag.push(("Offers".to_owned(), trader.offers_to_game()));
                tag.push(("Xp".to_owned(), Tag::Int(trader.xp as i32)));
            }
        }
        tag.extend(self.variety_to_game());
        tag.extend(self.mind.to_game(self.kind));
        tag.extend(voice::voice(self.kind, uuid, self.mind.voice).map(|v| ("sound_variant".to_owned(), Tag::String(crate::script::full(v)))));
        // What it holds and wears, and its saddle.
        let mut gear = self.gear.clone();
        match (self.kind, &self.carry) {
            (Kind::CopperGolem, Some(stack)) => gear.extend(Piece::of(0, crate::menu::Stack::from_raw(stack), gear::USUAL)),
            // The flower a mooshroom was fed, as what its stew will do.
            (Kind::Mooshroom, Some(stew)) => tag.extend(crate::components::to_nbt(&crate::menu::Stack::from_raw(stew).data).into_iter().find(|(k, _)| k.trim_start_matches("minecraft:") == "suspicious_stew_effects").map(|(_, v)| ("stew_effects".to_owned(), v))),
            _ => {}
        }
        tag.extend(gear::to_game(&gear, self.saddled));
        if self.kind == Kind::Villager {
            let items = self.pack.iter().flatten().filter_map(|s| crate::playerdata::item_tag(0, s)).collect();
            tag.push(("Inventory".to_owned(), Tag::List(items)));
            // Its bed and workstation, and the bell it meets at.
            let places = [("minecraft:home", self.bed), ("minecraft:job_site", self.work), ("minecraft:meeting_point", self.mind.meet)];
            let memories: Vec<_> = places
                .into_iter()
                .filter_map(|(name, at)| {
                    let (x, y, z) = at?;
                    let at = crate::nbt::compound([("dimension", Tag::String("minecraft:overworld".to_owned())), ("pos", Tag::IntArray(vec![x, y, z]))]);
                    Some((name.to_owned(), crate::nbt::compound([("value", at)])))
                })
                .collect();
            tag.push(("Brain".to_owned(), crate::nbt::compound([("memories", Tag::Compound(memories))])));
        }
        if self.kind == Kind::Allay {
            // What it has gathered, and whom it brings it to.
            let items = self.pack.iter().flatten().filter_map(|s| crate::playerdata::item_tag(0, s)).collect();
            tag.push(("Inventory".to_owned(), Tag::List(items)));
            let mut memories = Vec::new();
            if let Some(owner) = self.owner {
                memories.push(("minecraft:liked_player".to_owned(), crate::nbt::compound([("value", int_uuid(owner))])));
            }
            if let Some(((x, y, z), left)) = self.mind.note {
                let at = crate::nbt::compound([("dimension", Tag::String("minecraft:overworld".to_owned())), ("pos", Tag::IntArray(vec![x, y, z]))]);
                memories.push(("minecraft:liked_noteblock".to_owned(), crate::nbt::compound([("value", at)])));
                memories.push(("minecraft:liked_noteblock_cooldown_ticks".to_owned(), crate::nbt::compound([("value", Tag::Int(i32::from(left)))])));
            }
            if !memories.is_empty() {
                tag.push(("Brain".to_owned(), crate::nbt::compound([("memories", Tag::Compound(memories))])));
            }
        } else if let Some(pack) = self.pack.as_ref().filter(|_| touch::carries_chest(self.kind)) {
            tag.push(("ChestedHorse".to_owned(), Tag::Byte(1)));
            tag.push(("Items".to_owned(), Tag::List(pack.iter().enumerate().filter_map(|(i, s)| crate::playerdata::item_tag(i as i8, s)).collect())));
        }
        Tag::Compound(tag)
    }

    /// Its variety as the game saves it: a sheep's colour (and whether it is shorn), a cat's,
    /// wolf's, frog's, cow's, pig's or chicken's variant by name, a horse's markings and the like by number.
    fn variety_to_game(&self) -> Vec<(String, crate::nbt::Tag)> {
        use crate::nbt::Tag;
        let named = |list: &str| crate::config_data::registry_entry_name(list, self.look).map(|n| vec![("variant".to_owned(), Tag::String(format!("minecraft:{}", n.trim_start_matches("minecraft:"))))]).unwrap_or_default();
        let number = |key: &str| vec![(key.to_owned(), Tag::Int(self.look))];
        let word = |key: &str, words: &[&str]| words.get(self.look.max(0) as usize).map(|w| vec![(key.to_owned(), Tag::String((*w).to_owned()))]).unwrap_or_default();
        match self.kind {
            Kind::Creeper => vec![("powered".to_owned(), Tag::Byte(i8::from(self.look == CHARGED)))],
            Kind::Sheep => vec![("Color".to_owned(), Tag::Byte((self.look & 15) as i8)), ("Sheared".to_owned(), Tag::Byte(i8::from(self.sheared)))],
            // (A shulker's colour, 16 for one that has none; kept here as a hundred more than the colour.)
            Kind::Shulker => vec![("Color".to_owned(), Tag::Byte(if (100..116).contains(&self.look) { self.look - 100 } else { 16 } as i8))],
            Kind::CopperGolem => copper::to_game(self.look, self.sheared, self.work),
            Kind::Cat => named("cat_variant"),
            Kind::Wolf => named("wolf_variant"),
            Kind::Frog => named("frog_variant"),
            Kind::Cow => named("cow_variant"),
            Kind::Pig => named("pig_variant"),
            Kind::Chicken => named("chicken_variant"),
            Kind::Llama | Kind::TraderLlama => vec![("Variant".to_owned(), Tag::Int(self.look & 0xFF)), ("Strength".to_owned(), Tag::Int(touch::strength(self.look)))],
            Kind::SnowGolem => vec![("Pumpkin".to_owned(), Tag::Byte(i8::from(!self.sheared)))],
            Kind::Bee => vec![("HasNectar".to_owned(), Tag::Byte(i8::from(self.sheared))), ("HasStung".to_owned(), Tag::Byte(i8::from(self.mind.stung > 0)))],
            Kind::Bogged => vec![("sheared".to_owned(), Tag::Byte(i8::from(self.sheared)))],
            Kind::Horse | Kind::Parrot | Kind::Axolotl | Kind::TropicalFish => number("Variant"),
            Kind::Rabbit => number("RabbitType"),
            Kind::Fox => word("Type", &["red", "snow"]),
            Kind::Mooshroom => word("Type", &["red", "brown"]),
            Kind::Panda => {
                let gene = |g: i32| Tag::String(PANDA_GENES.get(g.max(0) as usize).copied().unwrap_or("normal").to_owned());
                vec![("MainGene".to_owned(), gene(self.look & 0xFF)), ("HiddenGene".to_owned(), gene((self.look >> 8) & 0xFF))]
            }
            _ => Vec::new(),
        }
    }

    /// Its variety from what the game saved (see `variety_to_game`), if it says.
    fn variety_from_game(kind: Kind, tag: &crate::nbt::Tag) -> Option<i32> {
        use crate::nbt::Tag;
        let named = |list: &str| {
            let name = tag.get("variant")?.as_str()?;
            crate::config_data::registry_entry_id(list, name).or_else(|| crate::config_data::registry_entry_id(list, name.trim_start_matches("minecraft:")))
        };
        let number = |key: &str| tag.get(key).and_then(Tag::as_int);
        let word = |key: &str, words: &[&str]| words.iter().position(|w| tag.get(key).and_then(Tag::as_str) == Some(w)).map(|i| i as i32);
        match kind {
            Kind::Creeper => number("powered").map(|p| if p != 0 { CHARGED } else { 2 }),
            Kind::Sheep => number("Color").map(|c| c & 15),
            Kind::Shulker => number("Color").map(|c| if (0..16).contains(&c) { c + 100 } else { 2 }),
            Kind::CopperGolem => copper::age_from_game(tag),
            Kind::Cat => named("cat_variant"),
            Kind::Wolf => named("wolf_variant"),
            Kind::Frog => named("frog_variant"),
            Kind::Cow => named("cow_variant"),
            Kind::Pig => named("pig_variant"),
            Kind::Chicken => named("chicken_variant"),
            Kind::Llama | Kind::TraderLlama => Some(number("Variant").unwrap_or(0) & 0xFF | number("Strength").unwrap_or(0).clamp(0, 5) << 8),
            Kind::Horse | Kind::Parrot | Kind::Axolotl | Kind::TropicalFish => number("Variant"),
            Kind::Rabbit => number("RabbitType"),
            Kind::Fox => word("Type", &["red", "snow"]),
            Kind::Mooshroom => word("Type", &["red", "brown"]),
            Kind::Panda => {
                let gene = |key: &str| PANDA_GENES.iter().position(|g| tag.get(key).and_then(Tag::as_str) == Some(g)).unwrap_or(0) as i32;
                Some(gene("MainGene") | gene("HiddenGene") << 8)
            }
            _ => None,
        }
    }

    /// A creature from an entity the game (or Paper) saved, if it is one Titan has.
    fn from_game(tag: &crate::nbt::Tag, rng: &mut Rng) -> Option<Self> {
        use crate::nbt::Tag;
        let kind = Kind::of_structure(tag.get("id").and_then(Tag::as_str)?.trim_start_matches("minecraft:"))?;
        let pos: Vec<f64> = tag.get("Pos")?.as_list()?.iter().filter_map(|t| if let Tag::Double(v) = t { Some(*v) } else { None }).collect();
        let &[x, y, z] = pos.as_slice() else { return None };
        if ![x, y, z].iter().all(|v| v.is_finite()) {
            return None;
        }
        let uuid_of = |t: &Tag| match t {
            Tag::IntArray(v) if v.len() == 4 => Some(Uuid::from_u128(v.iter().fold(0u128, |a, &p| (a << 32) | u128::from(p as u32)))),
            _ => None,
        };
        let health = match tag.get("Health") {
            Some(Tag::Float(h)) => *h,
            _ => kind.health(),
        };
        let baby = if tag.get("IsBaby").and_then(crate::script::snbt::number).is_some_and(|n| n != 0.0) {
            ALWAYS_A_BABY
        } else {
            tag.get("Age").and_then(Tag::as_int).filter(|a| *a < 0).map_or(0, |a| a.unsigned_abs())
        };
        let liked = || tag.get("Brain")?.get("memories")?.get("minecraft:liked_player")?.get("value").and_then(uuid_of);
        let owner = if kind == Kind::Allay { liked() } else { tag.get("Owner").and_then(uuid_of) };
        // Only what the game keeps: animals, the creatures of villages, tamed ones and any told
        // to stay. A wild monster in the file is passed over, as it would have wandered off.
        let stays = tag.get("PersistenceRequired").and_then(crate::script::snbt::number).is_some_and(|n| n != 0.0);
        // The name may be plain text or a text component. (Its looks are kept beside it.)
        let name = tag.get("CustomName").map(crate::script::rich::plain).filter(|n| !n.is_empty());
        if !(kind.kept_when_far() || matches!(kind, Kind::Cat) || kind == Kind::Ocelot && tag.get("Trusting").and_then(Tag::as_int) == Some(1) || kind == Kind::ZombieVillager && tag.get("ConversionTime").and_then(crate::script::snbt::number).is_some_and(|n| n > 0.0) || owner.is_some() || stays || name.is_some()) {
            return None;
        }
        let data = tag.get("VillagerData");
        let named = |key: &str, list: &[&str]| data.and_then(|d| d.get(key)).and_then(Tag::as_str).and_then(|n| list.iter().position(|x| *x == n.trim_start_matches("minecraft:")));
        let villager = matches!(kind, Kind::Villager | Kind::ZombieVillager);
        let look = if villager { named("type", &crate::trades::KINDS).map_or(2, |i| i as i32) } else { Self::variety_from_game(kind, tag).unwrap_or(0) };
        let trader = if villager {
            // (One without a job may have been told what to offer.)
            let told = tag.get("Offers").and_then(|o| o.get("Recipes")).and_then(Tag::as_list).is_some_and(|r| !r.is_empty());
            named("profession", &crate::trades::PROFESSIONS).filter(|p| *p != 0 || told).map(|profession| {
                let level = data.and_then(|d| d.get("level")).and_then(Tag::as_int).unwrap_or(1).clamp(1, 5) as u8;
                let xp = tag.get("Xp").and_then(Tag::as_int).unwrap_or(0).max(0) as u32;
                // Its own offers where each is one of its job's; else made afresh for its level.
                let own = tag.get("Offers").and_then(|o| crate::trades::Trader::from_game_offers(profession as u8, level, xp, o));
                Box::new(own.unwrap_or_else(|| crate::trades::Trader::at_level(profession as u8, level, &mut |n| (rng.next() % n.max(1) as u64) as usize, &mut crate::trades::Plains)))
            })
        } else if kind == Kind::WanderingTrader {
            let own = tag.get("Offers").and_then(|o| crate::trades::Trader::from_game_offers(crate::trades::WANDERING, 1, 0, o)).filter(|t| t.trades());
            Some(Box::new(own.unwrap_or_else(|| crate::trades::Trader::wandering(&mut |n| (rng.next() % n.max(1) as u64) as usize, &mut crate::trades::Plains))))
        } else {
            None
        };
        // What it holds and wears, and its saddle.
        let (mut gear, saddled) = gear::from_game(tag);
        let carry = match kind {
            Kind::CopperGolem => gear.iter().position(|g| g.0 == 0).map(|i| gear.remove(i).stack().to_raw()),
            Kind::Mooshroom => tag.get("stew_effects").map(|e| crate::menu::Stack { data: crate::components::from_nbt(Some(&crate::nbt::compound([("suspicious_stew_effects", e.clone())]))), ..touch::some_of("suspicious_stew", 1) }.to_raw()),
            _ => None,
        };
        let (waxed, weathers) = if kind == Kind::CopperGolem { copper::wait_from_game(tag) } else { (false, None) };
        let flag = |key: &str| tag.get(key).and_then(crate::script::snbt::number).map(|n| n != 0.0);
        let sheared = waxed || flag("Sheared") == Some(true) || flag("sheared") == Some(true) || kind == Kind::Bee && flag("HasNectar") == Some(true) || kind == Kind::SnowGolem && flag("Pumpkin") == Some(false);
        let pack = (flag("ChestedHorse") == Some(true)).then(|| {
            let mut pack = vec![vec![0]; 15];
            for (at, stack) in tag.get("Items").and_then(Tag::as_list).unwrap_or(&[]).iter().filter_map(|t| Some((t.get("Slot")?.as_int()?, crate::playerdata::item_from_tag(t)?))) {
                if let Some(place) = usize::try_from(at).ok().and_then(|i| pack.get_mut(i)) {
                    *place = stack;
                }
            }
            pack
        });
        let pack = if kind == Kind::Allay { tag.get("Inventory").and_then(Tag::as_list).and_then(|l| l.first()).and_then(crate::playerdata::item_from_tag).map(|s| vec![s]) } else { pack };
        let pack = if kind == Kind::Villager { tag.get("Inventory").and_then(Tag::as_list).filter(|l| !l.is_empty()).map(|l| l.iter().take(8).filter_map(crate::playerdata::item_from_tag).collect()) } else { pack };
        let collar = tag.get("CollarColor").and_then(Tag::as_int).filter(|c| (0..16).contains(c)).map_or(RED, |c| c as u8);
        // A villager's own bed and workplace, where they are in this world.
        let place = |name: &str| {
            let at = tag.get("Brain")?.get("memories")?.get(name)?.get("value")?;
            match at.get("pos") {
                Some(Tag::IntArray(p)) if p.len() == 3 && kind == Kind::Villager && at.get("dimension").and_then(Tag::as_str) == Some("minecraft:overworld") => Some((p[0], p[1], p[2])),
                _ => None,
            }
        };
        let (bed, work) = (place("minecraft:home"), place("minecraft:job_site").or(weathers));
        let marks = Marks::from_game(tag, kind);
        let marks = Marks { set: marks.set & !STAYS, ..marks.beside(kind) };
        Some(Kept { pack, lead: tag.get("leash").and_then(leads::End::from_game), kind, pos: (x, y, z), health, look, trader, saddled, sheared, tamed: owner.is_some() && kind != Kind::Allay || kind.tamed_by_riding() && flag("Tame") == Some(true), owner, bed, work, gear, carry, baby, name, collar, uuid: tag.get("UUID").and_then(uuid_of).unwrap_or_default(), marks, mind: Mind::from_game(tag) })
    }

    /// The fields after the owner in `creatures.txt`: bed, workstation, gear, what is carried, baby time,
    /// name and collar colour.
    fn extra_text(&self) -> String {
        let spot = |p: Option<(i32, i32, i32)>| p.map_or_else(|| "-".to_owned(), |(x, y, z)| format!("{x},{y},{z}"));
        let gear = if self.gear.is_empty() { "-".to_owned() } else { self.gear.iter().map(Piece::to_text).collect::<Vec<_>>().join("/") };
        let carry = self.carry.as_ref().map_or_else(|| "-".to_owned(), |c| c.iter().map(|b| format!("{b:02x}")).collect());
        // The name is written as its bytes in hex, so spaces in it do not split the line.
        let name = self.name.as_ref().map_or_else(|| "-".to_owned(), |n| n.bytes().map(|b| format!("{b:02x}")).collect());
        let pack = self.pack.as_ref().map_or_else(|| "-".to_owned(), |p| format!("p{}", p.iter().map(|s| s.iter().map(|b| format!("{b:02x}")).collect::<String>()).collect::<Vec<_>>().join(",")));
        let tags = if self.marks.tags.is_empty() { "-".to_owned() } else { self.marks.tags.iter().map(|t| t.bytes().map(|b| format!("{b:02x}")).collect::<String>()).collect::<Vec<_>>().join(",") };
        format!("{} {} {gear} {carry} {} {name} {} {} {} {tags}", spot(self.bed), spot(self.work), self.baby, self.collar, self.uuid.simple(), self.marks.set) + &format!(" {}", [self.marks.speed, self.marks.most_health, self.marks.scale, self.marks.reinforcements, self.marks.tempt, self.marks.jump, self.marks.follow, self.marks.resist, self.marks.attack, self.marks.armor].iter().map(|v| v.map_or_else(|| "-".to_owned(), |v| v.to_string())).chain(self.marks.more.iter().map(|(id, v)| format!("{id}={v}"))).collect::<Vec<_>>().join(",")) + &format!(" {}", self.lead.map_or_else(|| "-".to_owned(), leads::End::to_text)) + &format!(" {pack} {}", self.mind.to_text(self.kind))
    }

    fn read_extra(&mut self, words: &[&str]) {
        let spot = |w: Option<&&str>| -> Option<(i32, i32, i32)> {
            let n: Vec<i32> = w?.split(',').filter_map(|v| v.parse().ok()).collect();
            (n.len() == 3).then(|| (n[0], n[1], n[2]))
        };
        self.bed = spot(words.first());
        self.work = spot(words.get(1));
        self.gear = words.get(2).filter(|g| **g != "-").map(|g| g.split('/').filter_map(Piece::from_text).collect()).unwrap_or_default();
        self.carry = words.get(3).filter(|c| **c != "-" && c.len() % 2 == 0).and_then(|c| (0..c.len()).step_by(2).map(|i| u8::from_str_radix(c.get(i..i + 2)?, 16).ok()).collect());
        self.baby = words.get(4).and_then(|b| b.parse().ok()).unwrap_or(0);
        let text = |n: &str| (n.len() % 2 == 0 && n.is_ascii()).then(|| (0..n.len()).step_by(2).map(|i| u8::from_str_radix(&n[i..i + 2], 16).ok()).collect::<Option<Vec<u8>>>()).flatten().and_then(|b| String::from_utf8(b).ok());
        self.name = words.get(5).filter(|n| **n != "-").and_then(|n| text(n));
        self.uuid = words.get(7).and_then(|u| Uuid::parse_str(u).ok()).unwrap_or_default();
        let mut own = words.get(10).map(|w| w.split(',').map(|v| v.parse::<f64>().ok()).collect::<Vec<_>>()).unwrap_or_default().into_iter();
        let mut next = || own.next().flatten();
        let more = words.get(10).map(|w| w.split(',').filter_map(|v| v.split_once('=')).filter_map(|(id, v)| Some((id.parse().ok().filter(|id| usize::from(*id) < crate::attributes::ALL.len())?, v.parse().ok()?))).collect()).unwrap_or_default();
        self.marks = Marks { more, speed: next(), most_health: next(), scale: next(), reinforcements: next(), tempt: next(), jump: next(), follow: next(), resist: next(), attack: next(), armor: next(), set: words.get(8).and_then(|s| s.parse().ok()).unwrap_or(0), tags: words.get(9).filter(|t| **t != "-").map(|t| t.split(',').filter_map(text).collect()).unwrap_or_default() };
        self.lead = words.get(11).and_then(|w| leads::End::from_text(w));
        let bytes = |h: &str| (0..h.len()).step_by(2).map(|i| u8::from_str_radix(h.get(i..i + 2)?, 16).ok()).collect::<Option<Vec<u8>>>();
        self.pack = words.get(12).and_then(|w| w.strip_prefix('p')).map(|w| w.split(',').filter(|s| !s.is_empty()).map(|s| bytes(s).unwrap_or_else(|| vec![0])).collect());
        self.mind = words.get(13).filter(|w| **w != "-").map(|w| Mind::from_text(w)).unwrap_or_default();
        self.collar = words.get(6).and_then(|c| c.parse().ok()).filter(|c| *c < 16).unwrap_or(RED);
    }
}

impl State {
    /// Keeps a structure's creature until a player comes back; others are let go.
    fn put_away(&mut self, m: &Mob) {
        if let (Some(home), 0) = (m.kept_home(), m.dead) {
            self.away.entry(home).or_default().push(Kept::of(m));
        }
    }

    /// The lines of `creatures.txt`: chunks whose creatures were made, the
    /// creatures of structures, and spawners.
    fn to_text(&self) -> String {
        use std::fmt::Write;
        let mut out = String::from("# Titan: the creatures that belong to structures, and spawners\n");
        let mut settled: Vec<_> = self.settled.iter().collect();
        settled.sort_unstable();
        for (cx, cz) in settled {
            let _ = writeln!(out, "S {cx} {cz}");
        }
        let living = self.list.iter().filter(|m| m.dead == 0).filter_map(|m| Some((m.kept_home()?, Kept::of(m))));
        let kept = self.away.iter().flat_map(|(home, list)| list.iter().map(move |k| (*home, k.clone())));
        for ((cx, cz), k) in living.chain(kept) {
            let trader = k.trader.as_ref().map_or_else(|| "-".to_owned(), |t| t.to_token());
            // s saddled, t tamed, h shorn.
            let flags: String = [(k.saddled, 's'), (k.tamed, 't'), (k.sheared, 'h')].iter().filter(|f| f.0).map(|f| f.1).collect();
            let flags = if flags.is_empty() { "-".to_owned() } else { flags };
            let owner = k.owner.map_or_else(|| "-".to_owned(), |o| o.to_string());
            let _ = writeln!(out, "C {cx} {cz} {} {:.2} {:.2} {:.2} {:.1} {} {trader} {flags} {owner} {}", k.kind.name(), k.pos.0, k.pos.1, k.pos.2, k.health, k.look, k.extra_text());
        }
        let mut spawners: Vec<_> = self.spawners.iter().map(|(p, (k, _))| (*p, *k)).collect();
        spawners.sort_unstable_by_key(|(pos, _)| *pos);
        for ((x, y, z), kind) in spawners {
            let _ = writeln!(out, "W {x} {y} {z} {}", kind.name());
        }
        // (Those that have begun are kept with the block.)
        let mut trials: Vec<_> = self.trials.iter().filter_map(|(p, t)| Some((*p, t.untouched()?))).collect();
        trials.sort_unstable();
        for ((x, y, z), name) in trials {
            let _ = writeln!(out, "R {x} {y} {z} {name}");
        }
        // How long each player has gone without sleep (for phantoms).
        let mut awake: Vec<_> = self.awake.iter().filter(|(_, t)| **t > 0).collect();
        awake.sort_unstable();
        for (uuid, ticks) in awake {
            let _ = writeln!(out, "A {uuid} {ticks}");
        }
        out
    }

    /// Reads what [`to_text`](Self::to_text) wrote; lines it does not understand are skipped.
    fn read_text(&mut self, text: &str) {
        for line in text.lines() {
            let parts: Vec<&str> = line.split_whitespace().collect();
            let int = |i: usize| parts.get(i).and_then(|v| v.parse::<i32>().ok());
            let float = |i: usize| parts.get(i).and_then(|v| v.parse::<f64>().ok());
            match parts.first() {
                Some(&"S") => {
                    if let (Some(cx), Some(cz)) = (int(1), int(2)) {
                        self.settled.insert((cx, cz));
                        self.peopled.insert((cx, cz));
                    }
                }
                Some(&"C") => {
                    if let (Some(cx), Some(cz), Some(kind), Some(x), Some(y), Some(z), Some(health)) = (int(1), int(2), parts.get(3).and_then(|n| Kind::of_structure(n)), float(4), float(5), float(6), float(7)) {
                        let look = int(8).unwrap_or(2);
                        let trader = parts.get(9).and_then(|t| crate::trades::Trader::from_token(t)).map(Box::new);
                        let flags = parts.get(10).copied().unwrap_or("-");
                        let mut kept = Kept { pack: None, lead: None, kind, pos: (x, y, z), health: health as f32, look, trader, saddled: flags.contains('s'), sheared: flags.contains('h'), tamed: flags.contains('t'), owner: parts.get(11).and_then(|o| Uuid::parse_str(o).ok()), bed: None, work: None, gear: Vec::new(), carry: None, baby: 0, name: None, collar: RED, uuid: Uuid::nil(), marks: Marks::default(), mind: Mind::default() };
                        kept.read_extra(parts.get(12..).unwrap_or(&[]));
                        for who in parts.get(9).map(|t| crate::trades::cured_in(t)).unwrap_or_default() {
                            repute::cured_by(&mut kept.mind.dealings, who);
                        }
                        self.away.entry((cx, cz)).or_default().push(kept);
                    }
                }
                Some(&"W") => {
                    if let (Some(x), Some(y), Some(z), Some(kind)) = (int(1), int(2), int(3), parts.get(4).and_then(|n| Kind::of_structure(n))) {
                        let delay = SPAWNER_FIRST;
                        self.spawners.insert((x, y, z), (kind, delay));
                    }
                }
                Some(&"R") => {
                    if let (Some(x), Some(y), Some(z), Some(name)) = (int(1), int(2), int(3), parts.get(4)) {
                        self.trials.insert((x, y, z), trial::Trial::generated(name));
                    }
                }
                Some(&"A") => {
                    if let (Some(uuid), Some(ticks)) = (parts.get(1).and_then(|u| Uuid::parse_str(u).ok()), parts.get(2).and_then(|t| t.parse::<u32>().ok())) {
                        self.awake.insert(uuid, ticks);
                    }
                }
                _ => {}
            }
        }
    }
}

/// How near a player must be for a spawner to work, as in the game.
const SPAWNER_REACH: f64 = 16.0;
/// Ticks between a spawner's goes: the game picks from 200 to 800.
const SPAWNER_DELAY: (f64, f64) = (200.0, 800.0);
/// A spawner starts a second after a player comes near, as in the game.
const SPAWNER_FIRST: u32 = 20;

/// The creatures of each chunk of a region, as the game's entity files keep them.
type EntityChunks = std::collections::BTreeMap<(i32, i32), Vec<crate::nbt::Tag>>;

/// Something a creature is about to do to a block.
struct Wish {
    /// Who: its number, kind and where it is.
    by: (i32, &'static str, (f64, f64, f64)),
    spot: (i32, i32, i32),
    /// What the block was, and what it becomes.
    was: Option<u16>,
    to: u16,
    does: Box<dyn FnOnce(&Shared) + Send>,
}

pub struct Mobs {
    state: Mutex<State>,
    /// The last few that blew up: their ids, names and kinds.
    burst: Mutex<std::collections::VecDeque<(i32, Option<String>, Kind)>>,
    /// What players did with creatures that may earn an advancement, kept apart from the
    /// creatures themselves so it can be noted while they are being worked on.
    deeds: Mutex<Vec<Deed>>,
    /// The game's `entities` files this server wrote, each with a check of what it holds.
    game_files: Mutex<std::collections::HashMap<(i32, i32), u64>>,
    /// The bodies that are in a creature's way as blocks are: boats and shulkers, this tick.
    solid: Mutex<Vec<physics::Aabb>>,
    /// Farmland that turned to dirt: what stands on it is lifted on to the higher block next tick.
    raised: Mutex<Vec<(i32, i32, i32)>>,
    /// What creatures are about to do to blocks, done once they have all had their turn.
    wishes: Mutex<Vec<Wish>>,
    /// Chunks whose light, biomes and structures spawning or wandering asked about before they were
    /// worked out. That is slow (milliseconds a chunk, many times that on a small server),
    /// so it is never done in the tick: they are worked out in the background, and the
    /// spots in them passed over until then.
    wanted: Mutex<std::collections::HashSet<(i32, i32)>>,
    /// Whether the background is at it now.
    working: std::sync::atomic::AtomicBool,
    /// Until when (in `clock()` nanoseconds) creatures may still search out paths this
    /// tick, and whether one has yet: see `PATH_NANOS_A_TICK`.
    paths_until: std::sync::atomic::AtomicU64,
    pathed: std::sync::atomic::AtomicBool,
    /// The slowest part of the last tick, and how long it took (for the slow tick warning).
    slowest: Mutex<(&'static str, std::time::Duration)>,
    /// Whose turn took longest in the last tick (a kind of creature, or the villages' upkeep), and how long.
    slowest_turn: Mutex<Turn>,
    /// Note blocks that played since the last tick, for allays to hear.
    notes: Mutex<Vec<(i32, i32, i32)>>,
    /// The raids under way, as raiders know them.
    raids: Mutex<Vec<raiding::Going>>,
    /// What packs' structures come with besides creatures, not yet made.
    left: Mutex<Vec<StructureCreature>>,
    /// Arrows and tridents creatures have let fly this tick, not yet on their way.
    loosed: Mutex<Vec<gear::Shot>>,
}

/// How long creatures may spend a tick searching out paths (the first search always
/// runs). A search that cannot reach its end looks over hundreds of places, and many
/// creatures may want one in the same tick: those past this wait a tick, which nobody
/// sees, rather than the tick running late.
const PATH_NANOS_A_TICK: u64 = 3_000_000;

/// The slowest turn of a tick: whose it was (a kind of creature), how long it took, where
/// the creature stood, and how many chunks had to be made in all the turns of that tick.
#[derive(Debug, Clone, Copy, Default)]
pub struct Turn {
    pub whose: &'static str,
    pub took: std::time::Duration,
    pub at: (i32, i32, i32),
    pub chunks_made: u32,
    /// How many were read back from the disk in those turns, and how long that took.
    pub read_back: (u32, std::time::Duration),
    /// How long the turns of that tick waited for locks other threads held, the longest
    /// such wait and what it was for; and how long they spent searching out paths.
    pub waited: std::time::Duration,
    pub longest_wait: (std::time::Duration, &'static str),
    pub searching: std::time::Duration,
    /// How long the tick's thread had a processor during those turns: far less than they
    /// took means it was kept waiting, not working.
    pub on_processor: std::time::Duration,
}

/// How long natural spawning may take a tick.
const SPAWN_NANOS_A_TICK: u64 = 4_000_000;

/// Nanoseconds since the server started.
fn clock() -> u64 {
    static START: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
    START.get_or_init(std::time::Instant::now).elapsed().as_nanos() as u64
}

impl Default for Mobs {
    fn default() -> Self {
        // Different each time the server runs; the same in every test, so a test plays out
        // the same way each time it is run.
        let seed = if cfg!(test) { 0x5EED } else { std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(1, |d| d.as_nanos() as u64) | 1 };
        Self { state: Mutex::new(State { bells: Vec::new(), list: Vec::new(), rng: Rng(seed), peopled: Default::default(), settled: Default::default(), away: Default::default(), spawners: Default::default(), trials: Default::default(), claimed: Default::default(), beds: Default::default(), awake: Default::default(), visits: (24_000, 25), patrol: 12_000, phantoms: 0, callers: Default::default(), ready: Default::default(), asked: Default::default(), queue: Vec::new(), foes: Default::default(), hearts: Default::default(), resin_wait: Default::default(), lovers: Default::default(), earned: Vec::new(), obituaries: Vec::new(), fangs: Vec::new(), knots: Default::default() }), burst: Default::default(), wanted: Default::default(), working: Default::default(), paths_until: Default::default(), pathed: Default::default(), slowest: Mutex::new(("", std::time::Duration::ZERO)), slowest_turn: Mutex::new(Turn::default()), raids: Default::default(), left: Default::default(), loosed: Default::default(), game_files: Default::default(), solid: Default::default(), raised: Default::default(), wishes: Default::default(), notes: Default::default(), deeds: Default::default() }
    }
}

/// Whether an animal can walk through the block (air and small plants).
/// A creaking heart puts a resin clump on the pale oak wood about it: on an open face of the
/// first log it comes to that has one, looking out from the heart through logs that touch, two
/// blocks at most (`CreakingHeartBlockEntity.spreadResin`). Where it grew, if it did.
fn resin(shared: &Shared, heart: (i32, i32, i32), rng: &mut Rng) -> Option<(i32, i32, i32)> {
    let blocks = shared.world.blocks();
    let clump = blocks.state_of("resin_clump")?;
    const SIDES: [((i32, i32, i32), &str); 6] = [((0, -1, 0), "down"), ((0, 1, 0), "up"), ((0, 0, -1), "north"), ((0, 0, 1), "south"), ((-1, 0, 0), "west"), ((1, 0, 0), "east")];
    let shuffled = |rng: &mut Rng| {
        let mut order = [0usize, 1, 2, 3, 4, 5];
        for i in (1..6).rev() {
            order.swap(i, (rng.next() % (i as u64 + 1)) as usize);
        }
        order
    };
    let log = |p: (i32, i32, i32)| shared.world.block_at_resident(p.0, p.1, p.2).is_some_and(|s| crate::script::packs::in_tag("block", "pale_oak_logs", blocks.name_of(s)));
    let mut seen = std::collections::HashSet::from([heart]);
    let mut queue = std::collections::VecDeque::from([(heart, 0)]);
    let mut visited = 0;
    while let Some((at, depth)) = queue.pop_front() {
        visited += 1;
        if visited > 64 {
            break;
        }
        if log(at) {
            for i in shuffled(rng) {
                let (d, _) = SIDES[i];
                let beside = (at.0 + d.0, at.1 + d.1, at.2 + d.2);
                let Some(state) = shared.world.block_at_resident(beside.0, beside.1, beside.2) else { continue };
                // The clump's face that is against the log looks back at it.
                let back = SIDES[i ^ 1].1;
                let grown = if blocks.is_air(state) {
                    blocks.changed(clump, &[(back, "true")])
                } else if blocks.name_of(state) == "water" && blocks.property(state, "level") == Some("0") {
                    blocks.changed(clump, &[(back, "true"), ("waterlogged", "true")])
                } else if blocks.name_of(state) == "resin_clump" && blocks.property(state, back) != Some("true") {
                    blocks.changed(state, &[(back, "true")])
                } else {
                    continue;
                };
                let _ = shared.edit_block(beside, grown);
                return Some(beside);
            }
        }
        if depth < 2 {
            for i in shuffled(rng) {
                let (d, _) = SIDES[i];
                let next = (at.0 + d.0, at.1 + d.1, at.2 + d.2);
                if log(next) && seen.insert(next) {
                    queue.push_back((next, depth + 1));
                }
            }
        }
    }
    None
}

pub fn passable(shared: &Shared, x: i32, y: i32, z: i32) -> bool {
    cell_flags(shared, x, y, z) & PASS != 0
}

/// What creatures make of each block state: walk through it, stand on it, swim in it.
const PASS: u8 = 1;
const FIRM: u8 = 2;

/// The flags of the block at a place (0 where the chunk is not in memory).
fn cell_flags(shared: &Shared, x: i32, y: i32, z: i32) -> u8 {
    let Some(state) = shared.world.block_at_resident(x, y, z) else { return 0 };
    static FLAGS: std::sync::OnceLock<Vec<u8>> = std::sync::OnceLock::new();
    let flags = FLAGS.get_or_init(|| {
        let blocks = shared.world.blocks();
        (0..blocks.states())
            .map(|s| {
                let state = s as u16;
                if blocks.is_air(state) {
                    PASS
                } else if blocks.liquid_of(state).is_some() || (blocks.fluid_of(state).is_some() && height_of(blocks, state) == 0) {
                    0
                } else if height_of(blocks, state) == 0 {
                    // Nothing to bump into: plants, torches, rails, redstone, signs, open doors.
                    PASS
                } else {
                    FIRM
                }
            })
            .collect()
    });
    flags.get(usize::from(state)).copied().unwrap_or(0)
}

/// How high what can be bumped into in a block state reaches, in sixteenths of
/// a block: 0 for nothing (air, plants, torches, rails), 8 for a slab, 15 for
/// a path, 16 for a full block, 24 for a fence or wall: the top of the game's
/// own collision boxes. An open door or gate is a way through.
fn height_of(blocks: &crate::world::WorldBlocks, state: u16) -> u8 {
    if blocks.property(state, "open") == Some("true") && (blocks.name_of(state).ends_with("_door") || blocks.name_of(state).ends_with("fence_gate")) {
        return 0;
    }
    physics::top_of(state)
}

/// The top of what can be bumped into in a cell, in sixteenths; 255 where
/// the chunk is not in memory (nothing goes there).
fn top(shared: &Shared, x: i32, y: i32, z: i32) -> u8 {
    let Some(state) = shared.world.block_at_resident(x, y, z) else { return 255 };
    static TOPS: std::sync::OnceLock<Vec<u8>> = std::sync::OnceLock::new();
    let tops = TOPS.get_or_init(|| {
        let blocks = shared.world.blocks();
        (0..blocks.states()).map(|s| height_of(blocks, s as u16)).collect()
    });
    tops.get(usize::from(state)).copied().unwrap_or(16)
}

/// Whether a block of this name can be walked through: small plants and thin snow.
pub fn walk_through(n: &str) -> bool {
    let plant = ["grass", "flower", "fern", "dandelion", "poppy", "tulip", "sapling", "orchid", "allium", "bluet", "daisy", "cornflower", "lily_of_the_valley", "bush", "leaf_litter", "petals"].iter().any(|p| n.contains(p)) && !n.ends_with("_block");
    // Leaves (flowering azalea leaves among them), azalea bushes and flower pots are in the way, whatever they are called.
    let solid_anyway = n.contains("leaves") || n.contains("azalea") || n == "flower_pot" || n.starts_with("potted_");
    (plant && !solid_anyway) || n == "snow"
}

/// Whether the block can be stood on.
pub fn firm(shared: &Shared, x: i32, y: i32, z: i32) -> bool {
    cell_flags(shared, x, y, z) & FIRM != 0
}

fn cell(v: f64) -> i32 {
    v.floor() as i32
}

/// What came of a blow.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hurt {
    /// There is no such creature.
    Missing,
    /// It took no harm.
    No,
    Yes,
}

/// A blow for a creature.
pub struct Wound<'a> {
    pub from: (f64, f64, f64),
    /// The player behind it.
    pub by: Option<(Uuid, i32)>,
    pub cause: &'static str,
    pub damage: f32,
    pub reach: f64,
    /// How much harder than usual it pushes.
    pub push: f64,
    pub weapon: Option<&'a crate::menu::Stack>,
    /// What struck, where that is not the player: an arrow, say.
    pub direct: Option<crate::script::Being>,
    /// The creature behind it, where that is not a player.
    pub other: Option<i32>,
}

impl Mobs {
    /// The slowest part of the creatures' last tick, and how long it took.
    pub fn slowest_part(&self) -> (&'static str, std::time::Duration) {
        *self.slowest.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Whose turn was slowest in the creatures' last tick, and how long it took.
    pub fn slowest_turn(&self) -> Turn {
        *self.slowest_turn.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Whether a creature may search out a path now: see `PATH_NANOS_A_TICK`.
    fn may_search(&self) -> bool {
        use std::sync::atomic::Ordering;
        cfg!(test) || !self.pathed.swap(true, Ordering::Relaxed) || clock() < self.paths_until.load(Ordering::Relaxed)
    }

    /// Whether the light and biomes of a chunk not worked out yet may be worked out here
    /// and now: never in the server (it asks for them in the background instead, see
    /// `work_out_wanted`), always in tests, which have no background.
    fn may_work_out(&self, chunk: (i32, i32)) -> bool {
        if cfg!(test) {
            return true;
        }
        self.wanted.lock().unwrap_or_else(|e| e.into_inner()).insert(chunk);
        false
    }

    /// Whether a chunk's biomes are known; if not, they are asked for.
    pub fn biomes_ready(&self, shared: &Shared, chunk: (i32, i32)) -> bool {
        shared.world.biomes_kept(chunk.0, chunk.1) || self.may_work_out(chunk)
    }

    /// Whether a chunk's light is known; if not, it is asked for.
    pub fn light_ready(&self, shared: &Shared, chunk: (i32, i32)) -> bool {
        if shared.world.light_kept(chunk.0 * 16, 64, chunk.1 * 16).is_some() {
            return true;
        }
        if self.may_work_out(chunk) {
            shared.world.work_out_light(chunk.0, chunk.1);
            return true;
        }
        false
    }

    /// Works out, in the background, the light and biomes of the chunks asked about
    /// (those still in memory); one batch at a time, and what is asked meanwhile waits
    /// for the next.
    pub fn work_out_wanted(shared: &std::sync::Arc<Shared>) {
        use std::sync::atomic::Ordering;
        if shared.mobs.working.load(Ordering::Relaxed) {
            return;
        }
        let chunks: Vec<(i32, i32)> = shared.mobs.wanted.lock().unwrap_or_else(|e| e.into_inner()).drain().collect();
        if chunks.is_empty() {
            return;
        }
        shared.mobs.working.store(true, Ordering::Relaxed);
        let shared = std::sync::Arc::clone(shared);
        tokio::task::spawn_blocking(move || {
            crate::stats::background_thread();
            for (cx, cz) in chunks {
                if shared.world.is_resident(cx, cz) {
                    if shared.world.light_kept(cx * 16, 64, cz * 16).is_none() {
                        shared.world.work_out_light(cx, cz);
                    }
                    if !shared.world.biomes_kept(cx, cz) {
                        shared.world.biome_at(cx * 16, 64, cz * 16);
                    }
                    if shared.dim == 0 && !shared.world.haunts_known(cx, cz) {
                        shared.world.haunt_at((cx * 16, 64, cz * 16));
                    }
                }
            }
            shared.mobs.working.store(false, Ordering::Relaxed);
        });
    }

    fn state(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Writes the creatures of structures and the spawners to `creatures.txt` in `dir`, and
    /// when the wandering trader may come next, as the game keeps it, with the overworld's.
    pub fn save(&self, dir: &std::path::Path) -> std::io::Result<()> {
        let (text, visits) = {
            let state = self.state();
            (state.to_text(), state.visits)
        };
        if crate::layout::land(dir) != dir {
            crate::nbt::save_data(&dir.join(TRADER_FILE), crate::nbt::compound([("spawn_delay", crate::nbt::Tag::Int(visits.0 as i32)), ("spawn_chance", crate::nbt::Tag::Int(visits.1 as i32))]))?;
        }
        let path = dir.join("creatures.txt");
        let temporary = dir.join("creatures.txt.tmp");
        std::fs::write(&temporary, text)?;
        std::fs::rename(temporary, path)
    }

    /// Reads them back, when the server starts. A world from the game or Paper, which has no
    /// `creatures.txt`, has its creatures read from the game's own `entities` files instead.
    pub fn load(&self, dir: &std::path::Path) {
        if let Some(kept) = crate::nbt::read_data(&dir.join(TRADER_FILE)) {
            let n = |k: &str, usual: u32| kept.get(k).and_then(crate::nbt::Tag::as_int).and_then(|n| u32::try_from(n).ok()).unwrap_or(usual);
            self.state().visits = (n("spawn_delay", 24_000), n("spawn_chance", 25));
        }
        if let Ok(text) = std::fs::read_to_string(dir.join("creatures.txt")) {
            self.state().read_text(&text);
            return;
        }
        let mut state = self.state();
        for entry in std::fs::read_dir(crate::layout::land(dir).join("entities")).into_iter().flatten().flatten() {
            if !entry.file_name().to_string_lossy().ends_with(".mca") {
                continue;
            }
            let Ok(bytes) = std::fs::read(entry.path()) else { continue };
            for chunk in crate::anvil::decode_tag_region(&bytes) {
                let mut found = Vec::new();
                for entity in chunk.get("Entities").and_then(crate::nbt::Tag::as_list).unwrap_or(&[]) {
                    seats::unfold(entity, None, &mut found);
                }
                for (entity, on) in found {
                    if let Some(mut kept) = Kept::from_game(entity, &mut state.rng) {
                        kept.mind.on = on;
                        let home = (cell(kept.pos.0) >> 4, cell(kept.pos.2) >> 4);
                        state.settled.insert(home);
                        state.peopled.insert(home);
                        state.away.entry(home).or_default().push(kept);
                    }
                }
            }
        }
    }

    /// Writes the creatures that are kept (those of `creatures.txt`) as the game keeps
    /// creatures too, in `entities/r.X.Z.mca` in `dir`, so a world taken to the game or Paper
    /// has its villagers, golems and pets; `others` (frames, armor stands and the like) go in
    /// with them. Only files whose creatures changed are written.
    pub fn save_for_the_game(&self, dir: &std::path::Path, others: Vec<((i32, i32), crate::nbt::Tag)>) -> std::io::Result<()> {
        let mut regions: std::collections::BTreeMap<(i32, i32), EntityChunks> = Default::default();
        let (mut all, mut rides) = (Vec::new(), Vec::new());
        {
            let state = self.state();
            let living = state.list.iter().filter(|m| m.dead == 0 && m.kept_home().is_some()).map(Kept::of);
            let kept = state.away.values().flatten().cloned();
            for k in living.chain(kept) {
                let chunk = (cell(k.pos.0) >> 4, cell(k.pos.2) >> 4);
                all.push((chunk, k.to_game()));
                rides.extend(k.mind.on.map(|on| (all.len() - 1, on)));
            }
        }
        all.extend(others);
        for (chunk, tag) in seats::fold(all, rides) {
            regions.entry((chunk.0 >> 5, chunk.1 >> 5)).or_default().entry(chunk).or_default().push(tag);
        }
        let mut written = self.game_files.lock().unwrap_or_else(|e| e.into_inner());
        let folder = crate::layout::land(dir).join("entities");
        // Regions whose creatures have all gone since they were written: written empty.
        let gone: Vec<(i32, i32)> = written.keys().filter(|r| !regions.contains_key(r)).copied().collect();
        for region in gone {
            regions.insert(region, Default::default());
        }
        for ((rx, rz), chunks) in regions {
            let tags: Vec<(i32, i32, crate::nbt::Tag)> = chunks
                .into_iter()
                .map(|((x, z), entities)| (x, z, crate::nbt::compound([("DataVersion", crate::nbt::Tag::Int(crate::anvil::DATA_VERSION)), ("Position", crate::nbt::Tag::IntArray(vec![x, z])), ("Entities", crate::nbt::Tag::List(entities))])))
                .collect();
            let bytes = crate::anvil::encode_tag_region(&tags);
            let hash = bytes.iter().fold(0xcbf2_9ce4_8422_2325u64, |h, b| (h ^ u64::from(*b)).wrapping_mul(0x100_0000_01b3));
            if written.get(&(rx, rz)) == Some(&hash) {
                continue;
            }
            std::fs::create_dir_all(&folder)?;
            let path = folder.join(format!("r.{rx}.{rz}.mca"));
            let temporary = path.with_extension("mca.tmp");
            std::fs::write(&temporary, &bytes)?;
            std::fs::rename(&temporary, &path)?;
            if tags.is_empty() {
                written.remove(&(rx, rz));
            } else {
                written.insert((rx, rz), hash);
            }
        }
        Ok(())
    }

    /// A villager's job and offers, if this is a villager; `None` inside for one with nothing to trade.
    pub fn trader(&self, entity_id: i32) -> Option<Option<crate::trades::Trader>> {
        let state = self.state();
        let m = state.list.iter().find(|m| m.id == entity_id && m.dead == 0 && matches!(m.kind, Kind::Villager | Kind::WanderingTrader))?;
        Some(m.trader.as_deref().filter(|t| t.trades()).cloned())
    }

    /// A villager is trading with somebody at `at`: it stays with them a while. Whether it can,
    /// alive and no more than `reach` from them.
    pub fn serve(&self, entity_id: i32, who: Uuid, at: (f64, f64, f64), reach: f64) -> bool {
        self.with(entity_id, |m| {
            let eyes = (at.0, at.1 + 1.62, at.2);
            let half = m.kind.attr().width / 2.0;
            let off = |a: f64, low: f64, high: f64| (low - a).max(a - high).max(0.0);
            let gap = (off(eyes.0, m.pos.0 - half, m.pos.0 + half).powi(2) + off(eyes.1, m.pos.1, m.pos.1 + m.kind.attr().height).powi(2) + off(eyes.2, m.pos.2 - half, m.pos.2 + half).powi(2)).sqrt();
            let can = gap <= reach && m.view.customer.is_none_or(|c| c.0 == who);
            if can {
                m.view.customer = Some((who, 15));
            }
            can
        }) == Some(true)
    }

    /// Whether a villager has no time for a player: it sleeps, or trades with another.
    pub fn engaged(&self, entity_id: i32, who: Uuid) -> bool {
        self.with(entity_id, |m| m.asleep || m.view.customer.is_some_and(|c| c.0 != who)) == Some(true)
    }

    /// A player made these trades with a villager: it learns from them, and
    /// may reach a new level with new offers, and thinks the better of them. Returns what it
    /// offers now, and how many levels it rose.
    pub fn record_trades(&self, shared: &Shared, who: Uuid, entity_id: i32, made: &[usize]) -> Option<(crate::trades::Trader, u32)> {
        let mut state = self.state();
        let State { list, rng, .. } = &mut *state;
        let m = list.iter_mut().find(|m| m.id == entity_id && m.dead == 0)?;
        let trader = m.trader.as_mut()?;
        let mut levelled = 0;
        let mut origin = Homeland { shared, at: m.pos, kind: m.look as u8 };
        for &offer in made {
            levelled += u32::from(trader.traded(offer, &mut |n| (rng.next() % n as u64) as usize, &mut origin));
        }
        let now = (**trader).clone();
        let id = m.id;
        if m.kind == Kind::Villager {
            // Four points of `trading` gossip for every trade made (`GossipType.TRADING`).
            repute::of(m).add(who, repute::TRADING, 4 * made.len() as i32);
            shared.players.broadcast_near(frame(&EntityEvent { entity_id, event: 14 }), cell(m.pos.0), cell(m.pos.2));
        }
        if levelled > 0 {
            show_villager(shared, m);
        }
        drop(state);
        self.answer(shared, id, None);
        if levelled > 0 {
            self.give_effect(shared, id, crate::effects::Effect { id: crate::effects::id::REGENERATION, amplifier: 0, ticks: 200, how: 0 });
        }
        Some((now, levelled))
    }

    /// A note block played (allays hear it in the next tick).
    pub fn note_played(&self, at: (i32, i32, i32)) {
        let mut notes = self.notes.lock().unwrap_or_else(|e| e.into_inner());
        if notes.len() < 64 {
            notes.push(at);
        }
    }

    /// A villager's "no" when it has nothing to trade.
    pub fn refuse(&self, shared: &Shared, entity_id: i32) {
        let state = self.state();
        if let Some(m) = state.list.iter().find(|m| m.id == entity_id) {
            repute::shake(shared, m);
        }
        if let (Some(m), Some(sound)) = (state.list.iter().find(|m| m.id == entity_id), crate::sounds::id("entity.villager.no")) {
            shared.players.broadcast_near(frame(&EntitySound { sound, source: sound_source::NEUTRAL, entity_id, volume: 1.0, pitch: 1.0 }), cell(m.pos.0), cell(m.pos.2));
        }
    }

    /// A spawn egg used on a block. On a spawner it gives it the egg's
    /// creature; elsewhere the creature appears beside the clicked face.
    /// Returns whether the egg was used.
    pub fn use_egg(&self, shared: &Shared, egg: &str, clicked: (i32, i32, i32), beside: (i32, i32, i32)) -> bool {
        let Some(creature) = egg.strip_suffix("_spawn_egg") else { return false };
        // The dragon is no ordinary creature: it hangs where it came out.
        if creature == "ender_dragon" {
            let at = (f64::from(beside.0) + 0.5, f64::from(beside.1), f64::from(beside.2) + 0.5);
            return crate::things::summon(shared, "ender_dragon", at, &crate::nbt::Tag::Compound(Vec::new())).is_some();
        }
        let Some(kind) = Kind::of_structure(creature) else { return false };
        let blocks = shared.world.blocks();
        let mut state = self.state();
        let cage = shared.world.block_at(clicked.0, clicked.1, clicked.2).map_or("", |s| blocks.name_of(s));
        if cage == "spawner" {
            shared.world.entities().set_spawner(clicked, creature);
            state.spawners.remove(&clicked);
            crate::script::blocks::show(shared, clicked);
            return true;
        }
        if cage == "trial_spawner" {
            trial::hatch(shared, &mut state.trials, clicked, creature);
            return true;
        }
        let at = (f64::from(beside.0) + 0.5, f64::from(beside.1), f64::from(beside.2) + 0.5);
        let state = &mut *state;
        let m = crate::java::heard::because("SPAWNER_EGG", || make(shared, kind, at, None, &mut state.rng));
        if kind == Kind::Villager {
            show_villager(shared, &m);
        }
        state.list.push(m);
        true
    }

    /// A player right-clicked a creature holding `held`: a saddle goes on one
    /// that takes it, and one that can be ridden is got on (a horse not yet
    /// tamed may throw them off). Returns `Some(used_the_item)` if this was riding.
    pub fn ride(&self, shared: &Shared, rider: (Uuid, i32), entity_id: i32, held: &crate::menu::Stack) -> Option<bool> {
        let mut state = self.state();
        if state.list.iter().any(|m| m.rider.is_some_and(|r| r.0 == rider.0) || m.passengers.iter().any(|p| p.0 == rider.0)) {
            return None;
        }
        let State { list, rng, .. } = &mut *state;
        let m = list.iter_mut().find(|m| m.id == entity_id && m.dead == 0 && m.baby == 0 && m.kind.rideable() && (m.kind != Kind::SkeletonHorse || m.tamed))?;
        let horse = m.kind.tamed_by_riding();
        // A happy ghast takes a harness (of any colour) where others take a saddle.
        let (slot, at) = if m.kind == Kind::HappyGhast { ("body", BODY_SLOT) } else { ("saddle", SADDLE_SLOT) };
        let fits = touch::suits(m.kind, held, slot) && crate::uses::says(held, "equippable").is_some_and(|how| crate::uses::yes(&how, "equip_on_interact", false));
        let wild = !m.tamed && (horse || m.kind == Kind::Nautilus || m.kind == Kind::ZombieNautilus);
        if fits && !m.saddled && !wild {
            touch::put_on(shared, m, at, crate::menu::Stack { count: 1, ..held.clone() });
            return Some(true);
        }
        // A harnessed happy ghast takes three more riders behind the one who steers.
        // (And a camel one, saddled or not.)
        if m.rider.is_some() && (camel::is(m.kind) && m.passengers.is_empty() || m.kind == Kind::HappyGhast && m.saddled && m.passengers.len() < 3 && !fits) {
            m.passengers.push(rider);
            shared.players.broadcast(frame(&titan_protocol::packets::play::SetPassengers { vehicle: entity_id, passengers: riders_of(m) }));
            return Some(false);
        }
        // A horse can be got on to tame it; the others only with a saddle on.
        let bareback = horse || camel::is(m.kind) || m.tamed && matches!(m.kind, Kind::Nautilus | Kind::ZombieNautilus);
        if m.rider.is_some() || !(m.saddled || bareback) {
            return None;
        }
        m.rider = Some(rider);
        m.target = None;
        m.path.clear();
        shared.players.broadcast(frame(&titan_protocol::packets::play::SetPassengers { vehicle: entity_id, passengers: vec![rider.1] }));
        shared.mobs.did(Deed { who: rider.0, trigger: "started_riding", creature: Some(m.kind.name()), variety: None, item: None, baby: false, passenger: None });
        if horse && !m.tamed {
            // Each try makes it likelier to take to its rider (`AbstractHorse.tameWithName`).
            if (rng.next() % 100) < u64::from(m.temper) {
                m.tamed = true;
                crate::happen::later(crate::happen::Of::Tame, || about![entity_id, rider.0]);
                shared.mobs.did(Deed { who: rider.0, trigger: "tame_animal", creature: Some(m.kind.name()), variety: None, item: None, baby: false, passenger: None });
                shared.players.broadcast_near(frame(&EntityEvent { entity_id, event: 7 }), cell(m.pos.0), cell(m.pos.2));
                shared.players.broadcast_near(frame(&SetEntityData { entity_id, entries: vec![DataEntry::Byte(HORSE_FLAGS, HORSE_TAME)] }), cell(m.pos.0), cell(m.pos.2));
            } else {
                m.temper = m.temper.saturating_add(5).min(if matches!(m.kind, Kind::Llama | Kind::TraderLlama) { 30 } else { 100 });
                // It bucks them off in a moment.
                m.cooldown = 40;
            }
        }
        Some(false)
    }

    /// The player gets off what they ride. Returns where they should stand.
    pub fn dismount(&self, shared: &Shared, rider: Uuid) -> Option<(f64, f64, f64)> {
        let mut state = self.state();
        let m = state.list.iter_mut().find(|m| m.rider.is_some_and(|r| r.0 == rider) || m.passengers.iter().any(|p| p.0 == rider))?;
        if m.passengers.iter().any(|p| p.0 == rider) {
            m.passengers.retain(|p| p.0 != rider);
        } else {
            // The one who steered gets off: the next rider takes the reins.
            m.rider = (!m.passengers.is_empty()).then(|| m.passengers.remove(0));
        }
        // A creature someone saddled or tamed is theirs: kept, like a village's, where it was left.
        if m.saddled || m.tamed {
            m.home = Some((cell(m.pos.0) >> 4, cell(m.pos.2) >> 4));
        }
        shared.players.broadcast(frame(&titan_protocol::packets::play::SetPassengers { vehicle: m.id, passengers: riders_of(m) }));
        Some((m.pos.0, m.pos.1 + 0.2, m.pos.2))
    }

    /// The rider of a saddled pig or strider used the stick it follows: it
    /// runs faster for a while (its rider's game does the running).
    pub fn boost(&self, shared: &Shared, rider: Uuid) -> bool {
        let mut state = self.state();
        let State { list, rng, .. } = &mut *state;
        let Some(m) = list.iter_mut().find(|m| m.rider.is_some_and(|r| r.0 == rider) && matches!(m.kind, Kind::Pig | Kind::Strider)) else { return false };
        let ticks = 140 + (rng.next() % 841) as i32;
        shared.players.broadcast(frame(&SetEntityData { entity_id: m.id, entries: vec![DataEntry::Int(BOOST_TIME, ticks)] }));
        true
    }

    /// A player right-clicked a wolf or cat holding `held`: a bone (a wolf) or
    /// raw cod or salmon (a cat) tames a wild one one time in three; their own
    /// sits or stands up. Returns `Some(used_the_item)` if it was one of these.
    /// Morning: a tamed cat near where its owner slept may have brought them something
    /// (seven times in ten), from the game's table of cats' gifts. `beds` are the beds just left.
    pub fn morning_gifts(&self, shared: &Shared, beds: &[(i32, i32, i32)]) {
        let close = |a: (f64, f64, f64), b: (i32, i32, i32), reach: f64| (a.0 - f64::from(b.0)).abs() < reach && (a.1 - f64::from(b.1)).abs() < reach && (a.2 - f64::from(b.2)).abs() < reach;
        // (Seven times in ten, as the morning has it in the game's `day` timeline.)
        let gift_chance = crate::environment::number(shared, "gameplay/cat_waking_up_gift_chance", beds.first().copied());
        let cats: Vec<(f64, f64, f64)> = {
            let mut state = self.state();
            let State { list, rng, .. } = &mut *state;
            list.iter().filter(|m| m.kind == Kind::Cat && m.tamed && m.dead == 0 && m.baby == 0).filter(|m| m.owner.and_then(|o| shared.players.friend(o)).is_some_and(|owner| beds.iter().any(|bed| close(owner, *bed, 3.0) && close(m.pos, *bed, 10.0)))).filter(|_| rng.unit() < gift_chance).map(|m| m.pos).collect()
        };
        for at in cats {
            for stack in crate::script::loot::gift(shared, "gameplay/cat_morning_gift", at) {
                shared.drops.spawn(&shared.players, shared.next_entity_id(), (at.0, at.1 + 0.3, at.2), stack);
            }
        }
    }

    /// Notes something that may earn an advancement (see [`Deed`]).
    pub fn did(&self, deed: Deed) {
        self.deeds.lock().unwrap_or_else(|e| e.into_inner()).push(deed);
    }

    pub fn take_deeds(&self) -> Vec<Deed> {
        std::mem::take(&mut *self.deeds.lock().unwrap_or_else(|e| e.into_inner()))
    }

    /// Advancements creatures earned players since last asked: who, the trigger, the creature and its variety.
    pub fn take_earned(&self) -> Vec<Earned> {
        std::mem::take(&mut self.state().earned)
    }

    /// The tamed animals that died since last asked, for their owners to be told.
    pub fn take_obituaries(&self) -> Vec<Obituary> {
        std::mem::take(&mut self.state().obituaries)
    }

    pub fn tame_or_sit(&self, shared: &Shared, entity_id: i32, player: Uuid, held: Option<&str>) -> Option<bool> {
        let mut state = self.state();
        let State { list, rng, lovers, .. } = &mut *state;
        let m = list.iter_mut().find(|m| m.id == entity_id && m.dead == 0 && matches!(m.kind, Kind::Wolf | Kind::Cat))?;
        if m.tamed {
            let owned = m.owner == Some(player);
            // Its food heals it when hurt (a cat's, from its owner); at full health it is ready
            // to breed, and a young one grows, whoever feeds it (the game's `mobInteract`).
            // A dye is for its collar, not for sitting down.
            if let Some(food) = held.filter(|f| m.kind.eats(f)) {
                let most = if m.kind == Kind::Wolf { 40.0 } else { m.most_health() };
                if m.health < most && (owned || m.kind == Kind::Wolf) {
                    let heal = if m.kind == Kind::Wolf { 2.0 * wolf_food(food).unwrap_or(1.0) } else { 2.0 };
                    m.health = (m.health + heal).min(most);
                    return Some(true);
                }
                if breeding::fed(shared, m, player, lovers) {
                    return Some(true);
                }
            }
            if !owned {
                return None;
            }
            if held.is_some_and(|h| h.ends_with("_dye")) {
                return None;
            }
            m.sitting = !m.sitting;
            m.target = None;
            m.path.clear();
            shared.players.broadcast_near(frame(&tame_data(m)), cell(m.pos.0), cell(m.pos.2));
            return Some(false);
        }
        let food = match m.kind {
            Kind::Wolf => matches!(held, Some("bone")),
            _ => matches!(held, Some("cod" | "salmon")),
        };
        if !food || m.angry > 0 {
            // A wild wolf eats too, though it has no young until it is tamed.
            let eaten = m.kind == Kind::Wolf && held.is_some_and(|f| m.kind.eats(f)) && breeding::fed(shared, m, player, lovers);
            return eaten.then_some(true);
        }
        if rng.next() % 3 == 0 {
            if crate::happen::wanted(crate::happen::Of::Tame) {
                // (Plugins are asked with nothing held, and it may be gone by the time they answer.)
                drop(state);
                if crate::happen::tell(crate::happen::Of::Tame, || about![entity_id, player]).no() {
                    return Some(true);
                }
                state = self.state();
            }
            let State { list, earned, .. } = &mut *state;
            let m = list.iter_mut().find(|m| m.id == entity_id && m.dead == 0)?;
            m.tamed = true;
            m.owner = Some(player);
            m.sitting = true;
            m.home = Some((cell(m.pos.0) >> 4, cell(m.pos.2) >> 4));
            m.target = None;
            if m.kind == Kind::Wolf {
                m.health = 40.0;
            }
            earned.push((player, "tame_animal", m.kind.name(), variety_name(m)));
            shared.players.broadcast_near(frame(&EntityEvent { entity_id, event: 7 }), cell(m.pos.0), cell(m.pos.2));
            shared.players.broadcast_near(frame(&tame_data(m)), cell(m.pos.0), cell(m.pos.2));
        } else {
            shared.players.broadcast_near(frame(&EntityEvent { entity_id, event: 6 }), cell(m.pos.0), cell(m.pos.2));
        }
        Some(true)
    }

    /// The ids of the creatures there are (for tests).
    #[cfg(test)]
    pub fn state_ids_for_tests(&self) -> Vec<i32> {
        self.state().list.iter().map(|m| m.id).collect()
    }

    /// Whether an arrow glances off this creature (the wither in its armour).
    pub fn arrow_proof(&self, entity_id: i32) -> bool {
        self.state().list.iter().any(|m| m.id == entity_id && wither_armoured(m))
    }

    /// A player's shield took a creature's blow. A ravager not roaring is stunned for two
    /// seconds half the time, or else throws them back hard (the game's `blockedByItem`):
    /// how the player is thrown, if not as usual.
    pub fn blocked_by_shield(&self, shared: &Shared, attacker: i32, player: (f64, f64, f64)) -> Option<(f64, f64, f64)> {
        let mut state = self.state();
        let State { list, rng, .. } = &mut *state;
        let m = list.iter_mut().find(|m| m.id == attacker && m.kind == Kind::Ravager && m.dead == 0 && m.view.roar == 0)?;
        let (dx, dz) = (player.0 - m.pos.0, player.2 - m.pos.2);
        if rng.next() % 2 == 0 {
            m.view.stunned = 40;
            shared.players.broadcast_near(frame(&EntityEvent { entity_id: m.id, event: 39 }), cell(m.pos.0), cell(m.pos.2));
            if let Some(sound) = crate::sounds::id("entity.ravager.stunned") {
                shared.players.broadcast_near(frame(&EntitySound { sound, source: sound_source::HOSTILE, entity_id: m.id, volume: 1.0, pitch: 1.0 }), cell(m.pos.0), cell(m.pos.2));
            }
            // Pushed apart, as two bodies are.
            let far = (dx * dx + dz * dz).sqrt().max(0.01);
            return Some((dx / far * 0.05, 0.0, dz / far * 0.05));
        }
        let dd = (dx * dx + dz * dz).max(0.001);
        Some((dx / dd * 4.0, 0.2, dz / dd * 4.0))
    }

    /// Piglins near a player who opened or broke what they guard turn on them (the
    /// game's `angerNearbyPiglins`): every piglin within sixteen blocks not already
    /// busy fighting, and (`must_see`, for a chest opened) only those that see it.
    pub fn anger_piglins(&self, shared: &Shared, player: Uuid, at: (f64, f64, f64), must_see: bool) {
        let mut state = self.state();
        for m in state.list.iter_mut().filter(|m| m.kind == Kind::Piglin && m.dead == 0 && m.baby == 0 && m.prey.is_none()) {
            let near = (m.pos.0 - at.0).abs() <= 16.3 && (m.pos.1 - at.1).abs() <= 16.9 && (m.pos.2 - at.2).abs() <= 16.3;
            if near && (!must_see || in_sight(shared, (m.pos.0, m.pos.1 + m.kind.attr().eye, m.pos.2), (at.0, at.1 + 1.62, at.2))) {
                m.angry = 600;
                m.view.grudge = Some(player);
                m.prey = Some(player);
                m.unseen = 0;
                m.admire = 0;
            }
        }
    }

    /// A player died at `at`: with the `forgive_dead_players` rule, the creatures round
    /// about that were angry with them let it go.
    pub fn player_died(&self, shared: &Shared, player: Uuid, at: (f64, f64, f64)) {
        if !shared.rules.on(crate::gamerules::rule::FORGIVE_DEAD) {
            return;
        }
        for m in self.state().list.iter_mut().filter(|m| m.angry > 0 && m.view.grudge == Some(player)) {
            if (m.pos.0 - at.0).abs() <= 32.5 && (m.pos.1 - at.1).abs() <= 10.5 && (m.pos.2 - at.2).abs() <= 32.5 {
                m.angry = 0;
                m.view.grudge = None;
                m.prey = None;
                m.hunting = false;
                if m.kind == Kind::Bee {
                    shared.players.broadcast_near(frame(&SetEntityData { entity_id: m.id, entries: vec![DataEntry::Byte(BEE_FLAGS, 0)] }), cell(m.pos.0), cell(m.pos.2));
                }
            }
        }
    }

    /// Bodies in the same place push each other apart, players' too, and where more than
    /// `max_entity_cramming` are crowded together they are crushed (the game's `pushEntities`).
    pub fn crowd(&self, shared: &Shared) {
        /// A body: its creature in the list or the player it is, its middle, and its box.
        struct Body {
            mob: Option<usize>,
            player: Option<Uuid>,
            pos: (f64, f64, f64),
            half: f64,
            tall: f64,
            carried: bool,
        }
        let mut crushed = Vec::new();
        let mut state = self.state();
        let State { list, rng, .. } = &mut *state;
        if list.is_empty() {
            return;
        }
        let pushed = |m: &Mob| m.dead == 0 && !matches!(m.kind, Kind::Bat | Kind::Vex) && !(m.kind == Kind::Warden && warden::dug_in(m));
        let mut bodies: Vec<Body> = list.iter().enumerate().filter(|(_, m)| pushed(m)).map(|(i, m)| {
            let grow = if m.baby > 0 { 0.5 } else if matches!(m.kind, Kind::Slime | Kind::MagmaCube) { f64::from(m.size.max(1)) } else { 1.0 };
            let attr = m.kind.attr();
            Body { mob: Some(i), player: None, pos: m.pos, half: attr.width * grow / 2.0, tall: attr.height * grow, carried: m.mount.is_some() }
        }).collect();
        bodies.extend(shared.players.solid_bodies().into_iter().map(|(who, pos, low)| Body { mob: None, player: Some(who), pos, half: 0.3, tall: if low { 1.5 } else { 1.8 }, carried: false }));
        // In order of where they begin, so each is only held against those it can reach.
        bodies.sort_unstable_by(|a, b| (a.pos.0 - a.half).total_cmp(&(b.pos.0 - b.half)));
        let limit = shared.rules.number(crate::gamerules::rule::MAX_ENTITY_CRAMMING);
        let mut among = vec![0i32; bodies.len()];
        static CLIMBED: std::sync::OnceLock<std::collections::HashSet<String>> = std::sync::OnceLock::new();
        let climbed = CLIMBED.get_or_init(|| crate::script::game_block_tag("climbable"));
        let ladders = |shared: &Shared, p: (f64, f64, f64)| climbed.contains(block_here(shared, cell(p.0), cell(p.1), cell(p.2)));
        for i in 0..bodies.len() {
            let a = &bodies[i];
            for (j, b) in bodies.iter().enumerate().skip(i + 1) {
                if b.pos.0 - b.half >= a.pos.0 + a.half {
                    break;
                }
                let (dx, dz) = (b.pos.0 - a.pos.0, b.pos.2 - a.pos.2);
                if dz.abs() >= a.half + b.half || a.pos.1 >= b.pos.1 + b.tall || b.pos.1 >= a.pos.1 + a.tall || (a.mob.is_none() && b.mob.is_none() && limit <= 0) {
                    continue;
                }
                // Someone climbing is let be.
                if ladders(shared, a.pos) || ladders(shared, b.pos) {
                    continue;
                }
                among[i] += i32::from(!b.carried);
                among[j] += i32::from(!a.carried);
                let rides = |x: &Body, y: &Body| x.mob.is_some_and(|x| {
                    let x = &list[x];
                    y.player.is_some_and(|p| x.rider.is_some_and(|r| r.0 == p) || x.passengers.iter().any(|q| q.0 == p)) || y.mob.is_some_and(|y| x.mount == Some(list[y].id))
                });
                if rides(a, b) || rides(b, a) {
                    continue;
                }
                let far = dx.abs().max(dz.abs());
                if far < 0.01 {
                    continue;
                }
                // Each pushes the other, so both go twice as far. (A player's own game moves them.)
                let root = far.sqrt();
                let push = |d: f64| d / root * (1.0 / root).min(1.0) * 0.05 * 2.0;
                let (px, pz) = (push(dx), push(dz));
                for (body, way) in [(a.mob, -1.0), (b.mob, 1.0)] {
                    let Some(m) = body.map(|i| &mut list[i]) else { continue };
                    // Whatever carries someone stands firm, and so does a shulker.
                    if m.rider.is_none() && m.passengers.is_empty() && m.mount.is_none() && m.kind != Kind::Shulker {
                        m.vel.0 += px * way;
                        m.vel.2 += pz * way;
                    }
                }
            }
        }
        if limit > 0 {
            for (body, near) in bodies.iter().zip(&among) {
                if *near > limit - 1 && rng.next() % 4 == 0 {
                    crushed.push((body.mob.map(|i| (list[i].id, list[i].pos)), body.player));
                }
            }
        }
        drop(state);
        for (mob, player) in crushed {
            if let Some((id, at)) = mob {
                self.hurt(shared, at, (None, "cramming"), id, 6.0, f64::MAX);
            }
            if let Some(who) = player {
                shared.players.harm_player(who, 6.0, "cramming");
            }
        }
    }

    /// A player used shears on a creature: a sheep with its wool gives one to
    /// three of it and is shorn. Returns whether something was shorn.
    /// A player holds an empty bucket or bowl out to a creature: a grown cow,
    /// mooshroom or goat fills the bucket with milk, a mooshroom the bowl with
    /// stew. Returns what the empty one becomes.
    pub fn milk(&self, shared: &Shared, entity_id: i32, held: &str) -> Option<&'static str> {
        let state = self.state();
        let m = state.list.iter().find(|m| m.id == entity_id && m.dead == 0 && m.baby == 0)?;
        let (filled, sound) = match (m.kind, held) {
            (Kind::Cow, "bucket") => ("milk_bucket", "entity.cow.milk"),
            (Kind::Mooshroom, "bucket") => ("milk_bucket", "entity.cow.milk"),
            (Kind::Goat, "bucket") => ("milk_bucket", if m.marks.has(SCREAMING) { "entity.goat.screaming.milk" } else { "entity.goat.milk" }),
            _ => return None,
        };
        if let Some(sound) = crate::sounds::id(sound) {
            shared.players.broadcast_near(frame(&EntitySound { sound, source: sound_source::PLAYERS, entity_id, volume: 1.0, pitch: 1.0 }), cell(m.pos.0), cell(m.pos.2));
        }
        Some(filled)
    }

    /// A plugin has a creature leave a player alone.
    pub fn leave_be(&self, id: i32, who: Uuid) {
        self.with(id, |m| {
            if !m.view.spares.contains(&who) {
                m.view.spares.push(who);
            }
        });
    }

    /// Whether shears would take something off a creature.
    pub fn shearable(&self, entity_id: i32) -> bool {
        self.state().list.iter().any(|m| m.id == entity_id && m.dead == 0 && m.baby == 0 && !m.sheared && matches!(m.kind, Kind::Sheep | Kind::Mooshroom | Kind::SnowGolem | Kind::Bogged | Kind::CopperGolem))
    }

    pub fn shear(&self, shared: &Shared, entity_id: i32) -> bool {
        let mut state = self.state();
        let State { list, rng, .. } = &mut *state;
        // A shorn mooshroom is a cow, and its mushrooms fall off.
        if let Some(i) = list.iter().position(|m| m.id == entity_id && m.dead == 0 && m.kind == Kind::Mooshroom && m.baby == 0) {
            let was = list.remove(i);
            shared.players.broadcast(frame(&RemoveEntities { entity_ids: vec![was.id] }));
            let mut cow = make(shared, Kind::Cow, was.pos, was.home, rng);
            turned(shared, &mut cow, &Kept::of(&was));
            list.push(cow);
            if let Some(sound) = crate::sounds::id("entity.mooshroom.shear") {
                shared.players.broadcast_near(frame(&EntitySound { sound, source: sound_source::PLAYERS, entity_id, volume: 1.0, pitch: 1.0 }), cell(was.pos.0), cell(was.pos.2));
            }
            crate::particles::show(shared, "explosion", (was.pos.0, was.pos.1 + 0.7, was.pos.2), (0.0, 0.0, 0.0), 0.0, 1);
            drop(state);
            // Five mushrooms of its colour, by the game's table for it (a data pack may say otherwise).
            let colour = if was.look == 1 { "brown" } else { "red" };
            // (The game's table for shearing one chooses by its colour; asked first, then the colour's own.)
            let shorn = crate::script::loot::about(shared, "shearing/mooshroom", &script::fallen(&was, "generic", None))
                .or_else(|| crate::script::loot::named(&format!("shearing/mooshroom/{colour}"), &crate::script::loot::Case::at(shared, was.pos)))
                .unwrap_or_else(|| crate::drops::item_named(&format!("{colour}_mushroom")).map(|mushroom| crate::drops::stack_of(mushroom, 5)).into_iter().collect());
            for stack in shorn {
                shared.drops.spawn(&shared.players, shared.next_entity_id(), (was.pos.0, was.pos.1 + 1.0, was.pos.2), stack);
            }
            return true;
        }
        let Some(m) = list.iter_mut().find(|m| m.id == entity_id && m.dead == 0 && m.kind == Kind::Sheep && m.baby == 0 && !m.sheared) else { return false };
        m.sheared = true;
        let colour = COLOURS[(m.look & 15) as usize];
        let wool = format!("{colour}_wool");
        shared.players.broadcast_near(frame(&SetEntityData { entity_id, entries: variety_data(m) }), cell(m.pos.0), cell(m.pos.2));
        if let Some(sound) = crate::sounds::id("entity.sheep.shear") {
            shared.players.broadcast_near(frame(&EntitySound { sound, source: sound_source::PLAYERS, entity_id, volume: 1.0, pitch: 1.0 }), cell(m.pos.0), cell(m.pos.2));
        }
        let count = 1 + (rng.next() % 3) as u32;
        let at = (m.pos.0, m.pos.1 + 1.0, m.pos.2);
        drop(state);
        // What the game's table for a sheep of that colour gives (one to three of its wool,
        // unless a data pack says otherwise).
        let shorn = crate::script::loot::gift(shared, &format!("shearing/sheep/{colour}"), at);
        if shorn.is_empty() {
            if let Some(wool) = crate::drops::item_named(&wool) {
                shared.drops.spawn(&shared.players, shared.next_entity_id(), at, crate::drops::stack_of(wool, count));
            }
        }
        // (Wool of one kind falls as one stack, as it would be within a moment anyway.)
        let mut stacks: Vec<crate::menu::Stack> = Vec::new();
        for stack in shorn.iter().map(|s| crate::menu::Stack::from_raw(s)) {
            match stacks.iter_mut().find(|have| have.item == stack.item && have.data == stack.data) {
                Some(have) => have.count += stack.count,
                None => stacks.push(stack),
            }
        }
        for stack in stacks {
            shared.drops.spawn(&shared.players, shared.next_entity_id(), at, stack.to_raw());
        }
        true
    }

    /// A player used a dye on a sheep: its wool takes the colour. Returns
    /// whether it did (a sheep already that colour takes none).
    pub fn dye(&self, shared: &Shared, entity_id: i32, player: Uuid, dye: &str) -> bool {
        let Some(colour) = dye.strip_suffix("_dye").and_then(|name| COLOURS.iter().position(|c| *c == name)) else { return false };
        let mut state = self.state();
        // A sheep's wool, or the collar of a pet of the player's (the game's `mobInteract`).
        let Some(m) = state.list.iter_mut().find(|m| {
            m.id == entity_id && m.dead == 0 && match m.kind {
                Kind::Sheep => !m.sheared && m.look != colour as i32,
                Kind::Wolf | Kind::Cat => m.tamed && m.owner == Some(player) && m.collar != colour as u8,
                _ => false,
            }
        }) else { return false };
        if m.kind == Kind::Sheep {
            m.look = colour as i32;
        } else {
            m.collar = colour as u8;
        }
        shared.players.broadcast_near(frame(&SetEntityData { entity_id, entries: variety_data(m) }), cell(m.pos.0), cell(m.pos.2));
        if let Some(sound) = crate::sounds::id("item.dye.use") {
            shared.players.broadcast_near(frame(&EntitySound { sound, source: sound_source::PLAYERS, entity_id, volume: 1.0, pitch: 1.0 }), cell(m.pos.0), cell(m.pos.2));
        }
        true
    }

    /// A name tag used on a creature: it takes the name and is kept from then on
    /// (the game's `NameTagItem`). False if there is no such creature.
    pub fn name(&self, shared: &Shared, entity_id: i32, name: String) -> bool {
        let mut state = self.state();
        let Some(m) = state.list.iter_mut().find(|m| m.id == entity_id && m.dead == 0) else { return false };
        m.name = Some(name);
        m.name_text = None;
        shared.players.broadcast_near(frame(&SetEntityData { entity_id, entries: vec![name_entry(m)] }), cell(m.pos.0), cell(m.pos.2));
        true
    }

    /// The creature a player rides, and its kind.
    pub fn mount_id(&self, rider: Uuid) -> Option<(i32, &'static str)> {
        self.state().list.iter().find(|m| m.rider.is_some_and(|r| r.0 == rider) || m.passengers.iter().any(|p| p.0 == rider)).map(|m| (m.id, m.kind.name()))
    }

    /// The players who ride a creature, each with where that is.
    pub fn all_riders(&self, out: &mut Vec<(Uuid, (f64, f64, f64))>) {
        for m in &self.state().list {
            out.extend(m.rider.iter().chain(&m.passengers).map(|r| (r.0, m.pos)));
        }
    }

    /// Where the creature a player rides is, if they ride one.
    #[cfg(test)]
    pub fn ridden_by(&self, rider: Uuid) -> Option<(f64, f64, f64)> {
        self.state().list.iter().find(|m| m.rider.is_some_and(|r| r.0 == rider) || m.passengers.iter().any(|p| p.0 == rider)).map(|m| m.pos)
    }

    /// The kind of creature a player rides now, if a creature.
    pub fn ridden_kind(&self, rider: Uuid) -> Option<&'static str> {
        self.state().list.iter().find(|m| m.rider.is_some_and(|r| r.0 == rider) || m.passengers.iter().any(|p| p.0 == rider)).map(|m| m.kind.name())
    }

    /// The rider of a creature moved it (their game steers horses, camels,
    /// and pigs and striders while they hold the stick).
    pub fn steer(&self, shared: &Shared, rider: Uuid, pos: (f64, f64, f64), yaw: f32) -> Option<&'static str> {
        let mut state = self.state();
        let m = state.list.iter_mut().find(|m| m.rider.is_some_and(|r| r.0 == rider))?;
        if camel::is(m.kind) && !m.saddled {
            return None;
        }
        if !pos.0.is_finite() || !pos.1.is_finite() || !pos.2.is_finite() || !yaw.is_finite() {
            return None;
        }
        let size = (m.kind.attr().width, m.kind.attr().height);
        if let Some(back) = crate::vehicles::may_ride_to(shared, m.pos, m.yaw, pos, size) {
            shared.players.send_to(m.rider.map_or(0, |r| r.1), frame(&back));
            return None;
        }
        m.pos = pos;
        m.yaw = yaw;
        m.sent = pos;
        m.sent_yaw = yaw;
        m.vel = (0.0, 0.0, 0.0);
        let rider_id = m.rider.map_or(0, |r| r.1);
        shared.players.broadcast_except(frame(&EntityPositionSync { entity_id: m.id, x: pos.0, y: pos.1, z: pos.2, yaw, pitch: 0.0, head_yaw: yaw, on_ground: true }), rider_id);
        shared.players.broadcast_except(frame(&RotateHead { entity_id: m.id, yaw }), rider_id);
        // The statistic the way counts for.
        Some(match m.kind.name() {
            "pig" => "pig_one_cm",
            "strider" => "strider_one_cm",
            "happy_ghast" => "happy_ghast_one_cm",
            "nautilus" | "zombie_nautilus" => "nautilus_one_cm",
            _ => "horse_one_cm",
        })
    }

    /// A player with an omen is at `at`: the trial spawners near enough to see
    /// them turn ominous (starting again if a trial is on). Returns whether any did.
    pub fn omen_near(&self, shared: &Shared, who: Uuid, at: (f64, f64, f64)) -> bool {
        let mut state = self.state();
        let State { trials, list, .. } = &mut *state;
        trial::omen(shared, trials, list, who, at)
    }

    /// The creatures in the chunks `near` picks, as the debug overlays want them.
    pub fn for_overlays(&self, near: impl Fn(i32, i32) -> bool) -> Vec<Overlaid> {
        let state = self.state();
        let seen = state.list.iter().filter(|m| m.dead == 0 && near((m.pos.0.floor() as i32) >> 4, (m.pos.2.floor() as i32) >> 4));
        seen.map(|m| {
            let goals = [
                (m.panic > 0, "PanicGoal"),
                (m.asleep, "SleepInBed"),
                (m.hide > 0, "HideFromBell"),
                (m.fuse > 0, "SwellGoal"),
                (m.sitting, "SitWhenOrderedToGoal"),
                (m.love > 0, "BreedGoal"),
                (m.prey.is_some(), "NearestAttackableTargetGoal"),
                (m.angry > 0, "HurtByTargetGoal"),
                (m.admire > 0, "AdmireItem"),
                (m.door.is_some(), "InteractWithDoor"),
                (m.hunting, "MoveTowardsTargetGoal"),
                (!m.hunting && m.target.is_some(), "WaterAvoidingRandomStrollGoal"),
                (m.target.is_none() && m.wait > 0, "DoNothing"),
            ];
            Overlaid {
                id: m.id,
                path: m.path.clone(),
                bee: (m.kind == Kind::Bee).then_some(m.hive),
                kind: m.kind.name(),
                pos: m.pos,
                size: leads::size_of(m),
                health: (m.health, m.most_health()),
                goals: goals.into_iter().filter(|g| g.0).map(|g| g.1).collect(),
                prey: m.prey,
                job: (m.kind == Kind::Villager).then(|| m.trader.as_ref().map_or(("none", 0), |t| (crate::trades::PROFESSIONS.get(usize::from(t.profession)).copied().unwrap_or("none"), t.xp as i32))),
                places: [m.bed, m.work, m.meet],
                food: m.food,
            }
        })
        .collect()
    }

    /// The entity type of the creature with this id.
    pub fn type_of(&self, entity_id: i32) -> Option<i32> {
        self.state().list.iter().find(|m| m.id == entity_id).map(|m| m.kind.entity_type())
    }

    /// What a message calls a creature: the name it was given, or its kind. One that has just
    /// blown up is still known.
    pub fn called(&self, entity_id: i32) -> Option<titan_protocol::text::TextPart> {
        use titan_protocol::text::TextPart;
        let here = self.state().list.iter().find(|m| m.id == entity_id).map(|m| (m.name.clone(), m.kind));
        let (name, kind) = here.or_else(|| self.burst.lock().unwrap_or_else(|e| e.into_inner()).iter().find(|b| b.0 == entity_id).map(|b| (b.1.clone(), b.2)))?;
        name.map(TextPart::Plain).or_else(|| Some(TextPart::Key(format!("entity.minecraft.{}", entity_name_of(kind.entity_type())?))))
    }

    /// Remembers one that is about to blow up, for who is killed by it.
    fn remember_burst(&self, m: &Mob) {
        let mut burst = self.burst.lock().unwrap_or_else(|e| e.into_inner());
        burst.push_back((m.id, m.name.clone(), m.kind));
        if burst.len() > 16 {
            burst.pop_front();
        }
    }

    /// Whether the creature with this id is still alive.
    pub fn alive(&self, entity_id: i32) -> bool {
        self.state().list.iter().any(|m| m.id == entity_id && m.dead == 0)
    }

    #[cfg(test)]
    pub fn kill_for_tests(&self, entity_id: i32) {
        if let Some(m) = self.state().list.iter_mut().find(|m| m.id == entity_id) {
            m.dead = 1;
        }
    }

    /// Whether a warden is within `reach` of `at`.
    pub fn warden_near(&self, at: (f64, f64, f64), reach: f64) -> bool {
        self.state().list.iter().any(|m| m.kind == Kind::Warden && m.dead == 0 && (m.pos.0 - at.0).powi(2) + (m.pos.1 - at.1).powi(2) + (m.pos.2 - at.2).powi(2) < reach * reach)
    }

    /// A creature built from blocks (the wither, an iron golem) comes to life at `at`.
    /// Makes a baby of a kind (a chick from an egg) that grows up in time.
    pub fn summon_baby(&self, shared: &Shared, name: &str, at: (f64, f64, f64), look: Option<i32>) {
        let Some(kind) = Kind::of_structure(name) else { return };
        let mut state = self.state();
        let State { list, rng, .. } = &mut *state;
        let mut m = make(shared, kind, at, None, rng);
        m.baby = GROW_TICKS;
        shared.players.broadcast(frame(&SetEntityData { entity_id: m.id, entries: vec![DataEntry::Bool(BABY, true)] }));
        if let Some(look) = look {
            m.look = look;
            ways::named(&mut m);
            show_variety(shared, &m);
        }
        list.push(m);
    }

    /// A bell rung at `pos` (struck on face `face`): it swings and sounds, the
    /// villagers within 32 blocks run home to hide for a while, and raiders
    /// within 48 glow for three seconds.
    pub fn ring_bell(&self, shared: &Shared, pos: (i32, i32, i32), face: i32) {
        const BELL: i32 = 948;
        if crate::happen::tell(crate::happen::Of::Bell, || about![shared.dim, pos.0, pos.1, pos.2, face, "-"]).no() {
            return;
        }
        shared.players.broadcast_near(frame(&titan_protocol::packets::play::BlockEvent { pos, action: 1, param: face.clamp(0, 5) as u8, block: BELL }), pos.0, pos.2);
        if let Some(sound) = crate::sounds::id("block.bell.use") {
            let at = (f64::from(pos.0) + 0.5, f64::from(pos.1) + 0.5, f64::from(pos.2) + 0.5);
            shared.players.broadcast_near(frame(&titan_protocol::packets::play::Sound { sound, source: sound_source::BLOCKS, pos: at, volume: 2.0, pitch: 1.0 }), pos.0, pos.2);
        }
        let mut state = self.state();
        let at = (f64::from(pos.0) + 0.5, f64::from(pos.1), f64::from(pos.2) + 0.5);
        let mut round = Vec::new();
        for m in state.list.iter_mut().filter(|m| m.dead == 0) {
            let d2 = (m.pos.0 - at.0).powi(2) + (m.pos.1 - at.1).powi(2) + (m.pos.2 - at.2).powi(2);
            if m.kind == Kind::Villager && d2 < 32.0 * 32.0 {
                m.hide = 500;
            } else if m.kind.raider() && d2 < 48.0 * 48.0 {
                round.push(m.id);
            }
        }
        // (One rung again while it hums begins again.)
        let hums = state.bells.iter().any(|b| b.pos == pos && b.hums);
        state.bells.retain(|b| b.pos != pos);
        if hums || !round.is_empty() {
            state.bells.push(Bell { pos, since: 0, hums, round });
        }
    }

    /// A creature is about to make `to` of the block at `spot`, which `does` does. That is put off
    /// till every creature has had its turn: plugins may have something against it, and cannot be
    /// asked while the creatures are held (they may well ask about a creature themselves).
    fn would(&self, shared: &Shared, m: &Mob, spot: (i32, i32, i32), to: u16, does: impl FnOnce(&Shared) + Send + 'static) {
        let was = shared.world.block_at_resident(spot.0, spot.1, spot.2);
        self.wishes.lock().unwrap_or_else(|e| e.into_inner()).push(Wish { by: (m.id, m.kind.name(), m.pos), spot, was, to, does: Box::new(does) });
    }

    /// Does what the creatures were about to, where no plugin is against it.
    fn grant(&self, shared: &Shared) {
        let wishes = std::mem::take(&mut *self.wishes.lock().unwrap_or_else(|e| e.into_inner()));
        for w in wishes {
            // (Another may have been at the same block.)
            let still = shared.world.block_at_resident(w.spot.0, w.spot.1, w.spot.2) == w.was;
            if still && !crate::java::block_changed(shared, w.by, None, w.spot, w.to) {
                (w.does)(shared);
            }
        }
    }

    /// An enderman holds this block now, or none.
    fn carries(&self, shared: &Shared, id: i32, block: Option<u16>) {
        self.with(id, |m| {
            m.carried = block;
            shared.players.broadcast_near(frame(&SetEntityData { entity_id: m.id, entries: vec![DataEntry::OptionalBlock(ENDERMAN_CARRIED, block)] }), cell(m.pos.0), cell(m.pos.2));
        });
    }

    /// What kind of creature one is, and where.
    pub fn what(&self, entity_id: i32) -> Option<(&'static str, (f64, f64, f64))> {
        self.state().list.iter().find(|m| m.id == entity_id && m.dead == 0).map(|m| (m.kind.name(), m.pos))
    }

    /// Where a creature is, if it is alive.
    pub fn position_of(&self, entity_id: i32) -> Option<(f64, f64, f64)> {
        self.state().list.iter().find(|m| m.id == entity_id && m.dead == 0).map(|m| m.pos)
    }

    /// There is a creaking heart here, for its creaking to be called up from.
    pub fn heart_found(&self, shared: &Shared, pos: (i32, i32, i32)) {
        let called = self.state().hearts.entry(pos).or_insert(None).is_some();
        wake_heart(shared, pos, called);
    }

    /// Makes a creature with a given entity id (one a plugin was promised). False if there is no such creature.
    pub fn summon_as(&self, shared: &Shared, name: &str, at: (f64, f64, f64), id: i32) -> bool {
        self.summon_known(shared, name, at, (id, Uuid::new_v4()))
    }

    /// The same, with a UUID it is to have too.
    fn summon_known(&self, shared: &Shared, name: &str, at: (f64, f64, f64), (id, uuid): (i32, Uuid)) -> bool {
        let Some(kind) = Kind::of_structure(name) else { return false };
        let mut state = self.state();
        let State { list, rng, .. } = &mut *state;
        let m = make(shared, kind, at, None, rng);
        // Shown under the promised id instead of the one it was made with.
        shared.players.broadcast(frame(&RemoveEntities { entity_ids: vec![m.id] }));
        let m = Mob { id, uuid, ..m };
        shared.players.broadcast(frame(&SpawnMob { entity_id: id, uuid: m.uuid, kind: kind.entity_type(), x: at.0, y: at.1, z: at.2, yaw: m.yaw }));
        show_variety(shared, &m);
        if !m.gear.is_empty() {
            shared.players.broadcast(frame(&gear_packet(&m)));
        }
        list.push(m);
        true
    }

    /// Takes a creature away at once (no drops, no death).
    pub fn despawn(&self, shared: &Shared, entity_id: i32) -> bool {
        let mut state = self.state();
        let before = state.list.len();
        state.list.retain(|m| m.id != entity_id);
        let gone = state.list.len() != before;
        if gone {
            shared.players.broadcast(frame(&RemoveEntities { entity_ids: vec![entity_id] }));
        }
        gone
    }

    /// The living creatures within `reach` of a spot: their id, kind's name and where they are.
    pub fn nearby(&self, at: (f64, f64, f64), reach: f64) -> Vec<(i32, &'static str, (f64, f64, f64))> {
        self.state().list.iter().filter(|m| m.dead == 0 && (m.pos.0 - at.0).powi(2) + (m.pos.1 - at.1).powi(2) + (m.pos.2 - at.2).powi(2) <= reach * reach).map(|m| (m.id, m.kind.name(), m.pos)).collect()
    }

    pub fn summon(&self, shared: &Shared, name: &str, at: (f64, f64, f64)) {
        let Some(kind) = Kind::of_structure(name) else { return };
        let mut state = self.state();
        let State { list, rng, .. } = &mut *state;
        let mut m = make(shared, kind, at, None, rng);
        // A golem someone built stays where it was built, kept like a village's.
        if kind == Kind::IronGolem {
            m.home = Some((cell(at.0) >> 4, cell(at.2) >> 4));
            m.marks.set |= PLAYER_MADE;
        }
        if kind == Kind::Warden {
            // It climbs out of the ground, still and unharmed, for nearly seven seconds.
            warden_pose(shared, &mut m, POSE_EMERGING, 134);
        }
        if kind == Kind::Wither {
            // It gathers its strength, glowing blue, healing up from a third of its health.
            m.charge = WITHER_CHARGE;
            m.health = WITHER_HEALTH / 3.0;
            shared.players.broadcast(frame(&SetEntityData { entity_id: m.id, entries: vec![DataEntry::Int(WITHER_INVULNERABLE, i32::from(WITHER_CHARGE))] }));
            shared.players.broadcast(frame(&boss_bar(&m)));
        }
        list.push(m);
    }

    /// The chunks whose structures' creatures are wanted (each given once);
    /// work them out away from the tick and hand them to [`creatures_found`](Self::creatures_found).
    pub fn wanted_creatures(&self) -> Vec<(i32, i32)> {
        std::mem::take(&mut self.state().queue)
    }

    /// The creatures of a chunk's structures, worked out.
    /// What packs' structures left word of, to be made now (see `script::template::left`).
    pub fn take_left(&self) -> Vec<StructureCreature> {
        std::mem::take(&mut *self.left.lock().unwrap_or_else(|e| e.into_inner()))
    }

    pub fn creatures_found(&self, chunk: (i32, i32), creatures: Vec<StructureCreature>) {
        let mut state = self.state();
        state.asked.remove(&chunk);
        if !state.peopled.contains(&chunk) {
            state.ready.insert(chunk, creatures);
        }
    }

    /// Each living creature: its id, where its feet are and how tall it is.
    pub fn bodies(&self) -> Vec<(i32, (f64, f64, f64), f64)> {
        self.state().list.iter().filter(|m| m.dead == 0).map(|m| (m.id, m.pos, m.kind.attr().height * if m.baby > 0 { 0.5 } else { 1.0 })).collect()
    }

    /// The same for what a creature (by its entity id) threw, or a dispenser.
    pub fn shot_by(&self, shared: &Shared, entity_id: i32, at: (f64, f64, f64), by: Option<i32>, damage: f32, (cause, what): (&'static str, &'static str)) {
        let direct = Some(crate::script::Being::flying(what, 0, at, shared.dim));
        self.struck(shared, entity_id, &Wound { from: at, by: None, cause, damage, reach: f64::MAX, push: 0.0, weapon: None, direct, other: by });
    }

    /// A creature was struck by a fireball, bullet or the like at `at`; `by` the player who
    /// threw it or turned it back, if one did. A ghast's own fireball sent back kills it.
    pub fn shot(&self, shared: &Shared, entity_id: i32, at: (f64, f64, f64), (by, owner): (Option<(Uuid, i32)>, i32), damage: f32, (cause, what): (&'static str, &'static str)) {
        let ghast = what == "fireball" && by.is_some() && self.state().list.iter().any(|m| m.id == entity_id && m.kind == Kind::Ghast);
        let direct = Some(crate::script::Being::flying(what, 0, at, shared.dim));
        self.struck(shared, entity_id, &Wound { from: at, by, cause, damage: if ghast { 1000.0 } else { damage }, reach: f64::MAX, push: 0.0, weapon: None, direct, other: (by.is_none() && owner != 0).then_some(owner) });
    }

    /// Something in flight struck a creature.
    pub fn struck(&self, shared: &Shared, entity_id: i32, w: &Wound<'_>) -> Hurt {
        // An enderman is gone before it reaches it.
        {
            let mut state = self.state();
            let State { list, rng, .. } = &mut *state;
            if let Some(m) = list.iter_mut().find(|m| m.id == entity_id && m.kind == Kind::Enderman && m.dead == 0) {
                for _ in 0..16 {
                    if blink(shared, m, None, rng) {
                        break;
                    }
                }
                return Hurt::No;
            }
        }
        let bare = crate::menu::Stack::EMPTY;
        let enchanted = (w.weapon.is_some_and(|s| crate::powers::has(s, "post_attack")) || self.enchanted_gear(entity_id).is_some()).then(|| w.weapon.unwrap_or(&bare));
        let victim = enchanted.and_then(|_| crate::powers::being(shared, entity_id));
        let before = self.with(entity_id, |m| m.health);
        let hurt = self.wound(shared, entity_id, w);
        if hurt != Hurt::Yes {
            return hurt;
        }
        if let Some(by) = w.by {
            self.state().foes.insert(by.0, entity_id);
            let took = (before.unwrap_or(0.0) - self.with(entity_id, |m| m.health).unwrap_or(0.0)).max(0.0);
            shared.statistics.add(by.0, crate::statistics::kind::CUSTOM, crate::statistics::custom::DAMAGE_DEALT, (took * 10.0).round() as i32);
        }
        if let Some((weapon, victim)) = enchanted.zip(victim) {
            crate::powers::Strike { cause: w.cause, victim, by: w.by.map(|b| b.1).or(w.other).and_then(|b| crate::powers::being(shared, b)), direct: w.direct.clone(), weapon }.landed(shared);
        }
        hurt
    }

    #[cfg(test)]
    pub fn velocity_for_tests(&self, id: i32) -> (f64, f64, f64) {
        self.state().list.iter().find(|m| m.id == id).map_or((0.0, 0.0, 0.0), |m| m.vel)
    }

    #[cfg(test)]
    pub fn speed_for_tests(&self, kind: &str) -> Option<f64> {
        self.state().list.iter().find(|m| m.kind.name() == kind).map(|m| m.vel.1)
    }

    /// What every living creature is, and where.
    pub fn walking(&self) -> Vec<(&'static str, (f64, f64, f64))> {
        self.state().list.iter().filter(|m| m.dead == 0).map(|m| (m.kind.name(), m.pos)).collect()
    }

    /// The creatures that may be heard moving about.
    pub fn movers(&self) -> Vec<crate::vibrations::Mover> {
        self.state().list.iter().filter(|m| m.dead == 0 && m.mount.is_none() && m.kind != Kind::Warden).map(|m| crate::vibrations::Mover { id: m.id, who: crate::vibrations::Who::Creature(m.id), at: m.pos, grounded: m.on_ground, gliding: false, sneaking: false, flaps: matches!(m.kind, Kind::Bat | Kind::Bee | Kind::Parrot | Kind::Phantom | Kind::Chicken | Kind::Allay) }).collect()
    }

    /// The wardens about: nothing they do is heard.
    pub fn wardens_about(&self) -> Vec<i32> {
        self.state().list.iter().filter(|m| m.kind == Kind::Warden).map(|m| m.id).collect()
    }

    /// What stands where a block has come, with where each started and where it ends up.
    pub fn carried_by(&self, cell: (i32, i32, i32), dir: (i32, i32, i32)) -> crate::physics::Carry<i32> {
        self.state().list.iter().filter(|m| m.dead == 0 && m.mount.is_none()).filter_map(|m| {
            let attr = m.kind.attr();
            let grown = if m.baby > 0 { 0.5 } else { 1.0 };
            crate::physics::carried_out(m.pos, attr.width * grown, attr.height * grown, cell, dir).map(|to| (m.id, m.pos, to))
        }).collect()
    }

    /// Moves one creature to a place while a piston carries it along.
    pub fn move_to(&self, shared: &Shared, id: i32, to: (f64, f64, f64)) {
        if let Some(m) = self.state().list.iter_mut().find(|m| m.id == id && m.dead == 0) {
            m.pos = to;
            shared.players.broadcast_near(frame(&EntityPositionSync { entity_id: m.id, x: to.0, y: to.1, z: to.2, yaw: m.yaw, pitch: 0.0, head_yaw: m.yaw, on_ground: m.on_ground }), cell(to.0), cell(to.2));
        }
    }

    /// Throws up those in a column of so many blocks, till they rise as fast as `most`.
    pub fn lift(&self, shared: &Shared, from: (i32, i32, i32), high: i32, most: f64, by: f64) {
        for m in self.state().list.iter_mut().filter(|m| m.dead == 0 && m.mount.is_none()) {
            let inside = cell(m.pos.0) == from.0 && cell(m.pos.2) == from.2 && m.pos.1 < f64::from(from.1 + high) && m.pos.1 >= f64::from(from.1) - 1.0;
            if inside && m.vel.1 < most && !crate::script::packs::in_tag("entity_type", "not_affected_by_geysers", m.kind.name()) {
                m.vel.1 += by;
                m.on_ground = false;
                m.fall = 0.0;
                shared.players.broadcast_near(frame(&titan_protocol::packets::play::SetEntityMotion { entity_id: m.id, velocity: m.vel }), from.0, from.2);
            }
        }
    }

    /// Puts a slime of a size into the world.
    pub fn summon_slime(&self, shared: &Shared, at: (f64, f64, f64), size: u8) {
        let mut state = self.state();
        let State { list, rng, .. } = &mut *state;
        let mut m = make(shared, Kind::Slime, at, None, rng);
        set_size(shared, &mut m, size);
        list.push(m);
    }

    /// Farmland turned to dirt here (see `raised`).
    pub fn note_raised(&self, pos: (i32, i32, i32)) {
        self.raised.lock().unwrap_or_else(|e| e.into_inner()).push(pos);
    }

    fn lift_raised(&self, shared: &Shared) {
        let raised = std::mem::take(&mut *self.raised.lock().unwrap_or_else(|e| e.into_inner()));
        if raised.is_empty() {
            return;
        }
        // The top it should be on, if it is in the last sixteenth or so of one of the blocks.
        let top = |at: (f64, f64, f64), half: f64| {
            raised.iter().find(|p| physics::in_top(at, half, **p)).map(|p| f64::from(p.1 + 1))
        };
        for m in &mut self.state().list {
            if let Some(y) = top(m.pos, m.kind.attr().width / 2.0) {
                (m.pos.1, m.vel.1) = (y, m.vel.1.max(0.0));
            }
        }
        let mut sunk = Vec::new();
        crate::things::each(shared, &mut |t| {
            let c = t.core_mut();
            sunk.extend(top(c.pos, 0.125).map(|y| (c.id, (c.pos.0, y, c.pos.2))));
        });
        for (id, to) in sunk {
            crate::things::move_to(shared, id, to, None);
        }
    }

    /// Whether a cat sits on the block at a place.
    pub fn cat_sits(&self, on: (i32, i32, i32)) -> bool {
        self.state().list.iter().any(|m| {
            // (Its body reaches into the space over the block.)
            let over = |v: f64, at: i32, half: f64| v + half > f64::from(at) && v - half < f64::from(at + 1);
            m.kind == Kind::Cat && habits::rests(m) && over(m.pos.0, on.0, 0.3) && over(m.pos.2, on.2, 0.3) && m.pos.1 + 0.7 > f64::from(on.1 + 1) && m.pos.1 < f64::from(on.1 + 2)
        })
    }

    /// Where every creature is.
    #[cfg(test)]
    pub fn positions(&self) -> Vec<(f64, f64, f64)> {
        self.state().list.iter().filter(|m| m.dead == 0).map(|m| m.pos).collect()
    }

    /// The spawn egg of the creature with this entity id.
    pub fn spawn_egg(&self, entity_id: i32) -> Option<i32> {
        let state = self.state();
        let kind = state.list.iter().find(|m| m.id == entity_id)?.kind;
        let name = format!("{}_spawn_egg", kind.name());
        crate::drops::item_named(&name)
    }

    /// All creatures, for whoever may have come near; `seen` is given who they are.
    pub fn looked_at(&self, look: &mut crate::sight::Look, seen: &mut Vec<(i32, Uuid)>) {
        let state = self.state();
        for m in state.list.iter().filter(|m| m.dead == 0) {
            let far = crate::sight::far(if m.rider.is_some() { "player" } else { m.kind.name() });
            look.at(m.id, far, (m.pos.0, m.pos.2), &mut |out| crate::sight::at_once(out, |out| shown(m, out)));
            seen.push((m.id, m.uuid));
        }
        if !look.any() {
            return;
        }
        // Who rides whom, once both have been shown.
        for m in state.list.iter().filter(|m| m.dead == 0) {
            let riders = riders_of(m);
            if !riders.is_empty() {
                look.on(m.id, &riders);
            }
            if let Some(mount) = m.mount.filter(|mount| state.list.iter().any(|o| o.id == *mount && o.dead == 0)) {
                look.on(mount, &[m.id]);
            }
        }
    }

    /// The packets that show every animal to a new arrival.
    pub fn join_packets(&self, out: &mut Vec<u8>) -> Result<(), titan_protocol::ProtocolError> {
        for m in self.state().list.iter().filter(|m| m.dead == 0) {
            titan_protocol::packets::play::bundled(out, |out| shown(m, out))?;
        }
        // Creatures that ride other creatures, once both have been shown.
        let state = self.state();
        state.knots.join_packets(out);
        state.fangs.iter().for_each(|f| crate::things::Thing::show(f, out));
        for m in state.list.iter().filter(|m| m.dead == 0) {
            if let Some(mount) = m.mount.filter(|mount| state.list.iter().any(|o| o.id == *mount && o.dead == 0)) {
                titan_protocol::encode_typed(out, &titan_protocol::packets::play::SetPassengers { vehicle: mount, passengers: vec![m.id] })?;
            }
        }
        Ok(())
    }

    /// Whether a player wears any piglin-safe armour (gold).
    pub(crate) fn piglin_safe_armor(shared: &Shared, who: Uuid) -> bool {
        shared.players.worn_by(who).iter().any(|name| crate::script::packs::in_tag("item", "piglin_safe_armor", name))
    }

    /// A player holds `food` out to a creature. True if it ate it: a grown
    /// animal that likes it then looks for a mate, a baby grows a little.
    pub fn feed(&self, shared: &Shared, entity_id: i32, food: &str, player: Uuid) -> bool {
        let mut state = self.state();
        let Some(m) = state.list.iter_mut().find(|m| m.id == entity_id && m.dead == 0) else { return false };
        // A piglin takes gold to look over, then barters.
        if m.kind == Kind::Piglin && food == "gold_ingot" && m.admire == 0 && m.angry == 0 && m.baby == 0 {
            m.admire = 119;
            m.target = None;
            if let Some(gold) = crate::drops::item_named("gold_ingot") {
                shared.players.broadcast_near(frame(&titan_protocol::packets::play::SetEquipment { entity_id, entries: vec![(1, crate::drops::stack_of(gold, 1))] }), cell(m.pos.0), cell(m.pos.2));
            }
            if let Some(sound) = crate::sounds::id("entity.piglin.admiring_item") {
                shared.players.broadcast_near(frame(&EntitySound { sound, source: sound_source::HOSTILE, entity_id, volume: 1.0, pitch: 1.0 }), cell(m.pos.0), cell(m.pos.2));
            }
            if !Self::piglin_safe_armor(shared, player) {
                self.did(Deed { who: player, trigger: "player_interacted_with_entity", creature: Some("piglin"), variety: None, item: Some("gold_ingot"), baby: false, passenger: None });
            }
            return true;
        }
        // A zombie villager under weakness given a golden apple starts to be cured: it
        // shakes for three to five minutes, then is a villager again.
        if m.kind == Kind::ZombieVillager && food == "golden_apple" && m.weak > 0 && m.curing == 0 {
            let wait = 3600 + (state.rng.next() % 2401) as u32;
            let Some(m) = state.list.iter_mut().find(|m| m.id == entity_id) else { return false };
            m.curing = wait;
            m.curer = Some(player);
            shared.players.broadcast_near(frame(&SetEntityData { entity_id, entries: vec![DataEntry::Bool(ZOMBIE_VILLAGER_CONVERTING, true)] }), cell(m.pos.0), cell(m.pos.2));
            shared.players.broadcast_near(frame(&EntityEvent { entity_id, event: 16 }), cell(m.pos.0), cell(m.pos.2));
            return true;
        }
        // (Wolves and cats: see `tame_or_sit`.)
        if !m.kind.eats(food) || matches!(m.kind, Kind::Wolf | Kind::Cat) {
            return false;
        }
        let sniffer_baby = m.kind == Kind::Sniffer && m.baby > 0;
        let State { list, lovers, .. } = &mut *state;
        let Some(m) = list.iter_mut().find(|m| m.id == entity_id) else { return false };
        if !breeding::fed(shared, m, player, lovers) {
            return false;
        }
        if sniffer_baby {
            let item = crate::drops::item_named(food).and_then(crate::drops::item_name);
            self.did(Deed { who: player, trigger: "player_interacted_with_entity", creature: Some("sniffer"), variety: None, item, baby: true, passenger: None });
        }
        true
    }

    /// A player hit a creature with `weapon`. `boost` is the part of the damage its enchantments
    /// gave, and `push` how much further than usual it throws. Returns whether it was one of ours,
    /// and whether it was hurt.
    #[allow(clippy::too_many_arguments)]
    pub fn attack_with(&self, shared: &Shared, from: (f64, f64, f64), by: (Uuid, i32), entity_id: i32, damage: f32, weapon: &crate::menu::Stack, boost: f32, push: f64) -> bool {
        self.attack_as(shared, "player_attack", from, by, entity_id, damage, weapon, boost, push, ATTACK_REACH) != Hurt::Missing
    }

    /// The same, with the kind of harm it does and how far the weapon reaches.
    #[allow(clippy::too_many_arguments)]
    pub fn attack_as(&self, shared: &Shared, cause: &'static str, from: (f64, f64, f64), by: (Uuid, i32), entity_id: i32, damage: f32, weapon: &crate::menu::Stack, boost: f32, push: f64, reach: f64) -> Hurt {
        // A guardian lying still has its spikes out: whoever strikes it is hurt for two.
        let spiked = self.state().list.iter().any(|m| m.id == entity_id && matches!(m.kind, Kind::Guardian | Kind::ElderGuardian) && !m.view.moving && m.dead == 0);
        // (Conditions ask what it was like as it was struck, which for one killed is gone after.)
        let victim = self.seen_one(entity_id).map(|m| crate::script::select::creature(m, shared.dim));
        let body = self.with(entity_id, |m| (m.pos, m.health));
        let hurt = self.wound(shared, entity_id, &Wound { from, by: Some(by), cause, damage, reach, push, weapon: Some(weapon), direct: None, other: None });
        if hurt == Hurt::Missing {
            return hurt;
        }
        if spiked {
            shared.players.harm_player_by(by.0, shared.rules.monster_damage(2.0), "thorns", entity_id);
        }
        // Their wolves go for it too.
        self.state().foes.insert(by.0, entity_id);
        if hurt != Hurt::Yes {
            return hurt;
        }
        if let Some((at, before)) = body {
            let took = (before - self.with(entity_id, |m| m.health).unwrap_or(0.0)).max(0.0);
            // Statistics: damage dealt, in tenths.
            use crate::statistics::{custom, kind};
            shared.statistics.add(by.0, kind::CUSTOM, custom::DAMAGE_DEALT, (took * 10.0).round() as i32);
            // A mace smash dealing a hundred damage or more in one blow: Overkill, over and over.
            if cause == "mace_smash" && crate::drops::item_name(weapon.item).is_some_and(|n| n == "mace") && damage >= 100.0 {
                crate::advancements::award(shared, by.0, "player_hurt_entity", &crate::advancements::Event { amount: Some(f64::from(damage)), ..Default::default() });
            }
            // An enchanted weapon's blue sparks, and the dark hearts of a hard hit.
            if boost > 0.0 {
                shared.players.broadcast_near(frame(&titan_protocol::packets::play::Animate { entity_id, action: titan_protocol::packets::play::Animate::MAGIC_CRITICAL_HIT }), cell(at.0), cell(at.2));
            }
            if took > 2.0 {
                crate::particles::show(shared, "damage_indicator", (at.0, at.1 + 0.5, at.2), (0.1, 0.0, 0.1), 0.2, (took * 0.5) as i32);
            }
        }
        if let Some(victim) = victim.filter(|_| crate::powers::has(weapon, "post_attack") || self.enchanted_gear(entity_id).is_some()) {
            crate::powers::Strike { cause, victim, by: crate::powers::being(shared, by.1), direct: None, weapon }.landed(shared);
        }
        hurt
    }

    /// Whether a creature is tamed by this player (a sweep of their sword spares it).
    pub fn owned_by(&self, entity_id: i32, player: Uuid) -> bool {
        self.state().list.iter().any(|m| m.id == entity_id && m.owner == Some(player))
    }

    /// Where a living creature stands and how big it is: its feet, width and height.
    pub fn body_of(&self, entity_id: i32) -> Option<((f64, f64, f64), f64, f64)> {
        self.state().list.iter().find(|m| m.id == entity_id && m.dead == 0).map(|m| (m.pos, m.kind.attr().width, m.kind.attr().height))
    }

    /// The living creatures whose bodies reach into the box from `lo` to `hi`, and where they stand.
    /// Whether a monster is too near a bed for somebody to lie down in it.
    pub fn monsters_by_bed(&self, bed: (i32, i32, i32), who: Uuid) -> bool {
        let at = (f64::from(bed.0) + 0.5, f64::from(bed.1), f64::from(bed.2) + 0.5);
        // (What the game counts as monsters: not slimes, ghasts, phantoms, shulkers and hoglins.)
        let counts = |m: &Mob| match m.kind {
            Kind::ZombifiedPiglin => m.angry > 0 && m.view.grudge.is_none_or(|g| g == who),
            Kind::Enderman => true,
            Kind::Slime | Kind::MagmaCube | Kind::Ghast | Kind::Phantom | Kind::Shulker | Kind::Hoglin | Kind::ZombieNautilus => false,
            kind => kind.hostile(),
        };
        self.state().list.iter().any(|m| {
            let (half, tall) = (m.kind.attr().width / 2.0, m.kind.attr().height);
            m.dead == 0 && (m.pos.0 - at.0).abs() < 8.0 + half && (m.pos.2 - at.2).abs() < 8.0 + half && m.pos.1 + tall > at.1 - 5.0 && m.pos.1 < at.1 + 5.0 && counts(m)
        })
    }

    /// Turns the villager out of the bed whose head is at `head`. False if there is none in it.
    pub fn out_of_bed(&self, shared: &Shared, head: (i32, i32, i32)) -> bool {
        let mut state = self.state();
        let Some(m) = state.list.iter_mut().find(|m| m.asleep && m.bed == Some(head) && m.dead == 0) else { return false };
        set_asleep(shared, m, false);
        true
    }

    pub fn touching(&self, lo: (f64, f64, f64), hi: (f64, f64, f64)) -> Vec<(i32, (f64, f64, f64))> {
        self.state()
            .list
            .iter()
            .filter(|m| m.dead == 0)
            .filter(|m| {
                let a = m.kind.attr();
                let half = a.width / 2.0;
                m.pos.0 + half > lo.0 && m.pos.0 - half < hi.0 && m.pos.2 + half > lo.2 && m.pos.2 - half < hi.2 && m.pos.1 + a.height > lo.1 && m.pos.1 < hi.1
            })
            .map(|m| (m.id, m.pos))
            .collect()
    }

    /// Lightning struck at `at`: every creature within three blocks not already in `hit` is hurt
    /// and set alight. A pig becomes a zombified piglin and a villager a witch, a creeper is
    /// charged, and a mooshroom changes colour.
    pub fn struck_by_lightning(&self, shared: &Shared, at: (f64, f64, f64), hit: &mut Vec<i32>) {
        let near = |p: (f64, f64, f64)| (p.0 - at.0).abs() < 3.4 && (p.2 - at.2).abs() < 3.4 && p.1 > at.1 - 5.0 && p.1 < at.1 + 9.0;
        let caught: Vec<(i32, Kind, (f64, f64, f64))> = self.state().list.iter().filter(|m| m.dead == 0 && near(m.pos) && !hit.contains(&m.id)).map(|m| (m.id, m.kind, m.pos)).collect();
        for (id, kind, pos) in caught {
            hit.push(id);
            let into = match kind {
                Kind::Pig if shared.rules.difficulty() > 0 => Some("zombified_piglin"),
                Kind::Villager if shared.rules.difficulty() > 0 => Some("witch"),
                _ => None,
            };
            if let Some(into) = into {
                if crate::happen::tell(crate::happen::Of::Transform, || about![id, into, "lightning"]).no() {
                    continue;
                }
                let name = self.with(id, |m| (m.name.clone(), m.name_text.clone())).unwrap_or_default();
                self.despawn(shared, id);
                let new = shared.next_entity_id();
                if self.summon_as(shared, into, pos, new) {
                    self.with(new, |m| {
                        m.marks.set |= STAYS;
                        (m.name, m.name_text) = name;
                    });
                    hit.push(new);
                }
                continue;
            }
            if kind != Kind::Mooshroom {
                self.hurt(shared, at, (None, "lightning_bolt"), id, if kind == Kind::Turtle { f32::MAX } else { 5.0 }, 64.0);
            }
            let stays = kind == Kind::Creeper && crate::happen::tell(crate::happen::Of::Charged, || about![id]).no();
            let mut state = self.state();
            let Some(m) = state.list.iter_mut().find(|m| m.id == id && m.dead == 0) else { continue };
            match kind {
                Kind::Mooshroom => {
                    m.look = i32::from(m.look == 0);
                    if let Some(sound) = crate::sounds::id("entity.mooshroom.convert") {
                        shared.players.broadcast_near(frame(&EntitySound { sound, source: sound_source::NEUTRAL, entity_id: id, volume: 2.0, pitch: 1.0 }), cell(pos.0), cell(pos.2));
                    }
                    show_variety(shared, m);
                    continue;
                }
                Kind::CopperGolem if m.look > 0 && !m.sheared => {
                    m.look -= 1;
                    m.work = None;
                    show_variety(shared, m);
                }
                Kind::Creeper if !stays => {
                    m.look = CHARGED;
                    show_variety(shared, m);
                }
                _ => {}
            }
            set_alight(shared, m, 160);
        }
    }

    /// Hurts a creature that has got over the last blow.
    #[cfg(test)]
    pub fn hurt_for_test(&self, shared: &Shared, id: i32, by: (Uuid, i32), damage: f32) -> bool {
        self.with(id, |m| m.hurt = 0);
        self.attack_with(shared, (0.5, -60.0, 0.5), by, id, damage, &crate::menu::Stack::EMPTY, 0.0, 0.0)
    }

    /// Hurts one creature from `from`, by a player if `by` is given.
    fn hurt(&self, shared: &Shared, from: (f64, f64, f64), (by, cause): (Option<(Uuid, i32)>, &'static str), entity_id: i32, damage: f32, reach: f64) -> bool {
        self.wound(shared, entity_id, &Wound { from, by, cause, damage, reach, push: 0.0, weapon: None, direct: None, other: None }) != Hurt::Missing
    }

    /// Hurts one creature, however it is done.
    pub fn wound(&self, shared: &Shared, entity_id: i32, w: &Wound<'_>) -> Hurt {
        let &Wound { from, by, cause, damage, reach, push, .. } = w;
        // What enchantments make of it, the weapon's and those it wears, is asked before anything is held.
        let behind = by.map(|b| b.1).or(w.other);
        let bare = crate::menu::Stack::EMPTY;
        let strike = |weapon| Some(crate::powers::Strike { cause, victim: crate::powers::being(shared, entity_id)?, by: behind.and_then(|b| crate::powers::being(shared, b)), direct: w.direct.clone(), weapon });
        let mut guarded = 0.0;
        if let Some(worn) = self.enchanted_gear(entity_id) {
            if let Some(s) = strike(&bare) {
                if s.immune(shared, &worn) {
                    return Hurt::No;
                }
                if !crate::powers::harm_is(shared, cause, "bypasses_enchantments") {
                    guarded = s.protection(shared, &worn).clamp(0.0, 20.0) as f32 / 25.0;
                }
            }
        }
        let pierced = w.weapon.filter(|s| crate::powers::has(s, "armor_effectiveness")).and_then(|weapon| {
            let kept = self.with(entity_id, |m| {
                let dealt = if m.hurt == 0 { damage } else { (damage - m.view.last_blow).max(0.0) };
                let (armor, toughness) = m.armour();
                crate::combat::armour_keeps(dealt, armor, toughness)
            })?;
            Some(strike(weapon)?.weigh(shared, "armor_effectiveness", f64::from(kept)).clamp(0.0, 1.0) as f32)
        });
        let last = (self.with(entity_id, |m| !m.gear.is_empty() && m.health <= damage) == Some(true)).then(|| strike(&bare)).flatten().map(|s| gear::Last { killer: s.by, victim: s.victim });
        let shoved = !crate::powers::harm_is(shared, cause, "no_knockback");
        let round = self.with(entity_id, |m| cube::full(m)) == Some(true);
        let striker = round.then(|| crate::powers::being(shared, behind?)).flatten().map(|b| cube::Striker { at: b.pos, eye: b.eye, look: b.rot });
        let through = crate::powers::harm_is(shared, cause, "bypasses_armor");
        let unstoppable = crate::powers::harm_is(shared, cause, "bypasses_invulnerability");
        let mut state = self.state();
        let State { list, rng, obituaries, hearts, resin_wait, .. } = &mut *state;
        let universal = shared.rules.on(crate::gamerules::rule::UNIVERSAL_ANGER);
        let mut drops: Vec<((f64, f64, f64), &'static str, u32)> = Vec::new();
        // Slimes to make from one that split: kind, where, size, how many.
        let mut splits: Vec<Split> = Vec::new();
        // A zombie hurt on Hard may call others of its kind, by its spawn_reinforcements odds.
        let mut reinforce: Option<((f64, f64, f64), Kind)> = None;
        // Where a shulker was when a bullet sent it elsewhere: another may be left there.
        let mut budded: Option<(f64, f64, f64)> = None;
        let mut reward = 0;
        // What it had on it as it died.
        let mut worn: Vec<Piece> = Vec::new();
        let mut killed: Option<(&'static str, Uuid)> = None;
        let mut fallen: Option<crate::script::loot::Fallen> = None;
        let mut died_at = (0.0, 0.0, 0.0);
        let mut carried: Option<((f64, f64, f64), Vec<u8>)> = None;
        // Kill triggers earned during the blow: the creature is still locked, so they are noted
        // here and awarded once it is let go.
        let mut earned_kills: Vec<Deed> = Vec::new();
        // What a player's kill was done with, for `player_killed_entity` criteria.
        #[allow(clippy::type_complexity)]
        let mut killed_by: Option<(Uuid, &'static str, Option<&'static str>, Option<&'static str>, Option<f64>, bool)> = None;
        // Which creature did it, if one did.
        let other_at = w.other.and_then(|id| list.iter().find(|m| m.id == id)).map(|o| o.pos);
        let other = w.other.filter(|_| by.is_none()).and_then(|id| list.iter().find(|m| m.id == id && m.dead == 0)).map(|o| foes::By::Creature(o.id, o.kind, o.uuid));
        let Some(m) = list.iter_mut().find(|m| m.id == entity_id && m.dead == 0) else { return Hurt::Missing };
        let (dx, dz) = (m.pos.0 - from.0, m.pos.2 - from.2);
        if (dx * dx + (m.pos.1 - from.1).powi(2) + dz * dz).sqrt() > reach {
            return Hurt::No;
        }
        // Still flinching from the last blow, only a harder one lands, and only what it has over
        // that one, without another flinch or push (the game's `invulnerableTime`).
        let full = m.hurt == 0;
        if !full && damage <= m.view.last_blow {
            return Hurt::No;
        }
        // A wither gathering its strength cannot be hurt, nor by the undead or for want of air
        // ever. Hurt, it breaks the blocks round it a second later, and its heads look about sooner.
        let friend = matches!(other, Some(foes::By::Creature(_, kind, _)) if !withers_foe(kind));
        if m.kind == Kind::Wither && (m.charge > 0 && !unstoppable || friend || cause == "drown") {
            return Hurt::No;
        }
        // One made so by a command is hurt only by a player in creative and by `/kill`.
        if m.marks.has(INVULNERABLE) && cause != "generic_kill" && !by.is_some_and(|b| shared.players.in_creative(b.0)) {
            return Hurt::No;
        }
        // A sulfur cube with a block in it is knocked about, not hurt.
        if m.kind == Kind::SulfurCube {
            if let Some(done) = cube::struck(shared, m, cause, damage, push, striker.as_ref(), from) {
                return done;
            }
        }
        // An allay is not hurt by whoever it brings things to.
        if m.kind == Kind::Allay && by.is_some_and(|b| m.owner == Some(b.0)) {
            return Hurt::No;
        }
        // A warden climbing out or digging down cannot be hurt.
        if m.kind == Kind::Warden && warden::dug_in(m) {
            return Hurt::No;
        }
        let marked = Blown { effects: m.view.under.clone(), at: m.pos, height: m.kind.attr().height, kind: m.kind, call: by.is_some() || w.other.is_some() || cause == "magic", dead: false, xp: ways::experience(m, rng) };
        if m.kind == Kind::Wither {
            if m.view.break_in == 0 {
                m.view.break_in = 20;
            }
            m.view.head_idle = m.view.head_idle.map(|i| i.saturating_add(3));
        }
        // Nothing hurts a creaking: it only sways. Its heart must be broken.
        if m.kind == Kind::Creaking {
            if let Some(sound) = crate::sounds::id("entity.creaking.sway") {
                shared.players.broadcast_near(frame(&EntitySound { sound, source: sound_source::HOSTILE, entity_id, volume: 1.0, pitch: 1.0 }), cell(m.pos.0), cell(m.pos.2));
            }
            // Struck by a player, its heart bleeds resin onto the pale oak about it: two or three
            // clumps if the heart is awake, and not again for five seconds (`creakingHurt`).
            let heart = hearts.iter().find(|(_, creaking)| **creaking == Some(entity_id)).map(|(heart, _)| *heart);
            if let Some(heart) = heart.filter(|_| by.is_some()) {
                let now = shared.world_ticks();
                let blocks = shared.world.blocks();
                if resin_wait.get(&heart).is_none_or(|until| now >= *until) {
                    resin_wait.retain(|_, until| *until > now);
                    resin_wait.insert(heart, now + 100);
                    let awake = shared.world.block_at_resident(heart.0, heart.1, heart.2).is_some_and(|s| blocks.property(s, "creaking_heart_state") == Some("awake"));
                    for _ in 0..if awake { 2 + rng.next() % 2 } else { 0 } {
                        if let Some(at) = resin(shared, heart, rng) {
                            crate::redstone::sound(shared, "block.resin.place", at, 1.0, 1.0);
                        }
                    }
                }
            }
            return Hurt::No;
        }
        // Armour takes some of the hit, as the game works it out.
        let (armor, toughness) = if through { (0.0, 0.0) } else { m.armour() };
        let dealt = if full { damage } else { damage - m.view.last_blow };
        m.view.last_blow = damage;
        let damage = if armor > 0.0 { dealt * (1.0 - pierced.unwrap_or_else(|| crate::combat::armour_keeps(dealt, armor, toughness))) } else { dealt };
        // The Resistance effect takes a fifth off for each of its levels, before what it wears
        // is asked (`getDamageAfterMagicAbsorb`); a player who struck is told how much it kept off.
        let unsoftened = damage;
        let damage = match m.view.under.iter().find(|e| e.id == crate::effects::id::RESISTANCE).filter(|_| !crate::powers::harm_is(shared, cause, "bypasses_resistance")) {
            Some(resistance) => damage * (1.0 - 0.2 * f32::from(resistance.amplifier.saturating_add(1))).max(0.0),
            None => damage,
        };
        if let Some(by) = by.filter(|_| unsoftened > damage) {
            shared.statistics.add(by.0, crate::statistics::kind::CUSTOM, crate::statistics::custom::DAMAGE_DEALT_RESISTED, ((unsoftened - damage) * 10.0).round() as i32);
        }
        let damage = quirks::softened(m, damage * (1.0 - guarded));
        // A wolf's armour takes all of it for as long as it lasts.
        let wolf_guard = m.gear.iter().position(|g| m.kind == Kind::Wolf && g.0 == BODY_SLOT).filter(|_| dealt > 0.0 && !crate::powers::harm_is(shared, cause, "bypasses_wolf_armor"));
        let damage = if wolf_guard.is_some() { 0.0 } else { damage };
        if let Some(i) = wolf_guard {
            touch::armour_worn(shared, m, i, dealt.ceil() as u32);
        }
        m.health -= damage;
        m.love = 0;
        gear::saved(shared, m, cause);
        // On Hard, a hurt zombie with a target calls one more beside it (its
        // spawn_reinforcements attribute, which the game sets to 0.1 on spawning).
        let odds = m.marks.reinforcements.unwrap_or(0.0).clamp(0.0, 1.0);
        if m.health > 0.0
            && matches!(m.kind, Kind::Zombie | Kind::ZombieVillager | Kind::Husk | Kind::Drowned | Kind::ZombifiedPiglin | Kind::Frostbite)
            && (m.target.is_some() || by.is_some() || w.other.is_some())
            && shared.rules.difficulty() == 3
            && odds > 0.0
            && rng.unit() < odds
        {
            reinforce = Some((m.pos, m.kind));
        }
        if full {
            m.hurt = HURT_TICKS;
            let kind = crate::config_data::registry_entry_id("damage_type", cause).unwrap_or(0);
            shared.players.broadcast(frame(&DamageEvent { entity_id, kind, attacker: behind }));
            shared.players.broadcast(frame(&HurtAnimation { entity_id, yaw: (-dx).atan2(dz).to_degrees() as f32 }));
        }
        let whose = crate::vibrations::Who::Creature(entity_id);
        crate::vibrations::emit(shared, "entity_damage", m.pos, whose);
        if m.health <= 0.0 {
            crate::vibrations::emit(shared, "entity_die", m.pos, whose);
        }
        // The cry of pain, or the last one: clients do not make these on their own.
        if let Some(sound) = voice::says(m, if m.health <= 0.0 { "death" } else { "hurt" }).filter(|_| full || m.health <= 0.0) {
            let source = if m.kind.hostile() { sound_source::HOSTILE } else { sound_source::NEUTRAL };
            shared.players.broadcast(frame(&EntitySound { sound, source, entity_id, volume: 1.0, pitch: 1.0 }));
        }
        // Knocked back and a little up, as the game does: 0.4 for the blow, then the blow's
        // own extra (half a block for each level of knockback, half for a sprint, 0.4 for a sweep).
        if full && shoved {
            let mut body = physics::Body { pos: m.pos, vel: m.vel, on_ground: m.on_ground, ..Default::default() };
            physics::knockback(&mut body, 0.4, dx, dz, m.resist());
            if push > 0.0 {
                // (What a player adds goes the way they face.)
                let (dx, dz) = by.map_or((dx, dz), |b| crate::melee::facing(shared.players.yaw_of(b.0)));
                physics::knockback(&mut body, push, dx, dz, m.resist());
            }
            m.vel = body.vel;
            if m.vel.1 > 0.0 {
                m.on_ground = false;
            }
        }
        if touch::horse(m.kind) && m.health > 0.0 && rng.next() % 3 == 0 {
            habits::rears(shared, m);
        }
        if m.kind == Kind::IronGolem || touch::horse(m.kind) {
            shared.players.broadcast_near(frame(&SetEntityData { entity_id, entries: vec![DataEntry::Float(9, m.health.max(0.0))] }), cell(m.pos.0), cell(m.pos.2));
        }
        if m.kind.boss() {
            use titan_protocol::packets::play::{BossChange, BossEvent};
            let change = if m.health <= 0.0 { BossChange::Remove } else { BossChange::Progress((m.health / m.most_health()).max(0.0)) };
            shared.players.broadcast(frame(&BossEvent { id: m.uuid, change }));
        }
        if m.health > 0.0 && full {
            let bullet = w.direct.as_ref().is_some_and(|d| d.kind == "shulker_bullet");
            ways::hurt(shared, m, by.map(|b| foes::By::Player(b.0)).or(other), rng);
            budded = quirks::hurt(shared, m, by.map(|b| b.0), w.other, cause, bullet, rng);
        }
        if m.health <= 0.0 {
            m.dead = 1;
            m.target = None;
            raiding::felled(shared, m, by);
            obituaries.extend(obituary(m, (cause, behind)));
            m.passengers.clear();
            if m.rider.take().is_some() {
                shared.players.broadcast(frame(&titan_protocol::packets::play::SetPassengers { vehicle: m.id, passengers: Vec::new() }));
            }
            reward = ways::experience(m, rng);
            killed = Some((m.kind.name(), m.uuid));
            died_at = m.pos;
            // A raider captain's ominous banner makes the kill `voluntary_exile`.
            let captain = m.gear.iter().any(|p| p.ominous_banner());
            // Killed by a projectile: the weapon and what struck decide the trigger.
            if let Some((who, _)) = by {
                let struck = w.direct.as_ref().map(|b| b.kind);
                let weapon = w.weapon.and_then(|s| crate::drops::item_name(s.item));
                let distance = shared.players.target_of(who).map(|p| (p.0 - died_at.0).hypot(p.2 - died_at.2));
                killed_by = Some((who, m.kind.name(), struck, weapon, distance, captain));
                if struck == Some("arrow") || struck == Some("spectral_arrow") || struck == Some("trident") {
                    earned_kills.push(Deed { who, trigger: "killed_by_arrow", creature: Some(m.kind.name()), variety: None, item: weapon, baby: m.baby != 0, passenger: None });
                }
            }
            // (An allay's one place is no chest.)
            let had_chest = m.pack.is_some() && touch::carries_chest(m.kind);
            // What a copper golem carried falls where it died.
            carried = m.carry.take().filter(|_| m.kind != Kind::Mooshroom).map(|c| (m.pos, c));
            shared.players.broadcast(frame(&EntityEvent { entity_id, event: 3 }));
            // Babies drop nothing; the rest what the game's loot table for them says.
            if (m.baby == 0 || m.baby == ALWAYS_A_BABY) && shared.rules.on(crate::gamerules::rule::MOB_DROPS) {
                fallen = Some(script::fallen(m, cause, behind));
                worn = std::mem::take(&mut m.gear);
                if m.saddled && m.kind != Kind::HappyGhast && !worn.iter().any(|g| g.0 == SADDLE_SLOT) {
                    worn.extend(Piece::of(SADDLE_SLOT, touch::some_of("saddle", 1), gear::KEPT));
                }
                for stack in m.pack.take().filter(|_| m.kind != Kind::Villager).into_iter().flatten().filter(|s| crate::container::item_of(s).is_some()) {
                    shared.drops.spawn(&shared.players, shared.next_entity_id(), m.pos, stack);
                }
                if had_chest {
                    drops.push((m.pos, "chest", 1));
                }
            }
            // An enderman drops the block it carried.
            if let Some(state) = m.carried.take() {
                let name = shared.world.blocks().name_of(state);
                if let Some(item) = crate::drops::item_named(name) {
                    if let Some(name) = crate::drops::item_name(item) {
                        drops.push((m.pos, name, 1));
                    }
                }
            }
            // A slime or magma cube bigger than the smallest splits into two to four smaller ones.
            if m.size > 1 {
                let count = if m.kind == Kind::SulfurCube { 2 } else { 2 + (rng.next() % 3) as u32 };
                crate::happen::later(crate::happen::Of::Split, || about![shared.dim, m.id, m.kind.name(), m.pos.0, m.pos.1, m.pos.2, count]);
                splits.push((m.kind, m.pos, m.size / 2, count));
            }
        } else if m.kind == Kind::Piglin && m.baby > 0 {
            // A baby piglin only runs, for five seconds.
            (m.panic, m.target, m.wait) = (100, None, 0);
            m.path.clear();
        // (A panda bites back whoever hurt it: `PandaHurtByTargetGoal`.)
        } else if ((m.kind.neutral() && !(m.kind == Kind::PolarBear && m.baby > 0)) || (matches!(m.kind, Kind::Panda | Kind::Dolphin) && m.baby == 0) || (m.kind == Kind::IronGolem && !m.marks.has(PLAYER_MADE))) && by.is_some() && !(m.tamed && m.owner == by.map(|b| b.0)) {
            m.angry = ANGRY_TICKS;
            // With the `universal_anger` rule it is angry with players at large, not with one.
            m.view.grudge = by.map(|b| b.0).filter(|_| !universal);
            m.prey = m.view.grudge;
            m.unseen = 0;
            m.view.drops_foe();
        } else if m.kind == Kind::Warden {
            let who = by.map_or_else(|| w.other.map_or(crate::vibrations::Who::Nobody, crate::vibrations::Who::Creature), |b| crate::vibrations::Who::Player(b.0));
            warden::struck(m, who, other_at.or(Some(from)), w.direct.is_none());
        } else if m.kind.hostile() && by.is_some() {
            // A monster turns on whoever hurt it, seen or not.
            m.prey = by.map(|b| b.0);
            m.unseen = 0;
            m.view.drops_foe();
        } else {
            foes::struck(shared, m, other, cause);
        }
        let call = by.map(|b| foes::By::Player(b.0)).or(other).filter(|_| m.dead == 0);
        // A villager remembers who hurt it, and so do those who see one killed.
        let mut murdered = None;
        if let Some(who) = by.map(|b| b.0).filter(|_| m.kind == Kind::Villager) {
            repute::struck(shared, m, who);
            murdered = (m.dead > 0).then_some((m.pos, who));
        }
        let pack = (m.kind == Kind::Wolf && m.dead == 0 && by.is_some()).then(|| (m.pos, m.owner, by.map(|b| b.0)));
        // Bees likewise: those within forty-eight blocks across (ten up or down) that have not stung.
        let swarm = (m.kind == Kind::Bee && m.dead == 0 && by.is_some()).then(|| (m.pos, by.map(|b| b.0)));
        // Zombified piglins stand together: those near one that is hurt turn on the player too.
        if m.kind == Kind::ZombifiedPiglin && by.is_some() {
            let at = m.pos;
            for other in list.iter_mut().filter(|o| o.kind == Kind::ZombifiedPiglin && o.dead == 0) {
                if (other.pos.0 - at.0).powi(2) + (other.pos.2 - at.2).powi(2) < 400.0 {
                    other.angry = ANGRY_TICKS;
                    other.view.grudge = by.map(|b| b.0).filter(|_| !universal);
                    if universal {
                        other.prey = None;
                    }
                }
            }
        }
        // A wolf calls its pack: wolves near it (sixteen blocks across, ten up or down) with
        // nobody to go for and the same owner turn on whoever hurt it, unless it is their
        // owner (the game's HurtByTargetGoal, alerting others).
        if let Some(call) = call {
            foes::rally(shared, list, entity_id, call, rng);
        }
        if let Some((at, who)) = murdered {
            repute::saw_murder(shared, list, at, who);
        }
        if let Some((at, who)) = swarm {
            for other in list.iter_mut().filter(|o| o.kind == Kind::Bee && o.dead == 0 && o.id != entity_id && o.prey.is_none() && o.charge == 0) {
                if (other.pos.0 - at.0).abs() <= 48.0 && (other.pos.2 - at.2).abs() <= 48.0 && (other.pos.1 - at.1).abs() <= 10.0 {
                    other.angry = ANGRY_TICKS;
                    other.view.grudge = who.filter(|_| !universal);
                    other.prey = other.view.grudge;
                    other.unseen = 0;
                    shared.players.broadcast_near(frame(&SetEntityData { entity_id: other.id, entries: vec![DataEntry::Byte(BEE_FLAGS, 2)] }), cell(other.pos.0), cell(other.pos.2));
                }
            }
        }
        if let Some((at, owner, who)) = pack {
            for other in list.iter_mut().filter(|o| o.kind == Kind::Wolf && o.dead == 0 && o.id != entity_id && o.prey.is_none() && o.owner == owner && o.owner != who) {
                if (other.pos.0 - at.0).abs() <= 16.0 && (other.pos.2 - at.2).abs() <= 16.0 && (other.pos.1 - at.1).abs() <= 10.0 {
                    other.angry = ANGRY_TICKS;
                    other.view.grudge = who.filter(|_| !universal);
                    other.prey = other.view.grudge;
                    other.unseen = 0;
                }
            }
        }
        for (kind, at, size, count) in splits {
            for i in 0..count {
                let angle = f64::from(i) * 2.1;
                let spot = (at.0 + angle.cos() * 0.3, at.1 + 0.3, at.2 + angle.sin() * 0.3);
                let mut small = make(shared, kind, spot, None, rng);
                if kind == Kind::SulfurCube {
                    small.baby = GROW_TICKS;
                    show_variety(shared, &small);
                    shared.players.broadcast(frame(&SetEntityData { entity_id: small.id, entries: vec![baby_data(&small)] }));
                }
                set_size(shared, &mut small, size);
                list.push(small);
            }
        }
        // One more of its kind, beside the one that called.
        if let Some(at) = budded {
            // The more shulkers there are within eight blocks of where it was, the less likely
            // another is: none once there are six.
            let near = list.iter().filter(|o| o.kind == Kind::Shulker && o.dead == 0 && (o.pos.0 - at.0).abs() <= 8.5 && (o.pos.1 - at.1).abs() <= 9.0 && (o.pos.2 - at.2).abs() <= 8.5).count();
            if rng.unit() >= (near as f64 - 1.0) / 5.0 {
                // (The new one is the colour of the one it came of.)
                let colour = list.iter().find(|m| m.id == entity_id).map_or(2, |m| m.look);
                let mut young = make(shared, Kind::Shulker, at, None, rng);
                young.look = colour;
                list.push(young);
            }
        }
        if let Some((at, kind)) = reinforce {
            // It comes up somewhere dark, seven to forty blocks off, with no player within seven
            // of it; fifty spots are tried (`Zombie.hurtServer`). Each call makes the caller, and
            // the one that came, less likely to call again.
            if let Some(spot) = reinforcement_spot(shared, at, rng) {
                let mut helper = make(shared, kind, spot, None, rng);
                helper.marks.reinforcements = Some(helper.marks.reinforcements.unwrap_or(0.0) - 0.05);
                list.push(helper);
                if let Some(caller) = list.iter_mut().find(|m| m.id == entity_id) {
                    caller.marks.reinforcements = Some(caller.marks.reinforcements.unwrap_or(0.0) - 0.05);
                }
            }
        }
        // An axolotl that the victim hurt gives its helper regeneration when it is avenged.
        let mut avenging: Option<Uuid> = None;
        if let Some((who, ..)) = killed_by {
            let now = shared.world_ticks();
            let remembers = list.iter().any(|o| {
                o.dead == 0
                    && o.id != entity_id
                    && (o.pos.0 - died_at.0).powi(2) + (o.pos.2 - died_at.2).powi(2) <= 256.0
                    && (o.pos.1 - died_at.1).abs() <= 10.0
                    && quirks::avenges(o, entity_id, now)
            });
            if remembers {
                avenging = Some(who);
            }
        }
        drop(state);
        if let Some(who) = avenging {
            if let Some(id) = crate::effects::effect_id("regeneration") {
                shared.players.give_effect(who, crate::effects::Effect { id, amplifier: 0, ticks: 100, how: 0 });
            }
            crate::advancements::award(shared, who, "effects_changed", &crate::advancements::Event { source: Some("axolotl"), ..Default::default() });
        }
        if let Some((who, victim, direct, item, distance, captain)) = killed_by {
            let dimension = crate::land::name_of(shared.dim).trim_start_matches("minecraft:");
            crate::advancements::award(shared, who, "player_killed_entity", &crate::advancements::Event { entity: Some(victim), direct, item, amount: distance, dimension: Some(dimension), ominous_banner: captain, ..Default::default() });
        }
        for deed in earned_kills {
            self.did(deed);
        }
        let taken = Blown { dead: killed.is_some(), ..marked }.settle(shared);
        // Killed by a player: its experience falls as orbs (babies give none), unless sculk had it.
        if let (true, Some(_), false) = (reward > 0, by, taken) {
            shared.orbs.drop_xp(shared, (died_at.0, died_at.1 + 0.5, died_at.2), reward);
        }
        // A creature a sculk catalyst took, killed by a player: `kill_mob_near_sculk_catalyst`.
        if taken && let (Some((creature, _)), Some(by)) = (killed, by) {
            crate::advancements::award(shared, by.0, "kill_mob_near_sculk_catalyst", &crate::advancements::Event { entity: Some(creature), ..Default::default() });
        }
        if let Some(by) = by {
            shared.script.struck(entity_id, by.1, true, shared.world_ticks());
        } else if let Some(other) = w.other {
            shared.script.struck(entity_id, other, false, shared.world_ticks());
        }
        // What it held or wore drops now and then, for a player's kill (8.5%, more with looting).
        if !worn.is_empty() {
            let players = by.is_some() || shared.script.player_behind(entity_id, shared.world_ticks()).is_some();
            gear::fall(shared, &worn, died_at, players, last.as_ref());
        }
        if let Some(f) = &fallen {
            script::leave(shared, f, died_at);
        }
        if let Some(killer) = w.other.filter(|_| killed.is_some() && by.is_none() && shared.script.player_behind(entity_id, shared.world_ticks()).is_none()) {
            script::rose(shared, killer, died_at);
        }
        if let (Some((creature, uuid)), Some(by)) = (killed, by) {
            count_kill(shared, by.0, creature, uuid);
        }
        // Plugins hear who killed what.
        if let (Some((creature, _)), Some(by)) = (killed, by) {
            if shared.plugins.wants("on_kill") {
                if let Some(name) = shared.players.name_of_uuid(by.0) {
                    shared.plugins.on_kill(shared, &name, creature);
                }
            }
        }
        for (pos, name, count) in drops {
            if let Some(item) = crate::drops::item_named(name) {
                shared.drops.spawn(&shared.players, shared.next_entity_id(), pos, crate::drops::stack_of(item, count));
            }
        }
        if let Some((pos, stack)) = carried {
            shared.drops.spawn(&shared.players, shared.next_entity_id(), pos, stack);
        }
        Hurt::Yes
    }

    /// One tick: animals walk about, new ones appear, far ones go.
    /// Returns a chunk it would like loaded (somewhere it wanted to put a creature).
    pub fn tick(&self, shared: &Shared, ticks: i64) -> Option<(i32, i32)> {
        self.lift_raised(shared);
        // Times its parts, keeping the slowest.
        let mut part_started = std::time::Instant::now();
        let mut slowest = ("", std::time::Duration::ZERO);
        let mut part = |name: &'static str| {
            let took = part_started.elapsed();
            part_started = std::time::Instant::now();
            if took > slowest.1 {
                slowest = (name, took);
            }
            *self.slowest.lock().unwrap_or_else(|e| e.into_inner()) = slowest;
        };
        self.paths_until.store(clock() + PATH_NANOS_A_TICK, std::sync::atomic::Ordering::Relaxed);
        self.pathed.store(false, std::sync::atomic::Ordering::Relaxed);
        let players = shared.players.positions();
        let targets = shared.players.targets();
        let sneaking = shared.players.sneaking();
        // How plain each is to creatures, unseen or in another's head.
        let veils = ways::Veils::now(shared);
        let (dark_sky, bright_sky) = (crate::environment::dark_outside(shared), crate::environment::bright_outside(shared));
        let mut state = self.state();
        let forced = shared.script.forced(shared.dim);
        if players.is_empty() {
            // Force-loaded chunks keep their creatures even with nobody in the dimension.
            for &c in forced.iter().filter(|c| shared.world.is_resident(c.0, c.1)) {
                wake(shared, &mut state, c);
            }
            if !state.list.is_empty() {
                let (kept, list): (Vec<_>, Vec<_>) = std::mem::take(&mut state.list).into_iter()
                    .partition(|m| forced.contains(&(cell(m.pos.0) >> 4, cell(m.pos.2) >> 4)));
                let gone: Vec<i32> = list.iter().map(|m| m.id).collect();
                for m in list {
                    // A villager put away asleep leaves its bed free.
                    if let (true, Some(bed)) = (m.asleep, m.bed) {
                        crate::farming::free_bed(shared, bed);
                    }
                    state.put_away(&m);
                }
                state.list = kept;
                if !gone.is_empty() {
                    shared.players.broadcast(frame(&RemoveEntities { entity_ids: gone }));
                }
            }
            if forced.is_empty() {
                return None;
            }
        }
        if ticks % PEOPLE_EVERY == 0 {
            people_structures(shared, &players, &mut state);
            for &c in forced.iter().filter(|c| shared.world.is_resident(c.0, c.1)) {
                wake(shared, &mut state, c);
            }
        }
        let State { list, rng, away, spawners, trials, awake, foes, hearts, lovers, earned, visits, patrol, phantoms, callers, beds, claimed, fangs, obituaries, knots, bells, .. } = &mut *state;
        bells_hum(shared, bells, list);
        leads::tick(shared, list, knots, ticks);
        {
            let mut solid = self.solid.lock().unwrap_or_else(|e| e.into_inner());
            solid.clear();
            shared.vehicles.hulls(&mut solid);
            solid.extend(list.iter().filter(|m| m.kind == Kind::Shulker && m.dead == 0).map(|m| physics::Aabb::of(m.pos, m.kind.attr().width, m.kind.attr().height)));
        }
        if shared.rules.on(crate::gamerules::rule::SPAWNERS) {
            let light = Light::now(shared);
            crate::java::heard::because("SPAWNER", || {
                spawner::run_blocks(shared, &players, &light, list, rng, spawners);
                spawner::run_carts(shared, &players, &light, list, rng);
                spawner::run_cages(shared, &players, &light, list, rng);
            });
            // Trial spawners found among the spawners (from before they were told apart).
            let trial: Vec<_> = spawners.iter().filter(|(p, _)| shared.world.block_at_resident(p.0, p.1, p.2).is_some_and(|s| shared.world.blocks().name_of(s) == "trial_spawner")).map(|(p, (k, _))| (*p, *k)).collect();
            for (p, kind) in trial {
                spawners.remove(&p);
                trials.entry(p).or_insert_with(|| trial::Trial::generated(trial::where_from(kind)));
            }
        }
        trial::run(shared, &Light::now(shared), list, rng, trials, shared.world_ticks());
        part("spawners and breeding");
        let mut gone = Vec::new();
        if ticks % 200 == 0 {
            lovers.retain(|id, _| list.iter().any(|m| m.id == *id && m.love > 0 && m.dead == 0));
        }
        breeding::run(shared, list, lovers, earned, rng);
        // (Whose turn takes longest is kept, for the warning when a tick runs late.)
        let mut worst_turn = Turn::default();
        let processor_before = crate::stats::thread_cpu();
        let made_before = crate::world::made_on_this_thread();
        let read_before = crate::world::read_on_this_thread();
        // Whether the land round a chunk is in memory, asked once a tick for each chunk creatures stand in.
        let mut settled: std::collections::HashMap<(i32, i32), bool> = std::collections::HashMap::new();
        let _ = (crate::stats::take_waits(), crate::stats::take_searched());
        if ticks % 20 == 0 {
            let started = std::time::Instant::now();
            // What is taken is what villagers have, those far off among them. (Thirty-two share a bell.)
            beds.clear();
            claimed.clear();
            let mut bells = std::collections::HashMap::new();
            for m in list.iter().filter(|m| m.kind == Kind::Villager && m.dead == 0) {
                beds.extend(m.bed);
                claimed.extend(m.work.into_iter().chain(jobs::site(m)));
                m.meet.into_iter().for_each(|b| *bells.entry(b).or_insert(0) += 1);
            }
            for k in away.values().flatten().filter(|k| k.kind == Kind::Villager) {
                beds.extend(k.bed);
                claimed.extend(k.work);
            }
            claimed.extend(bells.into_iter().filter(|b| b.1 >= 32).map(|b| b.0));
            villages(shared, list, beds, ticks, rng);
            worst_turn = Turn { whose: "the villages' upkeep", took: started.elapsed(), ..Turn::default() };
        }
        // Where every creature is, for those that fight other creatures, and where each player is.
        let bodies: Vec<(i32, (f64, f64, f64), Kind)> = list.iter().filter(|m| m.dead == 0).map(|m| (m.id, m.pos, m.kind)).collect();
        // What wardens could hear, and the creatures they leave be.
        let wardens = bodies.iter().any(|b| b.2 == Kind::Warden);
        shared.vibrations.wardens(wardens);
        let noises = if wardens { shared.vibrations.for_wardens() } else { Vec::new() };
        let spared: std::collections::HashSet<i32> = if wardens { list.iter().filter(|m| m.marks.has(INVULNERABLE)).map(|m| m.id).collect() } else { Default::default() };
        let seats = shared.vehicles.seats();
        // What a pet will not go for, whoever its owner strikes: tame creatures (but others' wolves),
        // creepers and ghasts (`Wolf.wantsToAttack`).
        let tame: std::collections::HashMap<i32, (Kind, Option<Uuid>)> = list.iter().filter(|m| m.tamed && m.dead == 0).map(|m| (m.id, (m.kind, m.owner))).collect();
        let fair = |id: i32, owner: Option<Uuid>| match tame.get(&id) {
            Some((Kind::Wolf, whose)) => *whose != owner,
            Some(_) => false,
            None => !bodies.iter().any(|b| b.0 == id && matches!(b.2, Kind::Creeper | Kind::Ghast)),
        };
        let owners: std::collections::HashMap<Uuid, (f64, f64, f64)> = shared.players.targets_all().into_iter().collect();
        // What players hold (animals follow their food), the animals in love, the grown ones
        // (their young keep by them) and the smallest cubes (frogs eat them).
        let holding = shared.players.holding();
        // Where the iron golems and the grown villagers are, for villagers deciding to call up a golem.
        let golems: Vec<(f64, f64, f64)> = list.iter().filter(|m| m.kind == Kind::IronGolem && m.dead == 0).map(|m| m.pos).collect();
        let villagers: Vec<(f64, f64, f64)> = list.iter().filter(|m| m.kind == Kind::Villager && m.dead == 0 && m.baby == 0).map(|m| m.pos).collect();
        let hated = repute::hated(list);
        // The young of those that some monsters tell from the grown.
        let young: std::collections::HashSet<i32> = list.iter().filter(|m| m.baby > 0 && matches!(m.kind, Kind::Turtle | Kind::Villager | Kind::PolarBear)).map(|m| m.id).collect();
        // What creatures' bites do besides (poison and the like): to whom.
        let mut doses: Vec<(i32, crate::effects::Effect)> = Vec::new();
        let golden = shared.players.wearing(|item| item.starts_with("golden_"));
        let gazes = shared.players.gazes();
        let masked = shared.players.wearing(|item| item == "carved_pumpkin");
        // Villagers a zombie struck this tick: one that dies of it rises as a zombie villager.
        let mut bitten: Vec<i32> = Vec::new();
        let in_love: Vec<(i32, (f64, f64, f64), Kind)> = list.iter().filter(|m| breeding::ready(m)).map(|m| (m.id, m.pos, m.kind)).collect();
        let grown: Vec<((f64, f64, f64), Kind)> = list.iter().filter(|m| m.dead == 0 && m.baby == 0 && !m.kind.hostile()).map(|m| (m.pos, m.kind)).collect();
        let small: std::collections::HashSet<i32> = list.iter().filter(|m| m.size == 1).map(|m| m.id).collect();
        // Blows creatures dealt other creatures this tick: whom, how hard, from where.
        // Who is struck, how hard, from where, and by what (the kind of harm, and which creature dealt it).
        let mut blows: Vec<Blow> = Vec::new();
        // Those an iron golem struck, which it throws up as well.
        // Those a golem or a hoglin throws, and how.
        let mut thrown: Vec<(i32, (f64, f64, f64))> = Vec::new();
        // Copper golems given a poppy, sheep to turn red, and where the blue ones are.
        let (mut gifts, mut dyed): (Vec<i32>, Vec<i32>) = (Vec::new(), Vec::new());
        const BLUE: i32 = 11;
        let blue: Vec<(i32, (f64, f64, f64))> = if list.iter().any(|m| m.kind == Kind::Evoker) { list.iter().filter(|m| m.kind == Kind::Sheep && m.look == BLUE && m.dead == 0).map(|m| (m.id, m.pos)).collect() } else { Vec::new() };
        let sleepers = shared.players.asleep();
        if ticks % 10 == 0 {
            habits::schools(list, rng);
        }
        // Creatures called up this tick (an evoker's vexes): what, and where.
        let mut summons: Vec<(Kind, (f64, f64, f64))> = Vec::new();
        let mut new_fangs: Vec<Fang> = Vec::new();
        // Creatures that became another kind this tick: what they are now, and where.
        let mut changed: Vec<(Kind, Kept)> = Vec::new();
        // Zombie villagers cured this tick: where, their job and trades, their look, who cured them.
        let mut cured: Vec<CuredVillager> = Vec::new();
        // Where creepers went off this tick; dealt with once the creatures are let go of.
        let mut booms: Vec<((f64, f64, f64), i32, f32)> = Vec::new();
        let notes = std::mem::take(&mut *self.notes.lock().unwrap_or_else(|e| e.into_inner()));
        // Sulfur cubes that went off with TNT in them.
        let mut cubes = Vec::new();
        // And those come to another block with something in them that does something about it.
        let mut chill: Vec<(i32, &'static str)> = Vec::new();
        let mut charged: Vec<(f64, f64, f64)> = Vec::new();
        // Where a wither burst out of its shield (a bigger blast, heard everywhere).
        let mut wither_born: Vec<((f64, f64, f64), i32)> = Vec::new();
        let mut turn: Option<(&'static str, (i32, i32, i32), std::time::Instant)> = None;
        let traders: Vec<(Uuid, u32)> = list.iter().filter(|m| m.kind == Kind::WanderingTrader && m.dead == 0).map(|m| (m.uuid, m.view.leaves)).collect();
        // What those that carry others are told by them.
        let led = lance::orders(list);
        let mut lanced = lance::Hits::default();
        // Wandering traders somebody hurt: who did, and when.
        let laden: std::collections::HashSet<i32> = list.iter().filter_map(|m| m.mount).collect();
        let wronged: Vec<ways::Wronged> = list.iter().filter(|m| m.kind == Kind::WanderingTrader && m.dead == 0).filter_map(ways::wronged).collect();
        let mut lit: Vec<(i32, u16)> = Vec::new();
        for m in list.iter_mut() {
            if let Some((whose, at, started)) = turn.replace((m.kind.name(), (cell(m.pos.0), cell(m.pos.1), cell(m.pos.2)), std::time::Instant::now())) {
                let took = started.elapsed();
                if took > worst_turn.took {
                    worst_turn = Turn { whose, took, at, ..worst_turn };
                }
            }
            // A creature takes its turn only where the land round it is in memory, as the game
            // only moves what is in loaded chunks: looking about would otherwise read chunks back
            // from the disk in the middle of the tick. It waits the moment that takes.
            if m.dead == 0 {
                let chunk = (cell(m.pos.0) >> 4, cell(m.pos.2) >> 4);
                if !*settled.entry(chunk).or_insert_with(|| shared.world.settled_round(chunk.0, chunk.1)) {
                    continue;
                }
            }
            if matches!(m.kind, Kind::Guardian | Kind::ElderGuardian) && m.dead == 0 {
                guardian_tick(shared, m, &targets, ticks);
            }
            if m.kind == Kind::Wolf && m.dead == 0 {
                wolf_tick(shared, m, &holding, rng);
            }
            if m.kind == Kind::Ravager && m.dead == 0 {
                ravager_tick(shared, m, rng);
            }
            // A piglin goes for gold lying within nine blocks and picks it up (the game's
            // GoToWantedItem and pickUpItem); one it cannot get to in ten seconds it leaves
            // for ten more.
            if m.kind == Kind::Piglin && m.dead == 0 && m.admire == 0 && m.prey.is_none() && m.mount.is_none() {
                if m.view.no_gold > 0 {
                    m.view.no_gold -= 1;
                } else if let Some((item, at)) = shared.drops.nearest_wanted(m.pos, 9.0, piglin_loves) {
                    let reach = m.kind.attr().width / 2.0 + 1.0;
                    if (at.0 - m.pos.0).abs() < reach && (at.2 - m.pos.2).abs() < reach && (at.1 - m.pos.1).abs() < 1.0 {
                        if let Some(stack) = shared.drops.take_one(&shared.players, item) {
                            // Held up in its other hand and looked over; gold ingots are bartered.
                            m.admire = 119;
                            m.view.admire_keeps = crate::container::item_of(&stack).and_then(crate::drops::item_name) != Some("gold_ingot") || m.baby > 0;
                            m.view.gold_time = 0;
                            m.target = None;
                            m.path.clear();
                            shared.players.broadcast_near(frame(&titan_protocol::packets::play::SetEquipment { entity_id: m.id, entries: vec![(1, stack.clone())] }), cell(m.pos.0), cell(m.pos.2));
                            m.carry = m.view.admire_keeps.then_some(stack);
                        }
                    } else {
                        m.target = Some((at.0, at.2));
                        m.view.goal = Some(at);
                        m.view.gold_time += 1;
                        if m.view.gold_time > 200 {
                            m.view.gold_time = 0;
                            m.view.no_gold = 200;
                            m.target = None;
                        }
                    }
                }
            }
            // A piglin looking over gold stands still, then throws out what it barters for it.
            if m.admire > 0 && m.dead == 0 {
                m.admire -= 1;
                if m.admire == 0 && std::mem::take(&mut m.view.admire_keeps) {
                    shared.players.broadcast_near(frame(&titan_protocol::packets::play::SetEquipment { entity_id: m.id, entries: vec![(1, vec![0])] }), cell(m.pos.0), cell(m.pos.2));
                    // It puts on what suits it, and carries the rest about.
                    gear::puts_on(shared, m, rng);
                } else if m.admire == 0 {
                    for stack in crate::script::loot::gift(shared, "gameplay/piglin_bartering", m.pos) {
                        crate::happen::later(crate::happen::Of::Barter, || about![m.id, crate::java::looks::item(&stack)]);
                        shared.drops.spawn(&shared.players, shared.next_entity_id(), (m.pos.0, m.pos.1 + 1.0, m.pos.2), stack);
                    }
                    shared.players.broadcast_near(frame(&titan_protocol::packets::play::SetEquipment { entity_id: m.id, entries: vec![(1, vec![0])] }), cell(m.pos.0), cell(m.pos.2));
                }
                continue;
            }
            if m.dead > 0 {
                m.dead += 1;
                if m.dead > DEATH_TICKS {
                    // The puff of smoke a creature leaves as it goes.
                    shared.players.broadcast_near(frame(&EntityEvent { entity_id: m.id, event: 60 }), cell(m.pos.0), cell(m.pos.2));
                    gone.push(m.id);
                }
                continue;
            }
            let nearest = players.iter().map(|p| (p.0 - m.pos.0).powi(2) + (p.1 - m.pos.1).powi(2) + (p.2 - m.pos.2).powi(2)).fold(f64::MAX, f64::min).sqrt();
            // (Whoever rides it is with it, though it was put far off a moment ago and they not yet.)
            let nearest = if m.rider.is_some() || !m.passengers.is_empty() { 0.0 } else { nearest };
            m.idle = if m.hunting || m.hurt > 0 || nearest < 32.0 { 0 } else { m.idle.saturating_add(1) };
            // One told to think of nothing (`NoAI`) stays where it is: it burns, drowns and chokes
            // like any other, and does nothing about it.
            let still = (m.marks.has(NO_AI) || held_still(m)) && nearest < DESPAWN_DISTANCE;
            // A wild, unnamed monster (or cat, or fish) nobody is near, left idle for half a minute, may wander off now and
            // then (one chance in 800 a tick, as in the game), so the ones out of sight do not
            // use up the room for more.
            if m.idle > 600 && !still && m.kept_home().is_none() && m.dead == 0 && !m.kind.boss() && !m.view.band.patrol && nearest > 32.0 && rng.next() % 800 == 0 {
                gone.push(m.id);
                continue;
            }
            // A boss stays wherever it is.
            // Neither do those the game keeps, in a chunk `/forceload` holds.
            let near = still || m.kind.boss() || nearest < if m.kept_home().is_some() { DESPAWN_DISTANCE } else { m.kind.despawns_at() } || (!forced.is_empty() && m.kept_home().is_some() && forced.contains(&(cell(m.pos.0) >> 4, cell(m.pos.2) >> 4)));
            if !near {
                if let (true, Some(bed)) = (m.asleep, m.bed) {
                    crate::farming::free_bed(shared, bed);
                }
                if let (Some(home), true) = (m.kept_home(), m.dead == 0) {
                    away.entry(home).or_default().push(Kept::of(m));
                }
                gone.push(m.id);
                continue;
            }
            if !shared.world.is_resident(cell(m.pos.0) >> 4, cell(m.pos.2) >> 4) {
                m.hurt = m.hurt.saturating_sub(u32::from(still));
                continue;
            }
            // A bee that stung, or a vex, dies in a while.
            if matches!(m.kind, Kind::Bee | Kind::Vex) && m.charge > 0 && m.dead == 0 {
                m.charge -= 1;
                if m.charge == 0 {
                    m.dead = 1;
                    shared.players.broadcast_near(frame(&EntityEvent { entity_id: m.id, event: 3 }), cell(m.pos.0), cell(m.pos.2));
                    continue;
                }
            }
            m.weak = m.weak.saturating_sub(1);
            if !m.view.under.is_empty() && m.dead == 0 {
                for e in std::mem::take(&mut m.view.under) {
                    // Poison and wither bite every so often, poison never to the death.
                    let beat = |every: i32| e.ticks % (every >> e.amplifier.min(5)).max(1) == 0;
                    match e.id {
                        crate::effects::id::POISON if beat(25) && m.health > 1.0 => blows.push((m.id, 1.0, m.pos, ("magic", None))),
                        crate::effects::id::WITHER if beat(40) => blows.push((m.id, 1.0, m.pos, ("wither", None))),
                        crate::effects::id::REGENERATION if beat(50) => m.health = (m.health + 1.0).min(m.most_health()),
                        _ => {}
                    }
                    if e.ticks == 1 {
                        if matches!(e.id, crate::effects::id::INVISIBILITY | crate::effects::id::GLOWING) {
                            shared.players.broadcast_near(frame(&SetEntityData { entity_id: m.id, entries: vec![DataEntry::Byte(0, flags(m))] }), cell(m.pos.0), cell(m.pos.2));
                        }
                    } else {
                        m.view.under.push(crate::effects::Effect { ticks: if e.ticks < 0 { -1 } else { e.ticks - 1 }, ..e });
                    }
                }
            }
            let swirls = crate::effects::Swirls::of(&m.view.under);
            if swirls != m.view.swirls {
                m.view.swirls = swirls;
                shared.players.broadcast_near(frame(&SetEntityData { entity_id: m.id, entries: swirls.entries().into() }), cell(m.pos.0), cell(m.pos.2));
            }
            // A bell's glow wears off.
            if m.glow > 0 {
                m.glow -= 1;
                if m.glow == 0 {
                    shared.players.broadcast_near(frame(&SetEntityData { entity_id: m.id, entries: vec![DataEntry::Byte(0, flags(m))] }), cell(m.pos.0), cell(m.pos.2));
                }
            }
            // Fire, lava, and the harm of a long fall.
            if m.dead == 0 {
                let (x, y, z) = (cell(m.pos.0), cell(m.pos.1 + 0.2), cell(m.pos.2));
                let fireproof = m.kind.attr().fireproof || m.view.under.iter().any(|e| e.id == crate::effects::id::FIRE_RESISTANCE);
                let within = block_here(shared, x, y, z);
                if !fireproof {
                    if within == "lava_cauldron" || lava_at(shared, x, y, z) {
                        set_alight(shared, m, 300);
                        if ticks % 10 == 0 {
                            blows.push((m.id, 4.0, m.pos, ("lava", None)));
                        }
                    } else if matches!(block_here(shared, x, y, z), "fire" | "soul_fire") {
                        set_alight(shared, m, 160);
                        if ticks % 10 == 0 {
                            blows.push((m.id, 1.0, m.pos, ("in_fire", None)));
                        }
                    } else if block_here(shared, x, y - 1, z) == "magma_block" && ticks % 10 == 0 && m.on_ground {
                        blows.push((m.id, 1.0, m.pos, ("hot_floor", None)));
                    }
                }
                if (ticks + i64::from(m.id)) % 5 == 0 {
                    pricked(shared, m, (x, y, z), fireproof, &mut blows);
                }
                if m.burning > 0 {
                    let cauldron = matches!(within, "water_cauldron" | "powder_snow_cauldron");
                    if cauldron {
                        let now = shared.world.block_at_resident(x, y, z).unwrap_or(0);
                        shared.mobs.would(shared, m, (x, y, z), now, move |shared| crate::farming::douse(shared, (x, y, z)));
                    }
                    let doused = fireproof || cauldron || water_at(shared, x, y, z) || (shared.like() == 0 && shared.weather() > 0 && ticks % 20 == 0 && open_sky(shared, x, y, z));
                    m.burning = if doused { 0 } else { m.burning - 1 };
                    if m.burning == 0 {
                        shared.players.broadcast_near(frame(&SetEntityData { entity_id: m.id, entries: vec![DataEntry::Byte(0, flags(m))] }), x, z);
                    } else if m.burning % 20 == 0 {
                        blows.push((m.id, 1.0, m.pos, ("on_fire", None)));
                    }
                }
                voice::tread(shared, m);
                breath::tick(shared, m, ticks, &mut blows);
                // What falls out of the world does not last there.
                if m.pos.1 < shared.void_y() && ticks % 10 == 0 {
                    blows.push((m.id, 4.0, m.pos, ("out_of_world", None)));
                }
                if m.harm > 0.0 {
                    blows.push((m.id, std::mem::take(&mut m.harm), m.pos, (m.view.landed_on.take().unwrap_or("fall"), None)));
                }
            }
            if still {
                m.hurt = m.hurt.saturating_sub(1);
                // A villager told to think of nothing (`NoAI`) still lets its customer go
                // after the same window (`LookAndFollowTradingPlayerSink`), so the next
                // player can trade with it.
                if m.kind == Kind::Villager {
                    m.view.customer = match m.view.customer.take() {
                        Some((who, left)) if left > 0 => Some((who, left - 1)),
                        _ => None,
                    };
                }
                continue;
            }
            // Whoever rides a nautilus needs no air.
            if ticks % 20 == 0
                && matches!(m.kind, Kind::Nautilus | Kind::ZombieNautilus)
                && let Some((rider, _)) = m.rider
            {
                shared.players.give_effect(rider, crate::effects::Effect { id: crate::effects::id::BREATH_OF_THE_NAUTILUS, amplifier: 0, ticks: 60, how: crate::effects::Effect::AMBIENT });
            }
            if m.kind == Kind::Allay {
                let at = m.pos;
                for note in notes.iter().filter(|n| (f64::from(n.0) + 0.5 - at.0).powi(2) + (f64::from(n.1) + 0.5 - at.1).powi(2) + (f64::from(n.2) + 0.5 - at.2).powi(2) <= 256.0) {
                    allay::hears(m, *note);
                }
            }
            if m.kind == Kind::SulfurCube && m.dead == 0 {
                chill.extend(cube::moved(m).map(|block| (m.id, block)));
            }
            if m.kind == Kind::SulfurCube && m.dead == 0 && cube::tick(shared, m) {
                cubes.push((m.pos, m.id, cube::blast(m).unwrap_or((3.0, false))));
                self.remember_burst(m);
                gone.push(m.id);
                continue;
            }
            if m.kind == Kind::Witch && m.dead == 0 {
                witch_drinks(shared, m, ticks, rng);
            }
            if m.dead == 0
                && let Some(into) = freeze::tick(shared, m, &mut blows, ticks)
            {
                changed.push((into, Kept::of(m)));
                gone.push(m.id);
                continue;
            }
            // Lives with an end or a change coming.
            if m.dead == 0 {
                match m.kind {
                    // Piglins and hoglins cannot bear the world outside the nether (or where a pack says so): in a
                    // quarter of a minute there they turn into their zombified kinds.
                    Kind::Hoglin | Kind::Piglin | Kind::PiglinBrute if crate::environment::flag_at(shared, "gameplay/piglins_zombify", (cell(m.pos.0), cell(m.pos.1), cell(m.pos.2))) => {
                        m.timer += 1;
                        if m.timer > 300 {
                            let hoglin = m.kind == Kind::Hoglin;
                            if let Some(sound) = crate::sounds::id("entity.piglin.converted_to_zombified") {
                            shared.players.broadcast_near(frame(&EntitySound { sound, source: sound_source::NEUTRAL, entity_id: m.id, volume: 1.0, pitch: 1.0 }), cell(m.pos.0), cell(m.pos.2));
                        }
                            crate::happen::later(crate::happen::Of::Transform, || about![m.id, if hoglin { "zoglin" } else { "zombified_piglin" }, "piglin_zombified"]);
                            changed.push((if hoglin { Kind::Zoglin } else { Kind::ZombifiedPiglin }, Kept::of(m)));
                            gone.push(m.id);
                            continue;
                        }
                    }
                    // A tadpole is a frog in a day.
                    Kind::Tadpole if !m.marks.has(AGE_LOCKED) => {
                        m.timer += 1;
                        if m.timer > 24_000 {
                            if let Some(sound) = crate::sounds::id("entity.tadpole.grow_up") {
                            shared.players.broadcast_near(frame(&EntitySound { sound, source: sound_source::NEUTRAL, entity_id: m.id, volume: 0.15, pitch: 1.0 }), cell(m.pos.0), cell(m.pos.2));
                        }
                            crate::happen::later(crate::happen::Of::Transform, || about![m.id, "frog", "metamorphosis"]);
                            changed.push((Kind::Frog, Kept::of(m)));
                            gone.push(m.id);
                            continue;
                        }
                    }
                    // An endermite lasts two minutes; a wandering trader and its llamas two days.
                    Kind::WanderingTrader | Kind::TraderLlama => {
                        if callers::leaves(m, &traders) {
                            gone.push(m.id);
                            continue;
                        }
                    }
                    Kind::Endermite if m.home.is_none() && !m.stays() => {
                        m.timer += 1;
                        if m.timer > 2400 {
                            shared.players.broadcast_near(frame(&EntityEvent { entity_id: m.id, event: 60 }), cell(m.pos.0), cell(m.pos.2));
                            gone.push(m.id);
                            continue;
                        }
                    }
                    // A zombie villager being cured: once its time is up, a villager again, with its old job.
                    Kind::ZombieVillager if m.curing > 0 => {
                        m.curing -= 1;
                        if m.curing == 0 {
                            if let Some(sound) = crate::sounds::id("entity.zombie_villager.converted") {
                                shared.players.broadcast_near(frame(&EntitySound { sound, source: sound_source::NEUTRAL, entity_id: m.id, volume: 1.0, pitch: 1.0 }), cell(m.pos.0), cell(m.pos.2));
                            }
                            if let Some(curer) = m.curer {
                                repute::cured_by(&mut m.view.dealings, curer);
                            }
                            // (What it picked up falls; what it came with goes with it.)
                            for piece in m.gear.iter().filter(|p| p.chance() > 1.0) {
                                shared.drops.spawn(&shared.players, shared.next_entity_id(), m.pos, piece.stack().to_raw());
                            }
                            cured.push(CuredVillager { was: Kept::of(m), trader: m.trader.take(), curer: m.curer, dealings: m.view.dealings.take() });
                            gone.push(m.id);
                            continue;
                        }
                    }
                    // Half a minute under water makes a drowned of a zombie, and a zombie of a husk.
                    Kind::Zombie | Kind::Husk if m.baby != ALWAYS_A_BABY || m.mount.is_none() => {
                        if water_at(shared, cell(m.pos.0), cell(m.pos.1 + 1.6), cell(m.pos.2)) {
                            m.timer += 1;
                            if m.timer > 600 {
                                if let Some(sound) = crate::sounds::id(if m.kind == Kind::Husk { "entity.husk.converted_to_zombie" } else { "entity.zombie.converted_to_drowned" }) {
                                    shared.players.broadcast_near(frame(&EntitySound { sound, source: sound_source::HOSTILE, entity_id: m.id, volume: 2.0, pitch: 1.0 }), cell(m.pos.0), cell(m.pos.2));
                                }
                                changed.push((if m.kind == Kind::Husk { Kind::Zombie } else { Kind::Drowned }, Kept::of(m)));
                                gone.push(m.id);
                                continue;
                            }
                        } else {
                            m.timer = 0;
                        }
                    }
                    Kind::Enderman => {
                        let (x, y, z) = (cell(m.pos.0), cell(m.pos.1 + 0.5), cell(m.pos.2));
                        let mine = (ticks + i64::from(m.id)).rem_euclid(20);
                        m.view.aggro_ago = m.view.aggro_ago.saturating_add(1);
                        m.view.stared = false;
                        // Looked in the face (from within its range, with nothing between), it is after whoever
                        // did it; stared at again from within four blocks while after them, it is off.
                        if (m.angry == 0 && mine % 5 == 0) || m.angry > 0 {
                            let head = (m.pos.0, m.pos.1 + m.kind.attr().eye, m.pos.2);
                            let starer = gazes.iter().find(|(id, (eye, (yaw, pitch)))| {
                                let to = (head.0 - eye.0, head.1 - eye.1, head.2 - eye.2);
                                let far = (to.0 * to.0 + to.1 * to.1 + to.2 * to.2).sqrt();
                                if !(0.5..=64.0).contains(&far) || masked.contains(id) {
                                    return false;
                                }
                                let (yaw, pitch) = (f64::from(*yaw).to_radians(), f64::from(*pitch).to_radians());
                                let look = (-yaw.sin() * pitch.cos(), -pitch.sin(), yaw.cos() * pitch.cos());
                                (look.0 * to.0 + look.1 * to.1 + look.2 * to.2) / far > 1.0 - 0.025 / far && in_sight(shared, *eye, head)
                            });
                            match starer {
                                Some((id, (eye, _))) if m.angry > 0 && m.prey == Some(*id) => {
                                    m.view.stared = true;
                                    m.view.teleport_time = 0;
                                    if (eye.0 - m.pos.0).powi(2) + (eye.1 - 1.62 - m.pos.1).powi(2) + (eye.2 - m.pos.2).powi(2) < 16.0 {
                                        blink(shared, m, None, rng);
                                    }
                                }
                                Some((id, _)) if m.angry == 0 => {
                                    m.angry = ANGRY_TICKS;
                                    m.prey = Some(*id);
                                    m.unseen = 0;
                                    m.view.aggro_ago = 0;
                                    if let Some(sound) = crate::sounds::id("entity.enderman.stare") {
                                        shared.players.broadcast_near(frame(&EntitySound { sound, source: sound_source::HOSTILE, entity_id: m.id, volume: 2.5, pitch: 1.0 }), x, z);
                                    }
                                }
                                _ => {}
                            }
                        }
                        // Water and rain hurt it, and it is off somewhere dry; by day it will not stay in the sun.
                        let wet = water_at(shared, x, y, z) || (shared.like() == 0 && shared.weather() > 0 && mine == 0 && open_sky(shared, x, y, z));
                        // (By day, half a minute after its target last changed, the brighter the more likely.)
                        let sunlit = bright_sky && m.view.aggro_ago >= 600 && open_sky(shared, x, y, z) && {
                            let bright = brightness(shared, x, y, z);
                            bright > 0.5 && rng.unit() * 30.0 < (bright - 0.4) * 2.0
                        };
                        if sunlit {
                            m.angry = 0;
                            m.prey = None;
                            m.view.aggro_ago = 0;
                        }
                        if wet || sunlit {
                            if wet && ticks % 10 == 0 {
                                blows.push((m.id, 1.0, m.pos, ("drown", None)));
                            }
                            blink(shared, m, None, rng);
                        }
                    }
                    // A hen lays an egg every five to ten minutes, of the kind its variant lays.
                    Kind::Chicken if m.baby == 0 && m.mount.is_none() => {
                        if m.timer == 0 {
                            m.timer = 6000 + (rng.next() % 6000) as u32;
                        }
                        m.timer -= 1;
                        if m.timer == 0 {
                            if let Some(egg) = crate::drops::item_named("egg") {
                                let variant = crate::config_data::registry_entry_name("chicken_variant", m.look).unwrap_or_else(|| "temperate".to_owned());
                                let at = (m.pos.0, m.pos.1 + 0.3, m.pos.2);
                                // The game asks after the hen's variant as `chicken/variant`, which the
                                // loot engine reads from the saved creature's `variant` tag.
                                let me = crate::script::select::Being::bare(crate::script::select::Who::Creature, m.id, m.uuid, "chicken", at, shared.dim);
                                let case = crate::script::loot::Case {
                                    me: Some(me),
                                    was: Some(crate::nbt::compound([
                                        ("id", crate::nbt::Tag::String("minecraft:chicken".to_owned())),
                                        ("variant", crate::nbt::Tag::String(format!("minecraft:{variant}"))),
                                        (
                                            "components",
                                            crate::nbt::compound([("minecraft:chicken/variant", crate::nbt::Tag::String(format!("minecraft:{variant}")))]),
                                        ),
                                    ])),
                                    ..crate::script::loot::Case::at(shared, (m.pos.0, m.pos.1, m.pos.2))
                                };
                                let laid = crate::script::loot::named("gameplay/chicken_lay", &case).unwrap_or_else(|| vec![crate::drops::stack_of(egg, 1)]);
                                for stack in laid {
                                    shared.drops.spawn(&shared.players, shared.next_entity_id(), at, stack);
                                }
                            }
                            if let Some(sound) = crate::sounds::id("entity.chicken.egg") {
                                shared.players.broadcast_near(frame(&EntitySound { sound, source: sound_source::NEUTRAL, entity_id: m.id, volume: 1.0, pitch: 1.0 }), cell(m.pos.0), cell(m.pos.2));
                            }
                        }
                    }
                    // A snow golem leaves snow where it walks, throws snowballs at monsters
                    // and melts where it is hot.
                    Kind::SnowGolem => {
                        let (x, y, z) = (cell(m.pos.0), cell(m.pos.1 + 0.1), cell(m.pos.2));
                        if ticks % 20 == i64::from(m.id.rem_euclid(20)) {
                            if crate::environment::flag_at(shared, "gameplay/snow_golem_melts", (x, y, z)) {
                                m.health -= 1.0;
                                if m.health <= 0.0 {
                                    m.dead = 1;
                                    shared.players.broadcast_near(frame(&EntityEvent { entity_id: m.id, event: 3 }), cell(m.pos.0), cell(m.pos.2));
                                    continue;
                                }
                            } else if m.on_ground && shared.rules.on(crate::gamerules::rule::MOB_GRIEFING) && shared.world.block_at_resident(x, y, z).is_some_and(|s| shared.world.blocks().is_air(s)) && block_here(shared, x, y - 1, z) != "snow" && firm(shared, x, y - 1, z) {
                                if let Ok(snow) = shared.world.blocks().parse_state("snow") {
                                    let _ = shared.edit_block((x, y, z), snow);
                                }
                            }
                            let d2 = |p: (f64, f64, f64)| (p.0 - m.pos.0).powi(2) + (p.1 - m.pos.1).powi(2) + (p.2 - m.pos.2).powi(2);
                            if let Some(foe) = bodies.iter().filter(|b| b.2.hostile() && d2(b.1) < 100.0).min_by(|a, b| d2(a.1).total_cmp(&d2(b.1))) {
                                let weapon = crate::drops::item_named("snowball").map_or(crate::menu::Stack::EMPTY, |i| crate::menu::Stack::new(i, 1));
                                shared.mobs.shots().push(gear::Shot { by: m.id, from: (m.pos.0, m.pos.1 + m.kind.attr().eye - 0.1, m.pos.2), at: (foe.1 .0, foe.1 .1 + foe.2.attr().eye - 1.1, foe.1 .2), weapon, effect: None });
                                m.yaw = (-(foe.1 .0 - m.pos.0)).atan2(foe.1 .2 - m.pos.2).to_degrees() as f32;
                                m.dirty = true;
                                if let Some(sound) = crate::sounds::id("entity.snow_golem.shoot") {
                            shared.players.broadcast_near(frame(&EntitySound { sound, source: sound_source::NEUTRAL, entity_id: m.id, volume: 1.0, pitch: 1.0 }), cell(m.pos.0), cell(m.pos.2));
                        }
                            }
                        }
                    }
                    _ => {}
                }
            }
            // The warden darkens the sight of those near it now and then; the rest is its own.
            if m.kind == Kind::Warden && m.dead == 0 {
                if ticks % 120 == 0 {
                    if let Some(darkness) = crate::effects::effect_id("darkness") {
                        for (uuid, _) in targets.iter().filter(|(_, p)| (p.0 - m.pos.0).powi(2) + (p.1 - m.pos.1).powi(2) + (p.2 - m.pos.2).powi(2) < 400.0) {
                            shared.players.give_effect(*uuid, crate::effects::Effect { id: darkness, amplifier: 0, ticks: 260, how: crate::effects::Effect::UNSEEN | crate::effects::Effect::NO_ICON });
                        }
                    }
                }
                let about = warden::About { players: &targets, bodies: &bodies, spared: &spared, heard: &noises };
                if warden::tick(shared, m, &about, &mut warden::Booms { blows: &mut blows, thrown: &mut thrown }, ticks, rng) {
                    gone.push(m.id);
                    continue;
                }
            }
            // The wither gathers its strength, then bursts out; after that it heals slowly.
            if m.kind == Kind::Wither {
                if m.charge > 0 {
                    m.charge -= 1;
                    m.health = (m.health + WITHER_HEALTH * 2.0 / 3.0 / f32::from(WITHER_CHARGE)).min(WITHER_HEALTH);
                    if m.charge % 20 == 0 {
                        shared.players.broadcast_near(frame(&SetEntityData { entity_id: m.id, entries: vec![DataEntry::Int(WITHER_INVULNERABLE, i32::from(m.charge))] }), cell(m.pos.0), cell(m.pos.2));
                        shared.players.broadcast(frame(&titan_protocol::packets::play::BossEvent { id: m.uuid, change: titan_protocol::packets::play::BossChange::Progress(m.health / WITHER_HEALTH) }));
                    }
                    if m.charge == 0 {
                        wither_born.push((m.pos, m.id));
                    }
                    continue;
                }
                if ticks % 20 == 0 && m.health < WITHER_HEALTH {
                    m.health = (m.health + 1.0).min(WITHER_HEALTH);
                }
                wither_heads(shared, m, &bodies, ticks, rng);
            }
            // An enderman now and then picks up a block near it (the game's `enderman_holdable`
            // blocks: grass, dirt, sand, flowers and the like), and later puts it down somewhere.
            if m.kind == Kind::Enderman && m.dead == 0 && shared.rules.on(crate::gamerules::rule::MOB_GRIEFING) {
                let blocks = shared.world.blocks();
                match m.carried {
                    None if rng.next() % 20 == 0 => {
                        let spot = (cell(m.pos.0) + (rng.next() % 5) as i32 - 2, cell(m.pos.1) + (rng.next() % 4) as i32 - 1, cell(m.pos.2) + (rng.next() % 5) as i32 - 2);
                        if let Some(state) = shared.world.block_at_resident(spot.0, spot.1, spot.2).filter(|s| enderman_holdable(blocks.name_of(*s))) {
                            let taken = blocks.state_of(blocks.name_of(state)).unwrap_or(state);
                            let id = m.id;
                            self.would(shared, m, spot, 0, move |shared| {
                                if shared.edit_block(spot, 0).is_ok() {
                                    shared.mobs.carries(shared, id, Some(taken));
                                }
                            });
                        }
                    }
                    Some(state) if rng.next() % 2000 == 0 => {
                        let spot = (cell(m.pos.0) + (rng.next() % 3) as i32 - 1, cell(m.pos.1) + (rng.next() % 3) as i32, cell(m.pos.2) + (rng.next() % 3) as i32 - 1);
                        let empty = shared.world.block_at_resident(spot.0, spot.1, spot.2).is_some_and(|s| blocks.is_air(s));
                        if empty && firm(shared, spot.0, spot.1 - 1, spot.2) {
                            let id = m.id;
                            self.would(shared, m, spot, state, move |shared| {
                                if shared.edit_block(spot, state).is_ok() {
                                    shared.mobs.carries(shared, id, None);
                                }
                            });
                        }
                    }
                    _ => {}
                }
            }
            if camel::is(m.kind) && m.dead == 0 {
                camel::tick(shared, m, laden.contains(&m.id), rng);
            }
            // Ridden: its rider's game moves it (but not a camel without a saddle). A horse not
            // yet tamed throws them off.
            if m.rider.is_some() && (m.saddled || !camel::is(m.kind)) {
                if m.kind.tamed_by_riding() && !m.tamed {
                    if m.cooldown > 0 {
                        m.cooldown -= 1;
                    } else {
                        m.rider = None;
                        shared.players.broadcast(frame(&titan_protocol::packets::play::SetPassengers { vehicle: m.id, passengers: Vec::new() }));
                        shared.players.broadcast_near(frame(&EntityEvent { entity_id: m.id, event: 6 }), cell(m.pos.0), cell(m.pos.2));
                        if let Some(sound) = crate::sounds::id("entity.horse.angry") {
                            shared.players.broadcast_near(frame(&EntitySound { sound, source: sound_source::NEUTRAL, entity_id: m.id, volume: 1.0, pitch: 1.0 }), cell(m.pos.0), cell(m.pos.2));
                        }
                        habits::rears(shared, m);
                    }
                }
                continue;
            }
            m.love = m.love.saturating_sub(1);
            m.rest = m.rest.saturating_sub(1);
            // Horses mend a little now and then.
            if touch::horse(m.kind) && m.health < m.most_health() && m.dead == 0 && rng.next() % 900 == 0 {
                m.health = (m.health + 1.0).min(m.most_health());
                shared.players.broadcast_near(frame(&SetEntityData { entity_id: m.id, entries: vec![DataEntry::Float(9, m.health)] }), cell(m.pos.0), cell(m.pos.2));
            }
            if m.baby > 0 && m.baby != ALWAYS_A_BABY && !m.marks.has(AGE_LOCKED) {
                m.baby -= 1;
                if m.baby == 0 {
                    shared.players.broadcast(frame(&SetEntityData { entity_id: m.id, entries: vec![DataEntry::Bool(BABY, false)] }));
                    if m.kind == Kind::SulfurCube {
                        set_size(shared, m, 2);
                    }
                    // A turtle that grows up leaves a scute behind, from the game's own table.
                    if m.kind == Kind::Turtle {
                        let at = (m.pos.0, m.pos.1 + 0.5, m.pos.2);
                        if let Some(stacks) = crate::script::loot::named("gameplay/turtle_grow", &crate::script::loot::Case::at(shared, at)) {
                            for stack in stacks {
                                shared.drops.spawn(&shared.players, shared.next_entity_id(), at, stack);
                            }
                        }
                    }
                }
            }
            if m.angry > 0 {
                m.angry -= 1;
            }
            // An iron golem fights the monsters near it (not creepers); a tamed wolf
            // whatever its owner last fought; tamed wolves and cats follow their
            // owner (and are brought along if left far behind) unless told to sit.
            if m.kind == Kind::IronGolem || (m.tamed && matches!(m.kind, Kind::Wolf | Kind::Cat)) {
                if m.cooldown > 0 {
                    m.cooldown -= 1;
                }
                // A golem goes for a player its village hates, or who hurt it, before anything else.
                if m.kind == Kind::IronGolem {
                    repute::defend(m, &hated, &targets);
                }
                let prey = if m.kind == Kind::IronGolem && m.angry > 0 { prey_of(shared, m, &targets, (&sneaking, &veils), ticks, rng) } else { None };
                if let Some((who, p, d2)) = prey {
                    (m.hunting, m.panic, m.target, m.high) = (true, 0, Some((p.0, p.2)), p.1);
                    if m.cooldown == 0 && within_melee(m, &p) && in_sight(shared, (m.pos.0, m.pos.1 + m.kind.attr().eye, m.pos.2), (p.0, p.1 + 1.62, p.2)) {
                        m.cooldown = 20;
                        let far = d2.sqrt().max(0.01);
                        let damage = shared.rules.monster_damage(7.5 + (rng.next() % 15) as f32);
                        shared.players.strike(who, crate::players::Blow { amount: damage, cause: "mob_attack", by: m.id, push: Some(((p.0 - m.pos.0) / far, (p.2 - m.pos.2) / far)), lift: 0.4, ..Default::default() });
                        foes.insert(who, m.id);
                        m.yaw = (-(p.0 - m.pos.0)).atan2(p.2 - m.pos.2).to_degrees() as f32;
                        shared.players.broadcast_near(frame(&EntityEvent { entity_id: m.id, event: 4 }), cell(m.pos.0), cell(m.pos.2));
                    }
                }
                let d2 = |p: (f64, f64, f64)| (p.0 - m.pos.0).powi(2) + (p.1 - m.pos.1).powi(2) + (p.2 - m.pos.2).powi(2);
                let foe = match m.kind {
                    Kind::IronGolem if prey.is_some() => None,
                    // A golem keeps after the monster it has; it looks for one at a chance in six a tick
                    // (the game's NearestAttackableTargetGoal for its enemies, creepers apart).
                    Kind::IronGolem => {
                        let kept = m.view.foe.and_then(|id| bodies.iter().find(|b| b.0 == id)).filter(|b| d2(b.1) < 256.0).copied();
                        let found = kept.or_else(|| (rng.next() % 6 == 0).then(|| bodies.iter().filter(|b| b.2.hostile() && b.2 != Kind::Creeper && d2(b.1) < 256.0).min_by(|a, b| d2(a.1).total_cmp(&d2(b.1))).copied()).flatten());
                        m.view.foe = found.map(|b| b.0);
                        found
                    }
                    // (Or whatever hurt it.)
                    Kind::Wolf if !m.sitting => m.owner.and_then(|o| foes.get(&o)).copied().filter(|id| fair(*id, m.owner)).into_iter().chain(m.view.foe).find_map(|id| bodies.iter().find(|b| b.0 == id && b.0 != m.id).filter(|b| d2(b.1) < 256.0).copied())
                        // (Tame or not, wolves go for skeletons.)
                        .or_else(|| {
                            let bony = bodies.iter().filter(|b| foes::archer(b.2) && d2(b.1) < 256.0).min_by(|a, b| d2(a.1).total_cmp(&d2(b.1))).copied();
                            bony.filter(|_| rng.next() % 10 == 0).inspect(|b| m.view.foe = Some(b.0))
                        }),
                    _ => None,
                };
                if let Some((foe_id, at, foe_kind)) = foe {
                    m.hunting = true;
                    m.panic = 0;
                    m.target = Some((at.0, at.2));
                    m.high = at.1;
                    // Within reach as the game reckons it: its box widened by 0.83 across, against the foe's.
                    let a = m.kind.attr();
                    let f = foe_kind.attr();
                    let reach = a.width / 2.0 + (2.04f64).sqrt() - 0.6 + f.width / 2.0;
                    let within = (at.0 - m.pos.0).abs() < reach && (at.2 - m.pos.2).abs() < reach && at.1 < m.pos.1 + a.height && m.pos.1 < at.1 + f.height;
                    if within && m.cooldown == 0 {
                        m.cooldown = 20;
                        // A golem's blow is 7.5 and 0 to 14 more, and throws its foe up; a wolf bites for 4.
                        let damage = if m.kind == Kind::IronGolem { 7.5 + (rng.next() % 15) as f32 } else { 4.0 };
                        blows.push((foe_id, damage, m.pos, ("mob_attack", Some(m.id))));
                        if m.kind == Kind::IronGolem {
                            thrown.push((foe_id, (0.0, 0.4, 0.0)));
                        }
                        m.yaw = (-(at.0 - m.pos.0)).atan2(at.2 - m.pos.2).to_degrees() as f32;
                        if m.kind == Kind::IronGolem {
                            shared.players.broadcast_near(frame(&EntityEvent { entity_id: m.id, event: 4 }), cell(m.pos.0), cell(m.pos.2));
                        }
                    }
                } else if prey.is_none() {
                    m.hunting = false;
                    let at = m.pos;
                    let d2 = |a: (f64, f64, f64), b: (f64, f64, f64)| (a.0 - b.0).powi(2) + (a.1 - b.1).powi(2) + (a.2 - b.2).powi(2);
                    m.view.speed_mod = None;
                    // A pet in love goes to its mate within eight blocks, unless its owner is more
                    // than ten off (the game's FollowOwnerGoal comes before its BreedGoal).
                    let owner_far = m.owner.and_then(|o| owners.get(&o)).is_some_and(|&at| d2(m.pos, at) > 100.0);
                    let mate = (breeding::ready(m) && !owner_far).then(|| in_love.iter().filter(|l| l.0 != m.id && breeding::kinds_pair(l.2, m.kind) && d2(at, l.1) < 64.0).min_by(|a, b| d2(at, a.1).total_cmp(&d2(at, b.1)))).flatten();
                    if let Some(mate) = mate {
                        m.target = Some((mate.1 .0, mate.1 .2));
                        m.view.courting = m.view.courting.saturating_add(1);
                    } else {
                        m.view.courting = 0;
                    }
                    if mate.is_some() || (m.kind == Kind::IronGolem && habits::poppy(shared, m, bright_sky, &bodies, &mut gifts, rng)) {
                    } else if m.tamed && m.sitting {
                        m.target = None;
                        m.path.clear();
                    } else if m.kind == Kind::Cat && habits::cat(shared, m, m.owner.and_then(|o| Some((*owners.get(&o)?, sleepers.contains(&o)))), &bodies, rng) {
                    } else if let Some(&at) = m.owner.and_then(|o| owners.get(&o)).filter(|_| m.tamed) {
                        if d2(m.pos, at) > 12.0 * 12.0 {
                            // Left far behind: it comes to its owner's side, once there is room there.
                            if let Some(to) = parrot::beside(shared, at, false, rng).filter(|_| m.view.lead.is_none()) {
                                m.pos = to;
                                m.path.clear();
                                m.target = None;
                                m.dirty = true;
                            }
                        } else if habits::heels(m, d2(m.pos, at)) {
                            m.target = Some((at.0, at.2));
                            m.view.goal = None;
                            m.view.speed_mod = Some(1.0);
                            m.repath = m.repath.min(10);
                            m.wait = 0;
                        }
                    }
                }
                if m.kind == Kind::Cat && m.sitting {
                    habits::cat(shared, m, None, &bodies, rng);
                }
                if m.kind == Kind::IronGolem && m.hunting {
                    habits::drops_poppy(shared, m);
                }
                if !m.sitting || m.view.lead.is_some() {
                    step(shared, m, rng);
                }
                if m.dirty {
                    m.dirty = false;
                    shared.players.broadcast_near(frame(&EntityPositionSync { entity_id: m.id, x: m.pos.0, y: m.pos.1, z: m.pos.2, yaw: m.yaw, pitch: 0.0, head_yaw: m.yaw, on_ground: m.on_ground }), cell(m.pos.0), cell(m.pos.2));
                    m.sent = m.pos;
                }
                continue;
            }
            if m.kind == Kind::Silverfish && ticks % 2 == 0 && m.dead == 0 && m.target.is_none() && m.prey.is_none() && m.path.is_empty()
                && let Some((spot, new)) = crate::nature::creeping::hides(shared, m.pos)
            {
                let (id, at) = (m.id, m.pos);
                self.would(shared, m, spot, new, move |shared| crate::nature::creeping::hid(shared, id, at, spot, new));
            }
            if copper::weathers(shared, m, rng) {
                gone.push(m.id);
                continue;
            }
            // With a customer it goes nowhere, but up to them (`LookAndFollowTradingPlayerSink`).
            let trading = match m.view.customer.take() {
                Some((who, left)) if left > 0 => {
                    m.view.customer = Some((who, left - 1));
                    let at = owners.get(&who).copied();
                    (m.view.gaze, m.view.gaze_player) = (2, true);
                    m.hunting = false;
                    m.wait = 5;
                    match at.filter(|at| m.kind == Kind::Villager && m.panic == 0 && (at.0 - m.pos.0).hypot(at.2 - m.pos.2) > 2.0) {
                        Some(at) => (m.target, m.view.speed_mod) = (Some((at.0, at.2)), Some(0.5)),
                        None => m.target = None,
                    }
                    m.panic == 0
                }
                _ => false,
            };
            // (A ravager minds itself under a raider, and a hoglin under anyone.)
            let orders = led.get(&m.id).filter(|_| m.rider.is_none() && !matches!(m.kind, Kind::Ravager | Kind::Hoglin));
            habits::beside(shared, m, (dark_sky, bright_sky), rng);
            let seen = ways::Seen { bodies: &bodies, targets: &targets, young: &young, tame: &tame, wronged: &wronged, bright: bright_sky, ticks };
            let busy = (m.dead == 0 && ways::mind(shared, m, &seen, &mut blows, &mut doses, rng)) || trading || (m.kind == Kind::Fox && m.dead == 0 && habits::fox(shared, m, &habits::Eyes { bodies: &bodies, targets: &targets, sneaking: &sneaking, bright: bright_sky }, rng)) || (m.dead == 0 && m.rider.is_none() && m.mount.is_none() && quirks::mind(shared, m, &bodies, &targets, &mut blows, ticks, rng)) || (m.kind == Kind::CopperGolem && m.dead == 0 && copper::mind(shared, m, ticks, rng)) || m.kind == Kind::Villager && m.dead == 0 && dread_of(m, &bodies, &targets, &sneaking).is_none() && villager_mind(shared, m, &mut Village { beds, claimed, golems: &golems, villagers: &villagers }, ticks, rng);
            if !busy && !orders.is_some_and(Option::is_some) && !m.kind.hostile() && m.angry == 0 && m.rider.is_none() && m.mount.is_none() && !m.sitting && m.admire == 0 {
                if m.kind == Kind::Fox {
                    gear::fox_mouth(shared, m, !m.hunting && m.panic == 0 && m.view.flee.is_none() && !m.sitting, rng);
                }
                animal_mind(shared, m, &Around { bodies: &bodies, targets: &targets, sneaking: &sneaking, holding: &holding, in_love: &in_love, grown: &grown, small: &small, young: &young }, &mut blows, ticks, rng);
            }
            // (An enderman goes for the endermites it sees, unprovoked.)
            if m.kind == Kind::Enderman && m.angry == 0 {
                foes::look(shared, m, &bodies, &young, rng);
            }
            if m.kind.hostile() || m.angry > 0 {
                if m.cooldown > 0 {
                    m.cooldown -= 1;
                }
                // Sunlight sets the undead alight, unless something on their head shades them.
                if m.kind.undead_burns() && ticks % 20 == i64::from(m.id.rem_euclid(20)) && crate::environment::flag_at(shared, "gameplay/monsters_burn", (cell(m.pos.0), cell(m.pos.1), cell(m.pos.2))) && shared.weather() == 0 && !water_at(shared, cell(m.pos.0), cell(m.pos.1 + 0.3), cell(m.pos.2)) && open_sky(shared, cell(m.pos.0), cell(m.pos.1), cell(m.pos.2)) && !gear::shaded(shared, m, rng) {
                    set_alight(shared, m, 160);
                }
                if m.marks.has(PICKS_UP) && (ticks + i64::from(m.id)) % 4 == 0 && shared.rules.on(crate::gamerules::rule::MOB_GRIEFING) {
                    gear::look_about(shared, m, rng);
                }
                // What it dreads comes first: a creeper runs from a cat, a skeleton from a wolf.
                // A piglin looks round for soul fire once a second (its brain's sensor), and keeps from it.
                if m.kind == Kind::Piglin && (ticks + i64::from(m.id)) % 20 == 0 {
                    m.view.repellent = repellent_near(shared, m.pos, piglins_shun);
                }
                let dread = dread_of(m, &bodies, &targets, &sneaking).or_else(|| m.view.repellent.filter(|_| matches!(m.kind, Kind::Piglin | Kind::Hoglin)).map(|from| Dread { from, walk: 1.0, sprint: 1.0 }));
                m.view.speed_mod = None;
                match dread {
                    Some(d) => flee(shared, m, d, rng),
                    None => keep_fleeing(m),
                }
                let was_hunting = m.hunting;
                // Piglins leave those who wear gold alone, until one hurts them.
                // A creature it is after: one that hurt it comes before any player, one it hunts after.
                let cowed = (dread.is_some() && m.kind != Kind::Evoker) || m.view.ways.pacified > 0 || orders.is_some();
                let mut quarry = if m.kind == Kind::Warden { warden::quarry(m, &bodies) } else { foes::kept(shared, m, &bodies, &young, ticks, rng) };
                // (By day the drowned go only for what is in the water.)
                let ashore = |m: &Mob, p: (f64, f64, f64)| m.kind != Kind::Drowned || !bright_sky || water_at(shared, cell(p.0), cell(p.1 + 0.1), cell(p.2));
                let bound = quarry.is_some() && (m.view.foe_hurt || m.kind.neutral());
                let prey = if cowed || bound { None } else if m.kind == Kind::Warden { warden::prey(m, &targets) } else { prey_of(shared, m, &targets, (&sneaking, &veils), ticks, rng) }.filter(|(id, ..)| !(m.kind == Kind::Piglin && m.baby > 0) && !(m.kind == Kind::Piglin && m.angry == 0 && golden.contains(id))).filter(|(_, p, _)| ashore(m, *p));
                if prey.is_some() {
                    m.view.drops_foe();
                    quarry = None;
                } else if quarry.is_none() && !cowed && m.kind != Kind::Warden && !(m.kind.neutral() && m.angry > 0) {
                    quarry = foes::look(shared, m, &bodies, &young, rng);
                }
                let quarry = quarry.filter(|q| !cowed && ashore(m, q.at));
                let prey = prey.or(quarry.map(|q| (q.uuid, q.at, (q.at.0 - m.pos.0).powi(2) + (q.at.2 - m.pos.2).powi(2))));
                m.hunting = prey.is_some();
                if prey.is_none() && m.kind == Kind::Warden {
                    warden::looks_into(m, ticks, rng);
                }
                if prey.is_none() && m.kind == Kind::Breeze {
                    breeze::rests(shared, m);
                }
                let lance = prey.and_then(|_| lance::held(m));
                if lance.is_none() && m.view.lance.is_some() {
                    lance::gives_up(shared, m);
                }
                if prey.is_none() && m.view.beam.is_some() {
                    guardian_beam_off(shared, m);
                }
                // Arms up (and an enderman's jaw open) while it is after someone.
                if was_hunting != m.hunting {
                    let entry = match m.kind {
                        Kind::Enderman => Some(DataEntry::Bool(ENDERMAN_CREEPY, m.hunting)),
                        Kind::Zombie | Kind::Husk | Kind::Drowned | Kind::ZombieVillager | Kind::Frostbite | Kind::ZombifiedPiglin | Kind::Vindicator | Kind::Piglin | Kind::PiglinBrute | Kind::Pillager | Kind::Skeleton | Kind::Stray | Kind::Bogged | Kind::Parched | Kind::WitherSkeleton => Some(DataEntry::Byte(MOB_FLAGS, if m.hunting { MOB_AGGRESSIVE } else { 0 })),
                        _ => None,
                    };
                    if let Some(entry) = entry {
                        shared.players.broadcast_near(frame(&SetEntityData { entity_id: m.id, entries: vec![entry] }), cell(m.pos.0), cell(m.pos.2));
                    }
                }
                if m.view.band.member.is_some() {
                    raiding::march(shared, m, rng);
                } else if m.view.band.patrol {
                    raiding::on_patrol(m);
                } else if m.kind == Kind::WanderingTrader && m.view.flee.is_none() && !trading {
                    callers::keep_about(m);
                }
                if prey.is_none() && m.panic == 0 && m.view.flee.is_none() && m.dead == 0 && m.mount.is_none() && m.rider.is_none() {
                    habits::idles(shared, m, bright_sky, &blue, &mut dyed, ticks, rng);
                }
                if let Some((_, p, d2)) = prey {
                    // A spider (or an angry wolf) a few blocks off springs at its prey.
                    // (The game's LeapAtTargetGoal: two to four blocks off, on the ground, a chance in
                    // three every other tick; 0.4 towards it and up, and a fifth of how it was moving.)
                    let d3 = d2 + (p.1 - m.pos.1).powi(2);
                    if matches!(m.kind, Kind::Spider | Kind::CaveSpider | Kind::Wolf) && m.on_ground && (4.0..=16.0).contains(&d3) && (ticks + i64::from(m.id)) % 2 == 0 && rng.next() % 3 == 0 {
                        let far = d2.sqrt().max(1e-4);
                        m.vel = ((p.0 - m.pos.0) / far * 0.4 + m.vel.0 * 0.2, 0.4, (p.2 - m.pos.2) / far * 0.4 + m.vel.2 * 0.2);
                        m.on_ground = false;
                    }
                    // An enderman far from its prey, and not stared at, is beside them every three seconds.
                    if m.kind == Kind::Enderman && d2 + (p.1 - m.pos.1).powi(2) > 256.0 && !m.view.stared {
                        m.view.teleport_time += 1;
                        if m.view.teleport_time >= 60 && blink(shared, m, Some(p), rng) {
                            m.view.teleport_time = 0;
                        }
                    }
                }
                if let Some((id, p, d2)) = prey {
                    // An evoker does not go after anyone: it casts from where it is.
                    if m.kind != Kind::Evoker {
                        m.target = Some((p.0, p.2));
                    }
                    // How high its prey is, for those that fly and swim.
                    m.high = p.1;
                    m.panic = 0;
                    let style = m.style();
                    if let Some(s) = &lance {
                        // (The quarry as it is, before the aim is moved up it.)
                        let mount = m.mount.and_then(|id| bodies.iter().find(|b| b.0 == id)).map(|b| b.2);
                        lance::charges(shared, m, s, p, mount, rng);
                        let whose = quarry.as_ref().map_or_else(|| shared.players.entity_id_of(id).unwrap_or(0), |q| q.id);
                        lance::meets_with(shared, m, s, (whose, p, lance::eyes_of(quarry.as_ref())), &bodies, &targets, &mut lanced);
                    }
                    // What follows aims at a player's height: at a creature, a third of the way up it.
                    let p = quarry.map_or(p, |q| (p.0, p.1 + q.kind.attr().height / 3.0 - 0.6, p.2));
                    // Guardians keep to their water; they only turn to look.
                    if matches!(m.kind, Kind::Guardian | Kind::ElderGuardian) {
                        m.target = None;
                        m.path.clear();
                    }
                    m.view.strafe = None;
                    match style {
                        // (Busy with its spear.)
                        _ if lance.is_some() => {}
                        // (An illusioner casting holds its fire.)
                        Style::Arrows(_) if m.kind == Kind::Illusioner && illusioner_casts(shared, m, id, ticks) => {}
                        Style::Arrows(sound_name) if bow_user(m.kind) => archer(shared, m, p, sound_name, rng),
                        Style::Arrows(sound_name) if m.kind == Kind::Pillager && m.holds("crossbow") => crossbowman(shared, m, p, sound_name, rng),
                        // A piglin holding a crossbow shoots as a pillager does, backing off from
                        // anyone within five blocks (the game's BackUpIfTooClose).
                        Style::Melee(_) if m.kind == Kind::Piglin && m.holds("crossbow") => {
                            crossbowman(shared, m, p, "item.crossbow.shoot", rng);
                            if d2 < 25.0 {
                                let far = d2.sqrt().max(0.01);
                                m.target = Some((m.pos.0 - (p.0 - m.pos.0) / far * 2.0, m.pos.2 - (p.2 - m.pos.2) / far * 2.0));
                                m.view.speed_mod = Some(0.75);
                                m.repath = 0;
                            }
                        }
                        // A drowned throws its trident from where it is (and has it still).
                        Style::Melee(_) if m.kind == Kind::Drowned && m.holds("trident") => {
                            let from = (m.pos.0, m.pos.1 + m.kind.attr().eye - 0.1, m.pos.2);
                            if in_sight(shared, from, (p.0, p.1 + 1.62, p.2)) {
                                if d2 < 100.0 {
                                    m.target = None;
                                    m.path.clear();
                                }
                                m.yaw = (-(p.0 - m.pos.0)).atan2(p.2 - m.pos.2).to_degrees() as f32;
                                if m.cooldown == 0 {
                                    m.cooldown = 40;
                                    shared.mobs.shots().push(gear::Shot { by: m.id, from, at: (p.0, p.1 + 0.6, p.2), weapon: m.held().map(Piece::stack).unwrap_or_default(), effect: None });
                                    if let Some(sound) = crate::sounds::id("entity.drowned.shoot") {
                                        shared.players.broadcast_near(frame(&EntitySound { sound, source: sound_source::HOSTILE, entity_id: m.id, volume: 1.0, pitch: 1.0 }), cell(m.pos.0), cell(m.pos.2));
                                    }
                                }
                            }
                        }
                        // A frostbite with an ice ball throws it (and has it still) as it comes on, but for
                        // its fists from within three blocks (its ranged goal lets go of it there).
                        Style::Melee(_) if m.kind == Kind::Frostbite && m.holds("ice_ball") && {
                            let d3 = d2 + (p.1 - m.pos.1).powi(2);
                            let near = if m.view.attack_time > 0 { 9.0 } else { 25.0 };
                            (near..=256.0).contains(&d3)
                        } => {
                            let far = (d2 + (p.1 - m.pos.1).powi(2)).sqrt() / 16.0;
                            let (least, most) = match shared.rules.difficulty() {
                                1 => (60.0, 60.0),
                                3 => (15.0, 30.0),
                                _ => (20.0, 40.0),
                            };
                            let from = (m.pos.0, m.pos.1 + m.kind.attr().eye - 0.1, m.pos.2);
                            m.yaw = (-(p.0 - m.pos.0)).atan2(p.2 - m.pos.2).to_degrees() as f32;
                            m.view.attack_time -= 1;
                            if m.view.attack_time == 0 && in_sight(shared, from, (p.0, p.1 + 1.62, p.2)) {
                                shared.mobs.shots().push(gear::Shot { by: m.id, from, at: (p.0, p.1 + 0.6, p.2), weapon: m.held().map(Piece::stack).unwrap_or_default(), effect: None });
                                if let Some(sound) = crate::sounds::id("entity.frostbite.throw") {
                                    shared.players.broadcast_near(frame(&EntitySound { sound, source: sound_source::HOSTILE, entity_id: m.id, volume: 1.0, pitch: 1.0 }), cell(m.pos.0), cell(m.pos.2));
                                }
                                shared.players.broadcast_near(frame(&titan_protocol::packets::play::SwingAnimation { entity_id: m.id, off_hand: false }), cell(m.pos.0), cell(m.pos.2));
                            }
                            if m.view.attack_time <= 0 {
                                m.view.attack_time = (least + (most - least) * far) as i32;
                            }
                        }
                        // An archer without its weapon only comes nearer.
                        Style::Arrows(_) => {}
                        Style::Spell(damage, ..) if matches!(m.kind, Kind::Guardian | Kind::ElderGuardian) => {
                            let struck = quarry.map(|q| q.id);
                            if guardian_beam(shared, m, id, struck, p, damage) {
                                blows.extend(struck.map(|q| (q, damage, m.pos, ("mob_attack", Some(m.id)))));
                            }
                        }
                        Style::Spell(..) if m.kind == Kind::Breeze => {
                            let facing = if quarry.is_some() { m.yaw + 180.0 } else { shared.players.yaw_of(id) };
                            breeze::fights(shared, m, p, facing, rng);
                        }
                        Style::Spell(..) if m.kind == Kind::Evoker => {
                            let vexes = bodies.iter().filter(|b| b.2 == Kind::Vex && (b.1.0 - m.pos.0).powi(2) + (b.1.1 - m.pos.1).powi(2) + (b.1.2 - m.pos.2).powi(2) < 256.0).count();
                            evoker_casts(shared, m, p, ticks, vexes, &mut summons, &mut new_fangs, rng);
                        }
                        Style::Spell(damage, every, reach, sound_name) => {
                            // A caster keeps a little way off and strikes from there.
                            if d2 < 36.0 {
                                m.target = None;
                                m.path.clear();
                            }
                            // A witch stands once within ten blocks of whoever it has seen (its RangedAttackGoal).
                            if m.kind == Kind::Witch && d2 < 100.0 && in_sight(shared, (m.pos.0, m.pos.1 + m.kind.attr().eye, m.pos.2), (p.0, p.1 + 1.62, p.2)) {
                                m.target = None;
                                m.path.clear();
                            }
                            let in_reach = d2 < reach * reach && (p.1 - m.pos.1).abs() < reach && !(m.kind == Kind::Witch && m.view.drinking > 0);
                            // A ghast opens its mouth half a second before it shoots.
                            if m.kind == Kind::Ghast && in_reach && m.cooldown == 10 {
                                m.burst = 1;
                                shared.players.broadcast_near(frame(&SetEntityData { entity_id: m.id, entries: vec![DataEntry::Bool(GHAST_CHARGING, true)] }), cell(m.pos.0), cell(m.pos.2));
                            }
                            // A shulker opens up while it has someone to shoot at.
                            if m.kind == Kind::Shulker && in_reach && m.burst == 0 {
                                m.burst = 1;
                                shared.players.broadcast_near(frame(&SetEntityData { entity_id: m.id, entries: vec![DataEntry::Byte(SHULKER_PEEK, 30)] }), cell(m.pos.0), cell(m.pos.2));
                            }
                            if in_reach && m.cooldown == 0 {
                                m.cooldown = every;
                                m.yaw = (-(p.0 - m.pos.0)).atan2(p.2 - m.pos.2).to_degrees() as f32;
                                let far = d2.sqrt().max(0.01);
                                let (ux, uz) = ((p.0 - m.pos.0) / far, (p.2 - m.pos.2) / far);
                                match m.kind {
                                    Kind::Ghast => {
                                        let from = (m.pos.0 + ux * 2.5, m.pos.1 + 2.0, m.pos.2 + uz * 2.5);
                                        shared.shots.fire(shared, crate::shots::Kind::Fireball, m.id, from, (p.0, p.1 + 1.0, p.2), None);
                                        m.burst = 0;
                                        shared.players.broadcast_near(frame(&SetEntityData { entity_id: m.id, entries: vec![DataEntry::Bool(GHAST_CHARGING, false)] }), cell(m.pos.0), cell(m.pos.2));
                                    }
                                    Kind::Blaze => {
                                        // Three in a volley, a little apart, then a rest.
                                        let spread = far.sqrt() * 0.25;
                                        let aim = (p.0 + rng.range(-spread, spread), p.1 + 1.0, p.2 + rng.range(-spread, spread));
                                        shared.shots.fire(shared, crate::shots::Kind::Small, m.id, (m.pos.0 + ux * 0.6, m.pos.1 + 1.0, m.pos.2 + uz * 0.6), aim, None);
                                        m.burst += 1;
                                        if m.burst < 3 {
                                            m.cooldown = 6;
                                        } else {
                                            m.burst = 0;
                                        }
                                    }
                                    Kind::Wither => {
                                        shared.shots.fire(shared, crate::shots::Kind::WitherSkull, m.id, (m.pos.0, m.pos.1 + 3.0, m.pos.2), (p.0, p.1 + 1.0, p.2), None);
                                    }
                                    Kind::Shulker => {
                                        m.cooldown = every + (rng.next() % 50) as u32;
                                        shared.shots.fire(shared, crate::shots::Kind::Bullet, m.id, (m.pos.0, m.pos.1 + 0.8, m.pos.2), (p.0, p.1 + 1.0, p.2), Some(id));
                                    }
                                    // Every third spell an evoker calls up three vexes instead.
                                    Kind::Evoker if m.burst >= 2 => {
                                        m.burst = 0;
                                        for i in 0..3 {
                                            let angle = f64::from(i) * 2.1;
                                            summons.push((Kind::Vex, (m.pos.0 + angle.cos(), m.pos.1 + 1.0, m.pos.2 + angle.sin())));
                                        }
                                        if let Some(sound) = crate::sounds::id("entity.evoker.prepare_summon") {
                                            shared.players.broadcast_near(frame(&EntitySound { sound, source: sound_source::HOSTILE, entity_id: m.id, volume: 1.0, pitch: 1.0 }), cell(m.pos.0), cell(m.pos.2));
                                        }
                                    }
                                    // A witch throws what suits, as the game's does: slowness at one eight or more
                                    // blocks off not slowed already, poison at one with eight or more health not
                                    // poisoned already, now and then weakness at one right beside it, else harming.
                                    // (It remembers what it threw and for how long.)
                                    Kind::Witch => {
                                        let health = shared.players.health_of(id).unwrap_or(20.0);
                                        let potion = if far >= 8.0 && ticks >= m.view.slowed_until {
                                            m.view.slowed_until = ticks + 1800;
                                            "slowness"
                                        } else if health >= 8.0 && ticks >= m.view.poisoned_until {
                                            m.view.poisoned_until = ticks + 900;
                                            "poison"
                                        } else if far <= 3.0 && ticks >= m.view.weakened_until && rng.unit() < 0.25 {
                                            m.view.weakened_until = ticks + 1800;
                                            "weakness"
                                        } else {
                                            "harming"
                                        };
                                        let weapon = crate::effects::potion_stack("splash_potion", potion, 1).map_or(crate::menu::Stack::EMPTY, |s| crate::menu::Stack::from_raw(&s));
                                        shared.mobs.shots().push(gear::Shot { by: m.id, from: (m.pos.0, m.pos.1 + m.kind.attr().eye - 0.1, m.pos.2), at: (p.0, p.1 + 0.52, p.2), weapon, effect: None });
                                    }
                                    _ => {
                                        if m.kind == Kind::Evoker {
                                            m.burst += 1;
                                        }
                                        shared.players.hit_player(id, shared.rules.monster_damage(damage), m.id, (ux * 0.3, uz * 0.3));
                                    }
                                }
                                if let Some(sound) = crate::sounds::id(sound_name) {
                                    shared.players.broadcast_near(frame(&EntitySound { sound, source: sound_source::HOSTILE, entity_id: m.id, volume: 1.0, pitch: 1.0 }), cell(m.pos.0), cell(m.pos.2));
                                }
                            }
                        }
                        Style::Explodes => {
                            if creeper_swell(shared, m, Some(p)) {
                                leaves_cloud(shared, m);
                                booms.push((m.pos, m.id, m.power));
                                self.remember_burst(m);
                                if m.look == CHARGED {
                                    charged.push(m.pos);
                                }
                                gone.push(m.id);
                                continue;
                            }
                        }
                        // Within fifteen blocks across and twenty up or down, the warden charges a
                        // sonic boom now and then (see `warden`).
                        Style::Melee(_) if m.kind == Kind::Warden && d2 < 15.0 * 15.0 && (p.1 - m.pos.1).abs() < 20.0 && m.view.sonic == 0 && m.view.sonic_wait == 0 && m.view.pose.is_none() => {
                            m.view.sonic = 60;
                            m.yaw = (-(p.0 - m.pos.0)).atan2(p.2 - m.pos.2).to_degrees() as f32;
                            shared.players.broadcast_near(frame(&EntityEvent { entity_id: m.id, event: 62 }), cell(m.pos.0), cell(m.pos.2));
                            if let Some(sound) = crate::sounds::id("entity.warden.sonic_charge") {
                                shared.players.broadcast_near(frame(&EntitySound { sound, source: sound_source::HOSTILE, entity_id: m.id, volume: 3.0, pitch: 1.0 }), cell(m.pos.0), cell(m.pos.2));
                            }
                        }
                        // A creature it is after is struck as a player is, within reach and in sight.
                        Style::Melee(damage) if quarry.is_some() => {
                            if let Some(q) = quarry.filter(|q| m.cooldown == 0 && foes::within(m, q.at, q.kind) && !(m.kind == Kind::Warden && (m.view.pose.is_some() || m.view.sonic > 0)) && !(m.kind == Kind::Ravager && (m.view.stunned > 0 || m.view.roar > 0)) && in_sight(shared, (m.pos.0, m.pos.1 + m.kind.attr().eye, m.pos.2), (q.at.0, q.at.1 + q.kind.attr().eye, q.at.2))) {
                                m.cooldown = HIT_EVERY;
                                let mut harm = blow_of(m, damage);
                                if matches!(m.kind, Kind::Hoglin | Kind::Zoglin) {
                                    let (hard, toss) = ways::tosses(m, q.at, rng);
                                    (harm, m.cooldown) = (hard, ways::rests(m));
                                    thrown.push((q.id, toss));
                                    shared.players.broadcast_near(frame(&EntityEvent { entity_id: m.id, event: 4 }), cell(m.pos.0), cell(m.pos.2));
                                }
                                // (The difficulty is for players alone.)
                                blows.push((q.id, harm, m.pos, ("mob_attack", Some(m.id))));
                                doses.extend(bite_of(shared, m).map(|(id, ticks)| (q.id, crate::effects::Effect { id, amplifier: 0, ticks, how: 0 })));
                                if m.kind == Kind::Ravager {
                                    ravager_bites(shared, m);
                                }
                                if m.kind == Kind::Warden {
                                    warden::hits(shared, m);
                                }
                                if matches!(m.kind, Kind::Zombie | Kind::Husk | Kind::Drowned | Kind::ZombieVillager | Kind::Frostbite | Kind::ZombifiedPiglin) {
                                    bitten.push(q.id);
                                    // A burning one with empty hands may set it alight.
                                    if m.burning > 0 && m.held().is_none() {
                                        let hard = crate::dwell::hard_at(shared, m.pos.0, m.pos.2);
                                        if rng.unit() < 0.3 * hard {
                                            lit.push((q.id, 40 * hard as u16));
                                        }
                                    }
                                }
                                if m.kind == Kind::Bee {
                                    foes::forget(m);
                                    stung(shared, m, rng);
                                }
                            }
                        }
                        // A phantom bites only as its swoop touches them (its box, widened a fifth of a
                        // block, meeting theirs), and then circles again.
                        Style::Melee(damage) if m.kind == Kind::Phantom => {
                            let grow = 1.0 + 0.15 * f64::from(m.size);
                            let (half, tall) = (m.kind.attr().width * grow / 2.0 + 0.2, m.kind.attr().height * grow + 0.2);
                            let touching = (p.0 - m.pos.0).abs() < half + 0.3 && (p.2 - m.pos.2).abs() < half + 0.3 && p.1 < m.pos.1 + tall && m.pos.1 - 0.2 < p.1 + 1.8;
                            if m.view.swooping && touching {
                                m.view.swooping = false;
                                if in_sight(shared, (m.pos.0, m.pos.1 + m.kind.attr().eye, m.pos.2), (p.0, p.1 + 1.62, p.2)) {
                                    let far = d2.sqrt().max(0.01);
                                    shared.players.hit_player(id, shared.rules.monster_damage(damage + f32::from(m.size)), m.id, ((p.0 - m.pos.0) / far, (p.2 - m.pos.2) / far));
                                    foes.insert(id, m.id);
                                    shared.players.broadcast_near(frame(&titan_protocol::packets::play::LevelEvent { event: 1039, pos: (cell(m.pos.0), cell(m.pos.1), cell(m.pos.2)), data: 0 }), cell(m.pos.0), cell(m.pos.2));
                                }
                            }
                        }
                        Style::Melee(damage) => {
                            // (The smallest slime does no harm.)
                            if within_melee(m, &p) && m.cooldown == 0 && !(m.kind == Kind::Slime && m.size <= 1) && !(m.kind == Kind::Ravager && (m.view.stunned > 0 || m.view.roar > 0)) && !(m.kind == Kind::Warden && (m.view.pose.is_some() || m.view.sonic > 0)) && in_sight(shared, (m.pos.0, m.pos.1 + m.kind.attr().eye, m.pos.2), (p.0, p.1 + 1.62, p.2)) {
                                m.cooldown = HIT_EVERY;
                                let far = d2.sqrt().max(0.01);
                                // A cube hits by its size; the smallest slime not at all.
                                let mut damage = blow_of(m, damage);
                                let (mut push, mut lift) = (((p.0 - m.pos.0) / far, (p.2 - m.pos.2) / far), 0.0);
                                // A hoglin throws whoever it hits up, and off any way.
                                if matches!(m.kind, Kind::Hoglin | Kind::Zoglin) {
                                    let (hard, toss) = ways::tosses(m, p, rng);
                                    (damage, m.cooldown, lift) = (hard, ways::rests(m), toss.1);
                                    push = (push.0 + toss.0 / 0.4, push.1 + toss.2 / 0.4);
                                    shared.players.broadcast_near(frame(&EntityEvent { entity_id: m.id, event: 4 }), cell(m.pos.0), cell(m.pos.2));
                                    copper::heard(shared, m, if m.kind == Kind::Hoglin { "entity.hoglin.attack" } else { "entity.zoglin.attack" });
                                }
                                // (Knocked back by the blow, and then again by how hard it knocks.)
                                let thrust = m.thrust();
                                if thrust > 0.0 {
                                    let more = (0.2 + thrust) / 0.4;
                                    push = (push.0 * more, push.1 * more);
                                }
                                if ways::killer(m) {
                                    copper::heard(shared, m, "entity.rabbit.attack");
                                }
                                // An axe knocks a raised shield aside.
                                let aside = if m.held().is_some_and(|p| p.1.ends_with("_axe")) { 5.0 } else { 0.0 };
                                // What the enchantments on its weapon add is worked out where the blow lands.
                                let weapon = m.enchanted_weapon();
                                let unweighed = weapon.is_some().then_some(damage);
                                let weapon = weapon.map(|w| w.to_raw()).unwrap_or_default();
                                shared.players.strike(id, crate::players::Blow { amount: shared.rules.monster_damage(damage), cause: if m.kind == Kind::Bee { "sting" } else { "mob_attack" }, by: m.id, push: Some(push), lift, aside, weapon, unweighed, ..Default::default() });
                                if m.kind == Kind::Warden {
                                    warden::hits(shared, m);
                                }
                                // A burning zombie with empty hands may set them alight.
                                if m.burning > 0 && m.held().is_none() && matches!(m.kind, Kind::Zombie | Kind::Husk | Kind::ZombieVillager | Kind::Drowned | Kind::Frostbite | Kind::ZombifiedPiglin) {
                                    let hard = crate::dwell::hard_at(shared, m.pos.0, m.pos.2);
                                    if rng.unit() < 0.3 * hard {
                                        shared.players.ignite(id, 2 * hard as u32);
                                    }
                                }
                                if m.kind == Kind::Ravager {
                                    ravager_bites(shared, m);
                                }
                                // The player's wolves go for whatever hit them.
                                foes.insert(id, m.id);
                                // A panda that has bitten back is content with that, unless it is an
                                // aggressive one, which goes on (`Panda.doHurtTarget`, `didBite`).
                                if m.kind == Kind::Panda {
                                    if let Some(sound) = crate::sounds::id("entity.panda.bite") {
                                        shared.players.broadcast_near(frame(&EntitySound { sound, source: sound_source::NEUTRAL, entity_id: m.id, volume: 1.0, pitch: 1.0 }), cell(m.pos.0), cell(m.pos.2));
                                    }
                                    if !panda_is(m, "aggressive") {
                                        (m.angry, m.prey, m.view.grudge, m.hunting) = (0, None, None, false);
                                    }
                                }
                                // A bee that stings loses its sting: it calms down, and dies within a minute.
                                if m.kind == Kind::Bee {
                                    stung(shared, m, rng);
                                }
                                let poison = bite_of(shared, m);
                                if let Some((effect, ticks)) = poison {
                                    shared.players.give_effect(id, crate::effects::Effect { id: effect, amplifier: 0, ticks, how: 0 });
                                }
                            }
                        }
                    }
                } else if m.kind == Kind::Shulker && m.burst == 1 {
                    // Nobody left to shoot at: it closes up.
                    m.burst = 0;
                    shared.players.broadcast_near(frame(&SetEntityData { entity_id: m.id, entries: vec![DataEntry::Byte(SHULKER_PEEK, 0)] }), cell(m.pos.0), cell(m.pos.2));
                } else if m.kind == Kind::Creeper && creeper_swell(shared, m, None) {
                    leaves_cloud(shared, m);
                    booms.push((m.pos, m.id, m.power));
                    self.remember_burst(m);
                    if m.look == CHARGED {
                        charged.push(m.pos);
                    }
                    gone.push(m.id);
                    continue;
                }
            }
            let seat = m.mount.map(|mount| bodies.iter().find(|b| b.0 == mount).map(|b| (b.1.0, b.1.1 + seat_height(b.2), b.1.2)).or_else(|| seats.get(&m.id).copied()));
            match seat {
                // Riding: it goes where its mount goes, and the players' games draw it there.
                Some(Some(seat)) => {
                    m.pos = seat;
                    m.vel = (0.0, 0.0, 0.0);
                    m.sent = m.pos;
                }
                // Its mount is gone: it is on its own feet again.
                Some(None) => {
                    m.mount = None;
                    m.dirty = true;
                }
                None => {
                    let (held, before) = ((m.kind == Kind::Ravager && ravager_still(m)) || (m.kind == Kind::Warden && warden::holds(m)) || sniffing::still(m) || camel::still(shared, m), m.pos);
                    sniffing::hurries(m);
                    if let Some(Some(o)) = orders {
                        // It goes after whoever its rider is after, as the rider would.
                        let own = m.hunting;
                        (m.target, m.high, m.view.strafe, m.hunting) = (o.target, o.high, o.strafe, true);
                        m.view.speed_mod = o.pace.or(Some(1.0));
                        if o.target.is_none() {
                            m.path.clear();
                        }
                        step(shared, m, rng);
                        m.hunting = own;
                    } else {
                        step(shared, m, rng);
                    }
                    if held {
                        (m.pos.0, m.pos.2, m.vel.0, m.vel.2) = (before.0, before.2, 0.0, 0.0);
                    }
                }
            }
            if m.chatter == 0 && !m.marks.has(SILENT) {
                m.chatter = rng.range(200.0, 600.0) as u32;
                if let Some(sound) = voice::idle(m, rng) {
                    let source = if m.kind.hostile() { sound_source::HOSTILE } else { sound_source::NEUTRAL };
                    shared.players.broadcast_near(frame(&EntitySound { sound, source, entity_id: m.id, volume: 1.0, pitch: 1.0 }), cell(m.pos.0), cell(m.pos.2));
                }
            } else {
                m.chatter = m.chatter.saturating_sub(1);
            }
            m.dirty = false;
            look_about(m, &players, rng);
            sync(shared, m);
        }
        if let Some((whose, at, started)) = turn {
            if started.elapsed() > worst_turn.took {
                worst_turn = Turn { whose, took: started.elapsed(), at, ..worst_turn };
            }
        }
        worst_turn.chunks_made = crate::world::made_on_this_thread() - made_before;
        let read_now = crate::world::read_on_this_thread();
        worst_turn.read_back = (read_now.0 - read_before.0, read_now.1.saturating_sub(read_before.1));
        let (waited, longest, which) = crate::stats::take_waits();
        worst_turn.waited = waited;
        worst_turn.longest_wait = (longest, which);
        worst_turn.searching = crate::stats::take_searched();
        worst_turn.on_processor = crate::stats::thread_cpu().saturating_sub(processor_before);
        *self.slowest_turn.lock().unwrap_or_else(|e| e.into_inner()) = worst_turn;
        part("their turns");
        for (id, ticks) in lit {
            if let Some(m) = list.iter_mut().find(|m| m.id == id && m.dead == 0) {
                set_alight(shared, m, ticks);
            }
        }
        habits::wear_poppies(shared, list, &gifts);
        for m in list.iter_mut().filter(|m| dyed.contains(&m.id) && m.dead == 0) {
            m.look = 14;
            show_variety(shared, m);
        }
        hive::tick(shared, list, ticks, rng);
        parrot::tick(shared, list, rng);
        // A ravager's roar: the creatures within four blocks of it (not illagers, and not
        // ravagers) are hurt for six, and thrown back hard (harder the nearer).
        let roars: Vec<(f64, f64, f64)> = list.iter_mut().filter_map(|m| std::mem::take(&mut m.view.roared).then_some(m.pos)).collect();
        for at in roars {
            for o in list.iter_mut().filter(|o| o.dead == 0 && o.kind != Kind::Ravager) {
                let (dx, dz) = (o.pos.0 - at.0, o.pos.2 - at.2);
                if dx.abs() > 5.5 || dz.abs() > 5.5 || (o.pos.1 - at.1).abs() > 6.0 {
                    continue;
                }
                if !matches!(o.kind, Kind::Pillager | Kind::Vindicator | Kind::Evoker | Kind::Illusioner) {
                    blows.push((o.id, 6.0, at, ("mob_attack", None)));
                }
                let dd = (dx * dx + dz * dz).max(0.001);
                o.vel = (o.vel.0 + dx / dd * 4.0, o.vel.1 + 0.2, o.vel.2 + dz / dd * 4.0);
            }
        }
        // A vex lives a short while.
        for (kind, was) in changed {
            let mut m = make(shared, kind, was.pos, None, rng);
            // It keeps what it had on it, its name and its age.
            turned(shared, &mut m, &was);
            m.gear = was.gear;
            script::show_gear(shared, &m, &[0, 1, 2, 3, 4, 5]);
            list.push(m);
        }
        for CuredVillager { was, trader, curer, dealings } in cured {
            let m = make(shared, Kind::Villager, was.pos, None, rng);
            let mut m = Mob { trader, look: was.look, ..m };
            m.view.dealings = dealings;
            turned(shared, &mut m, &was);
            show_villager(shared, &m);
            if let Some(curer) = curer {
                earned.push((curer, "cured_zombie_villager", "zombie_villager", None));
            }
            list.push(m);
        }
        for (kind, at) in summons {
            let mut m = make(shared, kind, at, None, rng);
            m.charge = 600 + (rng.next() % 1800) as u16;
            list.push(m);
        }
        // Fangs: shown as they come, snapping, biting and gone as the game's do.
        for f in &new_fangs {
            let mut out = Vec::new();
            crate::things::Thing::show(f, &mut out);
            shared.players.broadcast_near(out.into(), cell(f.pos.0), cell(f.pos.2));
        }
        fangs.extend(new_fangs);
        let mut fang_gone = Vec::new();
        for f in fangs.iter_mut() {
            f.warmup -= 1;
            if f.warmup >= 0 {
                continue;
            }
            if f.warmup == -1 {
                shared.players.broadcast_near(frame(&EntityEvent { entity_id: f.id, event: 4 }), cell(f.pos.0), cell(f.pos.2));
            }
            if f.warmup == -8 {
                // Whoever stands on it (its 0.5 by 0.8 box against theirs), but for the evoker's fellows.
                for (id, p, kind) in bodies.iter().filter(|b| b.0 != f.owner && !foes::fellow(b.2)) {
                    let a = kind.attr();
                    if (p.0 - f.pos.0).abs() < 0.25 + a.width / 2.0 && (p.2 - f.pos.2).abs() < 0.25 + a.width / 2.0 && p.1 < f.pos.1 + 0.8 && f.pos.1 < p.1 + a.height {
                        blows.push((*id, 6.0, f.pos, ("indirect_magic", Some(f.owner))));
                    }
                }
                for (id, p) in &targets {
                    if (p.0 - f.pos.0).abs() < 0.55 && (p.2 - f.pos.2).abs() < 0.55 && p.1 < f.pos.1 + 0.8 && f.pos.1 < p.1 + 1.8 {
                        shared.players.strike(*id, crate::players::Blow { amount: 6.0, cause: "indirect_magic", by: f.owner, direct: Some("evoker_fangs"), ..Default::default() });
                    }
                }
            }
            f.life += 1;
            if f.life > 22 {
                fang_gone.push(f.id);
            }
        }
        if !fang_gone.is_empty() {
            fangs.retain(|f| !fang_gone.contains(&f.id));
            shared.players.broadcast(frame(&RemoveEntities { entity_ids: fang_gone }));
        }
        // Creatures struck by creatures: hurt, thrown back, and (killed) dropping what they drop.
        // (Whether each drops anything, and the experience in it.)
        let mut fallen: Vec<(crate::script::loot::Fallen, bool, u32, Vec<Piece>)> = Vec::new();
        let mut blown: Vec<Blown> = Vec::new();
        let mut turned: Vec<Infected> = Vec::new();
        // Blows that enchantments have a say in, dealt once the creatures are let go of.
        let mut later: Vec<Blow> = Vec::new();
        // Who was hurt, for their kind to come to their help.
        let mut calls: Vec<(i32, foes::By)> = Vec::new();
        blows.append(&mut lanced.creatures);
        foes.extend(lanced.players.iter().map(|(who, blow)| (*who, blow.by)));
        for (id, damage, from, cause) in blows {
            let striker = cause.1.and_then(|by| list.iter().find(|m| m.id == by));
            let armed = striker.is_some_and(|m| m.enchanted_weapon().is_some());
            let other = striker.filter(|m| m.dead == 0).map(|o| foes::By::Creature(o.id, o.kind, o.uuid));
            let Some(m) = list.iter_mut().find(|m| m.id == id && m.dead == 0) else { continue };
            if m.hurt > 0 || m.charge > 0 || m.marks.has(INVULNERABLE) {
                continue;
            }
            if m.wears_enchanted() || armed && m.kind != Kind::Villager {
                later.push((id, damage, from, cause));
                continue;
            }
            let (armor, toughness) = if crate::powers::harm_is(shared, cause.0, "bypasses_armor") { (0.0, 0.0) } else { m.armour() };
            let damage = if armor > 0.0 { damage * (1.0 - (armor - damage / (2.0 + toughness / 4.0)).max(armor / 5.0).min(20.0) / 25.0) } else { damage };
            m.health -= damage;
            m.love = 0;
            gear::saved(shared, m, cause.0);
            m.hurt = HURT_TICKS;
            if m.health > 0.0 {
                foes::struck(shared, m, other, cause.0);
                ways::hurt(shared, m, other, rng);
                calls.extend(other.map(|o| (id, o)));
            }
            if let Some(by) = cause.1 {
                shared.script.struck(id, by, false, shared.world_ticks());
            }
            let (dx, dz) = (m.pos.0 - from.0, m.pos.2 - from.2);
            let far = (dx * dx + dz * dz).sqrt();
            // Harm from where it stands (fire, a fall) does not throw it; a blow does, less the more it resists.
            if far > 0.02 {
                let mut body = physics::Body { pos: m.pos, vel: m.vel, on_ground: m.on_ground, ..Default::default() };
                physics::knockback(&mut body, 0.4, dx, dz, m.resist());
                m.vel = body.vel;
                // An iron golem's blow throws it up as well, and a hoglin's any way.
                if let Some((_, by)) = thrown.iter().find(|t| t.0 == id) {
                    let much = (1.0 - m.resist()).max(0.0);
                    m.vel = (m.vel.0 + by.0 * much, m.vel.1 + by.1 * much, m.vel.2 + by.2 * much);
                }
                if m.vel.1 > 0.0 {
                    m.on_ground = false;
                }
            }
            shared.players.broadcast_near(frame(&HurtAnimation { entity_id: id, yaw: (-dx).atan2(dz).to_degrees() as f32 }), cell(m.pos.0), cell(m.pos.2));
            if let Some(sound) = voice::says(m, if m.health <= 0.0 { "death" } else { "hurt" }) {
                let source = if m.kind.hostile() { sound_source::HOSTILE } else { sound_source::NEUTRAL };
                shared.players.broadcast_near(frame(&EntitySound { sound, source, entity_id: id, volume: 1.0, pitch: 1.0 }), cell(m.pos.0), cell(m.pos.2));
            }
            // A villager a zombie kills rises as one of them: always on hard, half the time on normal.
            if m.health <= 0.0 && m.kind == Kind::Villager && bitten.contains(&id) && match shared.rules.difficulty() {
                3 => true,
                2 => rng.next() % 2 == 0,
                _ => false,
            } {
                shared.players.broadcast(frame(&titan_protocol::packets::play::LevelEvent { event: 1026, pos: (cell(m.pos.0), cell(m.pos.1), cell(m.pos.2)), data: 0 }));
                turned.push((id, m.pos, m.trader.take(), m.look, m.view.dealings.take(), m.name.clone(), m.name_text.clone()));
                continue;
            }
            blown.push(Blown { effects: m.view.under.clone(), at: m.pos, height: m.kind.attr().height, kind: m.kind, call: cause.1.is_some() || cause.0 == "magic", dead: m.health <= 0.0, xp: ways::experience(m, rng) });
            if m.health <= 0.0 {
                m.dead = 1;
                m.target = None;
                obituaries.extend(obituary(m, cause));
                shared.players.broadcast_near(frame(&EntityEvent { entity_id: id, event: 3 }), cell(m.pos.0), cell(m.pos.2));
                let drops = (m.baby == 0 || m.baby == ALWAYS_A_BABY) && shared.rules.on(crate::gamerules::rule::MOB_DROPS);
                let xp = ways::experience(m, rng);
                fallen.push((script::fallen(m, cause.0, cause.1), drops, xp, std::mem::take(&mut m.gear)));
            }
        }
        for (id, by) in calls {
            foes::rally(shared, list, id, by, rng);
        }
        if ticks % raiding::LOOK_EVERY == 0 {
            raiding::patrols(shared, list, rng);
            raiding::follow_banners(shared, list, rng);
        }
        if shared.dim == 1 && ticks % 20 == 0 {
            foes::hunt(shared, list, rng);
        }
        // It keeps its job, trades and name, to have them back if it is cured.
        for (id, at, trader, look, dealings, name, name_text) in turned {
            gone.push(id);
            let m = make(shared, Kind::ZombieVillager, at, None, rng);
            let mut m = Mob { trader, look, name, name_text, ..m };
            m.view.dealings = dealings;
            show_villager(shared, &m);
            list.push(m);
        }
        // Peaceful sends every monster away.
        if shared.rules.difficulty() == 0 {
            let monsters: Vec<i32> = list.iter().filter(|m| m.kind.hostile() && !gone.contains(&m.id)).map(|m| m.id).collect();
            gone.extend(monsters);
        }
        if !gone.is_empty() {
            // A boss sent away takes its bar with it.
            for m in list.iter().filter(|m| m.kind.boss() && m.dead == 0 && gone.contains(&m.id)) {
                shared.players.broadcast(frame(&titan_protocol::packets::play::BossEvent { id: m.uuid, change: titan_protocol::packets::play::BossChange::Remove }));
            }
            list.retain(|m| !gone.contains(&m.id));
            shared.players.broadcast(frame(&RemoveEntities { entity_ids: gone }));
        }
        seats::see(shared, list, ticks);
        part("blows and changes");
        // Monsters come while the rules allow, and never on peaceful.
        let monsters = shared.rules.on(crate::gamerules::rule::SPAWN_MOBS) && shared.rules.on(crate::gamerules::rule::SPAWN_MONSTERS) && shared.rules.difficulty() > 0;
        let wanted = None;
        // Creatures come as the game brings them: a try in every chunk near a player, for
        // every kind of creature there is still room for.
        if shared.rules.on(crate::gamerules::rule::SPAWN_MOBS) {
            natural_spawns(shared, &players, monsters, ticks, list, rng);
        }
        part("natural spawning");
        // At night a creaking heart with its logs about it wakes, and with a player near calls up
        // its creaking (`CreakingHeartBlockEntity`); by day, or with its heart broken, that goes.
        for (heart, creaking) in hearts.iter() {
            let from = creaking.and_then(|id| list.iter().find(|m| m.id == id && m.dead == 0)).map(|m| m.pos);
            if creaking.is_some() {
                let feet = (f64::from(heart.0) + 0.5, f64::from(heart.1), f64::from(heart.2) + 0.5);
                shared.redstone.creaking_off(*heart, from.map(|p| ((p.0 - feet.0).powi(2) + (p.1 - feet.1).powi(2) + (p.2 - feet.2).powi(2)).sqrt()));
            }
        }
        if shared.dim == 0 && ticks % 20 == 7 {
            let known: Vec<((i32, i32, i32), Option<i32>)> = hearts.iter().map(|(p, c)| (*p, *c)).collect();
            for (heart, creaking) in known {
                if !shared.world.is_resident(heart.0 >> 4, heart.2 >> 4) {
                    continue;
                }
                let state = wake_heart(shared, heart, creaking.is_some());
                let feet = (f64::from(heart.0), f64::from(heart.1), f64::from(heart.2));
                let near = players.iter().any(|p| (p.0 - feet.0).powi(2) + (p.1 - feet.1).powi(2) + (p.2 - feet.2).powi(2) < 32.0 * 32.0);
                let creature = creaking.and_then(|id| list.iter_mut().find(|m| m.id == id && m.dead == 0));
                match creature {
                    Some(c) if state != Some("awake") || (c.pos.0 - feet.0 - 0.5).hypot(c.pos.2 - feet.2 - 0.5).hypot(c.pos.1 - feet.1) > 34.0 => {
                        // It falls apart.
                        c.dead = DEATH_TICKS;
                        shared.players.broadcast_near(frame(&EntityEvent { entity_id: c.id, event: 3 }), cell(c.pos.0), cell(c.pos.2));
                        hearts.insert(heart, None);
                        shared.redstone.creaking_off(heart, None);
                    }
                    // (Resin comes when a player strikes the creaking, not with time: see `wound`.)
                    Some(_) => {}
                    None if state == Some("awake") && near && monsters => {
                        let blocks = shared.world.blocks();
                        let leaves = |x: i32, y: i32, z: i32| shared.world.block_at_resident(x, y, z).is_none_or(|s| blocks.name_of(s).ends_with("_leaves"));
                        let spot = (0..5).find_map(|_| {
                            let (x, z) = (heart.0 + (rng.next() % 33) as i32 - 16, heart.2 + (rng.next() % 33) as i32 - 16);
                            (heart.1 - 8..=heart.1 + 8).rev().find(|&y| dry_floor(shared, x, y, z) && !leaves(x, y - 1, z) && passable(shared, x, y + 2, z)).map(|y| (x, y, z))
                        });
                        hearts.insert(heart, None);
                        if let Some((x, y, z)) = spot {
                            let m = make(shared, Kind::Creaking, (f64::from(x) + 0.5, f64::from(y), f64::from(z) + 0.5), None, rng);
                            hearts.insert(heart, Some(m.id));
                            crate::sounds::play(shared, "entity.creaking.spawn", sound_source::HOSTILE, m.pos, 1.0, 1.0);
                            crate::redstone::sound(shared, "block.creaking_heart.spawn", heart, 1.0, 1.0);
                            list.push(m);
                        }
                    }
                    None => {
                        if creaking.is_some() {
                            hearts.insert(heart, None);
                            shared.redstone.creaking_off(heart, None);
                        }
                    }
                }
                if state.is_none() {
                    hearts.remove(&heart);
                }
            }
        }
        // Phantoms for those who have gone without sleep.
        if shared.dim == 0 && ticks % 20 == 0 {
            // Players who are away keep their count (it is saved) until they come back.
            let asleep = shared.players.asleep();
            for (uuid, _) in shared.players.targets_all() {
                let t = awake.entry(uuid).or_insert(0);
                *t = if asleep.contains(&uuid) { 0 } else { t.saturating_add(20) };
            }
        }
        // A wandering trader may come by once a day, and a pillager patrol set out every ten minutes or so.
        if shared.dim == 0 && ticks % 1200 == 300 && shared.rules.on(crate::gamerules::rule::SPAWN_WANDERING_TRADERS) {
            trader_visit(shared, &players, list, rng, visits);
        }
        if shared.dim == 0 && monsters && shared.rules.on(crate::gamerules::rule::SPAWN_PATROLS) {
            *patrol = patrol.saturating_sub(1);
            if *patrol == 0 {
                *patrol = 12_000 + (rng.next() % 1200) as u32;
                if bright_sky && rng.next() % 5 == 0 {
                    send_patrol(shared, &shared.players.lively(), list, away, rng);
                }
            }
        }
        if shared.dim == 0 && monsters && shared.rules.on(crate::gamerules::rule::SPAWN_PHANTOMS) {
            *phantoms = phantoms.saturating_sub(1);
            if *phantoms == 0 {
                *phantoms = (60 + (rng.next() % 60) as u32) * 20;
                if dark_sky {
                    spawn_phantoms(shared, list, rng, awake);
                }
            }
        }
        if shared.dim == 0 {
            callers::tick(shared, callers, monsters && !bright_sky, list, away, ticks, rng);
        }
        part("traders, patrols and phantoms");
        drop(state);
        self.grant(shared);
        for (who, blow) in lanced.players {
            shared.players.strike(who, blow);
        }
        for (id, who) in lanced.unseated {
            match who {
                Some(who) => {
                    let _ = shared.mobs.dismount(shared, who).is_some() || shared.vehicles.dismount(shared, who).is_some() || shared.props.dismount(shared, who).is_some();
                }
                None => {
                    self.unseat(shared, id);
                }
            }
        }
        let loosed = std::mem::take(&mut *self.shots());
        for shot in loosed {
            gear::loose(shared, shot);
        }
        for (id, dose) in doses {
            self.give_effect(shared, id, dose);
        }
        for (id, damage, from, (cause, by)) in later {
            let weapon = by.and_then(|b| self.with(b, |m| m.enchanted_weapon())).flatten();
            let victim = weapon.as_ref().and_then(|_| crate::powers::being(shared, id));
            let strike = victim.zip(weapon.as_ref()).map(|(victim, weapon)| crate::powers::Strike { cause, victim, by: by.and_then(|b| crate::powers::being(shared, b)), direct: None, weapon });
            let damage = strike.as_ref().map_or(damage, |s| s.weigh(shared, "damage", f64::from(damage)) as f32);
            let own = by.filter(|_| cause == "mob_attack").and_then(|b| self.with(b, |m| m.thrust())).unwrap_or(0.0);
            let push = strike.as_ref().map_or(own, |s| s.weigh(shared, "knockback", own * 2.0) / 2.0);
            self.struck(shared, id, &Wound { from, by: None, cause, damage, reach: f64::MAX, push, weapon: weapon.as_ref(), direct: None, other: by });
        }
        let mut eaten = Vec::new();
        for b in blown {
            let at = b.at;
            if b.settle(shared) {
                eaten.push(at);
            }
        }
        for (f, drops, xp, worn) in fallen {
            if drops {
                script::leave(shared, &f, f.seen.pos);
            }
            // One a player had hurt within five seconds is theirs, though a fall or a fire finished it.
            let by = shared.script.player_behind(f.seen.id, shared.world_ticks()).and_then(|id| shared.players.uuid_of(&shared.players.name_of(id)?));
            if let Some(killer) = f.by.filter(|_| by.is_none()) {
                script::rose(shared, killer, f.seen.pos);
            }
            if drops {
                gear::fall(shared, &worn, f.seen.pos, by.is_some(), None);
            }
            if let Some((by, _)) = by {
                if !eaten.contains(&f.seen.pos) {
                    shared.orbs.drop_xp(shared, (f.seen.pos.0, f.seen.pos.1 + 0.5, f.seen.pos.2), xp);
                }
                count_kill(shared, by, f.seen.kind, f.seen.uuid);
            }
        }
        for (id, block) in chill {
            cube::come_to(shared, id, block);
        }
        for (at, id, (power, fire)) in cubes {
            let by = if shared.rules.on(crate::gamerules::rule::MOB_GRIEFING) { crate::explosion::By::Tnt } else { crate::explosion::By::Monster };
            crate::explosion::explode_lit(shared, (at.0, at.1 + 0.06, at.2), power, fire, by, crate::explosion::Setter::Creature(id), "sulfur_cube");
        }
        for (at, id, blast) in booms {
            let power = if charged.contains(&at) { blast * 2.0 } else { blast }.max(0.0);
            // What a charged creeper's blast may take the head off: those of these kinds near it now.
            let heads: Vec<(i32, &'static str, (f64, f64, f64))> = if charged.contains(&at) {
                let near = |p: (f64, f64, f64)| (p.0 - at.0).powi(2) + (p.1 - at.1).powi(2) + (p.2 - at.2).powi(2) < 144.0;
                self.state().list.iter().filter(|m| m.dead == 0 && near(m.pos)).filter_map(|m| Some((m.id, head_of(m.kind)?, m.pos))).collect()
            } else {
                Vec::new()
            };
            // With mob griefing off, a creeper hurts but leaves the blocks.
            crate::explosion::explode_as(shared, (at.0, at.1 + 0.5, at.2), power, crate::explosion::By::Monster, crate::explosion::Setter::Creature(id), "creeper");
            // The first of them it killed leaves its head (one head a creeper, as in the game).
            let fell = heads.iter().find(|(id, ..)| self.state().list.iter().all(|m| m.id != *id || m.dead > 0));
            if let Some((id, head, pos)) = fell {
                // (By the game's table for a charged creeper's kill of that kind; its head, if the table is not to be had.)
                let killed = self.state().list.iter().find(|m| m.id == *id).map(|m| script::fallen(m, "player_explosion", None));
                let kind = killed.as_ref().map_or("", |f| f.seen.kind);
                // (The game's table chooses by what was killed; asked first, then that kind's own.)
                let left = killed.as_ref().and_then(|f| crate::script::loot::about(shared, "charged_creeper/root", f))
                    .or_else(|| crate::script::loot::named(&format!("charged_creeper/{kind}"), &crate::script::loot::Case::at(shared, *pos)))
                    .unwrap_or_else(|| crate::drops::item_named(head).map(|item| crate::drops::stack_of(item, 1)).into_iter().collect());
                for stack in left {
                    shared.drops.spawn(&shared.players, shared.next_entity_id(), (pos.0, pos.1 + 0.5, pos.2), stack);
                }
            }
        }
        for (at, id) in wither_born {
            // (From its eyes, `WitherBoss.customServerAiStep`.)
            crate::explosion::explode_as(shared, (at.0, at.1 + 2.975, at.2), 7.0, crate::explosion::By::Monster, crate::explosion::Setter::Creature(id), "wither");
            shared.players.global_event(&shared.rules, 1023, (cell(at.0), cell(at.1), cell(at.2)));
        }
        wanted
    }
}

/// One tick of one animal's life.
fn step(shared: &Shared, m: &mut Mob, rng: &mut Rng) {
    leads::follow(m);
    if m.panic > 0 {
        m.panic -= 1;
    }
    if m.hurt > 0 {
        m.hurt -= 1;
    }
    // A creaking cannot move while a player looks at it.
    if m.kind == Kind::Creaking && watched(shared, m.pos) {
        m.vel = (0.0, 0.0, 0.0);
        m.dirty = false;
        return;
    }
    match m.kind {
        // A shulker holds on to its wall.
        Kind::Shulker => {
            m.vel = (0.0, 0.0, 0.0);
            return;
        }
        Kind::Phantom => return fly_phantom(shared, m, rng),
        Kind::Wither if m.hunting => return fly_wither(shared, m),
        Kind::Bat => return fly_bat(shared, m, rng),
        Kind::Bee => return fly_bee(shared, m, rng),
        Kind::Allay => return allay::fly(shared, m, rng),
        Kind::Parrot => return parrot::fly(shared, m, rng),
        Kind::Vex => return fly_vex(shared, m, rng),
        _ => {}
    }
    // A villager or piglin shuts the door it opened once it is through.
    if let Some(door) = m.door.filter(|_| ways::opens_doors(m.kind)) {
        let gap = (f64::from(door.0) + 0.5 - m.pos.0).hypot(f64::from(door.2) + 0.5 - m.pos.2);
        if gap > 1.6 {
            set_door(shared, door, false);
            m.door = None;
        }
    }
    // Water creatures swim; those at home in both swim while in water.
    let wet = water_at(shared, cell(m.pos.0), cell(m.pos.1 + 0.3), cell(m.pos.2));
    if m.kind.swims() || (m.kind.amphibious() && wet) {
        return swim(shared, m, rng, wet);
    }
    // Striders stand on lava as on the ground.
    let strider = m.kind == Kind::Strider;
    let firm = |x: i32, y: i32, z: i32| firm(shared, x, y, z) || (strider && lava_at(shared, x, y, z));
    let before = m.pos;
    // Floating in water or lava: it swims where it is going, and can climb out.
    let afloat = !strider && shared.world.block_at_resident(cell(m.pos.0), cell(m.pos.1 + 0.2), cell(m.pos.2)).is_some_and(|s| shared.world.blocks().fluid_of(s).is_some());
    // Where it wants to walk this tick: a point, and at what speed.
    let mut wanted: Option<(f64, f64, f64, f64)> = None;
    match m.target {
        None => {
            let spot = if m.panic > 0 && !m.kind.hostile() {
                // The game's PanicGoal: for a while after being hurt, off at a run to
                // somewhere close (within 5 blocks, 4 up or down); on fire, to water.
                water_near(shared, m).or_else(|| random_spot(shared, m, 5, 4, false, rng))
            } else if m.wait > 0 {
                m.wait -= 1;
                None
            } else if m.hunting {
                // Busy with its quarry (an archer standing to shoot).
                None
            } else if rng.next() % 120 == 0 {
                // The game's (water avoiding) RandomStrollGoal: a chance in 120 a tick, off to
                // the best of ten spots within ten blocks (seven up or down); out of water if in it.
                if afloat {
                    random_spot(shared, m, 15, 7, true, rng).or_else(|| random_spot(shared, m, 10, 7, false, rng))
                } else if rng.unit() >= 0.001 {
                    random_spot(shared, m, 10, 7, true, rng)
                } else {
                    random_spot(shared, m, 10, 7, false, rng)
                }
            } else {
                None
            };
            if let Some(at) = spot {
                m.target = Some((at.0, at.2));
                m.view.goal = Some(at);
                m.repath = 0;
            }
        }
        Some((tx, tz)) => {
            let (dx, dz) = (tx - m.pos.0, tz - m.pos.2);
            let dist = (dx * dx + dz * dz).sqrt();
            if dist < if m.kind.hostile() && !habits::on_way(m) { 0.9 } else { 0.3 } {
                if !m.hunting {
                    m.target = None;
                }
            } else {
                // Work out a way round what is in between, again every so often (from the
                // ground or the water: in the air it keeps going as it was, as the game's
                // MoveControl does through a jump).
                // A hunter works its way out again (the game's MeleeAttackGoal) every 4 to 10
                // ticks, less often when far off, and only when its quarry has moved a block
                // (or now and then all the same).
                let quarry = (tx, m.high, tz);
                let moved = m.view.pathed_to.is_none_or(|q| (q.0 - quarry.0).powi(2) + (q.1 - quarry.1).powi(2) + (q.2 - quarry.2).powi(2) >= 1.0);
                let keep_path = !(m.on_ground || afloat) || (m.repath == 0 && m.hunting && !moved && rng.unit() >= 0.05);
                if keep_path {
                } else if m.repath == 0 && !shared.mobs.may_search() {
                    // No time left for searching this tick: it tries again next tick.
                } else if m.repath == 0 {
                    m.repath = if m.hunting {
                        m.view.pathed_to = Some(quarry);
                        let far = (tx - m.pos.0).powi(2) + (m.high - m.pos.1).powi(2) + (tz - m.pos.2).powi(2);
                        4 + (rng.next() % 7) as u32 + if far > 1024.0 { 10 } else if far > 256.0 { 5 } else { 0 }
                    } else {
                        60
                    };
                    // The game's pathfinder, towards the ground at the target (or the height of its quarry).
                    let walker = walker_of(shared, m);
                    let ty = match m.view.goal {
                        _ if m.hunting => m.high.floor() as i32,
                        // A spot it picked itself is at a known height.
                        Some(g) if g.0 == tx && g.2 == tz => g.1.floor() as i32,
                        _ => ground_y(shared, cell(tx), cell(tz), cell(m.pos.1)),
                    };
                    match pathfind::find(shared, &walker, (cell(tx), ty, cell(tz)), 1) {
                        Some((path, _)) => m.path = path,
                        None => m.path.clear(),
                    }
                    m.view.shaded = habits::shuns_sun(m) && habits::keeps_to_shade(shared, m);
                    if m.path.len() <= 1 && !m.hunting {
                        // Nowhere to go from here: it waits and tries elsewhere.
                        m.path.clear();
                        m.target = None;
                        m.wait = rng.range(20.0, 60.0) as u32;
                    }
                } else {
                    m.repath -= 1;
                }
                let speed = match m.view.speed_mod {
                    Some(f) => afoot(m, f),
                    None => gait_speed(m, if m.panic > 0 { Gait::Panic } else if m.hunting { Gait::Chase } else { Gait::Stroll }),
                };
                // A point of the path is reached once the body is about over it (the game's
                // PathNavigation: within half its width, or 0.75 less that for small ones).
                let width = m.kind.attr().width;
                let near = if habits::on_way(m) && m.path.len() == 1 { 0.3 } else if width > 0.75 { width / 2.0 } else { 0.75 - width / 2.0 };
                // Where the body stands over a cell of the path (a big one over the middle of its cells).
                let centre = (width + 1.0).floor() * 0.5;
                while m.path.last().is_some_and(|w| (f64::from(w.0) + centre - m.pos.0).abs() < near && (f64::from(w.2) + centre - m.pos.2).abs() < near && (f64::from(w.1) - m.pos.1).abs() < 1.0) {
                    m.path.pop();
                }
                // A path walked to its end is done (the game's navigation is done), near enough.
                if m.path.is_empty() && !m.hunting && m.repath > 0 {
                    m.target = None;
                }
                // Head for the next point of the path; a hunter with none goes straight for its quarry.
                wanted = match m.path.last() {
                    Some(w) => Some((f64::from(w.0) + centre, f64::from(w.1), f64::from(w.2) + centre, speed)),
                    None if m.hunting && !m.view.shaded => Some((tx, m.pos.1, tz, speed)),
                    None => None,
                };
            }
        }
    }
    let attr = m.kind.attr();
    if m.kind.flies() {
        // Ghasts, blazes and the like drift towards where they are going over the ground.
        if let Some((gx, _, gz, speed)) = wanted {
            let (hx, hz) = (gx - m.pos.0, gz - m.pos.2);
            let far = hx.hypot(hz).max(0.001);
            let step = match m.kind {
                // (A push of its flying speed every few ticks, whatever its hurry.)
                Kind::Ghast => 0.28,
                Kind::HappyGhast => 0.23,
                _ => (2.1586 * speed * speed).clamp(0.015, 0.45),
            }
            .min(far);
            let (nx, nz) = (m.pos.0 + hx / far * step + m.vel.0, m.pos.2 + hz / far * step + m.vel.2);
            if passable(shared, cell(nx), cell(m.pos.1), cell(nz)) && passable(shared, cell(nx), cell(m.pos.1) + 1, cell(nz)) {
                m.pos.0 = nx;
                m.pos.2 = nz;
            } else {
                m.repath = 0;
            }
            m.yaw = turn_towards(m.yaw, (hz.atan2(hx).to_degrees() - 90.0) as f32, 90.0);
        }
        let (cx, cz) = (cell(m.pos.0), cell(m.pos.2));
    if m.kind.flies() {
        // Ghasts and blazes hover a few blocks over the ground, rising slowly when lower.
        let y = cell(m.pos.1);
        let low = (1..=HOVER).any(|d| firm(cx, y - d, cz));
        m.vel.1 = 0.0;
        if low && passable(shared, cx, y + 2, cz) {
            m.pos.1 += 0.05;
        } else if !low && passable(shared, cx, cell(m.pos.1 - 0.05), cz) {
            m.pos.1 -= 0.02;
        }
        // It walks its path as if on the ground, wherever it floats.
        m.on_ground = true;
    }
        m.vel = (m.vel.0 * 0.6, 0.0, m.vel.2 * 0.6);
        m.dirty = m.pos != before;
        return;
    }
    // The game's MoveControl: turned towards the next point by up to 90 degrees a
    // tick and walking at its speed; jumping when that point is up more than a
    // step close by, or when it stands in something low it cannot step out of.
    let step = m.marks.own(own::STEP_HEIGHT).unwrap_or(attr.step);
    let mut intent = physics::Intent { speed: 0.0, yaw: m.yaw, jump: false, climbs: matches!(m.kind, Kind::Spider | Kind::CaveSpider), drifts: !m.kind.swims_free(), strafe: None, ball: cube::ball(m).or_else(|| breeze::bounding(m)) };
    if let Some((gx, gy, gz, speed)) = wanted {
        let (xd, yd, zd) = (gx - m.pos.0, gy - m.pos.1, gz - m.pos.2);
        if xd * xd + yd * yd + zd * zd >= 2.5e-7 {
            m.yaw = turn_towards(m.yaw, (zd.atan2(xd).to_degrees() - 90.0) as f32, 90.0);
            intent.speed = speed;
            let feet = shared.world.block_at_resident(cell(m.pos.0), cell(m.pos.1), cell(m.pos.2));
            let inside = feet.is_some_and(|s| {
                let name = shared.world.blocks().name_of(s);
                let top = f64::from(physics::top_of(s)) / 16.0;
                top > 0.0 && m.pos.1 < f64::from(cell(m.pos.1)) + top && !name.ends_with("_door") && !name.ends_with("_fence")
            });
            if (yd > step && xd * xd + zd * zd < attr.width.max(1.0)) || inside {
                intent.jump = true;
            }
        }
    }
    // Circling its target (an archer): sideways and forwards at its speed.
    if let (None, Some((x, z, speed))) = (wanted, m.view.strafe.take()) {
        intent.speed = speed;
        intent.strafe = Some((x, z));
    }
    intent.yaw = m.yaw;
    // Slimes go by hops: still on the ground between them, carried on through the air.
    if m.kind.hops() && intent.speed > 0.0 && m.on_ground {
        {
            if m.burst == 0 {
                intent.jump = true;
                // (After someone it rests a third as long.)
                m.burst = (10 + (rng.next() % 20) as u8) / if m.hunting { 3 } else { 1 };
                let jump = match m.kind {
                    Kind::MagmaCube => "entity.magma_cube.jump",
                    Kind::SulfurCube if m.baby > 0 => "entity.small_sulfur_cube.jump",
                    Kind::SulfurCube => "entity.sulfur_cube.jump",
                    _ => "entity.slime.jump",
                };
                if let Some(sound) = crate::sounds::id(jump) {
                    shared.players.broadcast_near(frame(&EntitySound { sound, source: sound_source::HOSTILE, entity_id: m.id, volume: 0.6, pitch: 1.0 }), cell(m.pos.0), cell(m.pos.2));
                }
            } else {
                m.burst -= 1;
                intent.speed = 0.0;
            }
        }
    }
    let hop = if m.kind == Kind::Rabbit { rabbit::hop(shared, m, &mut intent, wet, rng) } else { None };
    let world = physics::World { shared, on_lava: strider };
    // One that is a ball of something goes only where it is pushed.
    if intent.ball.is_some() {
        (intent.speed, intent.jump, intent.strafe) = (0.0, false, None);
    }
    let small = if m.kind == Kind::SulfurCube && m.baby > 0 { 0.5 } else { 1.0 } * m.marks.scale.unwrap_or(1.0);
    // (Jump boost adds a tenth for each level.)
    let springs = m.view.under.iter().find(|e| e.id == crate::effects::id::JUMP_BOOST).map_or(0.0, |e| 0.1 * (f64::from(e.amplifier) + 1.0));
    let low = breath::eyes(m) < 0.4;
    let build = physics::Build { width: attr.width * small, height: attr.height * small, step: if intent.ball.is_some() { 0.0 } else { step }, jump: hop.unwrap_or(m.marks.jump.unwrap_or(attr.jump)) + springs, gravity: m.marks.own(own::GRAVITY).unwrap_or(attr.gravity), on_lava: strider, low, feel: m.marks.feel() };
    // In water (or lava) deep enough it keeps its head up (the game's FloatGoal);
    // zombies, skeletons and golems sink and walk along the bottom.
    if !strider && floats(m.kind) && intent.ball.is_none() {
        let area = physics::Aabb::of(m.pos, attr.width, attr.height);
        let threshold = if low { 0.0 } else { 0.4 };
        let (water, lava) = world.fluid_depths(&area);
        if (water > threshold || lava > 0.0) && rng.unit() < 0.8 {
            intent.jump = true;
        }
    }
    let mut body = physics::Body { pos: m.pos, vel: m.vel, on_ground: m.on_ground, horizontal_collision: m.view.bumped, fall: f64::from(m.fall), jump_delay: m.view.jump_delay };
    // Levitation lifts it, and slow falling lets it down gently; neither lets a fall add up.
    let lifted = m.view.under.iter().find(|e| e.id == crate::effects::id::LEVITATION).map(|e| 0.05 * (f64::from(e.amplifier) + 1.0));
    let gentle = m.view.under.iter().any(|e| e.id == crate::effects::id::SLOW_FALLING);
    let build = physics::Build { gravity: if lifted.is_some() { 0.0 } else if gentle && m.vel.1 <= 0.0 { build.gravity.min(0.01) } else { build.gravity }, ..build };
    if lifted.is_some() || gentle {
        body.fall = 0.0;
    }
    let landed = {
        // Boats and shulkers are in the way as blocks are.
        let solid = shared.mobs.solid.lock().unwrap_or_else(|e| e.into_inner());
        physics::tick_among(&world, &mut body, &build, intent, &solid)
    };
    if let Some(rise) = lifted.filter(|_| !afloat) {
        let up = body.vel.1 / 0.98;
        body.vel.1 = (up + (rise - up) * 0.2) * 0.98;
    }
    (m.pos, m.vel, m.on_ground, m.fall) = (body.pos, body.vel, body.on_ground, body.fall as f32);
    (m.view.bumped, m.view.jump_delay) = (body.horizontal_collision, body.jump_delay);
    if let Some(fall) = landed {
        if m.kind == Kind::Rabbit {
            rabbit::rest(m, wanted.map_or(0.0, |w| w.3));
        }
        // Turtle eggs may break under it.
        let feet = (cell(m.pos.0), cell(m.pos.1), cell(m.pos.2));
        if fall > 0.0 && shared.world.block_at_resident(feet.0, feet.1, feet.2).is_some_and(|s| shared.world.blocks().name_of(s) == "turtle_egg") {
            let kind = m.kind.name();
            shared.mobs.would(shared, m, feet, 0, move |shared| crate::nature::changing::fell_on(shared, feet, Some(kind)));
        }
        // A heavy enough one coming down on farmland may trample it.
        let young = if m.baby > 0 { 0.125 } else { 1.0 };
        if rng.unit() < fall - 0.5 && attr.width * attr.width * attr.height * young > 0.512 && shared.rules.on(crate::gamerules::rule::MOB_GRIEFING) {
            if let Some(soil) = crate::farming::farmland_at(shared, (cell(m.pos.0), cell(m.pos.1), cell(m.pos.2))) {
                shared.mobs.would(shared, m, soil, shared.world.blocks().state_of("dirt").unwrap_or(0), move |shared| crate::farming::trample(shared, soil));
            }
        }
        // Landing hurts by a point for every block fallen past three, for most.
        if !m.kind.falls_softly() && !cube::full(m) {
            let ground = shared.world.block_at_resident(cell(m.pos.0), cell(m.pos.1 - 0.01), cell(m.pos.2)).map_or(crate::vitals::Landing::HARD, |s| crate::vitals::Landing::on(shared.world.blocks(), s));
            let (safe, multiplier, less) = m.kind.falls();
            let (safe, multiplier) = (m.marks.own(own::SAFE_FALL).unwrap_or(safe), m.marks.own(own::FALL_DAMAGE).unwrap_or(multiplier));
            let harm = ground.hurts(fall, safe, multiplier) - less;
            if harm > 0.0 {
                voice::thud(shared, m, harm);
                (m.harm, m.view.landed_on) = (harm, Some(ground.cause));
            }
        }
    }
    // Walking into something.
    if body.horizontal_collision && intent.speed > 0.0 && !intent.climbs {
        // What is in the way: in the cell it stands in (a door's panel) or the next one ahead.
        let y = cell(m.pos.1);
        let ahead = (m.pos.0 - f64::from(m.yaw.to_radians().sin()) * 0.6, m.pos.2 + f64::from(m.yaw.to_radians().cos()) * 0.6);
        let door_here = wooden_door(shared, cell(m.pos.0), y, cell(m.pos.2)) || wooden_door(shared, cell(m.pos.0), y + 1, cell(m.pos.2));
        let (cx, cz) = if door_here { (cell(m.pos.0), cell(m.pos.2)) } else { (cell(ahead.0), cell(ahead.1)) };
        // A villager or piglin opens a wooden door in its way (and shuts it behind it, above).
        if ways::opens_doors(m.kind) && (wooden_door(shared, cx, y, cz) || wooden_door(shared, cx, y + 1, cz)) {
            set_door(shared, (cx, y, cz), true);
            m.door = Some((cx, y, cz));
        }
        // On hard a zombie after its prey beats down a wooden door in its way; so does a
        // vindicator in a raid, on normal too.
        if (m.hunting && shared.rules.difficulty() == 3 && matches!(m.kind, Kind::Zombie | Kind::Husk | Kind::ZombieVillager | Kind::Frostbite)) || vindicator_breaks_doors(shared, m) {
            batter_door(shared, m, (cx, y, cz));
        }
        // Stuck against it: look for another way, and an idle wanderer gives up.
        if m.view.stuck >= 20 {
            m.view.stuck = 0;
            m.repath = 0;
            m.path.clear();
            if !m.hunting {
                m.target = None;
                m.wait = rng.range(10.0, 40.0) as u32;
            }
        } else {
            m.view.stuck += 1;
        }
    } else {
        m.view.stuck = 0;
    }
    m.dirty = m.pos != before;
}

/// What a creature can tell of the world round it in one tick.
struct Around<'a> {
    /// Every living creature: its id, where it is, its kind.
    bodies: &'a [(i32, (f64, f64, f64), Kind)],
    /// The players creatures may go for.
    targets: &'a [(Uuid, (f64, f64, f64))],
    sneaking: &'a std::collections::HashSet<Uuid>,
    holding: &'a [crate::players::Holding],
    in_love: &'a [(i32, (f64, f64, f64), Kind)],
    grown: &'a [((f64, f64, f64), Kind)],
    small: &'a std::collections::HashSet<i32>,
    young: &'a std::collections::HashSet<i32>,
}

/// A creature's flight from something it dreads (the game's `AvoidEntityGoal`):
/// off to a spot further from it, within sixteen blocks (seven up or down)
/// and no more than a right angle off straight away, walking, and running
/// once it is within seven blocks. It keeps on until it gets there.
fn flee(shared: &Shared, m: &mut Mob, dread: Dread, rng: &mut Rng) {
    let from = dread.from;
    let gap = |p: (f64, f64, f64)| (p.0 - from.0).powi(2) + (p.1 - from.1).powi(2) + (p.2 - from.2).powi(2);
    m.hunting = false;
    m.wait = 0;
    if m.view.flee.is_none() || m.target.is_none() {
        let Some(spot) = spot_away(shared, m, 16, 7, from, rng).filter(|&s| gap(s) >= gap(m.pos)) else { return };
        m.target = Some((spot.0, spot.2));
        m.view.goal = Some(spot);
        m.repath = 0;
        m.path.clear();
    }
    m.view.flee = Some(dread);
    m.view.speed_mod = Some(if gap(m.pos) < 49.0 { dread.sprint } else { dread.walk });
}

/// Keeps a creature that was fleeing going on to its spot at its pace, once what it fled is out of sight.
fn keep_fleeing(m: &mut Mob) {
    match m.view.flee {
        Some(d) if m.target.is_some() => m.view.speed_mod = Some(d.walk),
        _ => m.view.flee = None,
    }
}

/// A spot away from `from` (the game's `DefaultRandomPos.getPosAway`).
fn spot_away(shared: &Shared, m: &Mob, h: i32, v: i32, from: (f64, f64, f64), rng: &mut Rng) -> Option<(f64, f64, f64)> {
    spot_by(shared, m, (h, v), (m.pos.0 - from.0, m.pos.2 - from.2), std::f64::consts::FRAC_PI_2, rng)
}

/// A spot within `h` blocks across and `v` up or down, no further than `within` off a way
/// to go (the game's `DefaultRandomPos.getPosTowards`).
fn spot_by(shared: &Shared, m: &Mob, (h, v): (i32, i32), (mut ax, mut az): (f64, f64), within: f64, rng: &mut Rng) -> Option<(f64, f64, f64)> {
    let malus = path_malus(m.kind);
    let full = |x: i32, y: i32, z: i32| shared.world.block_at_resident(x, y, z).is_some_and(|s| physics::boxes_of(s) == [[0, 0, 0, 64, 64, 64]]);
    if ax == 0.0 && az == 0.0 {
        (ax, az) = (rng.unit() - 0.5, rng.unit() - 0.5);
    }
    let centre = az.atan2(ax) - std::f64::consts::FRAC_PI_2;
    let mut best: Option<((i32, i32, i32), f64)> = None;
    for _ in 0..10 {
        let angle = centre + (2.0 * rng.unit() - 1.0) * within;
        let dist = rng.unit().sqrt() * f64::from(h) * std::f64::consts::SQRT_2;
        let (xt, zt) = (-dist * angle.sin(), dist * angle.cos());
        if xt.abs() > f64::from(h) || zt.abs() > f64::from(h) {
            continue;
        }
        let yt = (rng.next() % (2 * v as u64 + 1)) as i32 - v;
        let at = ((m.pos.0 + xt).floor() as i32, (m.pos.1 + f64::from(yt)).floor() as i32, (m.pos.2 + zt).floor() as i32);
        if !full(at.0, at.1 - 1, at.2) || malus[usize::from(pathfind::type_at(&shared.world.sight(), at.0, at.1, at.2))] != 0.0 {
            continue;
        }
        let value = walk_value(shared, m, at.0, at.1, at.2);
        if best.is_none_or(|b| value > b.1) {
            best = Some((at, value));
        }
    }
    best.map(|(at, _)| (f64::from(at.0) + 0.5, f64::from(at.1), f64::from(at.2) + 0.5))
}

/// Something a creature flees: where it is, and how fast it goes from it walking and running.
#[derive(Clone, Copy, Debug)]
struct Dread {
    from: (f64, f64, f64),
    walk: f64,
    sprint: f64,
}

/// What a creature runs from, if any of it is near (the game's
/// `AvoidEntityGoal`s, with each creature's distances and speeds): the nearest.
fn dread_of(m: &Mob, bodies: &[(i32, (f64, f64, f64), Kind)], targets: &[(Uuid, (f64, f64, f64))], sneaking: &std::collections::HashSet<Uuid>) -> Option<Dread> {
    type Rule = (fn(Kind) -> bool, f64, f64, f64);
    // Creatures it flees (which, how near, walking and running speeds), and players (how near, speeds).
    let (creatures, players): (&[Rule], Option<(f64, f64, f64)>) = match m.kind {
        Kind::Creeper => (&[(|k| matches!(k, Kind::Cat | Kind::Ocelot), 6.0, 1.0, 1.2)], None),
        Kind::Skeleton | Kind::Stray | Kind::Bogged | Kind::Parched | Kind::WitherSkeleton => (&[(|k| k == Kind::Wolf, 6.0, 1.0, 1.2)], None),
        Kind::Spider | Kind::CaveSpider => (&[(|k| k == Kind::Armadillo, 6.0, 1.0, 1.2)], None),
        Kind::Rabbit if m.look != ways::KILLER => (&[(|k| k == Kind::Wolf, 10.0, 2.2, 2.2), (|k| k.hostile(), 4.0, 2.2, 2.2)], Some((8.0, 2.2, 2.2))),
        Kind::Fox => (&[(|k| matches!(k, Kind::Wolf | Kind::PolarBear), 8.0, 1.6, 1.4)], Some((16.0, 1.6, 1.4))),
        Kind::Ocelot if !m.view.quirk.trusting => (&[], Some((16.0, 0.8, 1.33))),
        // A worried panda keeps away from players and from monsters (`PandaAvoidGoal`).
        Kind::Panda if panda_is(m, "worried") && m.view.pose.is_none() => (&[(|k| k.hostile(), 4.0, 2.0, 2.0)], Some((8.0, 2.0, 2.0))),
        Kind::Cat if !m.tamed => (&[], Some((16.0, 0.8, 1.33))),
        Kind::Evoker => (&[(|k| k == Kind::Creaking, 8.0, 0.6, 1.0)], Some((8.0, 0.6, 1.0))),
        // A piglin keeps six blocks from the zombified (its brain's AVOID_ZOMBIFIED).
        Kind::Piglin => (&[(|k| k == Kind::ZombifiedPiglin, 6.0, 1.0, 1.0)], None),
        Kind::Illusioner | Kind::Pillager | Kind::Vindicator => (&[(|k| k == Kind::Creaking, 8.0, 1.0, 1.2)], None),
        Kind::WanderingTrader => (
            &[(|k| matches!(k, Kind::Zombie | Kind::Husk | Kind::Drowned | Kind::ZombieVillager | Kind::Frostbite | Kind::Vindicator | Kind::Vex), 8.0, 0.5, 0.5), (|k| matches!(k, Kind::Evoker | Kind::Illusioner), 12.0, 0.5, 0.5), (|k| k == Kind::Pillager, 15.0, 0.5, 0.5), (|k| k == Kind::Zoglin, 10.0, 0.5, 0.5)],
            None,
        ),
        // The game's `VillagerHostilesSensor` distances; it runs at its panic pace (0.5 × 1.5).
        Kind::Villager => (
            &[(|k| matches!(k, Kind::Zombie | Kind::Husk | Kind::Drowned | Kind::ZombieVillager | Kind::Frostbite | Kind::Vex), 8.0, 0.75, 0.75), (|k| matches!(k, Kind::Vindicator | Kind::Zoglin), 10.0, 0.75, 0.75), (|k| matches!(k, Kind::Evoker | Kind::Illusioner | Kind::Ravager), 12.0, 0.75, 0.75), (|k| k == Kind::Pillager, 15.0, 0.75, 0.75)],
            None,
        ),
        Kind::Phantom => (&[(|k| k == Kind::Cat, 16.0, 1.0, 1.0)], None),
        // A wild wolf keeps well away from llamas (the game's WolfAvoidEntityGoal).
        Kind::Wolf if !m.tamed => (&[(|k| matches!(k, Kind::Llama | Kind::TraderLlama), 24.0, 1.5, 1.5)], None),
        _ => return None,
    };
    // Within its distance, and three blocks up or down.
    let near = |p: (f64, f64, f64), r: f64| (p.1 - m.pos.1).abs() <= 3.0 && (p.0 - m.pos.0).powi(2) + (p.1 - m.pos.1).powi(2) + (p.2 - m.pos.2).powi(2) <= r * r;
    let d2 = |p: (f64, f64, f64)| (p.0 - m.pos.0).powi(2) + (p.1 - m.pos.1).powi(2) + (p.2 - m.pos.2).powi(2);
    let mut found: Vec<Dread> = Vec::new();
    // (How near the furthest-seen of them may be: nearly all of the others are further.)
    let widest = creatures.iter().fold(0.0f64, |a, c| a.max(c.1));
    for b in bodies.iter().filter(|b| !creatures.is_empty() && near(b.1, widest) && b.0 != m.id) {
        found.extend(creatures.iter().filter(|(which, r, ..)| which(b.2) && near(b.1, *r)).map(|&(_, _, walk, sprint)| Dread { from: b.1, walk, sprint }));
    }
    if let Some((r, walk, sprint)) = players {
        // A fox pays no heed to a player creeping up.
        let fox = m.kind == Kind::Fox;
        found.extend(targets.iter().filter(|(id, p)| near(*p, r) && !(fox && (sneaking.contains(id) || m.view.trusts.contains(id)))).map(|t| Dread { from: t.1, walk, sprint }));
    }
    if let Some((id, _)) = m.view.shun {
        found.extend(bodies.iter().filter(|b| b.0 == id && d2(b.1) < 144.0).map(|b| Dread { from: b.1, walk: 1.0, sprint: 1.0 }));
    }
    found.into_iter().min_by(|a, b| d2(a.from).total_cmp(&d2(b.from)))
}

/// What a hunter goes for: which kinds, from how far off, and how hard it bites.
type Quarry = (fn(Kind) -> bool, f64, f32);

/// What a kind of animal hunts, how far off it notices it and how hard it bites.
fn quarry_of(m: &Mob) -> Option<Quarry> {
    Some(match m.kind {
        Kind::Wolf if !m.tamed && m.baby == 0 => (|k| matches!(k, Kind::Sheep | Kind::Rabbit | Kind::Fox | Kind::Skeleton | Kind::Stray | Kind::Bogged | Kind::Parched | Kind::WitherSkeleton), 16.0, 4.0),
        Kind::Fox if m.baby == 0 => (|k| matches!(k, Kind::Chicken | Kind::Rabbit), 16.0, 2.0),
        Kind::Ocelot if m.baby == 0 => (|k| k == Kind::Chicken, 16.0, 3.0),
        Kind::Cat if !m.tamed && m.baby == 0 => (|k| k == Kind::Rabbit, 16.0, 3.0),
        Kind::PolarBear if m.baby == 0 => (|k| k == Kind::Fox, 10.0, 6.0),
        Kind::Axolotl => (|k| matches!(k, Kind::Cod | Kind::Salmon | Kind::TropicalFish | Kind::Pufferfish | Kind::Squid | Kind::GlowSquid | Kind::Tadpole | Kind::Drowned | Kind::Guardian), 8.0, 2.0),
        Kind::Frog => (|k| matches!(k, Kind::Slime | Kind::MagmaCube), 10.0, 10.0),
        _ => return None,
    })
}

/// What an animal makes up its mind to do this tick, by the game's order of
/// things: run from what it dreads, go to its mate, hunt, follow the food a
/// player holds out, keep by its parents. Otherwise it is left to wander.
#[allow(clippy::too_many_arguments)]
fn animal_mind(shared: &Shared, m: &mut Mob, around: &Around<'_>, blows: &mut Vec<Blow>, ticks: i64, rng: &mut Rng) {
    let was_going = std::mem::take(&mut m.hunting);
    m.view.speed_mod = None;
    if m.panic > 0 {
        return;
    }
    // A worried panda sits through a thunderstorm, out of the water, and does nothing else
    // (`Panda.tick`, `isScared`).
    if panda_is(m, "worried") && shared.weather() == 2 && fluid_here(shared, cell(m.pos.0), cell(m.pos.1), cell(m.pos.2)).is_none() {
        if m.view.pose.is_none() {
            shared.players.broadcast_near(frame(&SetEntityData { entity_id: m.id, entries: vec![DataEntry::Byte(PANDA_FLAGS, PANDA_SITS)] }), cell(m.pos.0), cell(m.pos.2));
        }
        // (Held a few ticks at a time, so it gets up once the thunder is over.)
        m.view.pose = Some((5, 3));
        (m.target, m.angry, m.prey) = (None, 0, None);
        m.path.clear();
        return;
    }
    // A panda with nothing to do sits, then gets up again after a while.
    if m.kind == Kind::Panda && m.target.is_none() && m.love == 0 && m.view.flee.is_none() && m.angry == 0 {
        if m.view.pose.is_none() {
            if (ticks + i64::from(m.id)).rem_euclid(200) == 0 && rng.next() % 2 == 0 {
                m.view.pose = Some((5, 100 + (rng.next() % 100) as u8));
                m.target = None;
                m.path.clear();
                shared.players.broadcast_near(frame(&SetEntityData { entity_id: m.id, entries: vec![DataEntry::Byte(PANDA_FLAGS, PANDA_SITS)] }), cell(m.pos.0), cell(m.pos.2));
                return;
            }
        } else if let Some((_, left)) = m.view.pose {
            if left > 1 {
                m.view.pose = Some((5, left - 1));
                return;
            }
            m.view.pose = None;
            shared.players.broadcast_near(frame(&SetEntityData { entity_id: m.id, entries: vec![DataEntry::Byte(PANDA_FLAGS, 0)] }), cell(m.pos.0), cell(m.pos.2));
        }
    }
    let pos = m.pos;
    let d2 = |p: (f64, f64, f64)| (p.0 - pos.0).powi(2) + (p.1 - pos.1).powi(2) + (p.2 - pos.2).powi(2);
    // Food held out draws these more than anything frightens them (a wild cat, only while it is
    // not already running off).
    let bold = match m.kind {
        Kind::Ocelot => true,
        Kind::Cat => !m.tamed && m.view.flee.is_none(),
        Kind::Rabbit | Kind::Panda => !breeding::ready(m),
        _ => false,
    };
    if bold && lure::drawn(m, around.holding, ticks, rng) {
        return;
    }
    if let Some(d) = dread_of(m, around.bodies, around.targets, around.sneaking) {
        flee(shared, m, d, rng);
        return;
    }
    keep_fleeing(m);
    if m.view.flee.is_some() {
        return;
    }
    // Animals in love within eight blocks go to each other (the game's BreedGoal),
    // and have their young after three seconds of it, close together.
    if breeding::ready(m) {
        if let Some(mate) = around.in_love.iter().filter(|l| l.0 != m.id && breeding::kinds_pair(l.2, m.kind) && d2(l.1) < 64.0).min_by(|a, b| d2(a.1).total_cmp(&d2(b.1))) {
            m.target = Some((mate.1 .0, mate.1 .2));
            m.high = mate.1 .1;
            m.hunting = true;
            m.view.speed_mod = Some(goal_speed(m.kind, Goal::Breed));
            m.view.courting = m.view.courting.saturating_add(1);
            m.view.gaze = 1;
            m.view.gaze_player = false;
            m.view.gaze_at = (mate.1 .0, mate.1 .1 + m.kind.attr().eye, mate.1 .2);
            return;
        }
    }
    m.view.courting = 0;
    if let Some((quarry, range, bite)) = quarry_of(m) {
        m.cooldown = m.cooldown.saturating_sub(1);
        let frog = m.kind == Kind::Frog;
        // (Wolves, foxes and cats take a turtle's hatchlings too, on land.)
        let hatchling = |b: &(i32, (f64, f64, f64), Kind)| b.2 == Kind::Turtle && matches!(m.kind, Kind::Wolf | Kind::Fox | Kind::Cat | Kind::Ocelot) && around.young.contains(&b.0) && !water_at(shared, cell(b.1.0), cell(b.1.1 + 0.1), cell(b.1.2));
        let found = around.bodies.iter().filter(|b| d2(b.1) < range * range && (quarry(b.2) || hatchling(b)) && (!frog || around.small.contains(&b.0))).min_by(|a, b| d2(a.1).total_cmp(&d2(b.1)));
        if let Some(&(id, at, kind)) = found {
            m.target = Some((at.0, at.2));
            m.hunting = true;
            if m.kind == Kind::Fox && matches!(kind, Kind::Chicken | Kind::Rabbit) && habits::stalks(shared, m, (id, at, kind), blows) {
                return;
            }
            // A fox pounces on what it is about to catch: close in, on the
            // ground, not already mid-jump, it leaps at its prey.
            if m.kind == Kind::Fox && m.on_ground && d2(at) < 3.0 * 3.0 {
                let away = ((at.0 - pos.0), (at.2 - pos.2));
                let far = (away.0 * away.0 + away.1 * away.1).sqrt().max(0.01);
                m.vel = (away.0 / far * 0.6, 0.55, away.1 / far * 0.6);
                m.on_ground = false;
                m.yaw = (-(at.0 - pos.0)).atan2(at.2 - pos.2).to_degrees() as f32;
            }
            // A frog's tongue reaches a little way; the rest must come up close.
            let reach = if frog { 3.0 } else { reach_of(m) + 0.4 };
            if d2(at) < reach * reach && m.cooldown == 0 {
                m.cooldown = 20;
                blows.push((id, bite, pos, ("mob_attack", Some(m.id))));
                m.yaw = (-(at.0 - pos.0)).atan2(at.2 - pos.2).to_degrees() as f32;
                let sound = match m.kind {
                    Kind::Frog => "entity.frog.eat",
                    Kind::Fox => "entity.fox.bite",
                    Kind::Axolotl => "entity.axolotl.attack",
                    _ => "",
                };
                if let Some(sound) = crate::sounds::id(sound) {
                    shared.players.broadcast_near(frame(&EntitySound { sound, source: sound_source::NEUTRAL, entity_id: m.id, volume: 1.0, pitch: 1.0 }), cell(pos.0), cell(pos.2));
                }
            }
            return;
        }
    }
    let kind = m.kind;
    if !bold && lure::drawn(m, around.holding, ticks, rng) {
        return;
    }
    // The young keep by a grown one of their kind.
    if m.baby > 0 && m.baby != ALWAYS_A_BABY && ((ticks + i64::from(m.id)).rem_euclid(10) == 0 || was_going) {
        // The game's FollowParentGoal: after the nearest grown one within eight blocks
        // (sixteen once going) until within three.
        let reach = if was_going { 256.0 } else { 64.0 };
        if let Some((at, _)) = around.grown.iter().filter(|g| g.1 == kind && d2(g.0) < reach).min_by(|a, b| d2(a.0).total_cmp(&d2(b.0))).filter(|g| d2(g.0) > 9.0) {
            m.target = Some((at.0, at.2));
            m.hunting = true;
            m.view.speed_mod = Some(goal_speed(kind, Goal::Parent));
            return;
        }
    }
    // Whatever it was going after is gone: it stops and thinks again.
    if was_going {
        m.target = None;
        m.path.clear();
        m.wait = 10 + (rng.next() % 30) as u32;
    }
    if kind == Kind::Rabbit {
        rabbit::raid(shared, m, rng);
    }
}

/// Where a creature's "mob flags" are in its entity data, and the flag for arms raised to strike.
const MOB_FLAGS: u8 = 15;
/// Where a living thing's "using its hand" (drawing a bow) is in its entity data.
const LIVING_FLAGS: u8 = 8;
const MOB_AGGRESSIVE: u8 = 4;
/// Where an enderman's open jaw is in its entity data.
const ENDERMAN_CREEPY: u8 = 17;

/// An enderman is suddenly somewhere else: a dry place to stand within 32
/// blocks, or (given `toward`) within 8 of that spot. One try; false if the
/// place it picked would not do.
fn blink(shared: &Shared, m: &mut Mob, toward: Option<(f64, f64, f64)>, rng: &mut Rng) -> bool {
    let (centre, spread) = toward.map_or((m.pos, 32.0), |p| (p, 8.0));
    let (x, z) = (cell(centre.0 + rng.range(-spread, spread)), cell(centre.2 + rng.range(-spread, spread)));
    let top = cell(centre.1) + 8;
    let Some(y) = (top - 40..=top).rev().find(|&y| firm(shared, x, y - 1, z)) else { return false };
    if !(0..3).all(|d| passable(shared, x, y + d, z)) || fluid_here(shared, x, y, z).is_some() || fluid_here(shared, x, y - 1, z).is_some() {
        return false;
    }
    let from = m.pos;
    m.pos = (f64::from(x) + 0.5, f64::from(y), f64::from(z) + 0.5);
    crate::happen::later(crate::happen::Of::Blink, || about![m.id, from.0, from.1, from.2, m.pos.0, m.pos.1, m.pos.2]);
    crate::vibrations::emit(shared, "teleport", from, crate::vibrations::Who::Creature(m.id));
    m.vel = (0.0, 0.0, 0.0);
    m.fall = 0.0;
    m.path.clear();
    m.target = None;
    m.sent = m.pos;
    for at in [from, m.pos] {
        if let Some(sound) = crate::sounds::id("entity.enderman.teleport") {
            shared.players.broadcast_near(frame(&titan_protocol::packets::play::Sound { sound, source: sound_source::HOSTILE, pos: at, volume: 1.0, pitch: 1.0 }), cell(at.0), cell(at.2));
        }
        crate::particles::show(shared, "portal", (at.0, at.1 + 1.4, at.2), (0.3, 0.9, 0.3), 0.5, 32);
    }
    shared.players.broadcast_near(frame(&EntityPositionSync { entity_id: m.id, x: m.pos.0, y: m.pos.1, z: m.pos.2, yaw: m.yaw, pitch: 0.0, head_yaw: m.yaw, on_ground: true }), cell(m.pos.0), cell(m.pos.2));
    true
}

/// A stack with its count changed.
fn with_count(stack: &[u8], count: u32) -> Option<Vec<u8>> {
    let one = crate::drops::with_count_one(stack)?;
    let mut out = Vec::new();
    let mut v = count;
    while v >= 0x80 {
        out.push((v & 0x7F) as u8 | 0x80);
        v >>= 7;
    }
    out.push(v as u8);
    out.extend_from_slice(&one[1..]);
    Some(out)
}

/// The contents of a chest or barrel, made empty if it has none yet.
fn chest_contents(shared: &Shared, pos: (i32, i32, i32)) -> Option<Vec<Vec<u8>>> {
    let entities = shared.world.entities();
    if entities.chest(pos).is_none() {
        let name = shared.world.block_at_resident(pos.0, pos.1, pos.2).map(|s| shared.world.blocks().name_of(s))?;
        if !(name.ends_with("chest") || name == "barrel") || name == "ender_chest" {
            return None;
        }
        entities.create_box(pos, 27);
    }
    entities.chest(pos)
}

/// Puts what it can of `stack` into `slots`: onto stacks of the same item first, then into
/// empty slots. Returns what is left over.
fn deposit(slots: &mut [Vec<u8>], stack: Vec<u8>) -> Option<Vec<u8>> {
    let mut left = stack;
    let item = crate::container::item_of(&left);
    for slot in slots.iter_mut().filter(|s| crate::container::item_of(s) == item && item.is_some()) {
        let room = crate::drops::count_of(&left);
        // As much as fits on this stack.
        for n in (1..=room).rev() {
            let part = with_count(&left, n)?;
            if let Some(merged) = crate::drops::merged(slot, &part) {
                *slot = merged;
                if n == room {
                    return None;
                }
                left = with_count(&left, room - n)?;
                break;
            }
        }
    }
    if let Some(empty) = slots.iter_mut().find(|s| crate::container::item_of(s).is_none()) {
        *empty = left;
        return None;
    }
    Some(left)
}

/// What a villager can tell of its village in one tick.
struct Village<'a> {
    beds: &'a mut std::collections::HashSet<(i32, i32, i32)>,
    claimed: &'a mut std::collections::HashSet<(i32, i32, i32)>,
    golems: &'a [(f64, f64, f64)],
    villagers: &'a [(f64, f64, f64)],
}

/// Where a villager lies in its bed (`head`), and the bed's facing turned into the way it lies.
fn in_bed(head: (i32, i32, i32)) -> (f64, f64, f64) {
    (f64::from(head.0) + 0.5, f64::from(head.1) + 0.5625, f64::from(head.2) + 0.5)
}

/// A villager lies down in its bed, or gets up.
fn set_asleep(shared: &Shared, m: &mut Mob, asleep: bool) {
    let Some(head) = m.bed else { return };
    m.asleep = asleep;
    m.target = None;
    m.path.clear();
    if asleep {
        m.pos = in_bed(head);
        m.view.slept = Some(shared.world_ticks());
        crate::farming::take_bed(shared, head);
    } else {
        crate::farming::leave_bed(shared, head);
        m.pos.1 = f64::from(head.1) + 0.5625;
    }
    // The pose (2 asleep, 0 standing) and the bed it lies in.
    let entries = vec![DataEntry::Pose(if asleep { 2 } else { 0 }), DataEntry::SleepingAt(asleep.then_some(head))];
    shared.players.broadcast_near(frame(&SetEntityData { entity_id: m.id, entries }), head.0, head.2);
    shared.players.broadcast_near(frame(&EntityPositionSync { entity_id: m.id, x: m.pos.0, y: m.pos.1, z: m.pos.2, yaw: m.yaw, pitch: 0.0, head_yaw: m.yaw, on_ground: true }), head.0, head.2);
    m.sent = m.pos;
}

/// The nearest block round a spot that passes `test`, searching so far across and four up and down.
fn nearest_block(shared: &Shared, at: (i32, i32, i32), reach: i32, test: impl Fn(&'static str, u16, (i32, i32, i32)) -> bool) -> Option<(i32, i32, i32)> {
    let blocks = shared.world.blocks();
    let mut best: Option<(i32, (i32, i32, i32))> = None;
    // (All of them at once: asked for one by one, some ten thousand blocks take milliseconds.)
    let all = shared.world.box_resident((at.0 - reach, at.1 - 4, at.2 - reach), (at.0 + reach, at.1 + 4, at.2 + reach));
    let wide = (2 * reach + 1) as usize;
    for dy in -4..=4 {
        for dz in -reach..=reach {
            for dx in -reach..=reach {
                let far = dx * dx + dy * dy + dz * dz;
                if best.is_some_and(|b| b.0 <= far) {
                    continue;
                }
                let pos = (at.0 + dx, at.1 + dy, at.2 + dz);
                let Some(state) = all[(((dy + 4) as usize) * wide + (dz + reach) as usize) * wide + (dx + reach) as usize] else { continue };
                if test(blocks.name_of(state), state, pos) {
                    best = Some((far, pos));
                }
            }
        }
    }
    best.map(|b| b.1)
}

/// A villager's day, as the game's schedule has it: up and about in the
/// morning, at its workstation from 2000 to 9000, gathered at the village bell
/// till 11000, and from 12000 in its bed till morning. A bell heard sends it
/// home to hide. Returns whether it has somewhere to be (otherwise it wanders).
/// How far (squared) a creature at `pos` is from the middle of the block `p`.
fn gap(pos: (f64, f64, f64), p: (i32, i32, i32)) -> f64 {
    (f64::from(p.0) + 0.5 - pos.0).powi(2) + (f64::from(p.2) + 0.5 - pos.2).powi(2) + (f64::from(p.1) - pos.1).powi(2)
}

/// A villager makes for a block, and mills about once within `near` of it.
fn head_to(m: &mut Mob, to: (i32, i32, i32), near: f64, ticks: i64, rng: &mut Rng) {
    if gap(m.pos, to) > near * near {
        // (The height it makes for.)
        m.high = f64::from(to.1);
        if m.target.is_none() || ticks % 40 == 0 {
            m.target = Some((f64::from(to.0) + 0.5, f64::from(to.2) + 0.5));
        }
        m.hunting = true;
    } else {
        m.hunting = false;
        if m.target.is_none() && m.wait == 0 {
            m.wait = 40 + (rng.next() % 80) as u32;
        }
    }
}

fn villager_mind(shared: &Shared, m: &mut Mob, village: &mut Village<'_>, ticks: i64, rng: &mut Rng) -> bool {
    // Whether it is its hour to rest, by the game's schedule for villagers (one for the grown, one for the small).
    let activity = crate::environment::word(shared, if m.baby != 0 { "gameplay/baby_villager_activity" } else { "gameplay/villager_activity" }, Some((cell(m.pos.0), cell(m.pos.1), cell(m.pos.2))));
    let night = activity == "rest";
    let time = shared.day_time();
    m.gossip = m.gossip.saturating_sub(1);
    if let Some(d) = m.view.dealings.as_mut() {
        d.fade(shared.world_ticks());
    }
    let here = (cell(m.pos.0), cell(m.pos.1), cell(m.pos.2));
    let blocks = shared.world.blocks();
    // Its bed, if it is still a bed.
    if let Some(bed) = m.bed {
        if !shared.world.block_at_resident(bed.0, bed.1, bed.2).is_none_or(|s| blocks.name_of(s).ends_with("_bed")) {
            village.beds.remove(&bed);
            m.bed = None;
            if m.asleep {
                m.asleep = false;
                shared.players.broadcast_near(frame(&SetEntityData { entity_id: m.id, entries: vec![DataEntry::Pose(0), DataEntry::SleepingAt(None)] }), here.0, here.2);
            }
        }
    }
    if m.asleep {
        // Morning, or something hurt it: up it gets.
        if !night || m.panic > 0 || m.hurt > 0 {
            set_asleep(shared, m, false);
        } else {
            m.vel = (0.0, 0.0, 0.0);
            return true;
        }
    }
    if m.panic > 0 {
        return false;
    }
    jobs::gathers(shared, m);
    jobs::settle(shared, m, village, rng);
    // Hiding from a bell's warning: home to its bed (or just stay put).
    if m.hide > 0 {
        m.hide -= 1;
        match m.bed {
            Some(bed) if gap(m.pos, bed) > 2.0 => {
                m.target = Some((f64::from(bed.0) + 0.5, f64::from(bed.2) + 0.5));
                m.hunting = true;
            }
            _ => {
                m.target = None;
                m.wait = 10;
            }
        }
        return true;
    }
    if m.baby > 0 {
        return false;
    }
    if night {
        if let Some(bed) = m.bed {
            if gap(m.pos, bed) < 2.5 {
                set_asleep(shared, m, true);
            } else {
                head_to(m, bed, 0.5, ticks, rng);
            }
            return true;
        }
        return false;
    }
    if jobs::goes_to_site(shared, m, &activity, rng) {
        return true;
    }
    match time {
        2_000..9_000 => {
            if jobs::works(shared, m, ticks, rng) {
                return true;
            }
        }
        9_000..11_000 => {
            if let Some(bell) = m.meet {
                head_to(m, bell, 4.0, ticks, rng);
                return true;
            }
        }
        _ => {}
    }
    let _ = (village.golems, village.villagers);
    false
}

/// Once a second: villagers with food to spare and a free bed near have a
/// baby, and villagers who have slept call up an iron golem when frightened
/// or chatting together with none about.
fn villages(shared: &Shared, list: &mut Vec<Mob>, beds: &mut std::collections::HashSet<(i32, i32, i32)>, ticks: i64, rng: &mut Rng) {
    jobs::share_out(shared, list);
    jobs::hand_round(shared, list);
    // Breeding: two grown villagers within eight blocks, each with twelve food points, rested.
    let willing: Vec<usize> = (0..list.len()).filter(|&i| {
        let m = &list[i];
        m.kind == Kind::Villager && m.dead == 0 && m.baby == 0 && jobs::well_fed(m) && m.rest == 0 && !m.asleep
    }).collect();
    let mut babies = Vec::new();
    let mut used = std::collections::HashSet::new();
    for (n, &i) in willing.iter().enumerate() {
        if used.contains(&i) {
            continue;
        }
        let at = list[i].pos;
        let Some(&j) = willing[n + 1..].iter().find(|&&j| !used.contains(&j) && (list[j].pos.0 - at.0).powi(2) + (list[j].pos.2 - at.2).powi(2) < 64.0) else { continue };
        // A free bed for the baby, that they can get to.
        let Some(bed) = jobs::free_bed(shared, &list[i], beds) else { continue };
        beds.insert(bed);
        used.insert(i);
        used.insert(j);
        for k in [i, j] {
            jobs::eats(&mut list[k]);
            list[k].rest = 6_000;
            // Hearts.
            shared.players.broadcast_near(frame(&EntityEvent { entity_id: list[k].id, event: 12 }), cell(list[k].pos.0), cell(list[k].pos.2));
        }
        babies.push((at, bed));
    }
    for (at, bed) in babies {
        let mut baby = make(shared, Kind::Villager, at, None, rng);
        baby.baby = GROW_TICKS;
        baby.bed = Some(bed);
        baby.look = shared.world.villager_kind_at(cell(at.0), cell(at.1), cell(at.2));
        shared.players.broadcast(frame(&SetEntityData { entity_id: baby.id, entries: vec![DataEntry::Bool(BABY, true)] }));
        show_villager(shared, &baby);
        list.push(baby);
    }
    // Golems, as the game's `spawnGolemIfNeeded`: a villager wants one if it has slept within
    // the last day and sees no golem within sixteen blocks. One panicking asks every five
    // seconds and needs three such (itself among them) within ten blocks; two chatting (within
    // two blocks, each at most once a minute) need five.
    let now = shared.world_ticks();
    let grown: Vec<(usize, (f64, f64, f64))> = list.iter().enumerate().filter(|(_, m)| m.kind == Kind::Villager && m.dead == 0 && m.baby == 0 && !m.asleep).map(|(i, m)| (i, m.pos)).collect();
    let golems: Vec<(f64, f64, f64)> = list.iter().filter(|m| m.kind == Kind::IronGolem && m.dead == 0).map(|m| m.pos).collect();
    let wants = |m: &Mob| m.view.slept.is_some_and(|t| now - t < 24_000) && !golems.iter().any(|g| (g.0 - m.pos.0).abs() <= 16.0 && (g.2 - m.pos.2).abs() <= 16.0 && (g.1 - m.pos.1).abs() <= 16.0);
    let mut called: Option<(f64, f64, f64)> = None;
    let mut chats: Vec<(usize, usize)> = Vec::new();
    for &(i, at) in &grown {
        let m = &list[i];
        let agree = |needed: usize| grown.iter().filter(|(k, p)| (p.0 - at.0).abs() <= 10.3 && (p.2 - at.2).abs() <= 10.3 && (p.1 - at.1).abs() <= 11.95 && wants(&list[*k])).take(5).count() >= needed;
        if (m.panic > 0 || m.view.flee.is_some()) && ticks % 100 == 0 && wants(m) && agree(3) {
            called = Some(at);
            break;
        }
        if m.gossip > 0 || m.panic > 0 {
            continue;
        }
        if let Some(&(j, _)) = grown.iter().find(|(j, p)| *j != i && list[*j].gossip == 0 && list[*j].panic == 0 && !chats.iter().any(|c| c.0 == *j || c.1 == *j) && (p.0 - at.0).powi(2) + (p.1 - at.1).powi(2) + (p.2 - at.2).powi(2) <= 4.0) {
            if chats.iter().any(|c| c.0 == i || c.1 == i) {
                continue;
            }
            chats.push((i, j));
            if wants(m) && agree(5) {
                called = Some(at);
            }
        }
    }
    for (i, j) in chats {
        list[i].gossip = 1200;
        list[j].gossip = 1200;
        repute::tell(list, j, i, rng);
    }
    if let Some(at) = called {
        // Ten tries at somewhere to stand within eight blocks across and six up or down.
        let spot = (0..10).find_map(|_| {
            let (x, z) = (cell(at.0) + (rng.next() % 17) as i32 - 8, cell(at.2) + (rng.next() % 17) as i32 - 8);
            let y = (cell(at.1) - 6..=cell(at.1) + 6).rev().find(|&y| firm(shared, x, y - 1, z) && passable(shared, x, y, z) && passable(shared, x, y + 1, z) && passable(shared, x, y + 2, z))?;
            Some((f64::from(x) + 0.5, f64::from(y), f64::from(z) + 0.5))
        });
        if let Some(spot) = spot {
            let mut golem = make(shared, Kind::IronGolem, spot, None, rng);
            golem.home = Some((cell(spot.0) >> 4, cell(spot.2) >> 4));
            list.push(golem);
        }
    }
}

/// Sets a creature on fire for so many ticks (or keeps it burning that long).
fn set_alight(shared: &Shared, m: &mut Mob, ticks: u16) {
    if m.kind.attr().fireproof {
        return;
    }
    // (Marked first: the flags sent are read from it.)
    let ticks = m.marks.own(own::BURNING_TIME).map_or(ticks, |share| (f64::from(ticks) * share).ceil() as u16);
    let lit = m.burning == 0 && ticks > 0;
    m.burning = m.burning.max(ticks);
    if lit {
        shared.players.broadcast_near(frame(&SetEntityData { entity_id: m.id, entries: vec![DataEntry::Byte(0, flags(m))] }), cell(m.pos.0), cell(m.pos.2));
    }
}

/// A guardian's laser, the game's `GuardianAttackGoal`: it stops still and looks at
/// its target; ten ticks on the laser shows on them, and once it has been on them
/// four seconds (an elder's, three) it hurts, magic that armour does not stop (1,
/// 3 on hard, 2 more from an elder) and then its own blow. Losing sight of them, or
/// (all but an elder) having them within three blocks, ends it.
fn guardian_beam(shared: &Shared, m: &mut Mob, id: Uuid, creature: Option<i32>, p: (f64, f64, f64), damage: f32) -> bool {
    let elder = m.kind == Kind::ElderGuardian;
    m.target = None;
    m.path.clear();
    let d3 = (p.0 - m.pos.0).powi(2) + (p.1 - m.pos.1).powi(2) + (p.2 - m.pos.2).powi(2);
    let eye = (m.pos.0, m.pos.1 + m.kind.attr().eye, m.pos.2);
    if (!elder && d3 <= 9.0) || !in_sight(shared, eye, (p.0, p.1 + 1.62, p.2)) {
        if m.view.beam.is_some() {
            guardian_beam_off(shared, m);
        }
        return false;
    }
    m.yaw = (-(p.0 - m.pos.0)).atan2(p.2 - m.pos.2).to_degrees() as f32;
    let t = m.view.beam.map_or(-10, |t| t + 1);
    m.view.beam = Some(t);
    if t == 0 {
        if let Some(target) = creature.or_else(|| shared.players.entity_id_of(id)) {
            shared.players.broadcast_near(frame(&SetEntityData { entity_id: m.id, entries: vec![DataEntry::Int(GUARDIAN_TARGET, target)] }), cell(m.pos.0), cell(m.pos.2));
            shared.players.broadcast_near(frame(&EntityEvent { entity_id: m.id, event: 21 }), cell(m.pos.0), cell(m.pos.2));
        }
    } else if t >= if elder { 60 } else { 80 } {
        let magic = 1.0 + if shared.rules.difficulty() == 3 { 2.0 } else { 0.0 } + if elder { 2.0 } else { 0.0 };
        shared.players.harm_player_by(id, shared.rules.monster_damage(magic), "indirect_magic", m.id);
        shared.players.hit_player(id, shared.rules.monster_damage(damage), m.id, (0.0, 0.0));
        guardian_beam_off(shared, m);
        return true;
    }
    false
}

/// Whether the wither has its armour on: at half its health or less, when arrows glance off it.
fn wither_armoured(m: &Mob) -> bool {
    m.kind == Kind::Wither && m.charge == 0 && m.health <= WITHER_HEALTH / 2.0
}

/// Whether a creature can be harmed by the wither (the game's `wither_friends` are not:
/// the undead).
fn withers_foe(kind: Kind) -> bool {
    !matches!(kind, Kind::Wither | Kind::Zombie | Kind::Husk | Kind::Drowned | Kind::ZombieVillager | Kind::ZombifiedPiglin | Kind::Zoglin | Kind::Skeleton | Kind::Stray | Kind::WitherSkeleton | Kind::Bogged | Kind::Parched | Kind::Phantom | Kind::SkeletonHorse | Kind::ZombieHorse | Kind::Giant | Kind::Frostbite | Kind::ZombieNautilus | Kind::CamelHusk)
}

/// Where one of the wither's heads is: 0 the middle, 1 and 2 the sides.
fn wither_head(m: &Mob, head: usize) -> (f64, f64, f64) {
    if head == 0 {
        return (m.pos.0, m.pos.1 + 3.0, m.pos.2);
    }
    let angle = f64::from(m.yaw + 180.0 * (head as f32 - 1.0)).to_radians();
    (m.pos.0 + angle.cos() * 1.3, m.pos.1 + 2.2, m.pos.2 + angle.sin() * 1.3)
}

/// The wither's heads, after its middle one has done its part (`WitherBoss.customServerAiStep`).
/// Each side head looks again every half to one second: one with a target shoots it (and
/// waits two to three seconds), letting it go past thirty blocks or out of sight; one
/// without picks anyone within twenty blocks across and eight up or down but the undead;
/// on normal and hard, one idle for sixteen looks fires at a random spot near. A second
/// after it was hurt, it breaks every block round it but the few it cannot.
fn wither_heads(shared: &Shared, m: &mut Mob, bodies: &[(i32, (f64, f64, f64), Kind)], ticks: i64, rng: &mut Rng) {
    let shoot = |m: &Mob, head: usize, at: (f64, f64, f64)| {
        shared.players.broadcast_near(frame(&titan_protocol::packets::play::LevelEvent { event: 1024, pos: (cell(m.pos.0), cell(m.pos.1), cell(m.pos.2)), data: 0 }), cell(m.pos.0), cell(m.pos.2));
        shared.shots.fire(shared, crate::shots::Kind::WitherSkull, m.id, wither_head(m, head), at, None);
    };
    // Where a target is now: a player (by entity id) or a creature.
    let where_is = |id: i32| -> Option<(f64, f64, f64)> {
        shared.players.target_by_entity(id).map(|(_, p)| (p.0, p.1 + 0.9, p.2)).or_else(|| bodies.iter().find(|b| b.0 == id && withers_foe(b.2)).map(|b| (b.1 .0, b.1 .1 + b.2.attr().height * 0.5, b.1 .2)))
    };
    for i in 0..2 {
        if ticks < m.view.head_next[i] {
            continue;
        }
        m.view.head_next[i] = ticks + 10 + (rng.next() % 10) as i64;
        if shared.rules.difficulty() >= 2 {
            m.view.head_idle[i] += 1;
            if m.view.head_idle[i] > 15 {
                let at = (m.pos.0 + rng.range(-10.0, 10.0), m.pos.1 + rng.range(-5.0, 5.0), m.pos.2 + rng.range(-10.0, 10.0));
                shoot(m, i + 1, at);
                m.view.head_idle[i] = 0;
            }
        }
        let head = wither_head(m, i + 1);
        if m.view.heads[i] > 0 {
            let target = where_is(m.view.heads[i]).filter(|p| (p.0 - m.pos.0).powi(2) + (p.1 - m.pos.1).powi(2) + (p.2 - m.pos.2).powi(2) <= 900.0 && in_sight(shared, head, *p));
            match target {
                Some(at) => {
                    shoot(m, i + 1, at);
                    m.view.head_next[i] = ticks + 40 + (rng.next() % 20) as i64;
                    m.view.head_idle[i] = 0;
                }
                None => {
                    m.view.heads[i] = 0;
                    shared.players.broadcast_near(frame(&SetEntityData { entity_id: m.id, entries: vec![DataEntry::Int(WITHER_TARGETS[i + 1], 0)] }), cell(m.pos.0), cell(m.pos.2));
                }
            }
            continue;
        }
        let near = |p: (f64, f64, f64)| (p.0 - m.pos.0).abs() <= 20.45 && (p.2 - m.pos.2).abs() <= 20.45 && p.1 > m.pos.1 - 8.0 && p.1 < m.pos.1 + 11.5;
        let mut choices: Vec<i32> = shared.players.targets().into_iter().filter(|(_, p)| near(*p)).filter_map(|(id, _)| shared.players.entity_id_of(id)).collect();
        choices.extend(bodies.iter().filter(|b| b.0 != m.id && withers_foe(b.2) && near(b.1)).map(|b| b.0));
        if !choices.is_empty() {
            let pick = choices[(rng.next() % choices.len() as u64) as usize];
            m.view.heads[i] = pick;
            shared.players.broadcast_near(frame(&SetEntityData { entity_id: m.id, entries: vec![DataEntry::Int(WITHER_TARGETS[i + 1], pick)] }), cell(m.pos.0), cell(m.pos.2));
        }
    }
    // The middle head looks at its own target.
    let middle = m.prey.and_then(|p| shared.players.entity_id_of(p)).filter(|_| m.hunting).unwrap_or(0);
    if middle != m.view.head_shown {
        m.view.head_shown = middle;
        shared.players.broadcast_near(frame(&SetEntityData { entity_id: m.id, entries: vec![DataEntry::Int(WITHER_TARGETS[0], middle)] }), cell(m.pos.0), cell(m.pos.2));
    }
    if m.view.break_in > 0 {
        m.view.break_in -= 1;
        if m.view.break_in == 0 && shared.rules.on(crate::gamerules::rule::MOB_GRIEFING) {
            let blocks = shared.world.blocks();
            // (Heard once, however many blocks go.)
            let broke = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
            let (x0, y0, z0) = (cell(m.pos.0), cell(m.pos.1), cell(m.pos.2));
            for x in x0 - 1..=x0 + 1 {
                for y in y0..=y0 + 3 {
                    for z in z0 - 1..=z0 + 1 {
                        let Some(state) = shared.world.block_at_resident(x, y, z) else { continue };
                        let name = blocks.name_of(state);
                        if blocks.is_air(state) || wither_immune(name) || blocks.liquid_of(state).is_some() {
                            continue;
                        }
                        let broke = broke.clone();
                        shared.mobs.would(shared, m, (x, y, z), 0, move |shared| {
                            if shared.edit_block((x, y, z), 0).is_ok() {
                                crate::building::let_fall(shared, (x, y, z), state);
                                if !broke.swap(true, std::sync::atomic::Ordering::Relaxed) {
                                    shared.players.broadcast_near(frame(&titan_protocol::packets::play::LevelEvent { event: 1022, pos: (x0, y0, z0), data: 0 }), x0, z0);
                                }
                            }
                        });
                    }
                }
            }
        }
    }
}

/// The blocks the wither cannot break (the game's `wither_immune`).
fn wither_immune(name: &str) -> bool {
    matches!(name, "barrier" | "bedrock" | "end_portal" | "end_portal_frame" | "end_gateway" | "command_block" | "repeating_command_block" | "chain_command_block" | "structure_block" | "jigsaw" | "moving_piston" | "light" | "reinforced_deepslate" | "test_block" | "test_instance_block")
}

/// The wither's flight with a target (the game's `WitherBoss.aiStep`): it climbs till it is
/// five blocks over them (level with them once armoured), and makes for them across till
/// within three blocks.
fn fly_wither(shared: &Shared, m: &mut Mob) {
    let before = m.pos;
    let target = m.target.map(|(x, z)| (x, m.high, z));
    let mut vel = (m.vel.0, m.vel.1 * 0.6, m.vel.2);
    if let Some(t) = target {
        if m.pos.1 < t.1 || (!wither_armoured(m) && m.pos.1 < t.1 + 5.0) {
            let up = vel.1.max(0.0);
            vel.1 = up + 0.3 - up * 0.6;
        }
        let (dx, dz) = (t.0 - m.pos.0, t.2 - m.pos.2);
        let across = (dx * dx + dz * dz).sqrt();
        if across * across > 9.0 {
            vel.0 += dx / across * 0.3 - vel.0 * 0.6;
            vel.2 += dz / across * 0.3 - vel.2 * 0.6;
        }
    }
    if vel.0 * vel.0 + vel.2 * vel.2 > 0.05 {
        m.yaw = (vel.2.atan2(vel.0).to_degrees() - 90.0) as f32;
    }
    let a = m.kind.attr();
    let world = physics::World { shared, on_lava: false };
    let build = physics::Build { width: a.width, height: a.height, step: 0.0, jump: 0.0, gravity: 0.0, on_lava: false, low: false, feel: Default::default() };
    let mut body = physics::Body { pos: m.pos, vel, on_ground: false, ..Default::default() };
    physics::move_body(&world, &mut body, &build);
    m.pos = body.pos;
    m.vel = (body.vel.0 * 0.91, body.vel.1 * 0.98, body.vel.2 * 0.91);
    m.on_ground = false;
    m.dirty = m.pos != before;
}

/// The warden takes a pose for so many ticks, holding still in it.
fn warden_pose(shared: &Shared, m: &mut Mob, pose: u8, ticks: u8) {
    m.view.pose = Some((pose, ticks));
    m.target = None;
    m.path.clear();
    shared.players.broadcast_near(frame(&SetEntityData { entity_id: m.id, entries: vec![DataEntry::Pose(i32::from(pose))] }), cell(m.pos.0), cell(m.pos.2));
}

/// Whether a ravager stands still: biting, stunned or roaring (the game's `isImmobile`).
fn ravager_still(m: &Mob) -> bool {
    m.view.bite > 0 || m.view.stunned > 0 || m.view.roar > 0
}

/// A ravager bites: its jaws open (the game's entity event 4), and it stands still half a second.
fn ravager_bites(shared: &Shared, m: &mut Mob) {
    m.view.bite = 10;
    shared.players.broadcast_near(frame(&EntityEvent { entity_id: m.id, event: 4 }), cell(m.pos.0), cell(m.pos.2));
    if let Some(sound) = crate::sounds::id("entity.ravager.attack") {
        shared.players.broadcast_near(frame(&EntitySound { sound, source: sound_source::HOSTILE, entity_id: m.id, volume: 1.0, pitch: 1.0 }), cell(m.pos.0), cell(m.pos.2));
    }
}

/// A ravager's own ways each tick (the game's `Ravager.aiStep`): it tramples the leaves
/// it walks into (game rule allowing), jumping where there were none; its bite and stun
/// wear off, and once out of a stun it roars, a second later hurting everything within
/// four blocks but illagers for six and throwing creatures back.
fn ravager_tick(shared: &Shared, m: &mut Mob, rng: &mut Rng) {
    if m.view.bumped && shared.rules.on(crate::gamerules::rule::MOB_GRIEFING) {
        let a = m.kind.attr();
        let (lo, hi) = ((m.pos.0 - a.width / 2.0 - 0.2, m.pos.1 - 0.2, m.pos.2 - a.width / 2.0 - 0.2), (m.pos.0 + a.width / 2.0 + 0.2, m.pos.1 + a.height + 0.2, m.pos.2 + a.width / 2.0 + 0.2));
        let blocks = shared.world.blocks();
        let mut broke = false;
        for x in cell(lo.0)..=cell(hi.0) {
            for y in cell(lo.1)..=cell(hi.1) {
                for z in cell(lo.2)..=cell(hi.2) {
                    let Some(state) = shared.world.block_at_resident(x, y, z) else { continue };
                    let name = blocks.name_of(state);
                    if name.ends_with("_leaves") {
                        broke = true;
                        shared.mobs.would(shared, m, (x, y, z), 0, move |shared| {
                            if shared.edit_block((x, y, z), 0).is_ok() {
                                shared.players.broadcast_near(frame(&titan_protocol::packets::play::LevelEvent { event: 2001, pos: (x, y, z), data: i32::from(state) }), x, z);
                                crate::building::let_fall(shared, (x, y, z), state);
                            }
                        });
                    }
                }
            }
        }
        if !broke && m.on_ground {
            m.vel.1 = 0.42;
            m.on_ground = false;
        }
    }
    // What grows on farmland it walks through is trodden down.
    if shared.rules.on(crate::gamerules::rule::MOB_GRIEFING) {
        let (half, high) = (m.kind.attr().width / 2.0 - 1.0e-5, m.kind.attr().height);
        for x in cell(m.pos.0 - half)..=cell(m.pos.0 + half) {
            for y in cell(m.pos.1 + 1.0e-5)..=cell(m.pos.1 + high) {
                for z in cell(m.pos.2 - half)..=cell(m.pos.2 + half) {
                    if matches!(block_here(shared, x, y, z), "wheat" | "carrots" | "potatoes" | "beetroots" | "torchflower_crop" | "pitcher_crop") {
                        shared.mobs.would(shared, m, (x, y, z), 0, move |shared| {
                            if let Some(state) = shared.world.block_at_resident(x, y, z) {
                                crate::building::smash(shared, (x, y, z), state);
                            }
                        });
                    }
                }
            }
        }
    }
    m.view.bite = m.view.bite.saturating_sub(1);
    if m.view.stunned > 0 {
        m.view.stunned -= 1;
        if rng.next() % 6 == 0 {
            crate::particles::show(shared, "entity_effect", (m.pos.0, m.pos.1 + m.kind.attr().height - 0.3, m.pos.2), (0.3, 0.0, 0.3), 0.0, 1);
        }
        if m.view.stunned == 0 {
            m.view.roar = 20;
            crate::vibrations::emit(shared, "entity_action", m.pos, crate::vibrations::Who::Creature(m.id));
            if let Some(sound) = crate::sounds::id("entity.ravager.roar") {
                shared.players.broadcast_near(frame(&EntitySound { sound, source: sound_source::HOSTILE, entity_id: m.id, volume: 1.0, pitch: 1.0 }), cell(m.pos.0), cell(m.pos.2));
            }
        }
    }
    if m.view.roar > 0 {
        m.view.roar -= 1;
        if m.view.roar == 10 {
            let a = m.kind.attr();
            let near = |p: (f64, f64, f64), w: f64, h: f64| (p.0 - m.pos.0).abs() < a.width / 2.0 + 4.0 + w / 2.0 && (p.2 - m.pos.2).abs() < a.width / 2.0 + 4.0 + w / 2.0 && p.1 < m.pos.1 + a.height + 4.0 && m.pos.1 - 4.0 < p.1 + h;
            for (id, p) in shared.players.targets() {
                if near(p, 0.6, 1.8) {
                    shared.players.hit_player(id, shared.rules.monster_damage(6.0), m.id, (0.0, 0.0));
                }
            }
            m.view.roared = true;
            shared.players.broadcast_near(frame(&EntityEvent { entity_id: m.id, event: 69 }), cell(m.pos.0), cell(m.pos.2));
        }
    }
}

/// A wolf's own ways each tick: it begs, head on one side, at a player within eight
/// blocks holding a bone or wolf food, for two to four seconds at a time (the game's
/// `BegGoal`); and once out of water and on the ground it shakes itself dry.
fn wolf_tick(shared: &Shared, m: &mut Mob, holding: &[crate::players::Holding], rng: &mut Rng) {
    let d2 = |p: (f64, f64, f64)| (p.0 - m.pos.0).powi(2) + (p.1 - m.pos.1).powi(2) + (p.2 - m.pos.2).powi(2);
    let tempting = holding.iter().filter(|h| d2(h.1) < 64.0 && h.2.iter().flatten().any(|item| *item == "bone" || wolf_food(item).is_some())).min_by(|a, b| d2(a.1).total_cmp(&d2(b.1)));
    let begging = m.view.beg > 0;
    match tempting {
        Some(h) if m.angry == 0 && !m.hunting => {
            if m.view.beg == 0 {
                m.view.beg = 40 + (rng.next() % 40) as u16;
            }
            m.view.beg -= 1;
            m.view.gaze = 2;
            m.view.gaze_player = false;
            m.view.gaze_at = (h.1 .0, h.1 .1 + 1.62, h.1 .2);
        }
        _ => m.view.beg = 0,
    }
    if begging != (m.view.beg > 0) {
        shared.players.broadcast_near(frame(&SetEntityData { entity_id: m.id, entries: vec![DataEntry::Bool(WOLF_INTERESTED, m.view.beg > 0)] }), cell(m.pos.0), cell(m.pos.2));
    }
    if water_at(shared, cell(m.pos.0), cell(m.pos.1), cell(m.pos.2)) {
        m.view.wet = true;
    } else if m.view.wet && m.on_ground {
        m.view.wet = false;
        shared.players.broadcast_near(frame(&EntityEvent { entity_id: m.id, event: 8 }), cell(m.pos.0), cell(m.pos.2));
    }
}

/// What a guardian shows of itself each tick: its spikes drawn in while it swims
/// somewhere; and an elder's curse, every minute, of mining fatigue III for five
/// minutes on the players within fifty blocks not already well cursed, who see its
/// face for it (the game's `ElderGuardian.customServerAiStep`).
fn guardian_tick(shared: &Shared, m: &mut Mob, targets: &[(Uuid, (f64, f64, f64))], ticks: i64) {
    let moving = m.view.beam.is_none() && (m.target.is_some() || !m.path.is_empty());
    if moving != m.view.moving {
        m.view.moving = moving;
        shared.players.broadcast_near(frame(&SetEntityData { entity_id: m.id, entries: vec![DataEntry::Bool(GUARDIAN_MOVING, moving)] }), cell(m.pos.0), cell(m.pos.2));
    }
    if m.kind != Kind::ElderGuardian || (ticks + i64::from(m.id)) % 1200 != 0 {
        return;
    }
    m.view.cursed.retain(|&(_, until)| until > ticks);
    for &(id, p) in targets {
        let near = (p.0 - m.pos.0).powi(2) + (p.1 - m.pos.1).powi(2) + (p.2 - m.pos.2).powi(2) < 50.0 * 50.0;
        if !near || m.view.cursed.iter().any(|&(who, until)| who == id && until - ticks >= 1200) {
            continue;
        }
        m.view.cursed.retain(|&(who, _)| who != id);
        m.view.cursed.push((id, ticks + 6000));
        shared.players.give_effect(id, crate::effects::Effect { id: crate::effects::id::MINING_FATIGUE, amplifier: 2, ticks: 6000, how: 0 });
        if let Some(entity) = shared.players.entity_id_of(id) {
            shared.players.send_to(entity, frame(&titan_protocol::packets::play::GameEvent { event: 10, value: 1.0 }));
        }
    }
}

/// A guardian's laser goes off.
fn guardian_beam_off(shared: &Shared, m: &mut Mob) {
    m.view.beam = None;
    shared.players.broadcast_near(frame(&SetEntityData { entity_id: m.id, entries: vec![DataEntry::Int(GUARDIAN_TARGET, 0)] }), cell(m.pos.0), cell(m.pos.2));
}

/// How near (across the ground) a creature must be to land a blow: the game
/// reaches from its body's edge, so the wide ones hit from further off.
/// Whether a player standing at `p` is within a creature's reach (the game's
/// `isWithinMeleeAttackRange`): its box widened by √2.04 − 0.6 each way across
/// touches the player's.
fn within_melee(m: &Mob, p: &(f64, f64, f64)) -> bool {
    lance::grasps(m, *p, (0.6, 1.8))
}

fn reach_of(m: &Mob) -> f64 {
    m.kind.attr().width / 2.0 + 0.83 + 0.3
}

/// Whether one spot can be seen from another: nothing solid on the line between them.
pub(crate) fn in_sight(shared: &Shared, from: (f64, f64, f64), to: (f64, f64, f64)) -> bool {
    let d = (to.0 - from.0, to.1 - from.1, to.2 - from.2);
    let far = (d.0 * d.0 + d.1 * d.1 + d.2 * d.2).sqrt();
    let steps = (far * 2.0).ceil().max(1.0) as i32;
    let mut last = (i32::MIN, 0, 0);
    for i in 1..steps {
        let f = f64::from(i) / f64::from(steps);
        let at = (cell(from.0 + d.0 * f), cell(from.1 + d.1 * f), cell(from.2 + d.2 * f));
        if at == last {
            continue;
        }
        last = at;
        let flags = cell_flags(shared, at.0, at.1, at.2);
        if flags & FIRM != 0 && flags & PASS == 0 && !see_through(shared, at) {
            return false;
        }
    }
    true
}

/// Blocks that are in the way of feet but not of eyes.
fn see_through(shared: &Shared, at: (i32, i32, i32)) -> bool {
    let name = block_here(shared, at.0, at.1, at.2);
    name.contains("glass") || name.contains("leaves") || name.ends_with("_fence") || name.ends_with("_bars") || name.ends_with("fence_gate") || name == "barrier" || name == "ice"
}

/// Whether it is dark where a creature stands (for spiders, which leave players be in the light).
fn dark_here(shared: &Shared, m: &Mob) -> bool {
    brightness(shared, cell(m.pos.0), cell(m.pos.1 + 0.5), cell(m.pos.2)) < 0.5
}

/// The player a monster is after, as the game chooses: it keeps the one it
/// has while they are within its range and it has seen them in the last
/// three seconds; without one it looks about every half second for the
/// nearest player in range and in plain sight. Sneaking players are noticed
/// from four fifths as far. Returns who, where, and how far across the ground.
fn prey_of(shared: &Shared, m: &mut Mob, targets: &[(Uuid, (f64, f64, f64))], (sneaking, veils): (&std::collections::HashSet<Uuid>, &ways::Veils), ticks: i64, rng: &mut Rng) -> Option<(Uuid, (f64, f64, f64), f64)> {
    let found = hunted_by(shared, m, targets, (sneaking, veils), ticks, rng).filter(|p| m.view.spares.is_empty() || !m.view.spares.contains(&p.0));
    let who = found.map(|p| p.0);
    if m.view.quarry != who {
        m.view.quarry = who;
        if let Some(who) = who {
            crate::happen::later(crate::happen::Of::Target, || about![m.id, who]);
        }
    }
    found
}

fn hunted_by(shared: &Shared, m: &mut Mob, targets: &[(Uuid, (f64, f64, f64))], (sneaking, veils): (&std::collections::HashSet<Uuid>, &ways::Veils), ticks: i64, rng: &mut Rng) -> Option<(Uuid, (f64, f64, f64), f64)> {
    let range = m.marks.follow.unwrap_or(m.kind.attr().follow.max(8.0));
    let eye = (m.pos.0, m.pos.1 + m.kind.attr().eye, m.pos.2);
    let d3 = |p: &(f64, f64, f64)| (p.0 - m.pos.0).powi(2) + (p.1 - m.pos.1).powi(2) + (p.2 - m.pos.2).powi(2);
    let seen = |p: &(f64, f64, f64)| m.kind.senses_unseen() || in_sight(shared, eye, (p.0, p.1 + 1.62, p.2));
    let mine = (ticks + i64::from(m.id)).rem_euclid(10);
    let spider = matches!(m.kind, Kind::Spider | Kind::CaveSpider) && m.angry == 0;
    if m.angry == 0 {
        m.view.grudge = None;
    }
    // Angry with one player, it leaves the others alone.
    let grudge = m.view.grudge.filter(|_| m.kind.neutral() || matches!(m.kind, Kind::Panda | Kind::IronGolem | Kind::Dolphin));
    if let Some(id) = m.prey {
        let kept = targets.iter().find(|t| t.0 == id).filter(|t| d3(&t.1) <= range * range);
        match kept {
            Some((_, p)) => {
                if mine % 5 == 0 {
                    m.unseen = if seen(p) { 0 } else { m.unseen + 5 };
                }
                // In the light a spider loses interest sooner or later.
                let bored = spider && rng.next() % 100 == 0 && !dark_here(shared, m);
                if m.unseen > 60 || bored {
                    m.prey = None;
                }
            }
            None => m.prey = None,
        }
    } else if rng.next() % 10 == 0 && !(spider && !dark_here(shared, m)) {
        let reach = |id: &Uuid| (range * if sneaking.contains(id) { 0.8 } else { 1.0 } * veils.of(*id, m.kind)).max(2.0);
        m.prey = targets.iter().filter(|(id, p)| grudge.is_none_or(|g| g == *id) && d3(p) <= reach(id).powi(2) && seen(p)).min_by(|a, b| d3(&a.1).total_cmp(&d3(&b.1))).map(|t| t.0);
        m.unseen = 0;
    }
    let id = m.prey?;
    let (_, p) = targets.iter().find(|t| t.0 == id)?;
    Some((id, *p, (p.0 - m.pos.0).powi(2) + (p.2 - m.pos.2).powi(2)))
}

/// The blocks an enderman picks up (the game's `enderman_holdable` tag).
fn enderman_holdable(name: &str) -> bool {
    matches!(
        name,
        "grass_block" | "dirt" | "coarse_dirt" | "podzol" | "mycelium" | "rooted_dirt" | "moss_block" | "pale_moss_block" | "mud" | "muddy_mangrove_roots" | "sand" | "red_sand" | "gravel" | "clay" | "tnt" | "cactus" | "pumpkin" | "carved_pumpkin" | "melon" | "brown_mushroom" | "red_mushroom" | "crimson_fungus" | "crimson_nylium" | "crimson_roots" | "warped_fungus" | "warped_nylium" | "warped_roots" | "dandelion" | "poppy" | "blue_orchid" | "allium" | "azure_bluet" | "red_tulip" | "orange_tulip" | "white_tulip" | "pink_tulip" | "oxeye_daisy" | "cornflower" | "lily_of_the_valley" | "wither_rose" | "torchflower" | "closed_eyeblossom" | "open_eyeblossom"
    )
}

/// Whether a vindicator breaks down doors: in a raid, on normal and hard (the game's
/// `VindicatorBreakDoorGoal`).
fn vindicator_breaks_doors(shared: &Shared, m: &Mob) -> bool {
    m.kind == Kind::Vindicator && shared.rules.difficulty() >= 2 && raiding::fighting(shared, m)
}

/// A zombie knocks at a wooden door in its way: a knock a second, and after
/// twelve seconds (`BreakDoorGoal`) the door gives way.
fn batter_door(shared: &Shared, m: &mut Mob, ahead: (i32, i32, i32)) {
    let blocks = shared.world.blocks();
    let door = [ahead, (ahead.0, ahead.1 + 1, ahead.2)].into_iter().find(|p| shared.world.block_at_resident(p.0, p.1, p.2).is_some_and(|s| {
        let name = blocks.name_of(s);
        name.ends_with("_door") && name != "iron_door" && blocks.property(s, "open") == Some("false")
    }));
    let Some(door) = door else {
        m.burst = 0;
        return;
    };
    m.burst = m.burst.saturating_add(1);
    if m.burst % 20 == 0 {
        shared.players.broadcast_near(frame(&titan_protocol::packets::play::LevelEvent { event: 1019, pos: door, data: 0 }), door.0, door.2);
        shared.players.broadcast_near(frame(&titan_protocol::packets::play::SwingAnimation { entity_id: m.id, off_hand: false }), door.0, door.2);
    }
    if m.burst >= 240 {
        m.burst = 0;
        // Both halves go.
        let bottom = if shared.world.block_at_resident(door.0, door.1, door.2).and_then(|s| blocks.property(s, "half")) == Some("upper") { (door.0, door.1 - 1, door.2) } else { door };
        if let Some(state) = shared.world.block_at_resident(bottom.0, bottom.1, bottom.2) {
            shared.mobs.would(shared, m, bottom, 0, move |shared| {
                shared.players.broadcast_near(frame(&titan_protocol::packets::play::LevelEvent { event: 1021, pos: bottom, data: 0 }), bottom.0, bottom.2);
                shared.players.broadcast_near(frame(&titan_protocol::packets::play::LevelEvent { event: 2001, pos: bottom, data: i32::from(state) }), bottom.0, bottom.2);
                crate::building::break_by_world(shared, bottom, state);
                let _ = shared.edit_block((bottom.0, bottom.1 + 1, bottom.2), 0);
            });
        }
    }
}

fn water_at(shared: &Shared, x: i32, y: i32, z: i32) -> bool {
    shared.world.block_at_resident(x, y, z).and_then(|s| shared.world.blocks().fluid_of(s)).is_some_and(|f| f.0 == crate::fluid::Fluid::Water)
}

/// One tick of a creature in or out of water: in it, it swims about (or
/// after its prey) in three dimensions and never leaves it; out of it, a fish
/// flops and slowly dies.
fn swim(shared: &Shared, m: &mut Mob, rng: &mut Rng, wet: bool) {
    let before = m.pos;
    if !wet {
        // Stranded: it falls, flops, and (if it cannot live out of water) dries up.
        m.vel.1 = (m.vel.1 - 0.08) * 0.98;
        let (cx, cz) = (cell(m.pos.0), cell(m.pos.2));
        let ny = m.pos.1 + m.vel.1;
        if m.vel.1 <= 0.0 && firm(shared, cx, cell(ny), cz) {
            m.pos.1 = f64::from(cell(ny) + 1);
            m.vel.1 = 0.0;
            m.on_ground = true;
            if rng.unit() < 0.1 {
                m.vel = (rng.range(-0.1, 0.1), 0.3, rng.range(-0.1, 0.1));
                m.on_ground = false;
            }
        } else {
            m.pos.1 = ny;
        }
        let (nx, nz) = (m.pos.0 + m.vel.0, m.pos.2 + m.vel.2);
        if passable(shared, cell(nx), cell(m.pos.1), cell(nz)) {
            m.pos.0 = nx;
            m.pos.2 = nz;
        }
        let drag = if habits::leaping(m) { 0.91 } else { 0.8 };
        m.vel.0 *= drag;
        m.vel.2 *= drag;
        if m.on_ground {
            habits::lands(m);
        }
        // Three hundred ticks out of water it can bear, a dolphin two minutes (longer in the rain).
        let dolphin = m.kind == Kind::Dolphin;
        let rained_on = dolphin && shared.weather() > 0 && open_sky(shared, cell(m.pos.0), cell(m.pos.1), cell(m.pos.2));
        m.view.dry = if rained_on { 0 } else { m.view.dry.saturating_add(1) };
        let (bears, every, harm) = if dolphin { (2400, 10, 1.0) } else { (300, 20, 2.0) };
        if m.kind.swims() && m.view.dry > bears && m.view.dry % every == 0 {
            m.health -= harm;
            if m.health <= 0.0 && !gear::saved(shared, m, "dry_out") {
                m.dead = 1;
                shared.players.broadcast_near(frame(&EntityEvent { entity_id: m.id, event: 3 }), cell(m.pos.0), cell(m.pos.2));
            }
        }
        m.dirty = m.pos != before;
        return;
    }
    if !ways::fish(m.kind) {
        m.panic = 0;
    }
    m.view.dry = 0;
    // Back in the water after a leap; or up out of it.
    if habits::leaping(m) && m.vel.1 <= 0.0 {
        habits::lands(m);
        m.vel.1 *= 0.5;
    }
    habits::leaps(shared, m, rng);
    let driven = m.view.ways.drive;
    let minded = match m.kind {
        Kind::Dolphin => driven.map(|(to, _)| (to, 0.24)).or_else(|| dolphin::mind(shared, m, rng)),
        _ => driven,
    };
    // Where to: its prey, or now and then somewhere new close by.
    let goal = match m.target {
        _ if minded.is_some() => {
            m.target = None;
            minded.map(|(at, _)| at)
        }
        Some((tx, tz)) if m.hunting => Some((tx, m.high + 0.5, tz)),
        _ => {
            if m.wait > 0 {
                m.wait -= 1;
                None
            } else {
                m.wait = rng.range(40.0, 120.0) as u32;
                let g = (m.pos.0 + rng.range(-6.0, 6.0), m.pos.1 + rng.range(-3.0, 3.0), m.pos.2 + rng.range(-6.0, 6.0));
                m.high = g.1;
                m.target = Some((g.0, g.2));
                Some(g)
            }
        }
    }
    .or_else(|| m.target.map(|(tx, tz)| (tx, m.high, tz)));
    if matches!(m.kind, Kind::Squid | Kind::GlowSquid) {
        return squid_strokes(shared, m, rng, goal, driven.map_or(0.2, |d| d.1), before);
    }
    // How fast each gets going, a tick (its push there by what the water leaves of its pace).
    let speed: f64 = match m.kind {
        Kind::Dolphin => minded.map_or(if m.hunting { 0.288 } else { 0.24 }, |(_, speed)| speed),
        Kind::Nautilus => 0.11,
        Kind::ZombieNautilus => 0.121,
        Kind::Guardian | Kind::ElderGuardian => m.speed(),
        Kind::Axolotl if m.hunting => 0.36,
        Kind::Axolotl => 0.25,
        Kind::Frog => 0.11,
        Kind::Turtle => 0.1,
        Kind::Tadpole => 0.05,
        Kind::Drowned => 0.05,
        _ => 0.07 * driven.map_or(1.0, |d| d.1),
    };
    if let Some(g) = goal {
        let d = (g.0 - m.pos.0, g.1 - m.pos.1, g.2 - m.pos.2);
        let length = (d.0 * d.0 + d.1 * d.1 + d.2 * d.2).sqrt();
        if length < speed.max(0.5) {
            m.target = None;
        } else {
            let push = speed / 10.0 / length;
            m.vel = (m.vel.0 + d.0 * push, m.vel.1 + d.1 * push, m.vel.2 + d.2 * push);
            m.yaw = (-d.0).atan2(d.2).to_degrees() as f32;
        }
    }
    if m.vel.0.abs() + m.vel.1.abs() + m.vel.2.abs() > 0.003 {
        let next = (m.pos.0 + m.vel.0, m.pos.1 + m.vel.1, m.pos.2 + m.vel.2);
        let (nx, ny, nz) = (cell(next.0), cell(next.1 + 0.3), cell(next.2));
        // Fish keep to the water; the others may climb out onto land.
        if water_at(shared, nx, ny, nz) || ((!m.kind.swims() || habits::leaping(m)) && passable(shared, nx, ny, nz)) {
            m.pos = next;
            m.vel = (m.vel.0 * 0.9, m.vel.1 * 0.9, m.vel.2 * 0.9);
            // (Not down into the bottom.)
            if !passable(shared, nx, cell(next.1), nz) && !water_at(shared, nx, cell(next.1), nz) {
                (m.pos.1, m.vel.1) = (f64::from(ny), 0.0);
            }
        } else {
            m.target = None;
            m.view.ways.drive = None;
            m.vel = (0.0, 0.0, 0.0);
        }
    }
    m.on_ground = false;
    m.dirty = m.pos != before;
}

/// A squid swims in strokes: its tentacles go round once every 30 to 60 ticks
/// (the game's `tentacleSpeed`), and in the stroke, from three eighths to half
/// way round, it shoots off; between strokes it slows by a tenth a tick. Each
/// time round the players near are told (entity event 19), which is what
/// starts the tentacles moving again in their game.
fn squid_strokes(shared: &Shared, m: &mut Mob, rng: &mut Rng, goal: Option<(f64, f64, f64)>, pace: f64, before: (f64, f64, f64)) {
    let cycle = |rng: &mut Rng| (std::f64::consts::TAU / (0.2 / (rng.unit() + 1.0))).round() as u8;
    if m.burst == 0 {
        m.burst = cycle(rng);
    }
    m.timer += 1;
    if m.timer >= u32::from(m.burst) {
        m.timer = 0;
        if rng.next() % 10 == 0 {
            m.burst = cycle(rng);
        }
        shared.players.broadcast_near(frame(&EntityEvent { entity_id: m.id, event: 19 }), cell(m.pos.0), cell(m.pos.2));
    }
    let round = f64::from(m.timer) / f64::from(m.burst);
    let send = |m: &Mob| shared.players.broadcast_near(frame(&titan_protocol::packets::play::SetEntityMotion { entity_id: m.id, velocity: m.vel }), cell(m.pos.0), cell(m.pos.2));
    if (0.375..0.5).contains(&round) {
        // The stroke: off towards where it is going, or somewhere at random.
        let (dx, dy, dz) = match goal {
            Some(g) => (g.0 - m.pos.0, g.1 - m.pos.1, g.2 - m.pos.2),
            None => (rng.range(-1.0, 1.0), rng.range(-0.5, 0.5), rng.range(-1.0, 1.0)),
        };
        let length = (dx * dx + dy * dy + dz * dz).sqrt().max(0.001);
        let first = m.vel.0.abs() + m.vel.2.abs() < 0.05;
        m.vel = (dx / length * pace, dy / length * pace, dz / length * pace);
        m.yaw = (-dx).atan2(dz).to_degrees() as f32;
        if first {
            send(m);
        }
    } else {
        m.vel = (m.vel.0 * 0.9, m.vel.1 * 0.9, m.vel.2 * 0.9);
        if m.timer == 0 {
            send(m);
        }
    }
    let next = (m.pos.0 + m.vel.0, m.pos.1 + m.vel.1, m.pos.2 + m.vel.2);
    if water_at(shared, cell(next.0), cell(next.1 + 0.3), cell(next.2)) {
        m.pos = next;
    } else {
        m.vel = (0.0, 0.0, 0.0);
        m.target = None;
    }
    if goal.is_some_and(|g| (g.0 - m.pos.0).hypot(g.2 - m.pos.2) < 0.7) {
        m.target = None;
    }
    m.on_ground = false;
    m.dirty = m.pos != before;
}

/// Whether bees keep to their hives here and now (the game's `BEES_STAY_IN_HIVE`): at night,
/// and in rain.
fn bees_stay_in(shared: &Shared, at: (i32, i32, i32)) -> bool {
    crate::environment::flag_at(shared, "gameplay/bees_stay_in_hive", at)
}

/// The crops a bee carrying pollen helps grow (the game's `bee_growables`), and their
/// last age.
fn bee_grows(name: &str) -> Option<(&'static str, u8)> {
    match name {
        "torchflower_crop" => Some(("age", 2)),
        "wheat" | "carrots" | "potatoes" | "melon_stem" | "pumpkin_stem" => Some(("age", 7)),
        "beetroots" | "sweet_berry_bush" => Some(("age", 3)),
        _ => None,
    }
}

/// A bee's day, as the game's goals have it: off to a flower near its hive, a while on
/// it, then home with the nectar, growing the crops it passes over on the way (one in
/// thirty a tick, ten at most); in at night and in the rain too, unless it went in less
/// than twenty seconds ago. Going in, it is taken out of the world (see `tick`). Angry,
/// it flies at its target instead; tempted or in love, to where its target is.
fn fly_bee(shared: &Shared, m: &mut Mob, rng: &mut Rng) {
    let before = m.pos;
    m.view.stay_out = m.view.stay_out.saturating_sub(1);
    let led = m.view.tempted || m.love > 0;
    hive::mind(shared, m);
    let wants_home = m.angry == 0 && !m.hunting && !led && m.charge == 0 && m.view.stay_out == 0 && (m.sheared || bees_stay_in(shared, (cell(m.pos.0), cell(m.pos.1), cell(m.pos.2)))) && m.hive.is_some();
    // Pollen grows crops below it.
    if m.sheared && m.view.crops_grown < 10 && rng.next() % 30 == 0 {
        let blocks = shared.world.blocks();
        for down in 1..=2 {
            let at = (cell(m.pos.0), cell(m.pos.1) - down, cell(m.pos.2));
            let Some(state) = shared.world.block_at_resident(at.0, at.1, at.2) else { continue };
            // (Cave vines get berries.)
            if blocks.name_of(state).starts_with("cave_vines") {
                if blocks.property(state, "berries") == Some("false") && shared.edit_block(at, blocks.changed(state, &[("berries", "true")])).is_ok() {
                    shared.players.broadcast_near(frame(&titan_protocol::packets::play::LevelEvent { event: 2011, pos: at, data: 15 }), at.0, at.2);
                    m.view.crops_grown += 1;
                }
                continue;
            }
            let Some((property, most)) = bee_grows(blocks.name_of(state)) else { continue };
            let age = blocks.property(state, property).and_then(|a| a.parse::<u8>().ok()).unwrap_or(most);
            if age < most {
                // (A torchflower's last step is the flower itself.)
                let grown = if most == 2 && age == 1 { blocks.state_of("torchflower").unwrap_or(state) } else { blocks.changed(state, &[(property, &(age + 1).to_string())]) };
                let _ = shared.edit_block(at, grown);
                shared.players.broadcast_near(frame(&titan_protocol::packets::play::LevelEvent { event: 2011, pos: at, data: 15 }), at.0, at.2);
                m.view.crops_grown += 1;
            }
        }
    }
    let goal = if m.angry > 0 || m.hunting || led {
        m.target.map(|(x, z)| (x, m.high + 1.0, z))
    } else if wants_home {
        m.hive.map(|h| (f64::from(h.0) + 0.5, f64::from(h.1) + 0.5, f64::from(h.2) + 0.5))
    } else {
        // Looking for a flower: try a spot near now and then, then keep to it.
        if m.target.is_none() && rng.next() % 40 == 0 {
            // The flowers within a few blocks of its nest; one of them, picked at random.
            let centre = m.hive.unwrap_or((cell(m.pos.0), cell(m.pos.1), cell(m.pos.2)));
            let blocks = shared.world.blocks();
            let flowers: Vec<(i32, i32, i32)> = (-6..=6)
                .flat_map(|dx| (-6..=2).flat_map(move |dy| (-6..=6).map(move |dz| (centre.0 + dx, centre.1 + dy, centre.2 + dz))))
                .filter(|p| shared.world.block_at_resident(p.0, p.1, p.2).is_some_and(|s| crate::farming::flower(blocks.name_of(s))))
                .collect();
            if let Some(&spot) = flowers.get((rng.next() % flowers.len().max(1) as u64) as usize) {
                m.target = Some((f64::from(spot.0) + 0.5, f64::from(spot.2) + 0.5));
                m.high = f64::from(spot.1) + 0.3;
            }
        }
        m.target.map(|(x, z)| (x, m.high, z)).or_else(|| Some((m.pos.0 + rng.range(-2.0, 2.0), m.pos.1 + rng.range(-1.0, 1.0), m.pos.2 + rng.range(-2.0, 2.0))))
    };
    if let Some(g) = goal {
        let d = (g.0 - m.pos.0, g.1 - m.pos.1, g.2 - m.pos.2);
        let length = (d.0 * d.0 + d.1 * d.1 + d.2 * d.2).sqrt();
        if wants_home && length < 2.0 {
            // At its hive (within two blocks of its middle): in it goes.
            m.view.entering = true;
        } else if !wants_home && !led && length < 0.6 && m.angry == 0 && m.target.is_some() && !m.sheared {
            // On the flower a while, then it has nectar to take home.
            if m.wait == 0 {
                m.wait = 200;
            } else {
                m.wait -= 1;
                if m.wait == 0 {
                    m.sheared = true;
                    m.view.crops_grown = 0;
                    m.target = None;
                    shared.players.broadcast_near(frame(&SetEntityData { entity_id: m.id, entries: vec![DataEntry::Byte(BEE_FLAGS, BEE_NECTAR)] }), cell(m.pos.0), cell(m.pos.2));
                }
            }
        } else if m.wait > 0 && !m.sheared && m.target.is_none() {
            // Resting a moment.
            m.wait -= 1;
        } else {
            let step = if m.angry > 0 { 0.157 } else { 0.133_f64 }.min(length);
            let next = (m.pos.0 + d.0 / length.max(0.001) * step + m.vel.0, m.pos.1 + d.1 / length.max(0.001) * step, m.pos.2 + d.2 / length.max(0.001) * step + m.vel.2);
            if passable(shared, cell(next.0), cell(next.1), cell(next.2)) {
                m.pos = next;
            } else if passable(shared, cell(m.pos.0), cell(m.pos.1 + 1.0), cell(m.pos.2)) {
                m.pos.1 += 0.1;
            } else if !wants_home {
                m.target = None;
            }
            m.yaw = (-d.0).atan2(d.2).to_degrees() as f32;
        }
    }
    m.vel = (m.vel.0 * 0.6, 0.0, m.vel.2 * 0.6);
    m.on_ground = false;
    m.dirty = m.pos != before;
}

/// A vex's flight: straight at its prey, through walls and all; idle, it drifts.
fn fly_vex(shared: &Shared, m: &mut Mob, rng: &mut Rng) {
    let before = m.pos;
    let origin = *m.view.anchor.get_or_insert((cell(m.pos.0), cell(m.pos.1), cell(m.pos.2)));
    let far = |to: (f64, f64, f64), m: &Mob| ((to.0 - m.pos.0).powi(2) + (to.1 - m.pos.1).powi(2) + (to.2 - m.pos.2).powi(2)).sqrt();
    // It charges at its target's eyes, and otherwise drifts from one empty spot near where it
    // belongs to another.
    let (goal, speed) = match m.target {
        Some((x, z)) if m.hunting => (Some((x, m.high + 1.62, z)), 1.0),
        _ => {
            if m.view.goal.is_none() && rng.next() % 14 == 0 {
                let mut off = |r: u64| (rng.next() % (2 * r + 1)) as i32 - r as i32;
                let at = (origin.0 + off(7), origin.1 + off(5), origin.2 + off(7));
                if passable(shared, at.0, at.1, at.2) {
                    m.view.goal = Some((f64::from(at.0) + 0.5, f64::from(at.1) + 0.5, f64::from(at.2) + 0.5));
                }
            }
            (m.view.goal, 0.25)
        }
    };
    if let Some(to) = goal {
        let length = far(to, m);
        if length < 0.55 {
            m.view.goal = None;
            m.vel = (m.vel.0 * 0.5, m.vel.1 * 0.5, m.vel.2 * 0.5);
        } else {
            let push = speed * 0.05 / length;
            m.vel = (m.vel.0 + (to.0 - m.pos.0) * push, m.vel.1 + (to.1 - m.pos.1) * push, m.vel.2 + (to.2 - m.pos.2) * push);
            let facing = if m.hunting { (to.0 - m.pos.0, to.2 - m.pos.2) } else { (m.vel.0, m.vel.2) };
            m.yaw = (-facing.0).atan2(facing.1).to_degrees() as f32;
        }
    }
    // (Nothing is in its way.)
    m.pos = (m.pos.0 + m.vel.0, m.pos.1 + m.vel.1, m.pos.2 + m.vel.2);
    m.vel = (m.vel.0 * 0.91, m.vel.1 * 0.98, m.vel.2 * 0.91);
    m.on_ground = false;
    m.dirty = m.pos != before;
}

/// Whether a player near is looking at what stands at `at` (within about thirty degrees).
fn watched(shared: &Shared, at: (f64, f64, f64)) -> bool {
    shared.players.eyes().into_iter().any(|(eye, (yaw, pitch))| {
        let to = (at.0 - eye.0, at.1 + 1.3 - eye.1, at.2 - eye.2);
        let far = (to.0 * to.0 + to.1 * to.1 + to.2 * to.2).sqrt();
        if !(0.1..=24.0).contains(&far) {
            return false;
        }
        let (yaw, pitch) = (f64::from(yaw).to_radians(), f64::from(pitch).to_radians());
        let look = (-yaw.sin() * pitch.cos(), -pitch.sin(), yaw.cos() * pitch.cos());
        (look.0 * to.0 + look.1 * to.1 + look.2 * to.2) / far > 0.85
    })
}

/// A bat flutters from spot to spot (the game's `Bat.customServerAiStep`).
fn fly_bat(shared: &Shared, m: &mut Mob, rng: &mut Rng) {
    if m.view.ways.hangs {
        return ways::hang(m);
    }
    let before = m.pos;
    let free = |at: (f64, f64, f64)| {
        let at = (cell(at.0), cell(at.1), cell(at.2));
        passable(shared, at.0, at.1, at.2) && !water_at(shared, at.0, at.1, at.2)
    };
    let near = |g: (f64, f64, f64)| (g.0 - m.pos.0).powi(2) + (g.1 + 0.4 - m.pos.1).powi(2) + (g.2 - m.pos.2).powi(2) < 4.0;
    if m.view.goal.is_none_or(|g| !free(g) || near(g)) || rng.next() % 30 == 0 {
        let mut off = |n: u64| (rng.next() % n) as f64;
        m.view.goal = Some(((m.pos.0 + off(7) - off(7)).floor() + 0.5, (m.pos.1 + off(6) - 2.0).floor() + 0.1, (m.pos.2 + off(7) - off(7)).floor() + 0.5));
    }
    let g = m.view.goal.unwrap_or(m.pos);
    let towards = |d: f64, most: f64| if d == 0.0 { 0.0 } else { d.signum() * most };
    m.vel.0 += (towards(g.0 - m.pos.0, 0.5) - m.vel.0) * 0.1;
    m.vel.1 += (towards(g.1 - m.pos.1, 0.7) - m.vel.1) * 0.1;
    m.vel.2 += (towards(g.2 - m.pos.2, 0.5) - m.vel.2) * 0.1;
    m.yaw = (-m.vel.0).atan2(m.vel.2).to_degrees() as f32;
    let (sin, cos) = (f64::from(m.yaw.to_radians().sin()), f64::from(m.yaw.to_radians().cos()));
    m.vel.0 -= sin * 0.01;
    m.vel.2 += cos * 0.01;
    let attr = m.kind.attr();
    let build = physics::Build { width: attr.width, height: attr.height, step: 0.0, jump: 0.0, gravity: 0.0, on_lava: false, low: false, feel: Default::default() };
    let mut body = physics::Body { pos: m.pos, vel: m.vel, ..Default::default() };
    physics::move_body(&physics::World { shared, on_lava: false }, &mut body, &build);
    m.pos = body.pos;
    // (It falls as others do, but for what its fluttering takes off.)
    m.vel = (body.vel.0 * 0.91, (body.vel.1 - attr.gravity) * 0.98 * 0.6, body.vel.2 * 0.91);
    m.on_ground = false;
    m.dirty = m.pos != before;
}

/// A phantom's flight, as the game's `Phantom` goals and `PhantomMoveControl` have it.
/// With no one to go for, or between swoops, it circles a point (five to fifteen
/// blocks round, a little above or below it). Given a target it first circles twenty
/// to forty blocks over them, and half a second later swoops straight at them,
/// again every eight to twelve seconds; a swoop ends when it touches them (the hit is
/// in `tick`), bumps into something or is hurt. Losing its target, it rises ten to
/// thirty blocks over the ground. It turns four degrees a tick and speeds up to 1.8
/// while flying straight.
fn fly_phantom(shared: &Shared, m: &mut Mob, rng: &mut Rng) {
    let before = m.pos;
    let here = (cell(m.pos.0), cell(m.pos.1), cell(m.pos.2));
    let anchor = *m.view.anchor.get_or_insert((here.0, here.1 + 5, here.2));
    let target = m.prey.and(m.target).filter(|_| m.hunting).map(|(x, z)| (x, m.high, z));
    let sea = crate::land::sea_level(shared.dim).unwrap_or(match shared.like() {
        1 => 32,
        2 => 0,
        _ => 63,
    });
    let air = |x: i32, y: i32, z: i32| shared.world.block_at_resident(x, y, z).is_none_or(|b| shared.world.blocks().is_air(b));
    let mut above_target = |t: (f64, f64, f64), rng: &mut Rng| {
        let y = (cell(t.1) + 20 + (rng.next() % 20) as i32).max(sea + 1);
        m.view.anchor = Some((cell(t.0), y, cell(t.2)));
    };
    // The strategy: a new target, circle half a second first; then swoop now and then.
    match target {
        Some(t) => {
            if !m.view.had_target {
                m.view.had_target = true;
                m.view.next_swoop = 10;
                m.view.swooping = false;
                above_target(t, rng);
            }
            if !m.view.swooping {
                m.view.next_swoop -= 1;
                if m.view.next_swoop <= 0 {
                    m.view.swooping = true;
                    above_target(t, rng);
                    m.view.next_swoop = (8 + (rng.next() % 4) as i32) * 20;
                    if let Some(sound) = crate::sounds::id("entity.phantom.swoop") {
                        shared.players.broadcast_near(frame(&EntitySound { sound, source: sound_source::HOSTILE, entity_id: m.id, volume: 10.0, pitch: 0.95 + rng.unit() as f32 * 0.1 }), here.0, here.2);
                    }
                }
            }
        }
        None => {
            if m.view.had_target {
                m.view.had_target = false;
                m.view.swooping = false;
                if let Some(a) = m.view.anchor {
                    let ground = shared.world.top_block(a.0, a.2).map_or(a.1, |(y, _)| y + 1);
                    m.view.anchor = Some((a.0, ground + 10 + (rng.next() % 20) as i32, a.2));
                }
            }
        }
    }
    let anchor = m.view.anchor.unwrap_or(anchor);
    match target.filter(|_| m.view.swooping) {
        // Swooping: straight at their middle, until it bumps into something or is hurt.
        Some(t) => {
            m.view.circle = None;
            m.view.aim = (t.0, t.1 + 0.9, t.2);
            if m.hurt > 0 {
                m.view.swooping = false;
            }
        }
        None => {
            let next = |c: &mut (f32, f32, f32, f32)| {
                c.0 += c.3 * 15f32.to_radians();
                (f64::from(anchor.0) + f64::from(c.1 * c.0.cos()), f64::from(anchor.1) - 4.0 + f64::from(c.2), f64::from(anchor.2) + f64::from(c.1 * c.0.sin()))
            };
            let mut c = match m.view.circle {
                Some(c) => c,
                None => {
                    let mut c = (0.0, 5.0 + rng.unit() as f32 * 10.0, -4.0 + rng.unit() as f32 * 9.0, if rng.next() % 2 == 0 { 1.0 } else { -1.0 });
                    m.view.aim = next(&mut c);
                    c
                }
            };
            if rng.next() % 350 == 0 {
                c.2 = -4.0 + rng.unit() as f32 * 9.0;
            }
            if rng.next() % 250 == 0 {
                c.1 += 1.0;
                if c.1 > 15.0 {
                    c.1 = 5.0;
                    c.3 = -c.3;
                }
            }
            if rng.next() % 450 == 0 {
                c.0 = rng.unit() as f32 * std::f32::consts::TAU;
                m.view.aim = next(&mut c);
            }
            let d = (m.view.aim.0 - m.pos.0, m.view.aim.1 - m.pos.1, m.view.aim.2 - m.pos.2);
            if d.0 * d.0 + d.1 * d.1 + d.2 * d.2 < 4.0 {
                m.view.aim = next(&mut c);
            }
            if m.view.aim.1 < m.pos.1 && !air(here.0, here.1 - 1, here.2) {
                c.2 = c.2.max(1.0);
                m.view.aim = next(&mut c);
            }
            if m.view.aim.1 > m.pos.1 && !air(here.0, here.1 + 1, here.2) {
                c.2 = c.2.min(-1.0);
                m.view.aim = next(&mut c);
            }
            m.view.circle = Some(c);
        }
    }
    // Steering (`PhantomMoveControl`).
    if m.view.wing_speed == 0.0 {
        m.view.wing_speed = 0.1;
    }
    let (mut dx, dy, mut dz) = (m.view.aim.0 - m.pos.0, m.view.aim.1 - m.pos.1, m.view.aim.2 - m.pos.2);
    let mut across = (dx * dx + dz * dz).sqrt();
    if across.abs() > 1e-5 {
        let scale = 1.0 - (dy * 0.7).abs() / across;
        dx *= scale;
        dz *= scale;
        across = (dx * dx + dz * dz).sqrt();
        let whole = (dx * dx + dz * dz + dy * dy).sqrt();
        let prev = m.yaw;
        let a = wrap_degrees(m.yaw + 90.0);
        let b = wrap_degrees((dz.atan2(dx) as f32).to_degrees());
        m.yaw = approach_degrees(a, b, 4.0) - 90.0;
        let speed = &mut m.view.wing_speed;
        *speed = if wrap_degrees(m.yaw - prev).abs() < 3.0 { approach(*speed, 1.8, 0.005 * (1.8 / *speed)) } else { approach(*speed, 0.2, 0.025) };
        let pitch = -((-dy).atan2(across).to_degrees()) as f32;
        m.view.pitch = pitch;
        let heading = (m.yaw + 90.0).to_radians();
        let want = (
            f64::from(*speed * heading.cos()) * (dx / whole).abs(),
            f64::from(*speed * pitch.to_radians().sin()) * (dy / whole).abs(),
            f64::from(*speed * heading.sin()) * (dz / whole).abs(),
        );
        m.vel = (m.vel.0 + (want.0 - m.vel.0) * 0.2, m.vel.1 + (want.1 - m.vel.1) * 0.2, m.vel.2 + (want.2 - m.vel.2) * 0.2);
    }
    // Flying (`travelFlying`): moved, then slowed by the air.
    let attr = m.kind.attr();
    let grow = 1.0 + 0.15 * f64::from(m.size);
    let world = physics::World { shared, on_lava: false };
    let build = physics::Build { width: attr.width * grow, height: attr.height * grow, step: 0.0, jump: 0.0, gravity: 0.0, on_lava: false, low: false, feel: Default::default() };
    let mut body = physics::Body { pos: m.pos, vel: m.vel, on_ground: false, ..Default::default() };
    physics::move_body(&world, &mut body, &build);
    if body.horizontal_collision {
        // It turns about, and a swoop that hits something ends.
        m.yaw += 180.0;
        m.view.wing_speed = 0.1;
        m.view.swooping = false;
    }
    m.pos = body.pos;
    m.vel = (body.vel.0 * 0.91, body.vel.1 * 0.91, body.vel.2 * 0.91);
    m.on_ground = false;
    m.dirty = m.pos != before;
}

fn wrap_degrees(a: f32) -> f32 {
    let a = a % 360.0;
    if a >= 180.0 {
        a - 360.0
    } else if a < -180.0 {
        a + 360.0
    } else {
        a
    }
}

/// Turns `from` towards `to` by at most `step` degrees (the game's `approachDegrees`).
fn approach_degrees(from: f32, to: f32, step: f32) -> f32 {
    from + wrap_degrees(to - from).clamp(-step, step)
}

fn approach(from: f32, to: f32, step: f32) -> f32 {
    if from < to { (from + step).min(to) } else { (from - step).max(to) }
}

/// Phantoms for the players who have not slept in three days: once a minute
/// at night, for each such player out under the sky, a chance that grows the
/// longer they have been up (`PhantomSpawner`), of one to (difficulty + 1)
/// phantoms twenty to thirty-four blocks over them.
/// Somewhere to stand near a spot: on the highest block of a column within
/// `reach` of it, with room for a person. Ten tries, as the game makes.
fn standing_near(shared: &Shared, (x, z): (i32, i32), reach: i32, rng: &mut Rng) -> Option<(i32, i32, i32)> {
    (0..10).find_map(|_| {
        let (px, pz) = (x + (rng.next() % (reach as u64 * 2)) as i32 - reach, z + (rng.next() % (reach as u64 * 2)) as i32 - reach);
        let (top, _) = shared.world.top_block(px, pz)?;
        (firm(shared, px, top, pz) && passable(shared, px, top + 1, pz) && passable(shared, px, top + 2, pz) && fluid_here(shared, px, top + 1, pz).is_none()).then_some((px, top + 1, pz))
    })
}

/// The game's `WanderingTraderSpawner`, asked once a minute: each day a
/// trader may come (one chance in four at first, likelier each day none
/// does) to stand near one of the players with two llamas, for two days.
fn trader_visit(shared: &Shared, players: &[(f64, f64, f64)], list: &mut Vec<Mob>, rng: &mut Rng, visits: &mut (u32, u32)) {
    visits.0 = visits.0.saturating_sub(1200);
    if visits.0 > 0 {
        return;
    }
    visits.0 = 24_000;
    let chance = visits.1;
    visits.1 = (chance + 25).min(75);
    if rng.next() % 100 > u64::from(chance) || players.is_empty() {
        return;
    }
    let player = players[(rng.next() % players.len() as u64) as usize];
    if rng.next() % 10 != 0 {
        return;
    }
    let post = callers::meeting_place(list, raiding::at(player));
    let Some(at) = standing_near(shared, (post.0, post.2), 48, rng) else { return };
    if shared.world.biome_at(at.0, at.1, at.2) == "the_void" {
        return;
    }
    let mut trader = make(shared, Kind::WanderingTrader, (f64::from(at.0) + 0.5, f64::from(at.1), f64::from(at.2) + 0.5), None, rng);
    trader.trader = Some(Box::new(crate::trades::Trader::wandering(&mut |n| (rng.next() % n as u64) as usize, &mut Homeland { shared, at: trader.pos, kind: 2 })));
    (trader.view.leaves, trader.view.post) = (48_000, Some((post, false)));
    list.push(trader);
    for _ in 0..2 {
        if let Some(by) = standing_near(shared, (at.0, at.2), 4, rng) {
            let mut llama = make(shared, Kind::TraderLlama, (f64::from(by.0) + 0.5, f64::from(by.1), f64::from(by.2) + 0.5), None, rng);
            if let Some(trader) = list.iter().rev().find(|m| m.kind == Kind::WanderingTrader) {
                leads::tie_together(shared, &mut llama, trader);
            }
            list.push(llama);
        }
    }
    visits.1 = 25;
}

/// The game's `PatrolSpawner`: a few pillagers, the first of them the captain
/// with a banner on its head, set down a little way from one of the players
/// (not by a village) to walk the land.
fn send_patrol(shared: &Shared, players: &[(f64, f64, f64)], list: &mut Vec<Mob>, away: &std::collections::HashMap<(i32, i32), Vec<Kept>>, rng: &mut Rng) {
    if players.is_empty() {
        return;
    }
    let player = players[(rng.next() % players.len() as u64) as usize];
    let village = raiding::claims(list, away).into_iter().map(raiding::section).collect();
    if raiding::near_village(&village, raiding::at(player), 2) {
        return;
    }
    let mut far = || (24 + (rng.next() % 24) as i32) * if rng.next() % 2 == 0 { -1 } else { 1 };
    let (mut x, mut z) = (cell(player.0) + far(), cell(player.2) + far());
    // (None for the first five days of a world, nor on the mushroom fields.)
    if !crate::environment::flag_at(shared, "gameplay/can_pillager_patrol_spawn", (x, 64, z)) {
        return;
    }
    // More of them the harder the game is.
    let many = crate::dwell::hard_at(shared, f64::from(x), f64::from(z)).ceil() as u32 + 1;
    for i in 0..many {
        let place = shared.world.top_block(x, z).map(|(top, _)| top + 1).filter(|&y| firm(shared, x, y - 1, z) && passable(shared, x, y, z) && passable(shared, x, y + 1, z) && fluid_here(shared, x, y, z).is_none());
        let lit = place.and_then(|y| shared.world.light_kept(x, y, z)).is_some_and(|(_, block)| block > 8);
        match place.filter(|_| !lit) {
            Some(y) => {
                let mut m = make(shared, Kind::Pillager, (f64::from(x) + 0.5, f64::from(y), f64::from(z) + 0.5), None, rng);
                if i == 0 {
                    m.gear.retain(|p| p.0 != 5);
                    m.gear.push(Piece::captains());
                    shared.players.broadcast(frame(&gear_packet(&m)));
                }
                m.view.band.patrol = true;
                if i == 0 {
                    m.view.band.way = Some(raiding::far_off(m.pos, rng));
                }
                list.push(m);
            }
            // Without a captain there is no patrol.
            None if i == 0 => return,
            None => {}
        }
        x += (rng.next() % 5) as i32 - (rng.next() % 5) as i32;
        z += (rng.next() % 5) as i32 - (rng.next() % 5) as i32;
    }
}

/// What a patrol's captain wears on its head (shown and dropped as the ominous banner).
const CAPTAIN_BANNER: &str = "white_banner";

/// The illagers' ominous banner (`Raid.getOminousBannerInstance`): a white
/// banner with its eight layers, named and marked uncommon. As the stack is
/// sent in packets.
pub fn ominous_banner() -> Vec<u8> {
    use titan_protocol::WriteExt;
    // The data component types' numbers, and the dye colours' (white 0 to black 15).
    const ITEM_NAME: i32 = 9;
    const RARITY: i32 = 12;
    const BANNER_PATTERNS: i32 = 75;
    const LAYERS: [(&str, i32); 8] = [("rhombus", 9), ("stripe_bottom", 8), ("stripe_center", 7), ("border", 8), ("stripe_middle", 15), ("half_horizontal", 8), ("circle", 8), ("border", 15)];
    let Some(item) = crate::drops::item_named("white_banner") else { return vec![0] };
    let mut out = Vec::new();
    out.write_varint(1);
    out.write_varint(item);
    out.write_varint(3);
    out.write_varint(0);
    out.write_varint(BANNER_PATTERNS);
    out.write_varint(LAYERS.len() as i32);
    for (pattern, colour) in LAYERS {
        // A pattern from the registry is written as its number plus one (none means one written out in full).
        out.write_varint(listed("banner_pattern", pattern) + 1);
        out.write_varint(colour);
    }
    // Its name, `{translate: "block.minecraft.ominous_banner"}`, and its rarity, uncommon.
    out.write_varint(ITEM_NAME);
    out.push(10);
    let key = "block.minecraft.ominous_banner";
    out.push(8);
    out.extend_from_slice(&9u16.to_be_bytes());
    out.extend_from_slice(b"translate");
    out.extend_from_slice(&(key.len() as u16).to_be_bytes());
    out.extend_from_slice(key.as_bytes());
    out.push(0);
    out.write_varint(RARITY);
    out.write_varint(1);
    out
}

fn spawn_phantoms(shared: &Shared, list: &mut Vec<Mob>, rng: &mut Rng, awake: &std::collections::HashMap<Uuid, u32>) {
    for (uuid, p) in shared.players.targets() {
        let up = awake.get(&uuid).copied().unwrap_or(0);
        if up < INSOMNIA || (rng.next() % u64::from(up)) < u64::from(INSOMNIA) {
            continue;
        }
        let (x, y, z) = (cell(p.0), cell(p.1), cell(p.2));
        if y < 63 || !open_sky(shared, x, y, z) {
            continue;
        }
        // (Likelier the harder the game is there.)
        if crate::dwell::hard_at(shared, p.0, p.2) <= rng.range(0.0, 3.0) {
            continue;
        }
        let count = 1 + rng.next() % (u64::from(shared.rules.difficulty()) + 1);
        let at = (x + (rng.next() % 21) as i32 - 10, y + 20 + (rng.next() % 15) as i32, z + (rng.next() % 21) as i32 - 10);
        if !passable(shared, at.0, at.1, at.2) {
            continue;
        }
        for _ in 0..count {
            let mut m = make(shared, Kind::Phantom, (f64::from(at.0) + 0.5, f64::from(at.1), f64::from(at.2) + 0.5), None, rng);
            m.high = p.1;
            list.push(m);
        }
    }
}

/// Where a zombie called by one that was hurt comes up: a dark spot to stand on, seven to
/// forty blocks off along each way it is off at all, with no player within seven blocks.
fn reinforcement_spot(shared: &Shared, at: (f64, f64, f64), rng: &mut Rng) -> Option<(f64, f64, f64)> {
    let players = shared.players.targets();
    let darken = crate::environment::sky_darken(shared);
    for _ in 0..50 {
        let mut off = || (7 + (rng.next() % 34) as i32) * ((rng.next() % 3) as i32 - 1);
        let (x, y, z) = (cell(at.0) + off(), cell(at.1) + off(), cell(at.2) + off());
        if !standable(shared, x, y, z) {
            continue;
        }
        // As dark as a monster needs to come out of nowhere.
        let Some((sky, block)) = shared.world.light_kept(x, y, z).or_else(|| shared.world.light_resident(x, y, z)) else { continue };
        let sky_now = sky.saturating_sub(darken);
        if block > 0 || u64::from(sky) > rng.next() % 32 || u64::from(sky_now) > rng.next() % 8 {
            continue;
        }
        let spot = (f64::from(x) + 0.5, f64::from(y), f64::from(z) + 0.5);
        if players.iter().any(|(_, p)| (p.0 - spot.0).powi(2) + (p.1 - spot.1).powi(2) + (p.2 - spot.2).powi(2) < 49.0) {
            continue;
        }
        return Some(spot);
    }
    None
}

/// Whether a creature can stand in the cell: room for it, and floor under it.
fn standable(shared: &Shared, x: i32, y: i32, z: i32) -> bool {
    passable(shared, x, y, z) && passable(shared, x, y + 1, z) && firm(shared, x, y - 1, z)
}

/// How bright a spot is, from 0 to 1, as the game weighs it for where to wander
/// (its `getLightLevelDependentMagicValue`).
fn brightness(shared: &Shared, x: i32, y: i32, z: i32) -> f64 {
    // Light kept already costs nothing; a chunk's not worked out yet is asked for in the
    // background, and its spots count as half lit until then.
    let kept = shared.world.light_kept(x, y, z).or_else(|| shared.mobs.may_work_out((x >> 4, z >> 4)).then(|| shared.world.light_resident(x, y, z)).flatten());
    let Some((sky, block)) = kept else { return 0.5 };
    let darken = crate::environment::sky_darken(shared);
    let level = f64::from(sky.saturating_sub(darken).max(block)) / 15.0;
    let ambient = crate::environment::place(shared).ambient;
    level / (4.0 - 3.0 * level) * (1.0 - ambient) + ambient
}

/// How much a creature likes a spot to wander to (the game's `getWalkTargetValue`):
/// animals grass most, then light; monsters the dark; others any.
fn walk_value(shared: &Shared, m: &Mob, x: i32, y: i32, z: i32) -> f64 {
    if m.kind.category() == Category::Creature {
        if block_here(shared, x, y - 1, z) == "grass_block" { 10.0 } else { brightness(shared, x, y, z) - 0.5 }
    } else if m.kind.hostile() {
        0.5 - brightness(shared, x, y, z)
    } else {
        0.0
    }
}

/// A spot to wander or run to (the game's `LandRandomPos`, or `DefaultRandomPos`
/// when not `land`): the best of ten tries within `h` blocks across and `v` up or
/// down, where it could stand, not costly for it to stand on, and (on land) out
/// of anything solid and not in water.
fn random_spot(shared: &Shared, m: &Mob, h: i32, v: i32, land: bool, rng: &mut Rng) -> Option<(f64, f64, f64)> {
    let malus = path_malus(m.kind);
    let full = |x: i32, y: i32, z: i32| shared.world.block_at_resident(x, y, z).is_some_and(|s| physics::boxes_of(s) == [[0, 0, 0, 64, 64, 64]]);
    let mut best: Option<((i32, i32, i32), f64)> = None;
    for _ in 0..10 {
        let pick = |rng: &mut Rng, r: i32| (rng.next() % (2 * r as u64 + 1)) as i32 - r;
        let (dx, dy, dz) = (pick(rng, h), pick(rng, v), pick(rng, h));
        let mut at = ((m.pos.0 + f64::from(dx)).floor() as i32, (m.pos.1 + f64::from(dy)).floor() as i32, (m.pos.2 + f64::from(dz)).floor() as i32);
        if !(shared.limits().0..=shared.limits().1).contains(&at.1) || !full(at.0, at.1 - 1, at.2) {
            continue;
        }
        if land {
            while top(shared, at.0, at.1, at.2) != 0 && at.1 <= shared.limits().1 {
                at.1 += 1;
            }
            if water_at(shared, at.0, at.1, at.2) {
                continue;
            }
        }
        if malus[usize::from(pathfind::type_at(&shared.world.sight(), at.0, at.1, at.2))] != 0.0 {
            continue;
        }
        let value = walk_value(shared, m, at.0, at.1, at.2);
        if best.is_none_or(|b| value > b.1) {
            best = Some((at, value));
        }
    }
    best.map(|(at, _)| (f64::from(at.0) + 0.5, f64::from(at.1), f64::from(at.2) + 0.5))
}

/// On fire, the nearest water within five blocks (three high) to run to (the game's `PanicGoal`).
fn water_near(shared: &Shared, m: &Mob) -> Option<(f64, f64, f64)> {
    if m.burning == 0 {
        return None;
    }
    let (x, y, z) = (cell(m.pos.0), cell(m.pos.1), cell(m.pos.2));
    let mut spots: Vec<(i32, i32, i32)> = (-5..=5).flat_map(|dx| (-1..=1).flat_map(move |dy| (-5..=5).map(move |dz| (x + dx, y + dy, z + dz)))).filter(|p| water_at(shared, p.0, p.1, p.2)).collect();
    spots.sort_by_key(|p| (p.0 - x).abs() + (p.1 - y).abs() + (p.2 - z).abs());
    spots.first().map(|p| (f64::from(p.0), f64::from(p.1), f64::from(p.2)))
}

/// What the pathfinder needs to know of a creature (see `pathfind`).
fn walker_of(shared: &Shared, m: &Mob) -> pathfind::Walker {
    let a = m.kind.attr();
    // Willing to drop three blocks; one after a quarry more, the healthier it is
    // and the harder the game (the game's `getMaxFallDistance`).
    let max_fall = if m.hunting && m.kind != Kind::Villager {
        let spare = (m.health - m.most_health() * 0.33) as i32 - (3 - i32::from(shared.rules.difficulty())) * 4;
        3 + spare.max(0)
    } else {
        3
    };
    let opens_doors = match m.kind {
        Kind::Villager | Kind::Piglin | Kind::PiglinBrute => true,
        Kind::Zombie | Kind::Husk | Kind::ZombieVillager => shared.rules.difficulty() == 3,
        Kind::Vindicator => vindicator_breaks_doors(shared, m),
        _ => false,
    };
    pathfind::Walker {
        width: a.width,
        height: a.height,
        step: a.step,
        malus: path_malus(m.kind),
        opens_doors,
        floats: floats(m.kind),
        max_fall,
        range: a.follow.max(8.0),
        pos: m.pos,
        on_ground: m.on_ground,
        on_lava: m.kind == Kind::Strider,
    }
}

/// Whether a creature keeps its head above water (the game's `FloatGoal`, or a
/// brain that swims), and so may path across water.
fn floats(kind: Kind) -> bool {
    matches!(
        kind,
        Kind::Bee | Kind::Chicken | Kind::Cow | Kind::Mooshroom | Kind::Horse | Kind::Donkey | Kind::Mule | Kind::SkeletonHorse | Kind::ZombieHorse | Kind::Llama | Kind::TraderLlama | Kind::Cat | Kind::Ocelot | Kind::Fox | Kind::HappyGhast | Kind::Panda | Kind::Parrot | Kind::Pig | Kind::PolarBear | Kind::Rabbit | Kind::Sheep | Kind::Wolf | Kind::Creeper | Kind::Enderman | Kind::Endermite | Kind::Ravager | Kind::Silverfish | Kind::Vex | Kind::Witch | Kind::Evoker | Kind::Illusioner | Kind::Pillager | Kind::Vindicator | Kind::Spider | Kind::CaveSpider | Kind::WanderingTrader | Kind::Villager | Kind::Goat | Kind::Camel | Kind::CamelHusk | Kind::Armadillo | Kind::Sniffer
    )
}

/// What each path type costs a kind of creature, or -1 where it will not go:
/// the game's defaults, with each creature's own changes (its `setPathfindingMalus`).
fn path_malus(kind: Kind) -> [f32; 27] {
    use pathfind::kind::*;
    let mut m = pathfind::DEFAULT_MALUS;
    let mut set = |t: u8, v: f32| m[usize::from(t)] = v;
    let animal = matches!(
        kind,
        Kind::Pig | Kind::Cow | Kind::Mooshroom | Kind::Sheep | Kind::Chicken | Kind::Horse | Kind::Donkey | Kind::Mule | Kind::SkeletonHorse | Kind::ZombieHorse | Kind::Llama | Kind::TraderLlama | Kind::Rabbit | Kind::Wolf | Kind::Fox | Kind::Cat | Kind::Ocelot | Kind::Panda | Kind::PolarBear | Kind::Goat | Kind::Bee | Kind::Turtle | Kind::Frog | Kind::Axolotl | Kind::Armadillo | Kind::Camel | Kind::CamelHusk | Kind::Sniffer | Kind::Hoglin | Kind::Strider | Kind::Parrot | Kind::HappyGhast
    );
    // Animals, villagers and piglins keep out of fire and shy from what is next to it.
    if animal || matches!(kind, Kind::Villager | Kind::WanderingTrader | Kind::Piglin | Kind::PiglinBrute | Kind::CopperGolem) {
        set(FIRE, -1.0);
        set(FIRE_IN_NEIGHBOR, 16.0);
    }
    match kind {
        Kind::CopperGolem => set(DAMAGING_IN_NEIGHBOR, 16.0),
        Kind::Chicken | Kind::Axolotl | Kind::Drowned => set(WATER, 0.0),
        Kind::Bee => {
            set(AVOID_IN_AIR, -1.0);
            set(FENCE, -1.0);
            set(WATER, -1.0);
            set(WATER_BORDER, 16.0);
        }
        Kind::Fox => {
            set(DAMAGING, 0.0);
            set(DAMAGING_IN_NEIGHBOR, 0.0);
        }
        Kind::Frog => {
            set(DROP_DOWN, -1.0);
            set(WATER, 4.0);
        }
        Kind::Goat | Kind::Wolf => {
            set(POWDER_SNOW, -1.0);
            set(ON_TOP_OF_POWDER_SNOW, -1.0);
        }
        Kind::Parrot => {
            set(AVOID_IN_AIR, -1.0);
            set(FIRE_IN_NEIGHBOR, -1.0);
        }
        Kind::Sniffer => {
            set(DAMAGE_CAUTIOUS, -1.0);
            set(ON_TOP_OF_POWDER_SNOW, -1.0);
            set(WATER, -1.0);
        }
        Kind::Turtle => {
            set(DOOR_IRON_CLOSED, -1.0);
            set(DOOR_OPEN, -1.0);
            set(DOOR_WOOD_CLOSED, -1.0);
            set(WATER, 0.0);
        }
        Kind::Blaze => {
            set(FIRE, 0.0);
            set(FIRE_IN_NEIGHBOR, 0.0);
            set(LAVA, 8.0);
            set(WATER, -1.0);
        }
        Kind::Enderman => set(WATER, -1.0),
        Kind::Ravager => set(LEAVES, 0.0),
        Kind::Strider => {
            set(FIRE, 0.0);
            set(FIRE_IN_NEIGHBOR, 0.0);
            set(LAVA, 0.0);
            set(WATER, -1.0);
        }
        Kind::Breeze => {
            set(FIRE, -1.0);
            set(ON_TOP_OF_DROP_DOWN, -1.0);
        }
        Kind::Creaking | Kind::Warden => {
            set(DAMAGING, 8.0);
            set(FIRE, 0.0);
            set(FIRE_IN_NEIGHBOR, 0.0);
            set(LAVA, 8.0);
            set(POWDER_SNOW, 8.0);
            if kind == Kind::Warden {
                set(UNPASSABLE_RAIL, 0.0);
            }
        }
        Kind::WitherSkeleton | Kind::ZombifiedPiglin => set(LAVA, 8.0),
        Kind::Frostbite => {
            set(POWDER_SNOW, 0.0);
            set(ON_TOP_OF_POWDER_SNOW, 0.0);
        }
        _ => {}
    }
    m
}

/// The height a creature would stand at in a column near `around`: the first
/// cell going down with room to stand and ground under it.
fn ground_y(shared: &Shared, x: i32, z: i32, around: i32) -> i32 {
    (around - 8..=around + 4).rev().find(|&y| top(shared, x, y, z) == 0 && top(shared, x, y + 1, z) == 0 && !matches!(top(shared, x, y - 1, z), 0 | 255)).unwrap_or(around)
}

/// The angle `from` turned towards `to` by at most `most` degrees (the game's `Mth.rotateTowards`).
fn turn_towards(from: f32, to: f32, most: f32) -> f32 {
    let gap = (to - from + 540.0).rem_euclid(360.0) - 180.0;
    from + gap.clamp(-most, most)
}

/// Where a creature looks (the game's `LookControl`, with its look-at-player and
/// look-around goals): now and then (a chance in fifty a tick) at the nearest player
/// within eight blocks, for two to four seconds, following them; or, standing
/// idle, somewhere about it for one to two. A hunter looks at what it hunts. The
/// head turns by up to ten degrees a tick, up and down by up to forty; it keeps
/// within 75 degrees of the way the body faces, turning back to it when it has
/// nothing to look at.
fn look_about(m: &mut Mob, players: &[(f64, f64, f64)], rng: &mut Rng) {
    if m.dead > 0 || m.asleep {
        return;
    }
    // A phantom looks where it flies (its pitch set by its flight).
    if m.kind == Kind::Phantom {
        m.view.head = m.yaw;
        return;
    }
    let eye = m.pos.1 + m.kind.attr().height * 0.85;
    let d2 = |p: &(f64, f64, f64)| (p.0 - m.pos.0).powi(2) + (p.1 - m.pos.1).powi(2) + (p.2 - m.pos.2).powi(2);
    let range = look_range(m.kind);
    let nearest = players.iter().filter(|p| d2(p) < range * range).min_by(|a, b| d2(a).total_cmp(&d2(b))).copied();
    let looking_at = if let (true, Some((tx, tz))) = (m.hunting, m.target) {
        // At its quarry: the player standing there, or the spot.
        let quarry = players.iter().find(|p| (p.0 - tx).powi(2) + (p.2 - tz).powi(2) < 2.0).map(|p| (p.0, p.1 + 1.62, p.2));
        Some(quarry.unwrap_or((tx, m.high.max(m.pos.1) + 1.0, tz)))
    } else if m.view.gaze > 0 {
        m.view.gaze -= 1;
        if m.view.gaze_player {
            match nearest {
                Some(p) => Some((p.0, p.1 + 1.62, p.2)),
                None => {
                    m.view.gaze = 0;
                    None
                }
            }
        } else {
            Some(m.view.gaze_at)
        }
    } else {
        if rng.unit() < 0.02 {
            if let Some(p) = nearest {
                m.view.gaze_player = true;
                m.view.gaze = 40 + (rng.next() % 40) as u16;
                Some((p.0, p.1 + 1.62, p.2))
            } else if m.target.is_none() {
                let angle = rng.range(0.0, std::f64::consts::TAU);
                m.view.gaze_player = false;
                m.view.gaze_at = (m.pos.0 + angle.cos(), eye, m.pos.2 + angle.sin());
                m.view.gaze = 20 + (rng.next() % 20) as u16;
                Some(m.view.gaze_at)
            } else {
                None
            }
        } else {
            None
        }
    };
    match looking_at {
        Some((x, y, z)) => {
            let (dx, dy, dz) = (x - m.pos.0, y - eye, z - m.pos.2);
            let yaw = (dz.atan2(dx).to_degrees() - 90.0) as f32;
            let pitch = (-dy.atan2(dx.hypot(dz)).to_degrees()) as f32;
            m.view.head = turn_towards(m.view.head, yaw, 10.0);
            m.view.pitch = turn_towards(m.view.pitch, pitch, 40.0);
        }
        None => {
            m.view.head = turn_towards(m.view.head, m.yaw, 10.0);
            m.view.pitch = 0.0;
        }
    }
    // Never further round than 75 degrees from the body.
    let off = (m.view.head - m.yaw + 540.0).rem_euclid(360.0) - 180.0;
    if off.abs() > 75.0 {
        if m.path.is_empty() && m.target.is_none() {
            // Standing still, the body turns after the head.
            m.yaw = turn_towards(m.yaw, m.view.head, 10.0);
        } else {
            m.view.head = m.yaw + off.clamp(-75.0, 75.0);
        }
    }
}

/// Tells the players near how a creature moves, as the game's `ServerEntity`
/// does: every third tick (every other for an allay), a small move with its
/// angles when it has moved or turned (their games glide it there over those
/// ticks), the exact place after twenty seconds or when it lands or leaves the
/// ground, its movement when that changes, and where its head points.
fn sync(shared: &Shared, m: &mut Mob) {
    use titan_protocol::packets::play::{MoveEntityPos, MoveEntityRot, SetEntityMotion, pack_angle};
    let (id, pos, yaw, on_ground) = (m.id, m.pos, m.yaw, m.on_ground);
    let near = |packet: std::sync::Arc<[u8]>| shared.players.broadcast_near(packet, cell(pos.0), cell(pos.2));
    let v = &mut m.view;
    if !v.started {
        // As the creature was first shown.
        v.started = true;
        v.head = yaw;
        v.sent_yaw = pack_angle(yaw);
        v.sent_head = pack_angle(yaw);
        v.ground = on_ground;
        v.last = pos;
    }
    let velocity = (pos.0 - v.last.0, pos.1 - v.last.1, pos.2 - v.last.2);
    v.last = pos;
    let interval = if m.kind == Kind::Allay { 2 } else { 3 };
    if v.tick % interval == 0 {
        let (y, x) = (pack_angle(yaw), pack_angle(v.pitch));
        let turned = y != v.sent_yaw || x != v.sent_pitch;
        if m.mount.is_some() {
            // Riding: its seat moves it; only which way it faces is told.
            if turned {
                near(frame(&MoveEntityRot { entity_id: id, yaw, pitch: v.pitch, on_ground }));
                (v.sent_yaw, v.sent_pitch) = (y, x);
            }
            m.sent = pos;
        } else {
            v.teleport += 1;
            let sent = m.sent;
            let moved = (pos.0 - sent.0).powi(2) + (pos.1 - sent.1).powi(2) + (pos.2 - sent.2).powi(2) >= 7.629_394_531_25e-6;
            let send_position = moved || v.tick % 60 == 0;
            let encode = |a: f64, b: f64| (a * 4096.0).round() as i64 - (b * 4096.0).round() as i64;
            let delta = [encode(pos.0, sent.0), encode(pos.1, sent.1), encode(pos.2, sent.2)];
            let fits = delta.iter().all(|d| (-32768..=32767).contains(d));
            let exact = |v: &mut View, m_sent: &mut (f64, f64, f64)| {
                near(frame(&EntityPositionSync { entity_id: id, x: pos.0, y: pos.1, z: pos.2, yaw, pitch: v.pitch, head_yaw: v.head, on_ground }));
                *m_sent = pos;
                (v.sent_yaw, v.sent_pitch, v.sent_head) = (y, x, pack_angle(v.head));
            };
            if v.teleport > 400 || v.ground != on_ground {
                v.ground = on_ground;
                v.teleport = 0;
                exact(v, &mut m.sent);
            } else if send_position {
                if !fits {
                    exact(v, &mut m.sent);
                } else {
                    let delta = delta.map(|d| d as i16);
                    if turned {
                        near(frame(&MoveEntityPosRot { entity_id: id, delta, yaw, pitch: v.pitch, on_ground }));
                        (v.sent_yaw, v.sent_pitch) = (y, x);
                    } else {
                        near(frame(&MoveEntityPos { entity_id: id, delta, on_ground }));
                    }
                    m.sent = pos;
                }
            } else if turned {
                near(frame(&MoveEntityRot { entity_id: id, yaw, pitch: v.pitch, on_ground }));
                (v.sent_yaw, v.sent_pitch) = (y, x);
            }
            // Its movement (a bat's is not told).
            let change = (velocity.0 - v.sent_vel.0).powi(2) + (velocity.1 - v.sent_vel.1).powi(2) + (velocity.2 - v.sent_vel.2).powi(2);
            let still = velocity == (0.0, 0.0, 0.0);
            if m.kind != Kind::Bat && (change > 1e-7 || (change > 0.0 && still)) {
                v.sent_vel = velocity;
                near(frame(&SetEntityMotion { entity_id: id, velocity }));
            }
        }
        let head = pack_angle(v.head);
        if head != v.sent_head {
            v.sent_head = head;
            near(frame(&RotateHead { entity_id: id, yaw: v.head }));
        }
    }
    v.tick += 1;
}

/// Whether the block at a place is a wooden door (which a villager opens).
fn wooden_door(shared: &Shared, x: i32, y: i32, z: i32) -> bool {
    shared.world.block_at_resident(x, y, z).is_some_and(|s| {
        let name = shared.world.blocks().name_of(s);
        name.ends_with("_door") && name != "iron_door"
    })
}

/// Opens or shuts the door with a half at `pos` (both halves), with its sound.
fn set_door(shared: &Shared, pos: (i32, i32, i32), open: bool) {
    let blocks = shared.world.blocks();
    let Some(state) = shared.world.block_at_resident(pos.0, pos.1, pos.2) else { return };
    let bottom = if blocks.property(state, "half") == Some("upper") { (pos.0, pos.1 - 1, pos.2) } else { pos };
    let value = if open { "true" } else { "false" };
    let mut changed = false;
    for half in [bottom, (bottom.0, bottom.1 + 1, bottom.2)] {
        if let Some(s) = shared.world.block_at_resident(half.0, half.1, half.2).filter(|s| blocks.name_of(*s).ends_with("_door")) {
            if blocks.property(s, "open") != Some(value) {
                let _ = shared.edit_block(half, blocks.changed(s, &[("open", value)]));
                changed = true;
            }
        }
    }
    if changed {
        // The game's door sounds: 1006 opening, 1012 shutting.
        shared.players.broadcast_near(frame(&titan_protocol::packets::play::LevelEvent { event: if open { 1006 } else { 1012 }, pos: bottom, data: 0 }), bottom.0, bottom.2);
    }
}

/// Whether nothing solid is overhead for a good way up.
fn open_sky(shared: &Shared, x: i32, y: i32, z: i32) -> bool {
    (y + 2..y + 48).all(|h| passable(shared, x, h, z) || shared.world.block_at_resident(x, h, z).is_none())
}

/// The kinds of creature the game brings by itself, each with the name its
/// biome lists go by and how many a full set of chunks round one player may
/// hold (the game's `MobCategory`; monsters and animals follow the settings).
const SPAWNING: [(Category, &str, usize); 7] = [
    (Category::Monster, "monster", 70),
    (Category::Creature, "creature", 10),
    (Category::Ambient, "ambient", 15),
    (Category::Axolotl, "axolotls", 5),
    (Category::Underground, "underground_water_creature", 5),
    (Category::Water, "water_creature", 5),
    (Category::Fish, "water_ambient", 20),
];
/// The chunks round one player that creatures are counted over: 17 by 17.
const SPAWN_CHUNKS: usize = 289;
/// Creatures come no nearer a player than this, and no further than the next.
const SPAWN_NEAREST: f64 = 24.0;
/// Animals are only tried for this often; everything else every tick.
const ANIMALS_EVERY: i64 = 400;
const SEA_LEVEL: i32 = 63;

/// What the light is like where a creature might come: the sky's dimming, and the weather.
struct Light {
    place: Arc<crate::environment::Place>,
    darken: u8,
    thunder: bool,
    /// How bright the moon is, 0 to 1 (slimes of the swamp come by it).
    moon: f64,
}

impl Light {
    #[cfg(test)]
    fn dimmed(shared: &Shared, darken: u8) -> Self {
        Self { place: crate::environment::place(shared), darken, thunder: false, moon: 0.0 }
    }

    fn now(shared: &Shared) -> Self {
        // (How the moon favours slimes: the game's `moon` timeline has it from a half at the full moon to nothing at the new.)
        Self { place: crate::environment::place(shared), darken: crate::environment::sky_darken(shared), thunder: crate::environment::weathers(shared) && shared.weather() >= 2, moon: crate::environment::number(shared, "gameplay/surface_slime_spawn_chance", None) * 2.0 }
    }

    /// The sky's light and the blocks' light at a place; `None` while the chunk's
    /// light is not worked out (it is asked for).
    fn at(&self, shared: &Shared, x: i32, y: i32, z: i32) -> Option<(u8, u8)> {
        let found = shared.world.light_kept(x, y, z).or_else(|| {
            if !shared.mobs.may_work_out((x >> 4, z >> 4)) {
                return None;
            }
            shared.world.work_out_light(x >> 4, z >> 4);
            shared.world.light_kept(x, y, z)
        })?;
        // Only the overworld has a sky.
        Some(if shared.like() == 0 { found } else { (0, found.1) })
    }

    /// The biome at a place, on the same terms.
    fn biome(&self, shared: &Shared, x: i32, y: i32, z: i32) -> Option<String> {
        (shared.world.biomes_kept(x >> 4, z >> 4) || shared.mobs.may_work_out((x >> 4, z >> 4))).then(|| shared.world.biome_at(x, y, z))
    }

    /// The light a creature would see: the brighter of the blocks' light and what is left of the sky's.
    fn seen(&self, shared: &Shared, x: i32, y: i32, z: i32, darken: u8) -> Option<u8> {
        self.at(shared, x, y, z).map(|(sky, block)| block.max(sky.saturating_sub(darken)))
    }

    /// Dark enough for a monster (the game's `isDarkEnoughToSpawn`): the less of the
    /// sky's light reaches the place the likelier; no light from blocks at all in the
    /// overworld and the end; and then dark by the luck of a throw.
    fn dark(&self, shared: &Shared, x: i32, y: i32, z: i32, rng: &mut Rng) -> bool {
        let Some((sky, block)) = self.at(shared, x, y, z) else { return false };
        if u64::from(sky) > rng.next() % 32 {
            return false;
        }
        // The nether allows any light from blocks; the others none (unless a pack's type says).
        if self.place.monster_block_light < 15 && block > self.place.monster_block_light {
            return false;
        }
        let seen = block.max(sky.saturating_sub(if self.thunder { 10 } else { self.darken }));
        i64::from(seen) <= crate::environment::sampled(&self.place.monster_light, &mut || rng.unit())
    }
}

/// The fluid at a place in a chunk that is in memory.
fn fluid_here(shared: &Shared, x: i32, y: i32, z: i32) -> Option<crate::fluid::Fluid> {
    shared.world.block_at_resident(x, y, z).and_then(|s| shared.world.blocks().fluid_of(s)).map(|f| f.0)
}

/// The name of the block at a place in a chunk that is in memory.
fn block_here(shared: &Shared, x: i32, y: i32, z: i32) -> &'static str {
    shared.world.block_at_resident(x, y, z).map_or("", |s| shared.world.blocks().name_of(s))
}

/// One round of the game's natural spawning (`NaturalSpawner`), which is what
/// decides how fast a world fills and where.
///
/// Creatures are counted by kind over the chunks within eight of a player.
/// Each kind with room left gets one try in every such chunk within 128
/// blocks of a player: a place anywhere in it from the bottom of the world
/// to just over the ground. From that place up to three packs wander a few
/// blocks a step, each taking a creature from the biome's list at its first
/// good spot and putting up to a group of it wherever the creature's own
/// rules allow. Most tries land in rock or open air and come to nothing,
/// which is how the game gets the rates it has.
fn natural_spawns(shared: &Shared, players: &[(f64, f64, f64)], monsters: bool, ticks: i64, list: &mut Vec<Mob>, rng: &mut Rng) {
    let chunk_of = |p: &(f64, f64, f64)| (cell(p.0) >> 4, cell(p.2) >> 4);
    // The chunks in memory within eight of a player.
    let loaded = shared.world.residents(&shared.world.chunks_near(players, 8.min(i32::from(shared.live.simulation_distance()))));
    if loaded.is_empty() {
        return;
    }
    // How many of each kind there are: over all, and near each player.
    let slot = |c: Category| SPAWNING.iter().position(|s| s.0 == c);
    let counted = |m: &Mob| {
        m.dead == 0
            && match m.kind.category() {
                // Animals that came with their chunks count; tamed and ridden ones, and villagers, do not.
                Category::Creature => !m.kind.uncounted() && !m.saddled && !m.tamed,
                // Creatures that belong to a structure are not the wild ones being counted.
                _ => m.home.is_none() && !m.kind.boss(),
            }
            // Nor is any that is to stay.
            && !m.stays()
    };
    let mut total = [0usize; 7];
    let mut local = vec![[0usize; 7]; players.len()];
    for m in list.iter().filter(|m| counted(m)) {
        let Some(i) = slot(m.kind.category()) else { continue };
        total[i] += 1;
        let (mx, mz) = (cell(m.pos.0) >> 4, cell(m.pos.2) >> 4);
        for (n, p) in players.iter().enumerate() {
            let (cx, cz) = chunk_of(p);
            if (mx - cx).abs() <= 8 && (mz - cz).abs() <= 8 {
                local[n][i] += 1;
            }
        }
    }
    let most = |i: usize| match SPAWNING[i].0 {
        Category::Monster => shared.config.monsters_per_player as usize,
        Category::Creature => shared.config.animals_per_player as usize,
        _ => SPAWNING[i].2,
    };
    // The kinds with room left over all; animals only now and then.
    let open: Vec<usize> = (0..SPAWNING.len())
        .filter(|&i| match SPAWNING[i].0 {
            Category::Monster => monsters,
            Category::Creature => ticks % ANIMALS_EVERY == 0,
            _ => true,
        })
        .filter(|&i| total[i] < most(i) * loaded.len() / SPAWN_CHUNKS)
        .collect();
    if open.is_empty() {
        return;
    }
    let light = Light::now(shared);
    shared.world.tick_looked();
    // A few milliseconds a tick at most: past that the chunks left (it starts anywhere
    // among them) wait for the next tick, so a slow machine spawns a little slower
    // rather than falling behind.
    let until = clock() + SPAWN_NANOS_A_TICK;
    let first = (rng.next() % loaded.len() as u64) as usize;
    for &(cx, cz) in loaded[first..].iter().chain(&loaded[..first]) {
        if clock() > until {
            break;
        }
        // Only chunks with a player within 128 blocks of their middle.
        let (mx, mz) = (f64::from(cx * 16 + 8), f64::from(cz * 16 + 8));
        if !players.iter().any(|p| (p.0 - mx).powi(2) + (p.2 - mz).powi(2) < DESPAWN_DISTANCE * DESPAWN_DISTANCE) {
            continue;
        }
        for &i in &open {
            // Room near at least one of the players this chunk is near.
            let in_reach = |p: &(f64, f64, f64)| {
                let (px, pz) = chunk_of(p);
                (cx - px).abs() <= 8 && (cz - pz).abs() <= 8
            };
            if !players.iter().enumerate().any(|(n, p)| in_reach(p) && local[n][i] < most(i)) {
                continue;
            }
            let before = list.len();
            spawn_try(shared, players, SPAWNING[i], (cx, cz), &light, list, rng);
            for m in &list[before..] {
                let (ax, az) = (cell(m.pos.0) >> 4, cell(m.pos.2) >> 4);
                for (n, p) in players.iter().enumerate() {
                    let (px, pz) = chunk_of(p);
                    if (ax - px).abs() <= 8 && (az - pz).abs() <= 8 {
                        local[n][i] += 1;
                    }
                }
            }
        }
    }
}

/// One try for one kind of creature in one chunk (the game's `spawnCategoryForChunk`).
fn spawn_try(shared: &Shared, players: &[(f64, f64, f64)], (category, table, _): (Category, &str, usize), (cx, cz): (i32, i32), light: &Light, list: &mut Vec<Mob>, rng: &mut Rng) {
    let (x, z) = (cx * 16 + (rng.next() % 16) as i32, cz * 16 + (rng.next() % 16) as i32);
    let Some((top, _)) = shared.world.top_block(x, z) else { return };
    // Anywhere from the bottom of the world to just over the highest block.
    let bottom = shared.limits().0;
    let y = bottom + (rng.next() % (top + 2 - bottom + 1).max(1) as u64) as i32;
    if y < bottom + 1 {
        return;
    }
    // Inside solid rock, which is where most tries end.
    let flags = cell_flags(shared, x, y, z);
    if flags & FIRM != 0 && flags & PASS == 0 {
        return;
    }
    let spawn = if shared.dim == 0 { Some(shared.world.spawn()) } else { None };
    let mut cluster = 0;
    'packs: for _ in 0..3 {
        let (mut px, mut pz) = (x, z);
        let mut pack: Option<Kind> = None;
        let mut tries = (rng.unit() * 4.0).ceil() as u32;
        let mut made = 0;
        let mut n = 0;
        while n < tries {
            n += 1;
            px += (rng.next() % 6) as i32 - (rng.next() % 6) as i32;
            pz += (rng.next() % 6) as i32 - (rng.next() % 6) as i32;
            let at = (f64::from(px) + 0.5, f64::from(y), f64::from(pz) + 0.5);
            let nearest = players.iter().map(|p| (p.0 - at.0).powi(2) + (p.1 - at.1).powi(2) + (p.2 - at.2).powi(2)).fold(f64::MAX, f64::min);
            // Not within sight of a player, nor on top of where new players appear.
            if nearest <= SPAWN_NEAREST * SPAWN_NEAREST || spawn.is_some_and(|s| (s.0 - at.0).powi(2) + (s.1 - at.1).powi(2) + (s.2 - at.2).powi(2) < SPAWN_NEAREST * SPAWN_NEAREST) {
                continue;
            }
            if (px >> 4, pz >> 4) != (cx, cz) && !shared.world.is_resident(px >> 4, pz >> 4) {
                continue;
            }
            let kind = match pack {
                Some(kind) => kind,
                None => {
                    // The pack is of whatever the biome brings at its first good place.
                    let Some((kind, count)) = creature_for(shared, category, table, (px, y, pz), light, rng) else { continue 'packs };
                    pack = Some(kind);
                    tries = count;
                    kind
                }
            };
            if nearest > DESPAWN_DISTANCE * DESPAWN_DISTANCE || !may_come(shared, kind, (px, y, pz), light, rng) {
                continue;
            }
            // In two of the nether's biomes creatures crowd each other out (their `spawn_costs`).
            if shared.like() == 1 && !room_by_cost(block_here(shared, px, y - 1, pz), kind, (px, y, pz), list) {
                continue;
            }
            put_wild(shared, kind, (px, y, pz), made, list, rng);
            made += 1;
            cluster += 1;
            if cluster >= most_together(kind) {
                return;
            }
            // A school of fish is full at its own size; other packs go on to their count.
            if kind.category() == Category::Fish && made >= most_together(kind) {
                continue 'packs;
            }
        }
    }
}

/// The creature a biome brings of one kind at a place, by the game's weights,
/// and how many of it come together. `None` where the biome brings none, or
/// brings one the server does not have.
fn creature_for(shared: &Shared, category: Category, table: &str, (x, y, z): (i32, i32, i32), light: &Light, rng: &mut Rng) -> Option<(Kind, u32)> {
    // Inside a nether fortress, on its bricks, its own monsters come instead.
    if category == Category::Monster && shared.dim == 1 && block_here(shared, x, y - 1, z) == "nether_bricks" && shared.world.structure_at((x, y, z)).is_some_and(|s| s == "fortress") {
        return pick_of(FORTRESS_SPAWNS, rng);
    }
    // An ocean monument, a witch's hut and a pillager outpost bring their own, and nothing else.
    if category == Category::Monster && shared.dim == 0 {
        // Which structures touch the chunk is worked out in the background the first time.
        if !shared.world.haunts_known(x >> 4, z >> 4) && !shared.mobs.may_work_out((x >> 4, z >> 4)) {
            return None;
        }
        match shared.world.haunt_at((x, y, z)) {
            Some("monument") => return Some((Kind::Guardian, 2 + (rng.next() % 3) as u32)),
            Some("swamp_hut") => return Some((Kind::Witch, 1)),
            Some("pillager_outpost") => return Some((Kind::Pillager, 1)),
            _ => {}
        }
    }
    // Nothing whatever comes of itself in trial chambers and ancient cities.
    if shared.dim == 0 && y < 40 && shared.world.haunts_known(x >> 4, z >> 4) && matches!(shared.world.haunt_at((x, y, z)), Some("trial_chambers" | "ancient_city")) {
        return None;
    }
    let biome = light.biome(shared, x, y, z)?;
    // Rivers have few fish: nearly every try there comes to nothing.
    if category == Category::Fish && biome.contains("river") && rng.unit() < 0.98 {
        return None;
    }
    if crate::spawns::of(&biome, table).is_empty() && category == Category::Monster && shared.like() >= 1 {
        // A biome the server knows only by its ground.
        return pick_of(if shared.like() == 2 { END_SPAWNS } else { nether_spawns(block_here(shared, x, y - 1, z)) }, rng);
    }
    let (name, count) = crate::spawns::pick(&biome, table, rng.next(), rng.next())?;
    let kind = Kind::of_structure(name)?;
    // The nether's striders are listed with its animals; everything else goes by its own kind.
    (kind.category() == category || kind == Kind::Strider).then_some((kind, count))
}

/// One of a list of creatures, by weight, and how many come together.
fn pick_of(table: &[(Kind, u32, u32, u32)], rng: &mut Rng) -> Option<(Kind, u32)> {
    let total: u32 = table.iter().map(|e| e.1).sum();
    let mut pick = (rng.next() % u64::from(total.max(1))) as u32;
    let &(kind, _, least, most) = table.iter().find(|e| {
        let hit = pick < e.1;
        pick = pick.saturating_sub(e.1);
        hit
    })?;
    Some((kind, least + (rng.next() % u64::from(most - least + 1)) as u32))
}

/// The most of a creature one try makes (the game's `getMaxSpawnClusterSize`).
fn most_together(kind: Kind) -> u32 {
    match kind {
        Kind::Ghast => 1,
        Kind::Salmon => 5,
        Kind::Horse | Kind::Donkey | Kind::Llama => 6,
        Kind::Wolf | Kind::Rabbit | Kind::TropicalFish => 8,
        _ => 4,
    }
}

/// Whether a creature may come into being at a place: somewhere of the right
/// sort for it to be (on ground, in water, in lava), and then its own rules
/// (the game's `SpawnPlacements`).
fn may_come(shared: &Shared, kind: Kind, (x, y, z): (i32, i32, i32), light: &Light, rng: &mut Rng) -> bool {
    use crate::fluid::Fluid;
    let right_place = if kind == Kind::Strider {
        fluid_here(shared, x, y, z) == Some(Fluid::Lava)
    } else if in_water_spawner(kind) {
        // In water, with no solid block right over it.
        let over = cell_flags(shared, x, y + 1, z);
        fluid_here(shared, x, y, z) == Some(Fluid::Water) && (over & FIRM == 0 || over & PASS != 0)
    } else {
        // On the ground: something firm underfoot and two clear blocks, out of any fluid.
        standable(shared, x, y, z) && fluid_here(shared, x, y, z).is_none() && fluid_here(shared, x, y + 1, z).is_none()
    };
    right_place && own_rules(shared, kind, (x, y, z), light, false, rng)
}

/// A creature's own rules for where it comes into being, which hold for what a spawner
/// (`spawner`) makes as well, some of them more easily.
fn own_rules(shared: &Shared, kind: Kind, (x, y, z): (i32, i32, i32), light: &Light, spawner: bool, rng: &mut Rng) -> bool {
    use crate::fluid::Fluid;
    let below = block_here(shared, x, y - 1, z);
    let water = |y: i32| fluid_here(shared, x, y, z) == Some(Fluid::Water);
    // Near the sea's surface, with water under and over.
    let surface_water = |y: i32| (SEA_LEVEL - 13..=SEA_LEVEL).contains(&y) && water(y - 1) && water(y + 1);
    if kind == Kind::Strider {
        // In lava that has air over it.
        let top = (y..y + 64).find(|&h| fluid_here(shared, x, h, z) != Some(Fluid::Lava));
        return top.is_some_and(|h| passable(shared, x, h, z));
    }
    if in_water_spawner(kind) {
        return match kind {
            Kind::Drowned => {
                let Some(biome) = light.biome(shared, x, y, z) else { return false };
                let often = if biome.contains("river") { rng.next() % 15 == 0 } else { rng.next() % 40 == 0 && y < SEA_LEVEL - 5 };
                water(y - 1) && often && light.dark(shared, x, y, z, rng)
            }
            // Guardians come only in their monument (see `creature_for`), mostly out of the sky's sight.
            Kind::Guardian => water(y - 1) && (rng.next() % 20 == 0 || !open_sky(shared, x, y, z)),
            Kind::ElderGuardian => false,
            Kind::GlowSquid => y <= SEA_LEVEL - 33 && light.seen(shared, x, y, z, 0) == Some(0),
            Kind::Axolotl => below == "clay",
            // Five to twenty-five blocks under the sea's surface.
            Kind::Nautilus | Kind::ZombieNautilus => (SEA_LEVEL - 25..=SEA_LEVEL - 5).contains(&y) && water(y - 1) && water(y + 1),
            Kind::TropicalFish => water(y - 1) && water(y + 1) && (surface_water(y) || light.biome(shared, x, y, z).is_some_and(|b| b == "lush_caves")),
            _ => surface_water(y),
        };
    }
    // The light an animal needs, whatever the hour: the sky's counts in full.
    let bright = |shared: &Shared| light.seen(shared, x, y, z, 0).is_some_and(|seen| seen > 8);
    match kind {
        Kind::Slime | Kind::Villager | Kind::IronGolem | Kind::SnowGolem | Kind::Shulker | Kind::Phantom | Kind::WanderingTrader if spawner => true,
        Kind::Bat => {
            // Under the surface, in near darkness, on plain stone.
            let under = shared.world.top_block(x, z).is_some_and(|(top, _)| y < top);
            under && matches!(below, "stone" | "granite" | "diorite" | "andesite" | "tuff" | "deepslate") && light.seen(shared, x, y, z, light.darken).is_some_and(|seen| u64::from(seen) <= rng.next() % 4)
        }
        Kind::Slime => {
            // Deep down in one chunk in ten, whatever the light.
            if y < 40 {
                return rng.next() % 10 == 0 && slime_chunk(shared.world.seed() as i64, x >> 4, z >> 4);
            }
            // On a swamp's surface by night, the likelier the fuller the moon.
            (51..70).contains(&y) && rng.unit() < 0.5 && rng.unit() < light.moon && light.biome(shared, x, y, z).is_some_and(|b| b.contains("swamp")) && light.seen(shared, x, y, z, light.darken).is_some_and(|seen| u64::from(seen) <= rng.next() % 8)
        }
        Kind::Ghast => rng.next() % 20 == 0 && (2..5).all(|d| passable(shared, x, y + d, z)),
        Kind::ZombifiedPiglin | Kind::Piglin | Kind::Hoglin => below != "nether_wart_block",
        Kind::MagmaCube => true,
        // In any light but the brightest.
        Kind::Blaze | Kind::Breeze | Kind::Zoglin | Kind::Silverfish | Kind::Endermite => light.seen(shared, x, y, z, light.darken).is_some_and(|seen| seen < 12),
        Kind::Husk | Kind::Parched | Kind::Stray | Kind::Frostbite if spawner => light.dark(shared, x, y, z, rng),
        // Under the open sky only.
        Kind::Husk | Kind::Stray => light.dark(shared, x, y, z, rng) && open_sky(shared, x, y, z),
        // Three blocks tall.
        Kind::Enderman => light.dark(shared, x, y, z, rng) && passable(shared, x, y + 2, z),
        Kind::Ocelot => rng.next() % 3 != 0 && animal_ground(kind, below, y),
        kind if kind.category() == Category::Creature => animal_ground(kind, below, y) && bright(shared),
        _ => light.dark(shared, x, y, z, rng),
    }
}

/// Whether an animal may come standing on `below` at height `y` (the game's
/// `*_spawnable_on` block tags, as each animal's spawn rule uses them).
fn animal_ground(kind: Kind, below: &str, y: i32) -> bool {
    match kind {
        Kind::Rabbit => matches!(below, "grass_block" | "snow" | "snow_block" | "sand"),
        Kind::Fox | Kind::Wolf => matches!(below, "grass_block" | "snow" | "snow_block" | "podzol" | "coarse_dirt"),
        Kind::Goat => matches!(below, "stone" | "snow" | "snow_block" | "packed_ice" | "gravel"),
        Kind::PolarBear => matches!(below, "ice" | "grass_block" | "snow_block"),
        Kind::Mooshroom => below == "mycelium",
        Kind::Parrot => below == "grass_block" || below.ends_with("_leaves") || below.ends_with("_log"),
        Kind::Ocelot => below == "grass_block" || below.ends_with("_leaves"),
        Kind::Frog => matches!(below, "grass_block" | "mud" | "mangrove_roots" | "muddy_mangrove_roots"),
        Kind::Armadillo => matches!(below, "grass_block" | "red_sand" | "coarse_dirt") || below.ends_with("terracotta"),
        Kind::Turtle => below == "sand" && y < SEA_LEVEL + 4,
        _ => below == "grass_block",
    }
}

/// How likely each of a group after its first is to be young (the game's `AgeableMobGroupData`),
/// `nth` being how many came before it.
fn young_odds(kind: Kind, nth: u32) -> f64 {
    match kind {
        _ if nth == 0 || !(matches!(kind.category(), Category::Creature | Category::Water | Category::Underground) || matches!(kind, Kind::Axolotl | Kind::Strider | Kind::ZombieHorse)) => 0.0,
        Kind::Villager | Kind::WanderingTrader | Kind::TraderLlama | Kind::Parrot | Kind::Frog | Kind::Tadpole | Kind::Allay | Kind::Wolf | Kind::Hoglin => 0.0,
        Kind::Fox | Kind::Axolotl => f64::from(u8::from(nth >= 2)),
        Kind::Rabbit | Kind::PolarBear | Kind::Ocelot => 1.0,
        Kind::Strider => 0.5,
        Kind::Donkey | Kind::Mule | Kind::ZombieHorse | Kind::Panda => 0.2,
        Kind::Dolphin => 0.1,
        _ => 0.05,
    }
}

/// Makes a creature a young one, and shows it so.
fn young(shared: &Shared, m: &mut Mob) {
    m.baby = GROW_TICKS;
    shared.players.broadcast(frame(&SetEntityData { entity_id: m.id, entries: vec![baby_data(m)] }));
}

/// One wild creature, where the spawner put it: the `nth` of its group.
fn put_wild(shared: &Shared, kind: Kind, (x, y, z): (i32, i32, i32), nth: u32, list: &mut Vec<Mob>, rng: &mut Rng) {
    let wet = in_water_spawner(kind);
    // A strider sits on top of its lava.
    let y = if kind == Kind::Strider { (y..y + 64).find(|&h| fluid_here(shared, x, h, z) != Some(crate::fluid::Fluid::Lava)).unwrap_or(y) } else { y };
    let mut m = make(shared, kind, (f64::from(x) + 0.5, f64::from(y) + if wet { 0.2 } else { 0.0 }, f64::from(z) + 0.5), None, rng);
    m.on_ground = !wet;
    m.wait = 0;
    if kind.category() == Category::Creature {
        m.cooldown = 0;
    }
    // One spider in a hundred carries a skeleton; one baby zombie in twenty rides a chicken.
    let jockey = match kind {
        Kind::Spider if rng.next() % 100 == 0 => Some((Kind::Skeleton, true)),
        Kind::Zombie | Kind::Husk | Kind::ZombieVillager if m.baby == ALWAYS_A_BABY && rng.next() % 20 == 0 => Some((Kind::Chicken, false)),
        // One husk in ten comes riding a camel husk, spear in hand, with a parched behind it.
        Kind::Husk if m.baby == 0 && rng.next() % 10 == 0 => Some((Kind::CamelHusk, false)),
        // Half of the drowned that come with a trident come on a zombie nautilus, but not in rivers.
        Kind::Drowned if m.baby == 0 && m.holds("trident") && rng.next() % 2 == 0 && !shared.world.biome_at(x, y, z).contains("river") => Some((Kind::ZombieNautilus, false)),
        Kind::ZombieHorse => Some((Kind::Zombie, true)),
        // One strider in thirty carries a zombified piglin, and a tenth of the others a young one.
        Kind::Strider if m.baby == 0 && rng.next() % 30 == 0 && shared.rules.on(crate::gamerules::rule::SPAWN_MONSTERS) => Some((Kind::ZombifiedPiglin, true)),
        Kind::Strider if m.baby == 0 && rng.next() % 10 == 0 => Some((Kind::Strider, true)),
        _ => None,
    };
    if rng.unit() < young_odds(kind, nth) && jockey.is_none() {
        young(shared, &mut m);
    }
    let id = m.id;
    list.push(m);
    if let Some((other, other_rides)) = jockey {
        ride_together(shared, id, other, other_rides, list, rng);
        if other_rides && matches!(kind, Kind::ZombieHorse | Kind::Strider) {
            let Some(at) = list.iter().position(|m| m.mount == Some(id)) else { return };
            if other == Kind::Strider {
                young(shared, &mut list[at]);
                return;
            }
            let held = if kind == Kind::ZombieHorse { "iron_spear" } else { "warped_fungus_on_a_stick" };
            list[at].gear.retain(|g| g.0 != 0);
            list[at].gear.push((0, held).into());
            shared.players.broadcast(frame(&gear_packet(&list[at])));
            if let Some(strider) = list.iter_mut().find(|m| m.id == id && m.kind == Kind::Strider) {
                strider.saddled = true;
                shared.players.broadcast(frame(&saddle_packet(strider)));
            }
        }
        if other == Kind::CamelHusk {
            if let Some(husk) = list.iter_mut().find(|m| m.id == id) {
                husk.gear.retain(|g| g.0 != 0);
                husk.gear.push((0, "iron_spear").into());
                shared.players.broadcast(frame(&gear_packet(husk)));
            }
            if let Some(camel) = list.iter().find(|m| m.id == id).and_then(|m| m.mount) {
                let mut parched = make(shared, Kind::Parched, (f64::from(x) + 0.5, f64::from(y), f64::from(z) + 0.5), None, rng);
                parched.mount = Some(camel);
                shared.players.broadcast(frame(&titan_protocol::packets::play::SetPassengers { vehicle: camel, passengers: vec![id, parched.id] }));
                list.push(parched);
            }
        }
    }
}

/// Makes a second creature for one just made and sets one on the other's back:
/// `other_rides` says whether the new one is the rider (a skeleton on a
/// spider) or the mount (a chicken under a baby zombie).
fn ride_together(shared: &Shared, first: i32, other: Kind, other_rides: bool, list: &mut Vec<Mob>, rng: &mut Rng) {
    let Some(at) = list.iter().find(|m| m.id == first).map(|m| m.pos) else { return };
    let mut o = make(shared, other, at, None, rng);
    o.wait = 0;
    let (rider, mount) = if other_rides { (o.id, first) } else { (first, o.id) };
    if other_rides {
        o.mount = Some(mount);
    } else if let Some(m) = list.iter_mut().find(|m| m.id == first) {
        m.mount = Some(mount);
    }
    list.push(o);
    shared.players.broadcast(frame(&titan_protocol::packets::play::SetPassengers { vehicle: mount, passengers: vec![rider] }));
}

/// How far above a mount's feet its rider sits.
fn seat_height(mount: Kind) -> f64 {
    match mount {
        Kind::Spider => 0.6,
        Kind::Chicken => 0.45,
        Kind::Ravager => 1.6625,
        _ => 0.9,
    }
}

/// Whether a creature comes into being in water (the drowned and the sea's creatures).
fn in_water_spawner(kind: Kind) -> bool {
    kind.swims() || matches!(kind, Kind::Drowned | Kind::Guardian | Kind::ElderGuardian | Kind::Axolotl)
}

/// Room to stand on solid ground, out of water.
/// A creaking heart as it should be now: uprooted without a pale oak log of its own grain at
/// both ends (unless its creaking is about), else awake at night and dormant by day. What it is
/// then; nothing if there is no heart there.
fn wake_heart(shared: &Shared, heart: (i32, i32, i32), called: bool) -> Option<&'static str> {
    let blocks = shared.world.blocks();
    let state = shared.world.block_at_resident(heart.0, heart.1, heart.2).filter(|s| blocks.name_of(*s) == "creaking_heart")?;
    let axis = blocks.property(state, "axis").unwrap_or("y");
    let (dx, dy, dz) = match axis { "x" => (1, 0, 0), "z" => (0, 0, 1), _ => (0, 1, 0) };
    let logs = [1, -1].iter().all(|d| {
        let there = shared.world.block_at_resident(heart.0 + dx * d, heart.1 + dy * d, heart.2 + dz * d);
        there.is_some_and(|s| crate::script::packs::in_tag("block", "pale_oak_logs", blocks.name_of(s)) && blocks.property(s, "axis").is_none_or(|a| a == axis))
    });
    let now = if !logs && !called { "uprooted" } else if crate::environment::flag_at(shared, "gameplay/creaking_active", heart) { "awake" } else { "dormant" };
    if blocks.property(state, "creaking_heart_state") != Some(now) {
        let _ = shared.edit_block(heart, blocks.changed(state, &[("creaking_heart_state", now)]));
    }
    Some(now)
}

fn dry_floor(shared: &Shared, x: i32, y: i32, z: i32) -> bool {
    standable(shared, x, y, z) && !water_at(shared, x, y, z)
}

/// Whether slimes live under this chunk, as the game decides it from the
/// world's seed (Java's `Random`, seeded from the chunk, gives 0 of 10).
fn slime_chunk(seed: i64, cx: i32, cz: i32) -> bool {
    let s = seed
        .wrapping_add(i64::from(cx.wrapping_mul(cx).wrapping_mul(4_987_142)))
        .wrapping_add(i64::from(cx.wrapping_mul(5_947_611)))
        .wrapping_add(i64::from(cz.wrapping_mul(cz)).wrapping_mul(4_392_871))
        .wrapping_add(i64::from(cz.wrapping_mul(389_711)))
        ^ 987_234_911;
    let mut state = (s ^ 0x5_DEEC_E66D) & ((1 << 48) - 1);
    let mut next = || {
        state = (state.wrapping_mul(0x5_DEEC_E66D).wrapping_add(0xB)) & ((1 << 48) - 1);
        (state >> 17) as i32
    };
    // nextInt(10)
    loop {
        let bits = next();
        let value = bits % 10;
        if bits.wrapping_sub(value).wrapping_add(9) >= 0 {
            return value == 0;
        }
    }
}

/// What the nether's biomes bring, by the ground they are known by: the
/// game's monster spawns for each (kind, weight, fewest and most in a group).
fn nether_spawns(ground: &str) -> &'static [(Kind, u32, u32, u32)] {
    match ground {
        "crimson_nylium" | "nether_wart_block" | "crimson_stem" => &[(Kind::ZombifiedPiglin, 1, 2, 4), (Kind::Hoglin, 9, 3, 4), (Kind::Piglin, 5, 3, 4)],
        "warped_nylium" | "warped_wart_block" | "warped_stem" => &[(Kind::Enderman, 1, 4, 4)],
        "soul_sand" | "soul_soil" => &[(Kind::Skeleton, 20, 5, 5), (Kind::Ghast, 50, 4, 4), (Kind::Enderman, 1, 4, 4)],
        "basalt" | "blackstone" | "magma_block" => &[(Kind::Ghast, 40, 1, 1), (Kind::MagmaCube, 100, 2, 5)],
        _ => &[(Kind::Ghast, 50, 4, 4), (Kind::ZombifiedPiglin, 100, 4, 4), (Kind::MagmaCube, 2, 4, 4), (Kind::Enderman, 1, 4, 4), (Kind::Piglin, 15, 4, 4)],
    }
}

/// What a creature costs to bring in the soul sand valley and the warped forest (the biomes'
/// `spawn_costs`): the charge it lays on the place, and how much the place may bear.
fn spawn_cost(ground: &str, kind: Kind) -> Option<(f64, f64)> {
    match ground {
        "soul_sand" | "soul_soil" if matches!(kind, Kind::Enderman | Kind::Ghast | Kind::Skeleton | Kind::Strider) => Some((0.7, 0.15)),
        "warped_nylium" | "warped_wart_block" | "warped_stem" if kind == Kind::Enderman => Some((1.0, 0.12)),
        _ => None,
    }
}

/// Whether one more of a kind may come at a place, by what those already about cost: each
/// lays its charge on the place, less the further off it is, and the new one's charge times
/// all of that must stay within what the biome bears (the game's `PotentialCalculator`).
/// So ghasts and skeletons thin out in a soul sand valley and endermen in a warped forest.
/// (Those about are taken to stand in the same biome, which near enough to count they do.)
fn room_by_cost(ground: &str, kind: Kind, at: (i32, i32, i32), list: &[Mob]) -> bool {
    let Some((charge, budget)) = spawn_cost(ground, kind) else { return true };
    let mut felt = 0.0;
    for m in list.iter().filter(|m| m.dead == 0) {
        let Some((theirs, _)) = spawn_cost(ground, m.kind) else { continue };
        let (dx, dy, dz) = (f64::from(cell(m.pos.0) - at.0), f64::from(cell(m.pos.1) - at.1), f64::from(cell(m.pos.2) - at.2));
        let apart = (dx * dx + dy * dy + dz * dz).sqrt();
        if apart == 0.0 {
            return false;
        }
        felt += theirs / apart;
    }
    felt * charge <= budget
}

/// What the end's biomes bring: endermen, in fours.
const END_SPAWNS: &[(Kind, u32, u32, u32)] = &[(Kind::Enderman, 10, 4, 4)];

/// The monsters a fortress brings, inside its pieces (the game's `FORTRESS_ENEMIES`).
const FORTRESS_SPAWNS: &[(Kind, u32, u32, u32)] = &[(Kind::Blaze, 10, 2, 3), (Kind::ZombifiedPiglin, 5, 4, 4), (Kind::WitherSkeleton, 8, 5, 5), (Kind::Skeleton, 2, 5, 5), (Kind::MagmaCube, 3, 4, 4)];

fn lava_at(shared: &Shared, x: i32, y: i32, z: i32) -> bool {
    shared.world.block_at(x, y, z).and_then(|s| shared.world.blocks().liquid_of(s)).is_some_and(|f| f.0 == crate::fluid::Fluid::Lava)
}

/// Ticks between looks for structures whose creatures are yet to be put there.
const PEOPLE_EVERY: i64 = 40;
/// How many chunks from a player a structure's creatures appear.
const PEOPLE_REACH: i32 = 3;

/// Creatures put away when players left a chunk come back as they were. Whether any did.
fn wake(shared: &Shared, state: &mut State, (cx, cz): (i32, i32)) -> bool {
    let Some(kept) = state.away.remove(&(cx, cz)) else { return false };
    for k in kept {
        let m = back(shared, k, Some((cx, cz)), &mut state.rng);
        state.list.push(m);
    }
    true
}

/// What the blocks it is among do to a creature: a cactus pricks, a lit campfire burns, a berry
/// bush scratches one that moves (not foxes and bees), a wither rose withers.
fn pricked(shared: &Shared, m: &mut Mob, (x, y, z): (i32, i32, i32), fireproof: bool, blows: &mut Vec<Blow>) {
    let half = m.kind.attr().width * if m.baby > 0 { 0.25 } else { 0.5 };
    let near = |v: f64, b: i32| v + half > f64::from(b) + 0.0615 && v - half < f64::from(b) + 0.9385;
    'cactus: for bx in cell(m.pos.0 - half - 0.001)..=cell(m.pos.0 + half + 0.001) {
        for bz in cell(m.pos.2 - half - 0.001)..=cell(m.pos.2 + half + 0.001) {
            for by in cell(m.pos.1 - 0.07)..=y {
                if near(m.pos.0, bx) && near(m.pos.2, bz) && block_here(shared, bx, by, bz) == "cactus" {
                    blows.push((m.id, 1.0, m.pos, ("cactus", None)));
                    break 'cactus;
                }
            }
        }
    }
    let Some(state) = shared.world.block_at_resident(x, y, z) else { return };
    let blocks = shared.world.blocks();
    match blocks.name_of(state) {
        name @ ("campfire" | "soul_campfire") if !fireproof && blocks.property(state, "lit") == Some("true") => {
            blows.push((m.id, if name == "campfire" { 1.0 } else { 2.0 }, m.pos, ("campfire", None)));
        }
        "sweet_berry_bush" if !matches!(m.kind, Kind::Fox | Kind::Bee) && blocks.property(state, "age") != Some("0") => {
            if (m.pos.0 - m.view.last.0).abs() >= 0.003 || (m.pos.2 - m.view.last.2).abs() >= 0.003 {
                blows.push((m.id, 1.0, m.pos, ("sweet_berry_bush", None)));
            }
        }
        "open_eyeblossom" if m.kind == Kind::Bee && shared.rules.difficulty() > 0 && !m.view.under.iter().any(|e| e.id == crate::effects::id::POISON) => {
            m.view.under.push(crate::effects::Effect { id: crate::effects::id::POISON, amplifier: 0, ticks: 25, how: 0 });
        }
        "wither_rose" if shared.rules.difficulty() > 0 && !matches!(m.kind, Kind::Wither | Kind::WitherSkeleton) => {
            blows.push((m.id, 1.0, m.pos, ("wither", None)));
            m.view.under.retain(|e| e.id != crate::effects::id::WITHER || e.ticks > 40);
            m.view.under.push(crate::effects::Effect { id: crate::effects::id::WITHER, amplifier: 0, ticks: 40, how: 0 });
        }
        _ => {}
    }
}

/// A creature has become another kind: what it was called, how old it was, what it was under,
/// who led it and what commands put on it stay with it (`ConversionType.convertCommon`).
fn turned(shared: &Shared, m: &mut Mob, was: &Kept) {
    const STAY: u16 = NO_AI | SILENT | INVULNERABLE | NAME_SHOWN | STAYS | NO_GRAVITY;
    (m.name, m.name_text) = (was.name.clone(), was.mind.called.clone());
    m.marks.tags = was.marks.tags.clone();
    m.marks.set |= was.marks.set & STAY;
    if m.kind != Kind::Frog {
        m.baby = if was.baby > 0 && m.kind == Kind::Zoglin { ALWAYS_A_BABY } else { was.baby };
    }
    m.view.under = was.mind.under.clone();
    m.burning = was.mind.burning;
    m.view.lead = was.lead.map(leads::Lead::kept);
    shared.players.broadcast(frame(&SetEntityData { entity_id: m.id, entries: vec![baby_data(m)] }));
    show_variety(shared, m);
}

/// A creature that was put away, among the others again.
fn back(shared: &Shared, k: Kept, home: Option<(i32, i32)>, rng: &mut Rng) -> Mob {
    let m = crate::java::heard::because("", || make(shared, k.kind, k.pos, home, rng));
    let m = Mob { health: k.health, look: k.look, trader: k.trader, saddled: k.saddled, sheared: k.sheared, tamed: k.tamed, owner: k.owner, bed: k.bed, work: k.work, carry: k.carry, pack: k.pack, baby: k.baby, name: k.name, collar: k.collar, marks: k.marks, uuid: if k.uuid.is_nil() { m.uuid } else { k.uuid }, ..m };
    let mut m = m;
    let size = k.mind.size;
    k.mind.put(&mut m);
    if let Some(size) = size {
        let health = m.health;
        set_size(shared, &mut m, size);
        m.health = health;
    }
    m.view.lead = k.lead.map(leads::Lead::kept);
    let made: Vec<u8> = m.gear.iter().map(|p| p.0).collect();
    m.gear = k.gear;
    script::show_gear(shared, &m, &made);
    let mut shown = quirks::data(&m);
    shown.extend(ways::data(&m));
    shown.extend(habits::data(&m));
    if !m.view.under.is_empty() || m.burning > 0 {
        shown.push(DataEntry::Byte(0, flags(&m)));
    }
    if m.carried.is_some() {
        shown.push(DataEntry::OptionalBlock(ENDERMAN_CARRIED, m.carried));
    }
    if !shown.is_empty() {
        shared.players.broadcast(frame(&SetEntityData { entity_id: m.id, entries: shown }));
    }
    if m.kind.boss() {
        shared.players.broadcast(frame(&boss_bar(&m)));
    }
    if m.baby > 0 {
        shared.players.broadcast(frame(&SetEntityData { entity_id: m.id, entries: vec![DataEntry::Bool(BABY, true)] }));
    }
    if m.carry.is_some() && m.kind == Kind::CopperGolem {
        shared.players.broadcast(frame(&titan_protocol::packets::play::SetEquipment { entity_id: m.id, entries: vec![(0, m.carry.clone().unwrap_or_else(|| vec![0]))] }));
    }
    show_villager(shared, &m);
    // The variety it had, not the one it was just made with.
    show_variety(shared, &m);
    if m.saddled {
        shared.players.broadcast(frame(&saddle_packet(&m)));
    }
    if m.tamed {
        shared.players.broadcast(frame(&tame_data(&m)));
    }
    m
}

/// Puts the creatures of the structures near players where they belong: a
/// village's villagers, cats, golems and animals. Each chunk is done once,
/// when a player first comes near it.
fn people_structures(shared: &Shared, players: &[(f64, f64, f64)], state: &mut State) {
    // First those put away that players are near again, as far off as they would have stayed.
    let near = |k: &Kept| players.iter().any(|p| (p.0 - k.pos.0).powi(2) + (p.1 - k.pos.1).powi(2) + (p.2 - k.pos.2).powi(2) < (DESPAWN_DISTANCE - 8.0).powi(2)) && shared.world.is_resident(cell(k.pos.0) >> 4, cell(k.pos.2) >> 4);
    let mut woken = Vec::new();
    state.away.retain(|home, kept| {
        if shared.world.is_resident(home.0, home.1) {
            let (now, later): (Vec<Kept>, Vec<Kept>) = std::mem::take(kept).into_iter().partition(&near);
            *kept = later;
            woken.extend(now.into_iter().map(|k| (*home, k)));
        }
        !kept.is_empty()
    });
    for (home, k) in woken {
        let m = back(shared, k, Some(home), &mut state.rng);
        state.list.push(m);
    }
    for player in players {
        let (px, pz) = (cell(player.0) >> 4, cell(player.2) >> 4);
        for cx in px - PEOPLE_REACH..=px + PEOPLE_REACH {
            for cz in pz - PEOPLE_REACH..=pz + PEOPLE_REACH {
                // Only once the chunk is there to stand in.
                if !shared.world.is_resident(cx, cz) {
                    continue;
                }
                if wake(shared, state, (cx, cz)) {
                    continue;
                }
                if state.peopled.contains(&(cx, cz)) {
                    continue;
                }
                // Working out a chunk's structures can take a while: it is done away from the
                // tick (see `wanted_creatures`), and the creatures put there once it is ready.
                let creatures = if cfg!(test) {
                    shared.world.structure_creatures(cx, cz)
                } else {
                    match state.ready.remove(&(cx, cz)) {
                        Some(found) => found,
                        None => {
                            if state.asked.insert((cx, cz)) {
                                state.queue.push((cx, cz));
                            }
                            continue;
                        }
                    }
                };
                state.peopled.insert((cx, cz));
                for ((x, y, z), name) in &creatures {
                    // What a pack's structure left: made once this is done.
                    if name.starts_with(['=', '+']) {
                        shared.mobs.left.lock().unwrap_or_else(|e| e.into_inner()).push(((*x, *y, *z), name.clone()));
                        continue;
                    }
                    // A mineshaft's chest minecart, with its loot.
                    if name == "chest_minecart" {
                        shared.vehicles.add_loot_cart(shared, (*x, *y, *z), "chests/abandoned_mineshaft");
                        continue;
                    }
                    // An end city ship's elytra, in its frame.
                    if name == "elytra_frame" {
                        shared.props.add_elytra(shared, (*x, *y, *z));
                        continue;
                    }
                    if let Some(made) = name.strip_suffix("_spawner") {
                        // (One given something of its own since is kept with the block.)
                        if shared.world.entities().cage((*x, *y, *z)).is_some() {
                        } else if shared.world.block_at(*x, *y, *z).is_some_and(|s| shared.world.blocks().name_of(s) == "trial_spawner") {
                            state.trials.insert((*x, *y, *z), trial::Trial::generated(made));
                        } else if let Some(kind) = Kind::of_structure(made) {
                            state.spawners.insert((*x, *y, *z), (kind, SPAWNER_FIRST));
                        }
                        continue;
                    }
                    let Some(kind) = Kind::of_structure(name) else { continue };
                    if kind.hostile() && shared.rules.difficulty() == 0 {
                        continue;
                    }
                    let at = (f64::from(*x) + 0.5, f64::from(*y), f64::from(*z) + 0.5);
                    let mut m = make(shared, kind, at, Some((cx, cz)), &mut state.rng);
                    if kind == Kind::Villager {
                        // One in twelve is a nitwit and one a child, as the game's villages have
                        // them; the rest find work (see `jobs`).
                        m.look = shared.world.villager_kind_at(*x, *y, *z);
                        match state.rng.next() % 12 {
                            0 => m.trader = crate::trades::PROFESSIONS.iter().position(|p| *p == "nitwit").map(|p| Box::new(crate::trades::Trader::new(p as u8, &mut |_| 0, &mut crate::trades::Plains))),
                            1 => {
                                m.baby = GROW_TICKS;
                                shared.players.broadcast(frame(&SetEntityData { entity_id: m.id, entries: vec![DataEntry::Bool(BABY, true)] }));
                            }
                            _ => {}
                        }
                        show_villager(shared, &m);
                    }
                    state.list.push(m);
                }
                // The creaking hearts of the pale garden's trees.
                for heart in shared.world.find_in_chunk(cx, cz, |n| n == "creaking_heart") {
                    state.hearts.entry(heart).or_insert(None);
                }
                // Each bee nest made with the land has its bees (two or three), at home round it.
                if shared.like() == 0 {
                    for nest in shared.world.find_in_chunk(cx, cz, |n| n == "bee_nest") {
                        // (Unless the world came with them.)
                        if shared.world.entities().bees_in(nest) == 0 {
                            hive::fill(shared, nest, &mut || state.rng.next() as u32);
                        }
                        state.settled.insert((cx, cz));
                    }
                }
                // As the game does when it makes a chunk: now and then a group of the animals of its biome,
                // which stay there (kept when nobody is near, like a village's).
                let born = shared.like() == 0 && shared.rules.on(crate::gamerules::rule::SPAWN_MOBS) && chunk_animals(shared, (cx, cz), &mut state.list);
                if born {
                    state.settled.insert((cx, cz));
                }
                if !creatures.is_empty() {
                    state.settled.insert((cx, cz));
                    return;
                }
            }
        }
    }
}

/// The animals a chunk comes with, the first time players are near it
/// (`NaturalSpawner.spawnMobsForChunkGeneration`): one time in ten in most biomes, a group of
/// one creature of its biome, on grass and the like in daylight. The roll
/// follows from the world's seed and the chunk, so it comes out the same
/// whenever it is made. Returns whether any came.
fn chunk_animals(shared: &Shared, (cx, cz): (i32, i32), list: &mut Vec<Mob>) -> bool {
    const CHANCE: &str = "gameplay/creature_world_gen_spawn_probability";
    let mut rng = Rng((shared.world.seed() ^ (cx as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ (cz as u64).wrapping_mul(0xC2B2_AE3D_27D4_EB4F)) | 1);
    for _ in 0..3 {
        rng.next();
    }
    // (The biome is only looked up for the few chunks where it could matter.)
    let mut roll = rng.unit();
    if roll >= crate::environment::most(shared, CHANCE) {
        return false;
    }
    // On the surface, as the game finds it (`getTopNonCollidingPos`): the highest block
    // anything bumps into, leaves apart, where water counts too: never under the sea,
    // nor in a cave under the ground.
    let surface = |x: i32, z: i32| -> Option<(i32, &'static str)> {
        let (top, _) = shared.world.top_block(x, z)?;
        let blocks = shared.world.blocks();
        let y = (top - 64..=top).rev().find(|&y| water_at(shared, x, y, z) || (firm(shared, x, y, z) && !shared.world.block_at_resident(x, y, z).is_some_and(|s| blocks.name_of(s).ends_with("_leaves"))))?;
        if water_at(shared, x, y, z) || !dry_floor(shared, x, y + 1, z) {
            return None;
        }
        Some((y + 1, block_here(shared, x, y, z)))
    };
    let (mx, mz) = (cx * 16 + 8, cz * 16 + 8);
    let Some((y, _)) = surface(mx, mz) else { return false };
    let biome = shared.world.biome_at(mx, y, mz);
    let chance = crate::environment::number(shared, CHANCE, Some((mx, y, mz)));
    let mut any = false;
    // One group, and with the same luck again another.
    while roll < chance {
        let Some((name, count)) = crate::spawns::pick(&biome, "creature", rng.next(), rng.next()) else { break };
        if let Some(kind) = Kind::of_structure(name).filter(|k| k.category() == Category::Creature) {
            let first = (rng.next() % 16, rng.next() % 16);
            let first = (cx * 16 + first.0 as i32, cz * 16 + first.1 as i32);
            let (mut x, mut z) = first;
            for nth in 0..count {
                for _ in 0..4 {
                    let good = surface(x, z).filter(|&(y, below)| animal_ground(kind, below, y));
                    if let Some((y, _)) = good {
                        let mut m = make(shared, kind, (f64::from(x) + 0.5, f64::from(y), f64::from(z) + 0.5), Some((cx, cz)), &mut rng);
                        m.on_ground = true;
                        if rng.unit() < young_odds(kind, nth) {
                            young(shared, &mut m);
                        }
                        list.push(m);
                        any = true;
                    }
                    // The next a few steps off, within the chunk.
                    let mut step = || (rng.next() % 5) as i32 - (rng.next() % 5) as i32;
                    (x, z) = (x + step(), z + step());
                    while (x >> 4, z >> 4) != (cx, cz) {
                        (x, z) = (first.0 + step(), first.1 + step());
                    }
                    if good.is_some() {
                        break;
                    }
                }
            }
        }
        roll = rng.unit();
    }
    any
}

/// Shows a villager's kind, job and level.
fn show_villager(shared: &Shared, m: &Mob) {
    if matches!(m.kind, Kind::Villager | Kind::ZombieVillager) {
        shared.players.broadcast(frame(&SetEntityData { entity_id: m.id, entries: vec![villager_data(m)] }));
    }
}

fn villager_data(m: &Mob) -> DataEntry {
    let (profession, level) = m.trader.as_ref().map_or((0, 1), |t| (i32::from(t.profession), i32::from(t.level)));
    // A zombie villager keeps the look, job and level it had as a villager.
    match m.kind {
        Kind::ZombieVillager => DataEntry::ZombieVillager { kind: m.look, profession, level },
        _ => DataEntry::Villager { kind: m.look, profession, level },
    }
}

/// What a villager's offers come from: its kind, and maps drawn from where it stands.
struct Homeland<'a> {
    shared: &'a Shared,
    at: (f64, f64, f64),
    kind: u8,
}

impl crate::trades::Origin for Homeland<'_> {
    fn case(&self, profession: u8, level: u8) -> Option<crate::script::loot::Case<'_>> {
        use crate::nbt::{Tag, compound};
        let text = |s: &str| Tag::String(format!("minecraft:{s}"));
        let named = |list: &[&'static str], i: u8| list.get(usize::from(i)).copied().unwrap_or("none");
        let wanders = profession == crate::trades::WANDERING;
        let kind = if wanders { "wandering_trader" } else { "villager" };
        let me = crate::script::select::Being::bare(crate::script::select::Who::Creature, 0, Uuid::nil(), kind, self.at, self.shared.dim);
        let mut was = vec![("id".to_owned(), text(kind))];
        if !wanders {
            let data = [("type", text(named(&crate::trades::KINDS, self.kind))), ("profession", text(named(&crate::trades::PROFESSIONS, profession))), ("level", Tag::Int(i32::from(level)))];
            was.push(("VillagerData".to_owned(), compound(data)));
        }
        Some(crate::script::loot::Case { me: Some(me), was: Some(Tag::Compound(was)), ..crate::script::loot::Case::at(self.shared, self.at) })
    }

    fn kind(&self) -> u8 {
        self.kind
    }

    fn explorer_map(&mut self, map: &crate::trades::MapSpec<'_>) -> Option<crate::menu::Stack> {
        self.shared.maps.explorer(self.shared, (cell(self.at.0), cell(self.at.1), cell(self.at.2)), map)
    }
}

impl Mob {
    /// How fast it goes, as the game counts it: its own or its kind's.
    fn speed(&self) -> f64 {
        // Speed adds a fifth for each level, and slowness takes 15%.
        let pace = self.view.under.iter().fold(1.0, |n, e| match e.id {
            crate::effects::id::SPEED => n * (1.0 + 0.2 * (f64::from(e.amplifier) + 1.0)),
            crate::effects::id::SLOWNESS => n * (1.0 - 0.15 * (f64::from(e.amplifier) + 1.0)).max(0.0),
            _ => n,
        });
        // A lazy panda is half as fast as the rest (`Panda` gene: lazy, 0.07 against 0.15).
        let kind_speed = if self.kind == Kind::Panda && panda_lazy(self) { self.kind.attr().speed * 0.5 } else { self.kind.attr().speed };
        (self.marks.speed.unwrap_or(kind_speed) - freeze::drag(self)).max(0.0) * pace
    }

    /// How much further its blows knock (half its `attack_knockback`). A hoglin's throw is its own.
    fn thrust(&self) -> f64 {
        if matches!(self.kind, Kind::Hoglin | Kind::Zoglin) {
            return 0.0;
        }
        self.marks.own(own::ATTACK_KNOCKBACK).or_else(|| born_with(self.kind, own::ATTACK_KNOCKBACK)).unwrap_or(0.0) / 2.0
    }

    /// Its knockback resistance: its own where set, else its kind's.
    fn resist(&self) -> f64 {
        self.marks.resist.unwrap_or(self.kind.attr().resist)
    }

    /// The most health it can have.
    fn most_health(&self) -> f32 {
        if let Some(h) = self.marks.most_health {
            return h as f32;
        }
        // A weak panda has half the health of any other (`Panda` gene: weak).
        if self.kind == Kind::Panda && panda_gene(self) {
            return self.kind.health() * 0.5;
        }
        self.kind.health()
    }

    /// It is to stay however far players go, whatever it is (`isPersistenceRequired`,
    /// `requiresCustomPersistence`): named, led, in a raid, or told to.
    fn stays(&self) -> bool {
        self.marks.has(STAYS) || self.name.is_some() || self.view.lead.is_some() || self.view.band.member.is_some() || self.carried.is_some() || self.view.quirk.trusting
    }

    /// Where it is kept while no player is near, if it is kept at all: a creature of a
    /// structure, or a tamed or saddled one, where it belongs; an animal the game keeps
    /// (see `Kind::kept_when_far`; a chicken carrying a jockey is not) or a named one, where it is.
    fn kept_home(&self) -> Option<(i32, i32)> {
        self.home.or_else(|| {
            let jockey = self.kind == Kind::Chicken && !self.passengers.is_empty();
            let cured = self.kind == Kind::ZombieVillager && (self.curing > 0 || self.trader.as_ref().is_some_and(|t| t.xp > 0));
            (self.kind.kept_when_far() && !jockey || self.tamed || cured || self.stays()).then(|| (cell(self.pos.0) >> 4, cell(self.pos.2) >> 4))
        })
    }
}

/// The game's names of the equipment slots, by Titan's numbers for them.
const SLOT_NAMES: [&str; 8] = ["mainhand", "offhand", "feet", "legs", "chest", "head", "body", "saddle"];

/// A panda's genes, as the game names them in order.
const PANDA_GENES: [&str; 7] = ["normal", "lazy", "worried", "playful", "brown", "weak", "aggressive"];

/// Whether a panda's visible gene is `gene` (its main gene if dominant, else its hidden one).
fn panda_has(m: &Mob, gene: i32) -> bool {
    let main = m.look & 0xFF;
    let hidden = (m.look >> 8) & 0xFF;
    // Weak and brown are recessive: only shown when both genes carry them.
    if matches!(PANDA_GENES.get(gene as usize), Some(&"weak" | &"brown")) {
        main == gene && hidden == gene
    } else {
        main == gene
    }
}

fn panda_gene(m: &Mob) -> bool {
    panda_has(m, PANDA_GENES.iter().position(|g| *g == "weak").unwrap_or(5) as i32)
}

/// The gene a panda shows, by name.
fn panda_is(m: &Mob, gene: &str) -> bool {
    m.kind == Kind::Panda && PANDA_GENES.iter().position(|g| *g == gene).is_some_and(|i| panda_has(m, i as i32))
}

fn panda_lazy(m: &Mob) -> bool {
    panda_has(m, PANDA_GENES.iter().position(|g| *g == "lazy").unwrap_or(1) as i32)
}

/// A new creature, shown to everyone.
fn make(shared: &Shared, kind: Kind, at: (f64, f64, f64), home: Option<(i32, i32)>, rng: &mut Rng) -> Mob {
    let m = Mob { id: shared.next_entity_id(), uuid: Uuid::new_v4(), kind, pos: at, vel: (0.0, 0.0, 0.0), on_ground: false, hurt: 0, sent: at, sent_yaw: 0.0, chatter: rng.range(40.0, 400.0) as u32, path: Vec::new(), repath: 0, yaw: rng.range(0.0, 360.0) as f32, health: kind.health(), target: None, wait: rng.range(0.0, 60.0) as u32, panic: 0, dead: 0, dirty: false, cooldown: HIT_EVERY, hunting: false, fuse: 0, fuse_len: CREEPER_FUSE, power: CREEPER_POWER, love: 0, baby: 0, rest: 0, home, trader: None, look: 2, angry: 0, admire: 0, burst: 0, high: 0.0, size: 0, gear: Vec::new(), rider: None, saddled: false, tamed: false, temper: 0, charge: 0, sheared: false, owner: None, sitting: false, door: None, carried: None, hive: None, mount: None, bed: None, work: None, meet: None, asleep: false, searched: 0, food: 0, hide: 0, gossip: 0, passengers: Vec::new(), weak: 0, curing: 0, curer: None, carry: None, chest: None, pack: None, glow: 0, prey: None, unseen: 0, burning: 0, fall: 0.0, harm: 0.0, timer: 0, idle: 0, view: View::default(), props: Vec::new(), name: None, name_text: None, collar: RED, marks: Marks::default() };
    shared.players.broadcast(frame(&SpawnMob { entity_id: m.id, uuid: m.uuid, kind: kind.entity_type(), x: at.0, y: at.1, z: at.2, yaw: m.yaw }));
    let mut m = m;
    // A zombie villager has the look of the biome it is in and any job (a nitwit and none
    // among them), as the game's `ZombieVillager.finalizeSpawn` gives it; a villager turned
    // keeps its own instead (see where they turn).
    if kind == Kind::ZombieVillager {
        m.look = shared.world.villager_kind_at(cell(at.0), cell(at.1), cell(at.2));
        let profession = (rng.next() % 15) as u8;
        let mut origin = Homeland { shared, at, kind: m.look as u8 };
        m.trader = Some(Box::new(crate::trades::Trader::new(profession, &mut |n| (rng.next() % n.max(1) as u64) as usize, &mut origin)));
        show_villager(shared, &m);
    }
    // One zombie in twenty, of any of their kinds, is a baby.
    if matches!(kind, Kind::Zombie | Kind::Husk | Kind::Drowned | Kind::ZombieVillager | Kind::ZombifiedPiglin) && rng.next() % 20 == 0 {
        m.baby = ALWAYS_A_BABY;
        shared.players.broadcast(frame(&SetEntityData { entity_id: m.id, entries: vec![DataEntry::Bool(BABY, true)] }));
    }
    // So is one piglin, hoglin and zoglin in five, unless it came with a structure (and only the hoglin grows up).
    if matches!(kind, Kind::Piglin | Kind::Hoglin | Kind::Zoglin) && home.is_none() && rng.next() % 5 == 0 {
        m.baby = if kind == Kind::Hoglin { GROW_TICKS } else { ALWAYS_A_BABY };
        shared.players.broadcast(frame(&SetEntityData { entity_id: m.id, entries: vec![baby_data(&m)] }));
    }
    m.look = variety_for(shared, kind, at, rng);
    // (A bat starts out at rest, if there is anything over it.)
    m.view.ways.hangs = kind == Kind::Bat;
    if kind == Kind::TraderLlama {
        m.view.leaves = LLAMA_STAYS;
    }
    // One goat in fifty screams (the game's `Goat` picks IsScreamingGoat at 2%).
    if kind == Kind::Goat && rng.next() % 50 == 0 {
        m.marks.set |= SCREAMING;
    }
    // Zombies of every kind call for help on Hard, at the odds the game gives them.
    if matches!(kind, Kind::Zombie | Kind::ZombieVillager | Kind::Husk | Kind::Drowned | Kind::ZombifiedPiglin | Kind::Frostbite) {
        m.marks.reinforcements = Some(0.1);
    }
    breeding::roll(&mut m, rng);
    show_variety(shared, &m);
    let hard = gear::hardness(shared, at);
    m.gear = gear::equipment(kind, shared.rules.difficulty(), hard, rng);
    if kind == Kind::Piglin && m.baby > 0 {
        m.gear.clear();
    }
    if gear::picks_up(kind, m.baby == 0, hard, rng) {
        m.marks.set |= PICKS_UP;
    }
    if !m.gear.is_empty() {
        shared.players.broadcast(frame(&gear_packet(&m)));
    }
    // On hard a spider may come with an effect for life.
    if kind == Kind::Spider && shared.rules.difficulty() == 3 && rng.unit() < 0.1 * hard {
        let id = match rng.next() % 5 {
            0 | 1 => crate::effects::id::SPEED,
            2 => crate::effects::id::STRENGTH,
            3 => crate::effects::id::REGENERATION,
            _ => crate::effects::id::INVISIBILITY,
        };
        m.view.under.push(crate::effects::Effect { id, amplifier: 0, ticks: -1, how: 0 });
        shared.players.broadcast(frame(&SetEntityData { entity_id: m.id, entries: vec![DataEntry::Byte(0, flags(&m))] }));
    }
    if kind == Kind::SulfurCube {
        set_size(shared, &mut m, 2);
    }
    if matches!(kind, Kind::Slime | Kind::MagmaCube) {
        // One, two or four blocks across, as the game picks them.
        // (A bigger one more often where the game is hard.)
        let scale = rng.next() % 3;
        let size = 1 << (scale + u64::from(scale < 2 && rng.unit() < 0.5 * hard));
        set_size(shared, &mut m, size);
    }
    crate::java::heard::born(shared, m.id);
    m
}

/// The sixteen dye colours in the game's order, which is how a sheep's wool is numbered.
const COLOURS: [&str; 16] = ["white", "orange", "magenta", "light_blue", "yellow", "lime", "pink", "gray", "light_gray", "cyan", "purple", "blue", "brown", "green", "red", "black"];

/// Which of a list in the game's synced data a name is (a cat's `tabby`, a cow's `cold`).
fn listed(list: &str, name: &str) -> i32 {
    crate::config_data::registry_entry_id(list, name).unwrap_or(0)
}

/// Whether a biome is one of a family the game groups (its biome tags).
fn biome_is(biome: &str, family: &str) -> bool {
    const SNOWY: [&str; 11] = ["snowy_plains", "ice_spikes", "frozen_ocean", "snowy_taiga", "frozen_river", "snowy_beach", "frozen_peaks", "jagged_peaks", "snowy_slopes", "grove", "ice_caves"];
    match family {
        "jungle" => matches!(biome, "bamboo_jungle" | "jungle" | "sparse_jungle"),
        "savanna" => matches!(biome, "savanna" | "savanna_plateau" | "windswept_savanna"),
        "badlands" => matches!(biome, "badlands" | "eroded_badlands" | "wooded_badlands"),
        "nether" => matches!(biome, "nether_wastes" | "soul_sand_valley" | "crimson_forest" | "warped_forest" | "basalt_deltas"),
        "end" => biome.starts_with("the_end") || biome.starts_with("end_") || biome == "small_end_islands",
        // Where rabbits are white and foxes are snow foxes.
        "snowy" => SNOWY.contains(&biome),
        // Where frogs are the cold kind.
        "cold for frogs" => SNOWY.contains(&biome) || matches!(biome, "deep_frozen_ocean" | "deep_dark") || biome_is(biome, "end"),
        // Where cows, pigs and chickens are the cold kind.
        "cold" => {
            biome_is(biome, "cold for frogs")
                || matches!(biome, "cold_ocean" | "deep_cold_ocean" | "old_growth_pine_taiga" | "old_growth_spruce_taiga" | "taiga" | "windswept_forest" | "windswept_gravelly_hills" | "windswept_hills" | "stony_peaks" | "dappled_forest")
        }
        "warm for frogs" => matches!(biome, "desert" | "warm_ocean" | "mangrove_swamp") || ["jungle", "savanna", "nether", "badlands"].iter().any(|f| biome_is(biome, f)),
        "warm" => biome_is(biome, "warm for frogs") || matches!(biome, "deep_lukewarm_ocean" | "lukewarm_ocean"),
        _ => false,
    }
}

/// The variety a new creature is, as the game picks it: by the biome it
/// appears in for most, by chance for the rest. (How the number is read
/// depends on the creature; see [`variety_data`].)
fn variety_for(shared: &Shared, kind: Kind, at: (f64, f64, f64), rng: &mut Rng) -> i32 {
    let biome = || shared.world.biome_at(cell(at.0), cell(at.1), cell(at.2));
    let by_warmth = |list: &str, cold: &str, warm: &str| {
        let biome = biome();
        listed(list, if biome_is(&biome, cold) { "cold" } else if biome_is(&biome, warm) { "warm" } else { "temperate" })
    };
    match kind {
        Kind::CopperGolem => 0,
        // Mostly white where it is mild, brown where it is warm and black where it is cold.
        Kind::Sheep => {
            let biome = biome();
            ways::fleece(if biome_is(&biome, "cold") { "cold" } else if biome_is(&biome, "warm") { "warm" } else { "mild" }, rng)
        }
        Kind::Cow => by_warmth("cow_variant", "cold", "warm"),
        Kind::Pig => by_warmth("pig_variant", "cold", "warm"),
        Kind::Chicken => by_warmth("chicken_variant", "cold", "warm"),
        Kind::Frog => by_warmth("frog_variant", "cold for frogs", "warm for frogs"),
        Kind::Wolf => {
            let biome = biome();
            let name = match biome.as_str() {
                "snowy_taiga" => "ashen",
                "old_growth_pine_taiga" => "black",
                "old_growth_spruce_taiga" => "chestnut",
                "grove" => "snowy",
                "forest" => "woods",
                b if biome_is(b, "jungle") => "rusty",
                b if biome_is(b, "savanna") => "spotted",
                b if biome_is(b, "badlands") => "striped",
                _ => "pale",
            };
            listed("wolf_variant", name)
        }
        // Any but the all-black one, which belongs to witch huts and full moons.
        Kind::Cat => {
            const CATS: [&str; 10] = ["black", "british_shorthair", "calico", "jellie", "persian", "ragdoll", "red", "siamese", "tabby", "white"];
            // Black in and about a witch's hut, and one more to choose from under a full moon.
            let (x, y, z) = (cell(at.0), cell(at.1), cell(at.2));
            let hut = shared.dim == 0 && shared.world.haunts_known(x >> 4, z >> 4) && shared.world.haunt_at((x, y, z)) == Some("swamp_hut");
            let full = shared.clock_total(crate::clock::OVERWORLD).div_euclid(24_000).rem_euclid(8) == 0;
            let one = if hut { 10 } else { (rng.next() % if full { 11 } else { 10 }) as usize };
            listed("cat_variant", CATS.get(one).copied().unwrap_or("all_black"))
        }
        // A coat (seven) and its markings (five), packed as the game packs them.
        Kind::Horse => (rng.next() % 7) as i32 | ((rng.next() % 5) as i32) << 8,
        // Its colour, and above it how strong it is.
        Kind::Llama | Kind::TraderLlama => {
            let most = if rng.unit() < 0.04 { 5 } else { 3 };
            (rng.next() % 4) as i32 | (1 + (rng.next() % most) as i32) << 8
        }
        Kind::Parrot => (rng.next() % 5) as i32,
        // Four common colours; blue is one in 1200.
        Kind::Axolotl => if rng.next() % 1200 == 0 { 4 } else { (rng.next() % 4) as i32 },
        Kind::Fox => i32::from(biome_is(&biome(), "snowy")),
        // 0 brown, 1 white, 2 black, 3 black and white, 4 gold, 5 salt and pepper.
        Kind::Rabbit => {
            let (biome, roll) = (biome(), rng.next() % 100);
            if biome_is(&biome, "snowy") {
                if roll < 80 { 1 } else { 3 }
            } else if biome == "desert" {
                4
            } else if roll < 50 {
                0
            } else if roll < 90 {
                5
            } else {
                2
            }
        }
        // Small or large, one of six patterns, and two colours.
        Kind::TropicalFish => (rng.next() % 2) as i32 | ((rng.next() % 6) as i32) << 8 | ((rng.next() % 16) as i32) << 16 | ((rng.next() % 16) as i32) << 24,
        // Two genes, each as the game deals them: mostly ordinary.
        Kind::Panda => {
            let mut gene = || match rng.next() % 16 {
                0 => 1,
                1 => 2,
                2 => 3,
                4 => 6,
                5..9 => 5,
                9..11 => 4,
                _ => 0,
            };
            gene() | gene() << 8
        }
        Kind::Mooshroom => 0,
        // A villager's is set from its biome where it is made.
        _ => 2,
    }
}

/// A creature's custom name as the game shows it, keeping any colour or other looks.
fn name_entry(m: &Mob) -> DataEntry {
    match &m.name_text {
        Some(bytes) => DataEntry::Raw(2, 6, bytes.clone()),
        None => DataEntry::Name(m.name.clone()),
    }
}

/// What tells a player's game which variety a creature is, if it has varieties.
fn variety_data(m: &Mob) -> Vec<DataEntry> {
    let mut entries = variety_only(m);
    entries.extend(touch::look(m));
    if m.name.is_some() {
        entries.push(name_entry(m));
    }
    for (switch, place) in [(NAME_SHOWN, 3), (SILENT, 4)] {
        if m.marks.has(switch) {
            entries.push(DataEntry::Bool(place, true));
        }
    }
    if flags(m) != 0 {
        entries.push(DataEntry::Byte(0, flags(m)));
    }
    let swirls = crate::effects::Swirls::of(&m.view.under);
    if swirls.any() {
        entries.extend(swirls.entries());
    }
    // A collar's colour (each of their own places in the data), when not the red it starts as.
    match m.kind {
        Kind::Wolf if m.collar != RED => entries.push(DataEntry::Int(21, i32::from(m.collar))),
        Kind::Cat if m.collar != RED => entries.push(DataEntry::Int(23, i32::from(m.collar))),
        _ => {}
    }
    entries
}

/// What a mannequin is shown as (the game's own places and kinds of data): 6 is every entity's
/// pose, 15 and 16 the main hand and the skin layers shown, and 17 to 19 its own.
fn mannequin_data(m: &Mob) -> Vec<DataEntry> {
    use crate::nbt::Tag;
    const PROFILE: i32 = 41;
    const LAYERS: [&str; 7] = ["cape", "jacket", "left_sleeve", "right_sleeve", "left_pants_leg", "right_pants_leg", "hat"];
    let own = |key: &str| m.view.mannequin.iter().flat_map(|f| f.iter()).find(|(k, _)| k == key).map(|(_, v)| v);
    let yes = |key: &str| own(key).and_then(crate::script::snbt::number).is_some_and(|n| n != 0.0);
    let pose = own("pose").and_then(Tag::as_str).and_then(|p| MANNEQUIN_POSES.iter().find(|(name, _)| *name == p)).map_or(0, |p| p.1);
    let hidden = own("hidden_layers").and_then(Tag::as_list).unwrap_or(&[]).iter().filter_map(|l| LAYERS.iter().position(|n| Some(*n) == l.as_str())).fold(0u8, |bits, i| bits | 1 << i);
    let mut out = vec![DataEntry::Pose(pose), DataEntry::Byte(16, !hidden & 0x7f), DataEntry::Bool(18, yes("immovable"))];
    if own("main_hand").and_then(Tag::as_str) == Some("left") {
        out.push(DataEntry::MainHand(0));
    }
    if let Some(profile) = own("profile").and_then(crate::components::profile) {
        out.push(DataEntry::Raw(17, PROFILE, profile));
    }
    // "NPC" is under its name unless it is given something else to say, or nothing.
    if yes("hide_description") {
        out.push(DataEntry::Raw(19, crate::things::serial::MAYBE_TEXT, vec![0]));
    } else {
        let usual = || crate::nbt::compound([("translate", Tag::String("entity.minecraft.mannequin.label".to_owned()))]);
        let text = own("description").cloned().unwrap_or_else(usual);
        out.push(DataEntry::Raw(19, crate::things::serial::MAYBE_TEXT, [vec![1], crate::nbt::write_network(&text)].concat()));
    }
    out
}

/// Which variety a creature is, as its data.
fn variety_only(m: &Mob) -> Vec<DataEntry> {
    // The numbers of the game's data types for each list of varieties.
    const CAT: i32 = 21;
    const COW: i32 = 23;
    const WOLF: i32 = 25;
    const FROG: i32 = 27;
    const PIG: i32 = 28;
    const CHICKEN: i32 = 30;
    match m.kind {
        Kind::Creeper if m.look == CHARGED => vec![DataEntry::Bool(CREEPER_CHARGED, true)],
        Kind::Sheep => vec![DataEntry::Byte(SHEEP_WOOL, (m.look as u8 & 15) | if m.sheared { 0x10 } else { 0 })],
        Kind::Cat => vec![DataEntry::Listed(20, CAT, m.look)],
        Kind::Wolf => vec![DataEntry::Listed(23, WOLF, m.look)],
        Kind::Frog => vec![DataEntry::Listed(18, FROG, m.look)],
        Kind::Cow => vec![DataEntry::Listed(18, COW, m.look)],
        Kind::Pig => vec![DataEntry::Listed(19, PIG, m.look)],
        Kind::Chicken => vec![DataEntry::Listed(18, CHICKEN, m.look)],
        Kind::Horse => vec![DataEntry::Int(19, m.look)],
        Kind::Llama | Kind::TraderLlama => vec![DataEntry::Int(21, m.look & 0xFF)],
        Kind::Parrot => vec![DataEntry::Int(20, m.look)],
        Kind::Axolotl | Kind::Fox | Kind::Rabbit | Kind::Mooshroom => vec![DataEntry::Int(18, m.look)],
        Kind::TropicalFish => vec![DataEntry::Int(17, m.look)],
        Kind::CopperGolem => copper::look(m),
        Kind::Panda => vec![DataEntry::Byte(21, m.look as u8), DataEntry::Byte(22, (m.look >> 8) as u8)],
        Kind::Shulker => vec![DataEntry::Byte(SHULKER_COLOUR, if (100..116).contains(&m.look) { (m.look - 100) as u8 } else { 16 })],
        _ => Vec::new(),
    }
}

/// Two dye colours mixed, as the game mixes a lamb's wool or a pup's collar
/// (`DyeColor.getMixedColor`): what crafting the two dyes together makes, else one of them.
fn mixed_colour(a: u8, b: u8, rng: &mut Rng) -> u8 {
    let dye = |c: u8| COLOURS.get(usize::from(c)).and_then(|name| crate::drops::item_named(&format!("{name}_dye")));
    let crafted = dye(a).zip(dye(b)).and_then(|(x, y)| crate::crafting::craft(&[crate::menu::Stack::new(x, 1), crate::menu::Stack::new(y, 1)], 2, &[]));
    let made = crafted.and_then(|c| crate::drops::item_name(c.stack.item)?.strip_suffix("_dye").and_then(|n| COLOURS.iter().position(|c| *c == n)));
    match made {
        Some(c) => c as u8,
        None if rng.next() % 2 == 0 => a,
        None => b,
    }
}

/// The name of a creature's variety, for what asks by name (advancements).
fn variety_name(m: &Mob) -> Option<String> {
    let list = match m.kind {
        Kind::Cat => "cat_variant",
        Kind::Wolf => "wolf_variant",
        Kind::Frog => "frog_variant",
        _ => return None,
    };
    crate::config_data::registry_entry_name(list, m.look)
}

/// The packets that show one creature, whatever there is to see of it.
fn shown(m: &Mob, out: &mut Vec<u8>) -> Result<(), titan_protocol::ProtocolError> {
    // (Where players were last told it is: the small moves that follow go on from there.)
    let at = if m.view.started && m.mount.is_none() { m.sent } else { m.pos };
    titan_protocol::encode_typed(out, &SpawnMob { entity_id: m.id, uuid: m.uuid, kind: m.kind.entity_type(), x: at.0, y: at.1, z: at.2, yaw: m.yaw })?;
    if m.baby > 0 {
        titan_protocol::encode_typed(out, &SetEntityData { entity_id: m.id, entries: vec![baby_data(m)] })?;
    }
    if matches!(m.kind, Kind::Villager | Kind::ZombieVillager) {
        titan_protocol::encode_typed(out, &SetEntityData { entity_id: m.id, entries: vec![villager_data(m)] })?;
    }
    if m.size > 0 {
        titan_protocol::encode_typed(out, &SetEntityData { entity_id: m.id, entries: vec![DataEntry::Int(SLIME_SIZE, i32::from(m.size))] })?;
    }
    if !m.gear.is_empty() {
        titan_protocol::encode_typed(out, &gear_packet(m))?;
    }
    if m.saddled {
        titan_protocol::encode_typed(out, &saddle_packet(m))?;
    }
    if m.kind == Kind::CopperGolem && m.carry.is_some() {
        titan_protocol::encode_typed(out, &titan_protocol::packets::play::SetEquipment { entity_id: m.id, entries: vec![(0, m.carry.clone().unwrap_or_else(|| vec![0]))] })?;
    }
    if m.carried.is_some() {
        titan_protocol::encode_typed(out, &SetEntityData { entity_id: m.id, entries: vec![DataEntry::OptionalBlock(ENDERMAN_CARRIED, m.carried)] })?;
    }
    if m.kind.boss() {
        titan_protocol::encode_typed(out, &boss_bar(m))?;
    }
    if m.tamed {
        titan_protocol::encode_typed(out, &tame_data(m))?;
    }
    let told: Vec<crate::effects::Attribute> = m.marks.scale.map(|scale| (30, scale, Vec::new())).into_iter().chain(m.marks.more.iter().filter(|a| crate::attributes::ALL[usize::from(a.0)].told).map(|a| (i32::from(a.0), a.1, Vec::new()))).collect();
    if !told.is_empty() {
        out.extend(crate::effects::attribute_packet(m.id, &told));
    }
    if m.kind == Kind::Mannequin {
        titan_protocol::encode_typed(out, &SetEntityData { entity_id: m.id, entries: mannequin_data(m) })?;
    }
    // Rolled up, a horn short, or sitting against a wall.
    let mut quirk = quirks::data(m);
    quirk.extend(ways::data(m));
    quirk.extend(sniffing::data(m));
    quirk.extend(camel::data(m));
    quirk.extend(habits::data(m));
    if !quirk.is_empty() {
        titan_protocol::encode_typed(out, &SetEntityData { entity_id: m.id, entries: quirk })?;
    }
    // Its variety: a sheep's colour (and whether it is shorn), a cat's coat and so on.
    let variety = variety_data(m);
    if !variety.is_empty() {
        titan_protocol::encode_typed(out, &SetEntityData { entity_id: m.id, entries: variety })?;
    }
    // A horse's health, speed and jump, which its rider's game goes by.
    if let Some(own) = breeding::attributes(m) {
        out.extend(own);
        titan_protocol::encode_typed(out, &SetEntityData { entity_id: m.id, entries: vec![DataEntry::Float(9, m.health)] })?;
    }
    if m.sheared && m.kind == Kind::Bee {
        // A bee carrying nectar.
        titan_protocol::encode_typed(out, &SetEntityData { entity_id: m.id, entries: vec![DataEntry::Byte(BEE_FLAGS, BEE_NECTAR)] })?;
    }
    if m.rider.is_some() || !m.props.is_empty() {
        titan_protocol::encode_typed(out, &titan_protocol::packets::play::SetPassengers { vehicle: m.id, passengers: riders_of(m) })?;
    }
    Ok(())
}

/// Whether a creature is a baby, as clients are told (a piglin keeps it one place on).
fn baby_data(m: &Mob) -> DataEntry {
    DataEntry::Bool(BABY + u8::from(m.kind == Kind::Piglin), m.baby > 0)
}

/// How hard a creature's own blow is: a cube's goes by its size, the others' by what they hold.
fn blow_of(m: &Mob, damage: f32) -> f32 {
    let damage = match (m.marks.attack, m.kind, m.size) {
        (Some(own), ..) => own as f32 + weapon_bonus(&m.gear),
        (None, Kind::Slime, size) => f32::from(size),
        (None, Kind::MagmaCube, size) => f32::from(size) + 2.0,
        _ => damage + weapon_bonus(&m.gear),
    };
    (damage + might(m)).max(0.0)
}

/// What a creature's bite does besides, and for how long.
fn bite_of(shared: &Shared, m: &Mob) -> Option<(u8, i32)> {
    use crate::effects::id;
    // A cave spider's bite poisons on normal (7 seconds) and hard (15); a
    // wither skeleton's blow withers for 10.
    match (m.kind, shared.rules.difficulty()) {
        (Kind::CaveSpider, 2) => Some((id::POISON, 140)),
        (Kind::CaveSpider, 3) => Some((id::POISON, 300)),
        (Kind::WitherSkeleton, _) => Some((id::WITHER, 200)),
        // A husk's hit makes you hungry, longer the harder the game.
        (Kind::Husk, d) if d > 0 && m.held().is_none() => Some((id::HUNGER, 140 * crate::dwell::hard_at(shared, m.pos.0, m.pos.2) as i32)),
        (Kind::Frostbite, _) => Some((id::FREEZING, 60)),
        // A bee's sting poisons for ten seconds on normal, eighteen on hard.
        (Kind::Bee, 2) => Some((id::POISON, 200)),
        (Kind::Bee, 3) => Some((id::POISON, 360)),
        _ => None,
    }
}

/// A bee has lost its sting: it is calm, and dies within a minute.
fn stung(shared: &Shared, m: &mut Mob, rng: &mut Rng) {
    m.angry = 0;
    m.charge = 200 + (rng.next() % 1000) as u16;
    shared.players.broadcast_near(frame(&SetEntityData { entity_id: m.id, entries: vec![DataEntry::Byte(BEE_FLAGS, 4)] }), cell(m.pos.0), cell(m.pos.2));
}

/// What strength and weakness add to its blows.
fn might(m: &Mob) -> f32 {
    m.view.under.iter().fold(0.0, |n, e| match e.id {
        crate::effects::id::STRENGTH => n + 3.0 * f32::from(e.amplifier + 1),
        crate::effects::id::WEAKNESS => n - 4.0 * f32::from(e.amplifier + 1),
        _ => n,
    })
}

/// A creature's flags in its entity data: burning, invisible, outlined.
fn flags(m: &Mob) -> u8 {
    let under = |id: u8| m.view.under.iter().any(|e| e.id == id);
    u8::from(m.burning > 0) | if under(crate::effects::id::INVISIBILITY) { 0x20 } else { 0 } | if m.glow > 0 || m.marks.has(GLOWING) || under(crate::effects::id::GLOWING) { 0x40 } else { 0 }
}

/// Tells everyone near which variety a creature is.
fn show_variety(shared: &Shared, m: &Mob) {
    let entries = variety_data(m);
    if !entries.is_empty() {
        shared.players.broadcast(frame(&SetEntityData { entity_id: m.id, entries }));
    }
    if let Some(own) = breeding::attributes(m) {
        shared.players.broadcast(own.into());
        shared.players.broadcast(frame(&SetEntityData { entity_id: m.id, entries: vec![DataEntry::Float(9, m.health)] }));
    }
}

/// A boss's bar, shown to everyone in its dimension.
fn boss_bar(m: &Mob) -> titan_protocol::packets::play::BossEvent {
    use titan_protocol::packets::play::{BossChange, BossEvent, Title};
    BossEvent { id: m.uuid, change: BossChange::Add { title: m.name.clone().map_or_else(|| Title::Key("entity.minecraft.wither".to_owned()), Title::Text), progress: (m.health / m.most_health()).clamp(0.0, 1.0), color: 5, notches: 0, flags: 1 } }
}

/// How a tamed creature shows it: a horse's tamed flag, or a wolf's or cat's
/// tamed and sitting flags.
fn tame_data(m: &Mob) -> SetEntityData {
    let entry = if m.kind.tamed_by_riding() { DataEntry::Byte(HORSE_FLAGS, HORSE_TAME) } else { DataEntry::Byte(TAMABLE_FLAGS, TAMABLE_TAME | if m.sitting { TAMABLE_SITTING } else { 0 }) };
    SetEntityData { entity_id: m.id, entries: vec![entry] }
}

/// The saddle a creature wears, in the saddle slot.
fn saddle_packet(m: &Mob) -> titan_protocol::packets::play::SetEquipment {
    // A happy ghast wears its harness on its body.
    if m.kind == Kind::HappyGhast {
        let harness = m.gear.iter().find(|g| g.0 == BODY_SLOT).map_or_else(|| touch::some_of("white_harness", 1), Piece::stack);
        return titan_protocol::packets::play::SetEquipment { entity_id: m.id, entries: vec![(BODY_SLOT, if m.saddled { harness.to_raw() } else { vec![0] })] };
    }
    titan_protocol::packets::play::SetEquipment { entity_id: m.id, entries: vec![(SADDLE_SLOT, touch::saddle_of(m).to_raw())] }
}

/// How filling a wolf's food is (its nutrition), if it is wolf food (the game's
/// `wolf_food` tag: meat, fish and rabbit stew). A tamed wolf fed is healed twice that.
fn wolf_food(food: &str) -> Option<f32> {
    Some(match food {
        "beef" | "porkchop" | "rabbit" => 3.0,
        "cooked_beef" | "cooked_porkchop" => 8.0,
        "chicken" | "mutton" | "cod" | "salmon" => 2.0,
        "cooked_chicken" | "cooked_mutton" | "cooked_salmon" => 6.0,
        "cooked_rabbit" | "cooked_cod" => 5.0,
        "rotten_flesh" => 4.0,
        "tropical_fish" | "pufferfish" => 1.0,
        "rabbit_stew" => 10.0,
        _ => return None,
    })
}

/// A creature that was hurt, or killed: what comes of that besides its loot is seen to
/// once nothing is held of the creatures.
struct Blown {
    effects: Vec<crate::effects::Effect>,
    at: (f64, f64, f64),
    height: f64,
    kind: Kind,
    /// Whether a silverfish calls others over it.
    call: bool,
    dead: bool,
    xp: u32,
}

impl Blown {
    /// True if a sculk catalyst took its experience.
    fn settle(self, shared: &Shared) -> bool {
        use crate::nature::creeping;
        if self.kind == Kind::Silverfish && self.call {
            shared.creeping.call(shared, self.at);
        }
        if !self.effects.is_empty() {
            creeping::hurt(shared, &self.effects, self.at, self.height, self.kind.name());
            if self.dead {
                creeping::died(shared, &self.effects, self.at, self.height, false);
            }
        }
        self.dead && self.xp > 0 && shared.creeping.fed(shared, self.at, self.xp)
    }
}

/// Makes a slime or magma cube `size` blocks across: its health goes with it.
fn set_size(shared: &Shared, m: &mut Mob, size: u8) {
    m.size = size;
    m.health = cube_health(m.kind, size);
    shared.players.broadcast(frame(&SetEntityData { entity_id: m.id, entries: vec![DataEntry::Int(SLIME_SIZE, i32::from(size))] }));
}

/// A slime's or magma cube's health: its size squared.
fn cube_health(kind: Kind, size: u8) -> f32 {
    match kind {
        Kind::Slime | Kind::MagmaCube => f32::from(size) * f32::from(size),
        Kind::SulfurCube => 4.0 * f32::from(size),
        _ => kind.health(),
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    #[test]
    fn the_random_numbers_spread_over_their_range() {
        let mut rng = Rng(88172645463325252);
        let samples: Vec<f64> = (0..1000).map(|_| rng.range(3.0, 8.0)).collect();
        assert!(samples.iter().all(|v| (3.0..8.0).contains(v)));
        let mean = samples.iter().sum::<f64>() / 1000.0;
        assert!((mean - 5.5).abs() < 0.3);
    }

    #[test]
    fn entity_types_match_the_game() {
        assert_eq!(Kind::ANIMALS.map(Kind::entity_type), [103, 30, 116, 26]);
        assert_eq!(Kind::Zombie.entity_type(), 156);
        assert_eq!([Kind::Villager, Kind::IronGolem, Kind::Cat, Kind::Horse].map(Kind::entity_type), [145, 73, 21, 68]);
        // Every creature a structure can come with is one of ours, and none of the residents counts as wild.
        for name in ["villager", "zombie_villager", "cat", "horse", "sheep", "cow", "pig", "iron_golem"] {
            assert!(Kind::of_structure(name).is_some(), "{name}");
        }
        assert!(Kind::Villager.uncounted() && !Kind::Cow.uncounted() && !Kind::Villager.hostile());
        // Each animal has its own food; monsters are not fed.
        assert!(Kind::Cow.eats("wheat") && Kind::Sheep.eats("wheat") && Kind::Pig.eats("carrot") && Kind::Chicken.eats("wheat_seeds"));
        assert!(!Kind::Cow.eats("carrot") && !Kind::Zombie.eats("wheat") && !Kind::Chicken.eats("wheat"));
        assert!(Kind::Creeper.hostile() && Kind::Spider.hostile() && !Kind::Pig.hostile());
    }

    #[test]
    fn structure_creatures_and_spawners_are_kept_in_a_file() {
        let mut state = State { bells: Vec::new(), knots: Default::default(), list: Vec::new(), rng: Rng(7), peopled: Default::default(), settled: Default::default(), away: Default::default(), spawners: Default::default(), trials: Default::default(), claimed: Default::default(), beds: Default::default(), awake: Default::default(), visits: (24_000, 25), patrol: 12_000, phantoms: 0, callers: Default::default(), ready: Default::default(), asked: Default::default(), queue: Vec::new(), foes: Default::default(), hearts: Default::default(), resin_wait: Default::default(), lovers: Default::default(), earned: Vec::new(), obituaries: Vec::new(), fangs: Vec::new() };
        state.settled.insert((3, -4));
        state.away.insert((3, -4), vec![Kept { pack: None, lead: None, kind: Kind::Evoker, pos: (50.5, 70.0, -60.5), health: 12.0, look: 2, trader: None, saddled: true, sheared: false, tamed: true, owner: Some(Uuid::from_u128(7)), bed: Some((1, -60, 2)), work: None, gear: vec![(6, "blue_harness").into(), (0, "iron_axe").into()], carry: Some(crate::drops::stack_of(crate::drops::item_named("bread").unwrap(), 12)), baby: 900, name: None, collar: RED, uuid: Uuid::nil(), marks: Marks::default(), mind: Mind::default() }]);
        state.spawners.insert((10, 20, 30), (Kind::CaveSpider, 5));
        let text = state.to_text();
        let mut back = State { bells: Vec::new(), knots: Default::default(), list: Vec::new(), rng: Rng(9), peopled: Default::default(), settled: Default::default(), away: Default::default(), spawners: Default::default(), trials: Default::default(), claimed: Default::default(), beds: Default::default(), awake: Default::default(), visits: (24_000, 25), patrol: 12_000, phantoms: 0, callers: Default::default(), ready: Default::default(), asked: Default::default(), queue: Vec::new(), foes: Default::default(), hearts: Default::default(), resin_wait: Default::default(), lovers: Default::default(), earned: Vec::new(), obituaries: Vec::new(), fangs: Vec::new() };
        back.read_text(&text);
        assert!(back.peopled.contains(&(3, -4)) && back.settled.contains(&(3, -4)));
        assert_eq!(back.away[&(3, -4)], vec![Kept { pack: None, lead: None, kind: Kind::Evoker, pos: (50.5, 70.0, -60.5), health: 12.0, look: 2, trader: None, saddled: true, sheared: false, tamed: true, owner: Some(Uuid::from_u128(7)), bed: Some((1, -60, 2)), work: None, gear: vec![(6, "blue_harness").into(), (0, "iron_axe").into()], carry: Some(crate::drops::stack_of(crate::drops::item_named("bread").unwrap(), 12)), baby: 900, name: None, collar: RED, uuid: Uuid::nil(), marks: Marks::default(), mind: Mind::default() }]);
        assert_eq!(back.spawners[&(10, 20, 30)].0, Kind::CaveSpider);
    }

    #[test]
    fn structure_monsters_fight_their_own_way() {
        for kind in [Kind::Vindicator, Kind::Evoker, Kind::Pillager, Kind::Witch, Kind::Drowned, Kind::Guardian, Kind::ElderGuardian, Kind::CaveSpider, Kind::Silverfish] {
            assert!(kind.hostile() && Kind::of_structure(kind.name()) == Some(kind), "{kind:?}");
        }
        assert_eq!([Kind::Vindicator, Kind::Evoker, Kind::Pillager, Kind::Witch, Kind::Drowned, Kind::Guardian, Kind::ElderGuardian, Kind::Allay].map(Kind::entity_type), [146, 47, 106, 150, 39, 65, 41, 2]);
        assert!(matches!(Kind::Pillager.style(), Style::Arrows(_)) && matches!(Kind::Evoker.style(), Style::Spell(..)) && Kind::Vindicator.style() == Style::Melee(5.0));
        // With its iron axe a vindicator hits for 13, as in the game; a wither skeleton with its stone sword for 8.
        assert_eq!(5.0 + weapon_bonus(&[(0, "iron_axe").into()]), 13.0);
        assert_eq!(4.0 + weapon_bonus(&[(0, "stone_sword").into()]), 8.0);
        assert!(!Kind::Allay.hostile() && Kind::Allay.kept_when_far());
    }

    #[test]
    fn the_nethers_creatures_are_what_the_game_has() {
        assert_eq!([Kind::ZombifiedPiglin, Kind::Piglin, Kind::Hoglin, Kind::Ghast, Kind::MagmaCube, Kind::Blaze, Kind::WitherSkeleton, Kind::Enderman].map(Kind::entity_type), [160, 104, 66, 59, 83, 14, 152, 42]);
        for kind in [Kind::ZombifiedPiglin, Kind::Piglin, Kind::Hoglin, Kind::Ghast, Kind::MagmaCube, Kind::Blaze, Kind::WitherSkeleton, Kind::Enderman] {
            assert_eq!(Kind::of_structure(kind.name()), Some(kind));
            assert!(kind.hostile() != kind.neutral(), "{kind:?} fights or waits, one or the other");
            assert!(crate::drops::item_named(&format!("{}_spawn_egg", kind.name())).is_some(), "{kind:?}");
        }
        assert!(Kind::Ghast.flies() && Kind::Blaze.flies() && !Kind::Piglin.flies());
        // Each biome's table, known by its ground.
        assert!(nether_spawns("crimson_nylium").iter().any(|e| e.0 == Kind::Hoglin));
        assert!(nether_spawns("soul_sand").iter().any(|e| e.0 == Kind::Skeleton));
        // Spawn costs: one ghast ten blocks off leaves room in a soul sand valley; four near by do not.
        let ghast = |x: f64| Mob { kind: Kind::Ghast, ..pig((x, 40.0, 0.5)) };
        assert!(room_by_cost("soul_sand", Kind::Skeleton, (0, 40, 0), &[ghast(10.5)]));
        assert!(!room_by_cost("soul_sand", Kind::Skeleton, (0, 40, 0), &[ghast(10.5), ghast(-8.5), ghast(6.5), ghast(-5.5)]));
        assert!(!room_by_cost("soul_sand", Kind::Ghast, (0, 40, 0), &[ghast(0.5)]), "not on top of another");
        // Kinds and biomes with no cost are not held back, nor by creatures that cost nothing.
        assert!(room_by_cost("netherrack", Kind::Ghast, (0, 40, 0), &[ghast(1.5), ghast(2.5)]));
        assert!(room_by_cost("soul_sand", Kind::Skeleton, (0, 40, 0), &[pig((1.5, 40.0, 0.5)), pig((2.5, 40.0, 0.5))]));
        // One enderman within eight blocks is enough to keep another out of a warped forest.
        let enderman = |x: f64| Mob { kind: Kind::Enderman, ..pig((x, 40.0, 0.5)) };
        assert!(!room_by_cost("warped_nylium", Kind::Enderman, (0, 40, 0), &[enderman(8.5)]));
        assert!(room_by_cost("warped_nylium", Kind::Enderman, (0, 40, 0), &[enderman(9.5)]));
        assert!(nether_spawns("basalt").iter().any(|e| e.0 == Kind::MagmaCube));
        assert_eq!(nether_spawns("netherrack").iter().map(|e| e.1).sum::<u32>(), 168);
    }

    /// In the nether, groups of its creatures appear near a player.
    #[test]
    fn the_nether_fills_with_its_creatures() {
        // A fixed seed: some nethers have no open cave floor near the middle.
        let config = crate::config::Config { world_dir: std::path::PathBuf::new(), world_type: "flat".to_owned(), online_mode: false, seed: 7, ..Default::default() };
        let overworld = Shared::new(config, Default::default()).unwrap().with_nether().unwrap();
        let nether = overworld.other().unwrap();
        // A player in a cave of the nether near the origin, on its floor.
        let floor = |x: i32, z: i32| (1..128).find(|&y| nether.world.block_at(x, y, z).is_some_and(|s| nether.world.blocks().is_air(s)) && nether.world.block_at(x, y - 1, z).is_some_and(|s| !nether.world.blocks().is_air(s) && nether.world.blocks().liquid_of(s).is_none()));
        let (x, feet, z) = (0..64).find_map(|i| floor(i % 8 * 4, i / 8 * 4).map(|y| (i % 8 * 4, y, i / 8 * 4))).expect("a cave floor near the origin");
        let players = [(f64::from(x) + 0.5, f64::from(feet), f64::from(z) + 0.5)];
        let mut list = Vec::new();
        let mut rng = Rng(99);
        // The chunks round the player, as a joined player would have them.
        for cx in -3..=3 {
            for cz in -3..=3 {
                let _ = nether.world.block_at(cx * 16, 64, cz * 16);
            }
        }
        for tick in 1..4000 {
            natural_spawns(&nether, &players, true, tick, &mut list, &mut rng);
            if list.len() >= 4 {
                break;
            }
        }
        assert!(list.len() >= 4, "only {} appeared", list.len());
        for m in &list {
            assert!(nether_spawns("netherrack").iter().chain(nether_spawns("soul_sand")).chain(nether_spawns("basalt")).chain(nether_spawns("crimson_nylium")).chain(nether_spawns("warped_nylium")).chain(FORTRESS_SPAWNS).any(|e| e.0 == m.kind), "{:?}", m.kind);
            let (x, y, z) = (cell(m.pos.0), cell(m.pos.1), cell(m.pos.2));
            assert!(passable(&nether, x, y, z) && firm(&nether, x, y - 1, z), "{:?} stands at {:?}", m.kind, m.pos);
        }
    }

    /// A spawn egg makes its creature on the ground, and turns a spawner to
    /// its creature: the spawner then shows it and makes it.
    #[test]
    fn spawn_eggs_hatch_and_set_spawners() {
        let shared = flat();
        let spawner = shared.world.blocks().state_of("spawner").unwrap();
        shared.edit_block((3, -60, 3), spawner).unwrap();
        assert!(shared.mobs.use_egg(&shared, "pig_spawn_egg", (0, -61, 0), (0, -60, 0)));
        assert!(shared.mobs.state().list.iter().any(|m| m.kind == Kind::Pig && cell(m.pos.0) == 0 && cell(m.pos.1) == -60));
        assert!(shared.mobs.use_egg(&shared, "skeleton_spawn_egg", (3, -60, 3), (3, -59, 3)));
        assert_eq!(shared.world.entities().cage((3, -60, 3)).unwrap().creature(), Some("skeleton"));
        let shown = shared.world.entities().in_chunk((0, 0));
        assert!(shown.iter().any(|e| e.0 == (3, -60, 3) && e.1 == crate::blockentity::SPAWNER_TYPE), "the spinning creature is sent with the chunk");
        assert!(!shared.mobs.use_egg(&shared, "stone", (0, -61, 0), (0, -60, 0)));
        // With a player near, it makes skeletons round it in time.
        let players = [(3.5, -60.0, 6.5)];
        let (day, night) = (Light::dimmed(&shared, 0), Light::dimmed(&shared, 11));
        for c in [(0, 0), (-1, 0), (0, -1), (-1, -1)] {
            shared.world.work_out_light(c.0, c.1);
        }
        let mut state = shared.mobs.state();
        let State { list, rng, spawners, .. } = &mut *state;
        for _ in 0..900 {
            spawner::run_blocks(&shared, &players, &day, list, rng, spawners);
            spawner::run_cages(&shared, &players, &day, list, rng);
        }
        assert!(!list.iter().any(|m| m.kind == Kind::Skeleton), "in broad daylight");
        for _ in 0..900 {
            spawner::run_cages(&shared, &players, &night, list, rng);
        }
        assert!(list.iter().any(|m| m.kind == Kind::Skeleton), "the spawner made nothing");
    }

    /// The packets heard that move an arm, or that did before 26.4 and now wake a player:
    /// a game told that of a creature leaves the server.
    pub(crate) fn arms_moved(heard: &mut tokio::sync::broadcast::Receiver<crate::players::Message>) -> Vec<i32> {
        use titan_protocol::{Packet, packets::play::{Animate, SwingAnimation}};
        std::iter::from_fn(|| heard.try_recv().ok()).map(|m| i32::from(m.frame[1])).filter(|id| [Animate::ID, SwingAnimation::ID].contains(id)).collect()
    }

    #[test]
    fn zombies_break_doors_on_hard() {
        let mut rng = Rng(77);
        let shared = flat();
        shared.rules.set_difficulty("hard").unwrap();
        let blocks = shared.world.blocks();
        shared.edit_block((2, -60, 0), blocks.parse_state("oak_door[facing=west,half=lower,hinge=left,open=false,powered=false]").unwrap()).unwrap();
        shared.edit_block((2, -59, 0), blocks.parse_state("oak_door[facing=west,half=upper,hinge=left,open=false,powered=false]").unwrap()).unwrap();
        for z in (-40..=40).filter(|&z| z != 0) {
            for y in [-60, -59, -58] {
                shared.edit_block((2, y, z), blocks.state_of("stone").unwrap()).unwrap();
            }
        }
        let mut z = make(&shared, Kind::Zombie, (1.5, -60.0, 0.5), None, &mut rng);
        z.on_ground = true;
        let (mut heard, mut arms) = (shared.players.subscribe(), Vec::new());
        for _ in 0..300 {
            z.hunting = true;
            z.target = Some((6.5, 0.5));
            step(&shared, &mut z, &mut rng);
            shared.mobs.grant(&shared);
            arms.extend(arms_moved(&mut heard));
        }
        // It swings its arm at each knock, by the packet made for that.
        assert!(!arms.is_empty() && arms.iter().all(|id| *id == <titan_protocol::packets::play::SwingAnimation as titan_protocol::Packet>::ID), "{arms:?}");
        assert!(shared.world.blocks().is_air(shared.world.block_at(2, -60, 0).unwrap()), "the door is still there");
        assert!(shared.world.blocks().is_air(shared.world.block_at(2, -59, 0).unwrap()));
    }

    #[test]
    fn an_iron_golem_fights_monsters_and_a_wolf_is_tamed_and_sits() {
        let config = crate::config::Config { world_dir: std::path::PathBuf::new(), world_type: "flat".to_owned(), online_mode: false, spawn_monsters: false, spawn_animals: false, ..Default::default() };
        let shared = Shared::new(config, Default::default()).unwrap();
        let mut rng = Rng(5);
        let golem = make(&shared, Kind::IronGolem, (0.5, -60.0, 0.5), Some((0, 0)), &mut rng);
        let zombie = make(&shared, Kind::Zombie, (4.5, -60.0, 0.5), Some((0, 0)), &mut rng);
        let wolf = make(&shared, Kind::Wolf, (-5.5, -60.0, 0.5), Some((0, 0)), &mut rng);
        let (zombie_id, wolf_id) = (zombie.id, wolf.id);
        shared.mobs.state().list.extend([golem, zombie, wolf]);
        // Only with a player about does the world go on; one far off in creative will do.
        let slot = shared.players.reserve(Uuid::from_u128(1), "Owner", 99).unwrap();
        let _ = slot.announce();
        slot.apply_move(&titan_protocol::packets::play::PlayerMove { position: Some((40.0, -60.0, 40.0)), rotation: None, on_ground: true });
        // The golem looks for monsters at a chance in six a tick, as the game's does: give it time.
        for t in 1..400 {
            shared.mobs.tick(&shared, t);
            if shared.mobs.state().list.iter().all(|m| m.id != zombie_id || m.dead > 0) {
                break;
            }
        }
        assert!(shared.mobs.state().list.iter().all(|m| m.id != zombie_id || m.dead > 0), "the golem beat the zombie");
        let player = Uuid::from_u128(1);
        let mut tamed = false;
        for _ in 0..30 {
            assert!(shared.mobs.tame_or_sit(&shared, wolf_id, player, Some("bone")).is_some());
            if shared.mobs.state().list.iter().any(|m| m.id == wolf_id && m.tamed) {
                tamed = true;
                break;
            }
        }
        assert!(tamed);
        assert!(shared.mobs.state().list.iter().any(|m| m.id == wolf_id && m.sitting && m.owner == Some(player)));
        assert_eq!(shared.mobs.tame_or_sit(&shared, wolf_id, player, None), Some(false));
        assert!(shared.mobs.state().list.iter().any(|m| m.id == wolf_id && !m.sitting), "it stands up");
        assert_eq!(shared.mobs.tame_or_sit(&shared, wolf_id, Uuid::from_u128(2), None), None, "not theirs");
    }

    #[test]
    fn a_piglin_picks_up_gold_and_turns_on_one_who_opens_a_chest() {
        let shared = flat_with_a_player();
        let mut rng = Rng(9);
        let piglin = make(&shared, Kind::Piglin, (0.5, -60.0, 0.5), Some((0, 0)), &mut rng);
        let id = piglin.id;
        shared.mobs.state().list.push(piglin);
        let gold = shared.next_entity_id();
        let ingot = crate::drops::item_named("gold_ingot").unwrap();
        shared.drops.spawn_moving(&shared.players, gold, (4.5, -60.0, 0.5), (0.0, 0.0, 0.0), crate::drops::stack_of(ingot, 1), 0);
        let mut took = false;
        for t in 1..300 {
            shared.mobs.tick(&shared, t);
            if shared.drops.nearest_wanted((4.5, -60.0, 0.5), 2.0, |_| true).is_none() {
                took = true;
                break;
            }
        }
        assert!(took, "the piglin picked the gold up");
        assert!(shared.mobs.state().list.iter().any(|m| m.id == id && m.admire > 0), "and looks it over");
        let player = Uuid::from_u128(1);
        shared.mobs.anger_piglins(&shared, player, (3.5, -60.0, 0.5), false);
        assert!(shared.mobs.state().list.iter().any(|m| m.id == id && m.prey == Some(player) && m.admire == 0));
    }

    #[test]
    fn a_guardian_holds_its_laser_on_a_player_before_it_hurts() {
        let config = crate::config::Config { world_dir: std::path::PathBuf::new(), world_type: "flat".to_owned(), online_mode: false, spawn_monsters: false, spawn_animals: false, ..Default::default() };
        let shared = Shared::new(config, Default::default()).unwrap();
        // A pool for it, three deep.
        let water = shared.world.blocks().parse_state("water").unwrap();
        for x in -2..10 {
            for z in -3..4 {
                for y in -60..-57 {
                    let _ = shared.edit_block((x, y, z), water);
                }
            }
        }
        let mut rng = Rng(3);
        let guardian = make(&shared, Kind::Guardian, (0.5, -60.0, 0.5), Some((0, 0)), &mut rng);
        let id = guardian.id;
        shared.mobs.state().list.push(guardian);
        let slot = shared.players.reserve(Uuid::from_u128(1), "Diver", 99).unwrap();
        let _ = slot.announce();
        slot.apply_move(&titan_protocol::packets::play::PlayerMove { position: Some((7.5, -60.0, 0.5)), rotation: None, on_ground: true });
        shared.players.set_game_mode("Diver", 0);
        let mut first = None;
        for t in 1..400 {
            shared.mobs.tick(&shared, t);
            if let Some(harm) = slot.take_harm() {
                first = Some((t, harm));
                break;
            }
        }
        let (t, harm) = first.expect("the laser hurt");
        assert!(t > 85, "only after holding the laser on them: {t}");
        assert_eq!(harm.1, "mob_attack");
        assert!(shared.mobs.state().list.iter().any(|m| m.id == id && m.view.beam.is_none()), "and it starts again");
    }

    #[test]
    fn tamed_wolves_fed_meat_have_a_pup_of_their_own_and_wolves_beg_at_a_bone() {
        let shared = flat_with_a_player();
        let player = Uuid::from_u128(1);
        let mut rng = Rng(11);
        let mut ids = Vec::new();
        for x in [10.5, 12.5] {
            let w = make(&shared, Kind::Wolf, (x, -60.0, 14.5), Some((0, 0)), &mut rng);
            ids.push(w.id);
            shared.mobs.state().list.push(w);
        }
        for &id in &ids {
            for _ in 0..40 {
                if shared.mobs.state().list.iter().any(|m| m.id == id && m.tamed) {
                    break;
                }
                shared.mobs.tame_or_sit(&shared, id, player, Some("bone"));
            }
            assert_eq!(shared.mobs.tame_or_sit(&shared, id, player, None), Some(false), "it stands up");
            assert_eq!(shared.mobs.tame_or_sit(&shared, id, player, Some("cooked_beef")), Some(true), "fed at full health, it is ready to breed");
        }
        assert!(!shared.mobs.feed(&shared, ids[0], "beef", player), "not the way animals are fed");
        let mut pup = None;
        for t in 1..400 {
            shared.mobs.tick(&shared, t);
            pup = shared.mobs.state().list.iter().find(|m| m.kind == Kind::Wolf && m.baby > 0).map(|m| (m.tamed, m.owner));
            if pup.is_some() {
                break;
            }
        }
        assert_eq!(pup, Some((true, Some(player))), "the pup is theirs");
        // A wild wolf begs at a bone held near it.
        let wild = make(&shared, Kind::Wolf, (14.5, -60.0, 12.5), None, &mut rng);
        let wild_id = wild.id;
        shared.mobs.state().list.push(wild);
        let holding = [(player, (12.0, -60.0, 12.0), [Some("bone"), None], (0.0, 0.0))];
        let mut state = shared.mobs.state();
        let m = state.list.iter_mut().find(|m| m.id == wild_id).unwrap();
        wolf_tick(&shared, m, &holding, &mut rng);
        assert!(m.view.beg > 0);
        wolf_tick(&shared, m, &[], &mut rng);
        assert_eq!(m.view.beg, 0, "and stops when it is put away");
    }

    #[test]
    fn a_ravager_blocked_by_a_shield_is_stunned_then_roars_round_it() {
        let shared = flat_with_a_player();
        shared.players.set_game_mode("Near", 0);
        let mut rng = Rng(5);
        let ravager = make(&shared, Kind::Ravager, (14.5, -60.0, 12.5), Some((0, 0)), &mut rng);
        let pig = make(&shared, Kind::Pig, (16.5, -60.0, 12.5), Some((0, 0)), &mut rng);
        let (rid, pid) = (ravager.id, pig.id);
        shared.mobs.state().list.extend([ravager, pig]);
        // Half the time a block stuns it; the other half throws the player hard.
        let mut stunned = false;
        for _ in 0..20 {
            let thrown = shared.mobs.blocked_by_shield(&shared, rid, (12.0, -60.0, 12.0)).expect("a ravager");
            if shared.mobs.state().list.iter().any(|m| m.id == rid && m.view.stunned > 0) {
                stunned = true;
                break;
            }
            assert!(thrown.0 < -0.5, "thrown back away from it: {thrown:?}");
        }
        assert!(stunned);
        let at = shared.mobs.position_of(rid).unwrap();
        let mut pig_hurt = false;
        for t in 1..=60 {
            shared.mobs.tick(&shared, t);
            if t < 40 {
                let now = shared.mobs.position_of(rid).unwrap();
                assert!((now.0 - at.0).abs() < 1e-9 && (now.2 - at.2).abs() < 1e-9, "it stands still while stunned");
            }
            pig_hurt |= shared.mobs.state().list.iter().any(|m| m.id == pid && m.health < Kind::Pig.health());
        }
        assert!(pig_hurt, "its roar hurt the pig beside it");
        assert!(shared.mobs.blocked_by_shield(&shared, pid, (12.0, -60.0, 12.0)).is_none(), "only ravagers");
    }

    #[test]
    fn a_piglin_with_a_crossbow_shoots_at_a_player() {
        let shared = flat_with_a_player();
        shared.players.set_game_mode("Near", 0);
        let mut rng = Rng(21);
        let mut archer = make(&shared, Kind::Piglin, (19.5, -60.0, 12.5), Some((0, 0)), &mut rng);
        archer.gear = vec![(0, "crossbow").into()];
        archer.baby = 0;
        let id = archer.id;
        shared.mobs.state().list.push(archer);
        let mut shot = false;
        for t in 1..300 {
            shared.mobs.tick(&shared, t);
            shot |= shared.arrows.lock().unwrap().iter().any(|a| a.owner == id);
            if shot {
                break;
            }
        }
        assert!(shot, "the crossbow piglin shot at the player");
    }

    #[test]
    fn a_frostbite_throws_its_ice_ball_with_a_swing_of_the_arm() {
        let shared = flat_with_a_player();
        shared.players.set_game_mode("Near", 0);
        let mut rng = Rng(21);
        let mut thrower = make(&shared, Kind::Frostbite, (21.5, -60.0, 12.5), Some((0, 0)), &mut rng);
        thrower.gear = vec![(0, "ice_ball").into()];
        thrower.baby = 0;
        shared.mobs.state().list.push(thrower);
        let (mut heard, mut arms) = (shared.players.subscribe(), Vec::new());
        // (By night: it burns by day.)
        shared.set_day_time(18_000);
        for t in 1..300 {
            shared.mobs.tick(&shared, t);
            arms.extend(arms_moved(&mut heard));
            if !arms.is_empty() {
                break;
            }
        }
        assert_eq!(arms, [<titan_protocol::packets::play::SwingAnimation as titan_protocol::Packet>::ID]);
    }

    #[test]
    fn the_withers_side_heads_find_their_own_targets_and_it_breaks_out_when_hurt() {
        let shared = flat_with_a_player();
        let mut rng = Rng(8);
        let mut wither = make(&shared, Kind::Wither, (30.5, -60.0, 30.5), None, &mut rng);
        wither.health = WITHER_HEALTH;
        let pig = make(&shared, Kind::Pig, (36.5, -60.0, 30.5), None, &mut rng);
        let bodies = vec![(pig.id, pig.pos, Kind::Pig), (wither.id, wither.pos, Kind::Wither)];
        // A side head picks the pig (never another wither, nor the undead), then fires at it.
        for t in 0..40 {
            wither_heads(&shared, &mut wither, &bodies, t, &mut rng);
        }
        assert!(wither.view.heads.contains(&pig.id), "{:?}", wither.view.heads);
        assert!(shared.shots.count() > 0, "and shot at it");
        assert!(!withers_foe(Kind::Skeleton) && withers_foe(Kind::Pig));
        // Arrows glance off it only once it is down to half its health.
        assert!(!wither_armoured(&wither));
        wither.health = WITHER_HEALTH / 2.0;
        assert!(wither_armoured(&wither));
        // Hurt, it breaks the blocks round it a second later (not bedrock).
        let blocks = shared.world.blocks();
        shared.edit_block((31, -59, 30), blocks.state_of("stone").unwrap()).unwrap();
        shared.edit_block((29, -59, 30), blocks.state_of("bedrock").unwrap()).unwrap();
        wither.view.break_in = 20;
        for t in 40..61 {
            wither_heads(&shared, &mut wither, &bodies, t, &mut rng);
        }
        shared.mobs.grant(&shared);
        assert!(blocks.is_air(shared.world.block_at(31, -59, 30).unwrap()), "the stone is gone");
        assert_eq!(blocks.name_of(shared.world.block_at(29, -59, 30).unwrap()), "bedrock");
    }

    #[test]
    fn a_sweep_reaches_creatures_beside_the_one_struck_and_a_sprint_throws_further() {
        let shared = flat_with_a_player();
        shared.mobs.summon(&shared, "pig", (20.5, -60.0, 12.5));
        shared.mobs.summon(&shared, "pig", (21.8, -60.0, 12.5));
        shared.mobs.summon(&shared, "pig", (24.0, -60.0, 12.5));
        let ids: Vec<i32> = shared.mobs.state().list.iter().filter(|m| m.kind == Kind::Pig).map(|m| m.id).collect();
        // The box round the first pig, a block across and a quarter up and down, takes in the second only.
        let (at, width, height) = shared.mobs.body_of(ids[0]).unwrap();
        let half = width / 2.0 + 1.0;
        let caught: Vec<i32> = shared.mobs.touching((at.0 - half, at.1 - 0.25, at.2 - half), (at.0 + half, at.1 + height + 0.25, at.2 + half)).into_iter().map(|(id, _)| id).collect();
        assert!(caught.contains(&ids[0]) && caught.contains(&ids[1]) && !caught.contains(&ids[2]));
        // A plain blow pushes 0.4; one with a sprint (five tenths more) throws further.
        let speed = |id: i32| shared.mobs.state().list.iter().find(|m| m.id == id).map(|m| m.vel.0.hypot(m.vel.2)).unwrap();
        assert!(shared.mobs.attack_with(&shared, (19.0, -60.0, 12.5), (Uuid::from_u128(1), 99), ids[0], 1.0, &crate::menu::Stack::EMPTY, 0.0, 0.0));
        assert!(shared.mobs.attack_with(&shared, (20.3, -60.0, 12.5), (Uuid::from_u128(1), 99), ids[1], 1.0, &crate::menu::Stack::EMPTY, 0.0, 0.5));
        assert!((speed(ids[0]) - 0.4).abs() < 1e-6);
        // (The sprint's part goes the way the player faces: south, and the pig was to the east.)
        assert!((speed(ids[1]) - 0.2f64.hypot(0.5)).abs() < 1e-6, "halved, then half a block more");
    }

    #[test]
    fn while_flinching_only_a_harder_blow_lands_and_only_its_difference() {
        let shared = flat_with_a_player();
        shared.mobs.summon(&shared, "pig", (20.5, -60.0, 12.5));
        let id = shared.mobs.state().list.iter().find(|m| m.kind == Kind::Pig).unwrap().id;
        let health = || shared.mobs.state().list.iter().find(|m| m.id == id).unwrap().health;
        let hit = |damage: f32| shared.mobs.attack_with(&shared, (19.0, -60.0, 12.5), (Uuid::from_u128(1), 99), id, damage, &crate::menu::Stack::EMPTY, 0.0, 0.0);
        hit(1.0);
        assert_eq!(health(), 9.0);
        hit(3.0);
        assert_eq!(health(), 7.0, "two more, what three has over one");
        hit(2.0);
        assert_eq!(health(), 7.0, "a weaker blow does nothing");
    }

    #[test]
    fn the_warden_climbs_out_roars_and_charges_its_sonic_boom() {
        let shared = flat_with_a_player();
        shared.players.set_game_mode("Near", 0);
        shared.mobs.summon(&shared, "warden", (22.5, -60.0, 12.5));
        let id = shared.mobs.state().list.iter().find(|m| m.kind == Kind::Warden).unwrap().id;
        let pose = |shared: &Shared| shared.mobs.state().list.iter().find(|m| m.id == id).and_then(|m| m.view.pose.map(|p| p.0));
        assert_eq!(pose(&shared), Some(POSE_EMERGING));
        // Climbing out it cannot be hurt.
        assert!(shared.mobs.attack_with(&shared, (21.0, -60.0, 12.5), (Uuid::from_u128(1), 99), id, 20.0, &crate::menu::Stack::EMPTY, 0.0, 0.0));
        assert!(shared.mobs.state().list.iter().any(|m| m.id == id && m.health == Kind::Warden.health()));
        let (mut roared, mut boomed_at) = (false, None);
        for t in 1..=1000 {
            let now = shared.advance_world();
            // (The player is none too quiet, up out of its reach.)
            if t % 45 == 0 {
                crate::vibrations::emit(&shared, "drink", (12.0, -60.0, 12.0), crate::vibrations::Who::Player(Uuid::from_u128(1)));
            }
            crate::vibrations::tick(&shared, now);
            shared.mobs.tick(&shared, now);
            shared.mobs.with(id, |m| m.pos = (22.5, -60.0, 12.5));
            roared |= pose(&shared) == Some(POSE_ROARING);
            if let Some((_, cause)) = shared.players.take_harm_of(Uuid::from_u128(1)) {
                boomed_at = Some((t, cause));
                break;
            }
        }
        assert!(roared, "it roared at the player");
        let (t, cause) = boomed_at.expect("a sonic boom");
        assert_eq!(cause, "sonic_boom");
        assert!(t > 134 + 84 + 200 + 34, "only after climbing out, roaring and charging: {t}");
    }

    #[test]
    fn a_villager_opens_a_door_goes_through_and_shuts_it() {
        let shared = flat();
        let blocks = shared.world.blocks();
        shared.edit_block((2, -60, 0), blocks.parse_state("oak_door[facing=west,half=lower,hinge=left,open=false,powered=false]").unwrap()).unwrap();
        shared.edit_block((2, -59, 0), blocks.parse_state("oak_door[facing=west,half=upper,hinge=left,open=false,powered=false]").unwrap()).unwrap();
        for z in (-40..=40).filter(|&z| z != 0) {
            for y in [-60, -59, -58] {
                shared.edit_block((2, y, z), blocks.state_of("stone").unwrap()).unwrap();
            }
        }
        let mut rng = Rng(3);
        let mut v = make(&shared, Kind::Villager, (0.5, -60.0, 0.5), None, &mut rng);
        v.on_ground = true;
        let mut opened = false;
        for _ in 0..400 {
            if v.target.is_none() {
                v.target = Some((6.5, 0.5));
            }
            step(&shared, &mut v, &mut rng);
            opened |= blocks.describe(shared.world.block_at(2, -60, 0).unwrap()).contains("open=true");
            if v.pos.0 > 5.0 && v.door.is_none() {
                break;
            }
        }
        assert!(opened, "it opened the door");
        assert!(v.pos.0 > 3.0, "it went through: {:?}", v.pos);
        assert!(blocks.describe(shared.world.block_at(2, -60, 0).unwrap()).contains("open=false"), "and shut it");
    }

    #[test]
    fn an_enderman_picks_up_grass() {
        let config = crate::config::Config { world_dir: std::path::PathBuf::new(), world_type: "flat".to_owned(), online_mode: false, spawn_monsters: false, spawn_animals: false, ..Default::default() };
        let shared = Shared::new(config, Default::default()).unwrap();
        // By night: in daylight an enderman does not stay put.
        shared.set_day_time(18_000);
        let mut rng = Rng(5);
        let enderman = make(&shared, Kind::Enderman, (0.5, -60.0, 0.5), Some((0, 0)), &mut rng);
        shared.mobs.state().list.push(enderman);
        let slot = shared.players.reserve(Uuid::from_u128(1), "Watcher", 99).unwrap();
        let _ = slot.announce();
        slot.apply_move(&titan_protocol::packets::play::PlayerMove { position: Some((60.0, -60.0, 60.0)), rotation: None, on_ground: true });
        // One try in twenty a tick, and a quarter of the tries at the ground: given a minute it has one.
        for t in 1..1200 {
            shared.mobs.tick(&shared, t);
            if shared.mobs.state().list[0].carried.is_some() {
                break;
            }
        }
        let carried = shared.mobs.state().list[0].carried;
        assert!(carried.is_some_and(|s| shared.world.blocks().name_of(s) == "grass_block"), "{carried:?}");
    }

    #[test]
    fn a_bee_brings_nectar_home_and_fills_its_nest() {
        let shared = flat_with_a_player();
        let blocks = shared.world.blocks();
        let nest = (0, -57, 0);
        shared.edit_block(nest, blocks.parse_state("bee_nest[facing=south,honey_level=0]").unwrap()).unwrap();
        shared.edit_block((3, -60, 2), blocks.state_of("poppy").unwrap()).unwrap();
        let mut rng = Rng(11);
        let mut bee = make(&shared, Kind::Bee, (0.5, -58.0, 1.5), None, &mut rng);
        bee.hive = Some(nest);
        shared.mobs.state().list.push(bee);
        // It takes nectar from the poppy, goes into its nest with it, and stays in two
        // minutes before it comes out again, the nest a step fuller.
        // (The nest has two or three of its own as well, as any the land came with.)
        let level = || blocks.property(shared.world.block_at(0, -57, 0).unwrap(), "honey_level").unwrap_or("0").to_owned();
        for t in 1..8000 {
            shared.mobs.tick(&shared, t);
            if level() != "0" {
                break;
            }
        }
        assert_ne!(level(), "0", "the nest has some honey");
        // At night the nest's bees go in, three at most (the rest wait outside).
        shared.set_day_time(18_000);
        for t in 8000..12000 {
            shared.mobs.tick(&shared, t);
        }
        let state = shared.mobs.state();
        let inside = shared.world.entities().bees_in(nest);
        assert!((1..=3).contains(&inside), "in for the night: {inside}");
        assert!(state.list.iter().filter(|m| m.kind == Kind::Bee && m.hive == Some(nest)).count() + inside >= 1);
    }

    #[test]
    fn a_creaking_hearts_creaking_comes_at_night_and_goes_with_its_heart() {
        let config = crate::config::Config { world_dir: std::path::PathBuf::new(), world_type: "flat".to_owned(), online_mode: false, spawn_animals: true, ..Default::default() };
        let shared = Shared::new(config, Default::default()).unwrap();
        let blocks = shared.world.blocks();
        let heart = (0, -58, 0);
        shared.edit_block(heart, blocks.parse_state("creaking_heart[axis=y,creaking_heart_state=dormant,natural=true]").unwrap()).unwrap();
        for at in [(0, -57, 0), (0, -59, 0)] {
            shared.edit_block(at, blocks.parse_state("pale_oak_log[axis=y]").unwrap()).unwrap();
        }
        shared.mobs.state().hearts.insert(heart, None);
        shared.set_day_time(18_000);
        let slot = shared.players.reserve(Uuid::from_u128(1), "Walker", 99).unwrap();
        let _ = slot.announce();
        slot.apply_move(&titan_protocol::packets::play::PlayerMove { position: Some((10.0, -60.0, 10.0)), rotation: Some((90.0, 0.0)), on_ground: true });
        for t in 1..=100 {
            shared.mobs.tick(&shared, t);
        }
        let creaking = shared.mobs.state().hearts[&heart].expect("a creaking came");
        assert!(shared.mobs.alive(creaking));
        // Nothing hurts it.
        // (Pale oak above and below the heart, and one more log beside the upper one.)
        for at in [(0, -57, 0), (0, -59, 0), (1, -57, 0)] {
            shared.edit_block(at, blocks.parse_state("pale_oak_log[axis=y]").unwrap()).unwrap();
        }
        let clumps = || {
            let mut faces = 0;
            for x in -2..=3 {
                for y in -61..=-55 {
                    for z in -2..=2 {
                        let state = shared.world.block_at(x, y, z).unwrap();
                        if blocks.name_of(state) == "resin_clump" {
                            faces += ["down", "up", "north", "south", "west", "east"].iter().filter(|f| blocks.property(state, f) == Some("true")).count();
                        }
                    }
                }
            }
            faces
        };
        assert_eq!(clumps(), 0, "none comes with time");
        // (Struck from beside it: out of reach, a blow is no blow.)
        let beside = shared.mobs.with(creaking, |m| (m.pos.0 + 1.0, m.pos.1, m.pos.2)).unwrap();
        assert!(shared.mobs.attack_with(&shared, beside, (Uuid::from_u128(1), 99), creaking, 50.0, &crate::menu::Stack::EMPTY, 0.0, 0.0));
        assert!(shared.mobs.alive(creaking));
        // Struck by a player, its heart bleeds two or three clumps of resin onto the logs, and
        // no more for five seconds.
        let bled = clumps();
        assert!((2..=3).contains(&bled), "{bled} clumps");
        assert!(shared.mobs.attack_with(&shared, beside, (Uuid::from_u128(1), 99), creaking, 50.0, &crate::menu::Stack::EMPTY, 0.0, 0.0));
        assert_eq!(clumps(), bled);
        shared.age_for_tests(shared.world_ticks() + 100);
        assert!(shared.mobs.attack_with(&shared, beside, (Uuid::from_u128(1), 99), creaking, 50.0, &crate::menu::Stack::EMPTY, 0.0, 0.0));
        assert!(clumps() > bled);
        // Its heart broken, it goes.
        shared.edit_block(heart, 0).unwrap();
        for t in 41..=80 {
            shared.mobs.tick(&shared, t);
        }
        assert!(!shared.mobs.alive(creaking));
    }

    #[test]
    fn every_kind_is_found_by_its_name_and_number() {
        for kind in ALL_KINDS {
            assert_eq!(Kind::of_structure(kind.name()), Some(kind), "{kind:?}");
            assert_eq!(entity_name_of(kind.entity_type()), Some(kind.name()), "{kind:?}");
        }
    }

    #[test]
    fn a_sheep_is_shorn_once_until_its_wool_grows_back() {
        let shared = flat();
        let mut rng = Rng(5);
        let sheep = make(&shared, Kind::Sheep, (0.5, -60.0, 0.5), None, &mut rng);
        let id = sheep.id;
        shared.mobs.state().list.push(sheep);
        assert!(shared.mobs.shear(&shared, id));
        assert!(!shared.mobs.shear(&shared, id), "nothing left to shear");
        assert_eq!(shared.drops.positions().len(), 1, "wool fell");
    }

    #[test]
    fn a_ridden_creature_put_far_off_stays_and_takes_its_rider_along() {
        let shared = flat();
        let slot = shared.players.reserve(Uuid::from_u128(9), "Rider", 99).unwrap();
        slot.announce();
        let mut rng = Rng(5);
        let pigs = [0.5, 3.5].map(|x| make(&shared, Kind::Pig, (x, -60.0, 0.5), None, &mut rng));
        let (ridden, loose) = (pigs[0].id, pigs[1].id);
        shared.mobs.state().list.extend(pigs);
        assert_eq!(shared.mobs.ride(&shared, (Uuid::from_u128(9), 99), ridden, &touch::some_of("saddle", 1)), Some(true));
        assert_eq!(shared.mobs.ride(&shared, (Uuid::from_u128(9), 99), ridden, &crate::menu::Stack::EMPTY), Some(false));
        shared.mobs.state().list.iter_mut().for_each(|m| m.pos = (900_000.5, 200.0, 0.5));
        shared.mobs.tick(&shared, 1);
        let left: Vec<i32> = shared.mobs.state().list.iter().map(|m| m.id).collect();
        assert!(left.contains(&ridden) && !left.contains(&loose), "{left:?}");
        shared.carry_riders();
        assert_eq!(slot.position(), (900_000.5, 200.0, 0.5));
    }

    #[test]
    fn saddled_creatures_are_ridden_and_horses_tamed_by_riding() {
        let shared = flat();
        let mut rng = Rng(5);
        let pig = make(&shared, Kind::Pig, (0.5, -60.0, 0.5), None, &mut rng);
        let horse = make(&shared, Kind::Horse, (5.5, -60.0, 0.5), None, &mut rng);
        let (pig_id, horse_id) = (pig.id, horse.id);
        shared.mobs.state().list.extend([pig, horse]);
        let rider = (Uuid::from_u128(9), 99);
        // A pig needs a saddle first.
        assert_eq!(shared.mobs.ride(&shared, rider, pig_id, &crate::menu::Stack::EMPTY), None);
        assert_eq!(shared.mobs.ride(&shared, rider, pig_id, &touch::some_of("saddle", 1)), Some(true));
        assert_eq!(shared.mobs.ride(&shared, rider, pig_id, &crate::menu::Stack::EMPTY), Some(false));
        assert!(shared.mobs.ridden_by(rider.0).is_some());
        assert!(shared.mobs.steer(&shared, rider.0, (3.0, -60.0, 2.0), 90.0).is_some());
        assert_eq!(shared.mobs.ridden_by(rider.0), Some((3.0, -60.0, 2.0)));
        assert_eq!(shared.mobs.dismount(&shared, rider.0), Some((3.0, -59.8, 2.0)));
        // A wild horse takes no saddle, but riding it again and again tames it.
        assert_eq!(shared.mobs.ride(&shared, rider, horse_id, &touch::some_of("saddle", 1)), Some(false));
        let mut tries = 1;
        while !shared.mobs.state().list.iter().any(|m| m.id == horse_id && m.tamed) {
            shared.mobs.dismount(&shared, rider.0);
            shared.mobs.ride(&shared, rider, horse_id, &crate::menu::Stack::EMPTY);
            tries += 1;
            assert!(tries < 40);
        }
        shared.mobs.dismount(&shared, rider.0);
        assert_eq!(shared.mobs.ride(&shared, rider, horse_id, &touch::some_of("saddle", 1)), Some(true));
    }

    #[test]
    fn a_strider_walks_on_lava_and_a_phantom_swoops_down_on_its_player() {
        let shared = flat();
        let lava = shared.world.blocks().state_of("lava").unwrap();
        for x in -4..=4 {
            for z in -4..=4 {
                shared.edit_block((x, -61, z), lava).unwrap();
            }
        }
        let mut rng = Rng(3);
        let mut m = make(&shared, Kind::Strider, (0.5, -60.0, 0.5), None, &mut rng);
        m.target = Some((3.5, 0.5));
        for _ in 0..60 {
            step(&shared, &mut m, &mut rng);
        }
        assert!((m.pos.1 - (-61.0 + 57.0 / 64.0)).abs() < 0.01, "on the lava at its top, not in it: {:?}", m.pos);
        assert!(m.pos.0 > 1.5, "it walked: {:?}", m.pos);
        let mut p = make(&shared, Kind::Phantom, (0.5, -30.0, 0.5), None, &mut rng);
        p.high = -60.0;
        p.hunting = true;
        p.target = Some((0.5, 0.5));
        p.prey = Some(Uuid::from_u128(9));
        // Half a second circling over its player, then it swoops.
        let mut lowest = p.pos.1;
        for t in 0..200 {
            fly_phantom(&shared, &mut p, &mut rng);
            lowest = lowest.min(p.pos.1);
            if t == 5 {
                assert!(!p.view.swooping);
            }
        }
        assert!(lowest < -58.0, "it came down: {:?} {lowest}", p.pos);
    }

    #[test]
    #[ignore]
    fn a_dungeon_spawner_in_a_real_world_makes_monsters() {
        let config = crate::config::Config { world_dir: std::path::PathBuf::new(), seed: 42, online_mode: false, ..Default::default() };
        let shared = Shared::new(config, Default::default()).unwrap();
        let found = (-8..8).flat_map(|cx| (-8..8).map(move |cz| (cx, cz))).flat_map(|(cx, cz)| shared.world.structure_creatures(cx, cz)).find(|(_, n)| n.ends_with("_spawner"));
        let ((x, y, z), name) = found.expect("a dungeon near the middle");
        eprintln!("spawner {name} at {x} {y} {z}: {:?}", shared.world.block_at(x, y, z).map(|s| shared.world.blocks().name_of(s)));
        let players = [(f64::from(x) + 0.5, f64::from(y), f64::from(z) + 0.5)];
        for (cx, cz) in [(x >> 4, z >> 4)] {
            for dx in -3..=3 {
                for dz in -3..=3 {
                    let _ = shared.world.block_at((cx + dx) * 16, 0, (cz + dz) * 16);
                }
            }
        }
        let mut state = shared.mobs.state();
        for _ in 0..30 {
            people_structures(&shared, &players, &mut state);
        }
        eprintln!("spawners known: {:?}", state.spawners);
        let night = Light::dimmed(&shared, 11);
        let State { list, rng, spawners, .. } = &mut *state;
        for _ in 0..900 {
            spawner::run_blocks(&shared, &players, &night, list, rng, spawners);
        }
        eprintln!("made: {:?}", list.iter().map(|m| (m.kind, m.pos)).collect::<Vec<_>>());
        assert!(!list.is_empty());
    }

    #[test]
    #[ignore]
    fn animals_and_sea_creatures_come_near_the_spawn() {
        let config = crate::config::Config { world_dir: std::path::PathBuf::new(), seed: 42, online_mode: false, ..Default::default() };
        let shared = Shared::new(config, Default::default()).unwrap();
        let players = [(104.5, 72.0, 0.5)];
        for cx in 0..=13 {
            for cz in -7..=7 {
                let _ = shared.world.block_at(cx * 16, 0, cz * 16);
            }
        }
        let mut biomes: std::collections::BTreeMap<String, u32> = Default::default();
        for x in (40..170).step_by(8) {
            for z in (-60..60).step_by(8) {
                *biomes.entry(shared.world.biome_at(x, 63, z)).or_default() += 1;
            }
        }
        eprintln!("biomes: {biomes:?}");
        let mut list = Vec::new();
        let mut rng = Rng(9);
        for round in 0..60 {
            natural_spawns(&shared, &players, false, round * ANIMALS_EVERY, &mut list, &mut rng);
        }
        eprintln!("animals: {:?}", list.iter().map(|m| m.kind).collect::<Vec<_>>());
        let animals = list.len();
        // The nearest ocean.
        let sea = (-40..40).flat_map(|i| (-40..40).map(move |j| (i * 16, j * 16))).filter(|&(x, z)| shared.world.biome_at(x, 50, z).contains("ocean")).min_by_key(|&(x, z)| x * x + z * z).expect("an ocean");
        eprintln!("sea at {sea:?}: {}", shared.world.biome_at(sea.0, 50, sea.1));
        for cx in (sea.0 >> 4) - 4..=(sea.0 >> 4) + 4 {
            for cz in (sea.1 >> 4) - 4..=(sea.1 >> 4) + 4 {
                let _ = shared.world.block_at(cx * 16, 0, cz * 16);
            }
        }
        let swimmer = [(f64::from(sea.0), 63.0, f64::from(sea.1))];
        for tick in 1..60 {
            natural_spawns(&shared, &swimmer, false, tick, &mut list, &mut rng);
        }
        eprintln!("water: {:?}", list[animals..].iter().map(|m| m.kind).collect::<Vec<_>>());
        assert!(animals > 0 && list.len() > animals);
    }

    #[test]
    #[ignore]
    fn monsters_come_in_the_dark_underground_by_day() {
        let config = crate::config::Config { world_dir: std::path::PathBuf::new(), seed: 42, online_mode: false, ..Default::default() };
        let shared = Shared::new(config, Default::default()).unwrap();
        let players = [(-117.5, -25.0, 47.5)];
        let mut list = Vec::new();
        let mut rng = Rng(5);
        // The chunks round the player, as a joined player would have them.
        for cx in -16..=0 {
            for cz in -6..=10 {
                let _ = shared.world.block_at(cx * 16, 0, cz * 16);
            }
        }
        let started = std::time::Instant::now();
        // Ten seconds of tries, as the game loop makes them.
        for tick in 1..200 {
            natural_spawns(&shared, &players, true, tick, &mut list, &mut rng);
        }
        eprintln!("{} creatures in {:?}: {:?}", list.len(), started.elapsed(), list.iter().map(|m| (m.kind, m.pos)).collect::<Vec<_>>());
        assert!(list.len() >= 2);
        // What a tick costs once the chunks' light is worked out: with every kind at its
        // limit or not, and with the monsters cleared away so that they are tried for again.
        let count = |list: &Vec<Mob>| SPAWNING.iter().map(|s| (s.1, list.iter().filter(|m| m.kind.category() == s.0).count())).collect::<Vec<_>>();
        let started = std::time::Instant::now();
        for tick in 200..600 {
            natural_spawns(&shared, &players, true, tick, &mut list, &mut rng);
        }
        eprintln!("settled: {:?} a tick, {:?}", started.elapsed() / 400, count(&list));
        let started = std::time::Instant::now();
        let mut made = 0;
        for tick in 600..1000 {
            list.retain(|m| m.kind.category() != Category::Monster);
            let before = list.len();
            natural_spawns(&shared, &players, true, tick, &mut list, &mut rng);
            made += list.len() - before;
        }
        eprintln!("trying for monsters every tick: {:?} a tick, {made} made in 400 ticks", started.elapsed() / 400);
    }

    #[test]
    #[ignore]
    fn lookup_costs() {
        let config = crate::config::Config { world_dir: std::path::PathBuf::new(), seed: 42, online_mode: false, ..Default::default() };
        let shared = Shared::new(config, Default::default()).unwrap();
        for cx in -16..=0 {
            for cz in -6..=10 {
                let _ = shared.world.block_at(cx * 16, 0, cz * 16);
            }
        }
        let mut rng = Rng(1);
        let mut spots = Vec::new();
        for _ in 0..20_000 {
            spots.push((-256 + (rng.next() % 272) as i32, -64 + (rng.next() % 140) as i32, -96 + (rng.next() % 272) as i32));
        }
        let time = |name: &str, f: &dyn Fn(i32, i32, i32)| {
            let t = std::time::Instant::now();
            for &(x, y, z) in &spots {
                f(x, y, z);
            }
            eprintln!("{name}: {:?} each", t.elapsed() / spots.len() as u32);
        };
        time("top_block", &|x, _, z| { std::hint::black_box(shared.world.top_block(x, z)); });
        time("cell_flags", &|x, y, z| { std::hint::black_box(cell_flags(&shared, x, y, z)); });
        time("block_here", &|x, y, z| { std::hint::black_box(block_here(&shared, x, y, z)); });
        let light = Light::now(&shared);
        time("light, first", &|x, y, z| { std::hint::black_box(shared.world.light_resident(x, y, z)); });
        time("light, kept", &|x, y, z| { std::hint::black_box(light.at(&shared, x, y, z)); });
        eprintln!("kept: {:?} (chunks, bytes)", shared.world.looked_size());
        time("biome_at, first", &|x, y, z| { std::hint::black_box(shared.world.biome_at(x, y, z)); });
        time("biome_at, kept", &|x, y, z| { std::hint::black_box(shared.world.biome_at(x, y, z)); });
        time("is_resident", &|x, _, z| { std::hint::black_box(shared.world.is_resident(x >> 4, z >> 4)); });
        time("standable", &|x, y, z| { std::hint::black_box(standable(&shared, x, y, z)); });
    }

    /// A player on open flat ground with every chunk round them in memory.
    fn open_ground(time: i64) -> (Shared, [(f64, f64, f64); 1]) {
        let shared = flat();
        shared.set_day_time(time);
        for cx in -8..=8 {
            for cz in -8..=8 {
                let _ = shared.world.block_at(cx * 16, 0, cz * 16);
            }
        }
        // Well away from where new players appear, which nothing spawns near.
        (shared, [(0.5, -60.0, 0.5)])
    }

    #[test]
    fn at_night_monsters_fill_the_land_round_a_player_up_to_the_limit() {
        let (shared, players) = open_ground(18_000);
        let (mut list, mut rng) = (Vec::new(), Rng(3));
        let limit = shared.config.monsters_per_player as usize;
        let mut full_after = None;
        for tick in 1..=1200 {
            natural_spawns(&shared, &players, true, tick, &mut list, &mut rng);
            let monsters = list.iter().filter(|m| m.kind.category() == Category::Monster).count();
            if monsters >= limit && full_after.is_none() {
                full_after = Some(tick);
            }
        }
        // As in the game, open dark ground is at its limit within a minute.
        let full_after = full_after.expect("the limit is reached");
        assert!(full_after <= 1200, "full after {full_after} ticks");
        let monsters: Vec<&Mob> = list.iter().filter(|m| m.kind.category() == Category::Monster).collect();
        // One round can go a little over (every chunk tries before the count is taken again), never far.
        assert!(monsters.len() < limit + 40, "{} monsters", monsters.len());
        for m in &monsters {
            let from_player = ((m.pos.0 - 0.5).powi(2) + (m.pos.1 + 60.0).powi(2) + (m.pos.2 - 0.5).powi(2)).sqrt();
            assert!(from_player > SPAWN_NEAREST && from_player <= DESPAWN_DISTANCE, "{:?} at {from_player} blocks", m.kind);
        }
        // What plains bring, and more than one kind of it.
        let kinds: std::collections::HashSet<_> = monsters.iter().map(|m| format!("{:?}", m.kind)).collect();
        assert!(kinds.len() >= 3, "{kinds:?}");
        // With the limit reached, nothing more comes.
        let before = list.len();
        for tick in 1201..=1300 {
            natural_spawns(&shared, &players, true, tick, &mut list, &mut rng);
        }
        assert_eq!(list.len(), before);
    }

    #[test]
    fn by_day_no_monsters_come_out_in_the_open_and_animals_only_now_and_then() {
        let (shared, players) = open_ground(6_000);
        let (mut list, mut rng) = (Vec::new(), Rng(4));
        // Every tick but the ones animals are tried on.
        for tick in (1..=800).filter(|t| t % ANIMALS_EVERY != 0) {
            natural_spawns(&shared, &players, true, tick, &mut list, &mut rng);
        }
        // A flat world's ground is deep enough for slimes, which come in their own chunks
        // whatever the light (as they do in the game's flat worlds). Nothing else does.
        assert!(list.iter().all(|m| m.kind == Kind::Slime || (m.kind.category() != Category::Monster && m.kind.category() != Category::Creature)), "{:?}", list.iter().map(|m| m.kind).collect::<Vec<_>>());
        assert!(list.iter().filter(|m| m.kind == Kind::Slime).all(|m| slime_chunk(shared.world.seed() as i64, cell(m.pos.0) >> 4, cell(m.pos.2) >> 4)));
        // On their tick animals come, onto grass, up to their own limit.
        for round in 1..=40 {
            natural_spawns(&shared, &players, true, round * ANIMALS_EVERY, &mut list, &mut rng);
        }
        let animals = list.iter().filter(|m| m.kind.category() == Category::Creature).count();
        let limit = shared.config.animals_per_player as usize;
        // (The last pack to come may take it some way past: a pack of wolves is up to eight.)
        assert!(animals >= limit.min(4) && animals < limit + 16, "{animals} animals");
        // With monsters switched off none come, whatever the hour.
        shared.set_day_time(18_000);
        let mut quiet = Vec::new();
        for tick in 1..=200 {
            natural_spawns(&shared, &players, false, tick, &mut quiet, &mut rng);
        }
        assert!(quiet.iter().all(|m: &Mob| m.kind.category() != Category::Monster));
    }

    pub(crate) fn flat_with_a_player() -> std::sync::Arc<Shared> {
        let config = crate::config::Config { world_dir: std::path::PathBuf::new(), world_type: "flat".to_owned(), online_mode: false, spawn_monsters: false, spawn_animals: false, default_gamemode: "creative".to_owned(), ..Default::default() };
        let shared = std::sync::Arc::new(Shared::new(config, Default::default()).unwrap());
        shared.set_day_time(6000);
        let slot = shared.players.reserve(Uuid::from_u128(1), "Near", 99).unwrap();
        let _ = slot.announce();
        slot.apply_move(&titan_protocol::packets::play::PlayerMove { position: Some((12.0, -60.0, 12.0)), rotation: None, on_ground: true });
        std::mem::forget(slot);
        shared
    }

    #[test]
    fn a_villager_stays_with_the_customer_it_has() {
        let shared = flat_with_a_player();
        let (amy, ben) = (Uuid::from_u128(1), Uuid::from_u128(2));
        shared.mobs.summon(&shared, "villager", (5.5, -60.0, 12.0));
        let id = shared.mobs.state().list[0].id;
        assert!(!shared.mobs.serve(id, amy, (12.0, -60.0, 12.0), 5.0), "out of reach");
        for t in 1..=300 {
            assert!(shared.mobs.serve(id, amy, (12.0, -60.0, 12.0), 7.0));
            shared.mobs.tick(&shared, t);
        }
        assert!(shared.mobs.engaged(id, ben) && !shared.mobs.engaged(id, amy) && !shared.mobs.serve(id, ben, (6.0, -60.0, 12.0), 7.0));
        let gap = shared.mobs.with(id, |m| (m.pos.0 - 12.0).hypot(m.pos.2 - 12.0)).unwrap();
        assert!((1.0..2.2).contains(&gap), "it came up to them: {gap}");
        for t in 301..=320 {
            shared.mobs.tick(&shared, t);
        }
        assert!(!shared.mobs.engaged(id, ben), "free again once the window is shut");
    }

    #[test]
    fn a_villager_with_no_ai_still_lets_its_customer_go() {
        let shared = flat_with_a_player();
        let (amy, ben) = (Uuid::from_u128(1), Uuid::from_u128(2));
        shared.mobs.summon(&shared, "villager", (5.5, -60.0, 12.0));
        let id = shared.mobs.state().list[0].id;
        shared.mobs.with(id, |m| m.marks.set |= NO_AI).unwrap();
        assert!(shared.mobs.serve(id, amy, (12.0, -60.0, 12.0), 7.0));
        assert!(shared.mobs.engaged(id, ben));
        for t in 1..=20 {
            shared.mobs.tick(&shared, t);
        }
        assert!(!shared.mobs.engaged(id, ben), "free for the next customer");
        assert!(shared.mobs.serve(id, ben, (12.0, -60.0, 12.0), 7.0));
    }

    #[test]
    fn trading_earns_four_gossip_points_per_trade() {
        let shared = flat_with_a_player();
        let amy = Uuid::from_u128(1);
        shared.mobs.summon(&shared, "villager", (5.5, -60.0, 12.0));
        let id = shared.mobs.state().list[0].id;
        let farmer = crate::trades::PROFESSIONS.iter().position(|p| *p == "farmer").unwrap() as u8;
        shared.mobs.with(id, |m| {
            m.trader = Some(Box::new(crate::trades::Trader::new(farmer, &mut |n| n - 1, &mut crate::trades::Plains)));
        }).unwrap();
        assert_eq!(shared.mobs.reputation(id, amy), 0);
        shared.mobs.record_trades(&shared, amy, id, &[0]).unwrap();
        assert_eq!(shared.mobs.reputation(id, amy), 4);
        shared.mobs.record_trades(&shared, amy, id, &[0, 1]).unwrap();
        assert_eq!(shared.mobs.reputation(id, amy), 12);
    }

    /// How long the creatures' ticks take: `cargo test --release bench_creature_ticks -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn bench_creature_ticks() {
        let shared = flat_with_a_player();
        shared.players.set_game_mode("Near", 1);
        let kinds = ["spider", "skeleton", "creeper", "zombie", "cow", "chicken", "sheep", "pig"];
        for i in 0..160 {
            let (a, r) = (f64::from(i) * 2.4, 16.0 + f64::from(i % 40));
            shared.mobs.summon(&shared, kinds[i as usize % kinds.len()], (12.0 + a.cos() * r, -60.0, 12.0 + a.sin() * r));
        }
        for t in 1..=100 {
            shared.mobs.tick(&shared, t);
        }
        let started = std::time::Instant::now();
        for t in 101..=600 {
            shared.mobs.tick(&shared, t);
        }
        let alive = shared.mobs.state().list.iter().filter(|m| m.dead == 0).count();
        eprintln!("{alive} creatures: {:.3} ms a tick", started.elapsed().as_secs_f64() * 1000.0 / 500.0);
    }

    /// The same in the game's own jungle, where trees, water and slopes make finding a way
    /// harder: `cargo test --release bench_creature_ticks_in_a_jungle -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn bench_creature_ticks_in_a_jungle() {
        let config = crate::config::Config { world_dir: std::path::PathBuf::new(), world_type: "vanilla".to_owned(), seed: 12345, online_mode: false, spawn_monsters: false, spawn_animals: false, default_gamemode: "creative".to_owned(), ..Default::default() };
        let shared = std::sync::Arc::new(Shared::new(config, Default::default()).unwrap());
        shared.set_day_time(18000);
        let (px, pz) = (-1512, 40);
        for cx in (px >> 4) - 6..=(px >> 4) + 6 {
            for cz in (pz >> 4) - 6..=(pz >> 4) + 6 {
                shared.world.block_at(cx * 16, 64, cz * 16);
            }
        }
        let ground = |x: i32, z: i32| f64::from(shared.world.top_block(x, z).map_or(64, |t| t.0) + 1);
        let slot = shared.players.reserve(Uuid::from_u128(1), "Near", 99).unwrap();
        let _ = slot.announce();
        slot.apply_move(&titan_protocol::packets::play::PlayerMove { position: Some((f64::from(px), ground(px, pz), f64::from(pz))), rotation: None, on_ground: true });
        std::mem::forget(slot);
        shared.players.set_game_mode("Near", 1);
        let kinds = ["spider", "skeleton", "creeper", "zombie", "cow", "chicken", "sheep", "pig", "parrot", "ocelot"];
        for i in 0..160 {
            let (a, r) = (f64::from(i) * 2.4, 16.0 + f64::from(i % 40));
            let (x, z) = (f64::from(px) + a.cos() * r, f64::from(pz) + a.sin() * r);
            shared.mobs.summon(&shared, kinds[i as usize % kinds.len()], (x, ground(x.floor() as i32, z.floor() as i32), z));
        }
        for t in 1..=100 {
            shared.mobs.tick(&shared, t);
        }
        let started = std::time::Instant::now();
        let mut worst = std::time::Duration::ZERO;
        for t in 101..=600 {
            let one = std::time::Instant::now();
            shared.mobs.tick(&shared, t);
            worst = worst.max(one.elapsed());
        }
        let alive = shared.mobs.state().list.iter().filter(|m| m.dead == 0).count();
        eprintln!("{alive} creatures in a jungle: {:.3} ms a tick, worst {worst:?}", started.elapsed().as_secs_f64() * 1000.0 / 500.0);
    }

    #[test]
    fn creatures_go_at_the_games_speeds_and_have_its_sizes() {
        let shared = flat_with_a_player();
        let mut rng = Rng(4);
        let mut of = |kind: Kind| make(&shared, kind, (0.5, -60.0, 0.5), Some((0, 0)), &mut rng);
        let near = |a: f64, b: f64| (a - b).abs() < 0.004;
        let (mut zombie, spider, mut cow, mut enderman) = (of(Kind::Zombie), of(Kind::Spider), of(Kind::Cow), of(Kind::Enderman));
        // Walking on ordinary ground a creature settles at its speed squared over what
        // the ground leaves of its pace each tick (1 - 0.6 x 0.91), as in the game.
        let settled = |m: &mut Mob, gait: Gait| {
            let speed = gait_speed(m, gait);
            let world = physics::World { shared: &shared, on_lava: false };
            let a = m.kind.attr();
            let build = physics::Build { width: a.width, height: a.height, step: a.step, jump: a.jump, gravity: a.gravity, on_lava: false, low: false, feel: Default::default() };
            let mut body = physics::Body { pos: (0.5, -60.0, 0.5), on_ground: true, ..Default::default() };
            let mut last = body.pos.0;
            let mut pace = 0.0;
            for _ in 0..60 {
                physics::tick(&world, &mut body, &build, physics::Intent { speed, yaw: -90.0, jump: false, climbs: false, drifts: false, strafe: None, ball: None });
                pace = body.pos.0 - last;
                last = body.pos.0;
            }
            assert!(near(pace, speed * speed / (1.0 - 0.546)), "{:?} {pace} {}", m.kind, speed * speed / (1.0 - 0.546));
            pace
        };
        zombie.baby = 0;
        assert!(near(settled(&mut zombie, Gait::Chase), 0.1165));
        zombie.baby = ALWAYS_A_BABY;
        assert!(settled(&mut zombie, Gait::Chase) > 0.25, "a baby zombie is half as fast again");
        let mut spider = spider;
        settled(&mut spider, Gait::Chase);
        cow.baby = 0;
        assert!(settled(&mut cow, Gait::Stroll) < settled(&mut cow, Gait::Panic));
        enderman.baby = 0;
        settled(&mut enderman, Gait::Chase);
        // Every kind has the game's figures, and a wide creature reaches further.
        for kind in ALL_KINDS {
            let a = kind.attr();
            assert!(a.width > 0.0 && a.height > 0.0 && kind.health() > 0.0, "{}", kind.name());
        }
        assert_eq!((Kind::Pillager.health(), Kind::Witch.health(), Kind::Enderman.attr().follow, Kind::Zombie.attr().follow), (24.0, 26.0, 64.0, 35.0));
        assert!(reach_of(&spider) > reach_of(&zombie) + 0.3);
    }

    #[test]
    fn monsters_need_to_see_their_prey_and_burn_and_fall_as_in_the_game() {
        let shared = flat_with_a_player();
        shared.players.set_game_mode("Near", 0);
        shared.set_day_time(18_000);
        let wall = shared.world.blocks().parse_state("stone").unwrap();
        // A wall between the player (at 12, 12) and one zombie; another stands in the open.
        for x in 14..=22 {
            for y in -60..=-57 {
                shared.edit_block((x, y, 10), wall).unwrap();
            }
        }
        let mut rng = Rng(8);
        let hidden = make(&shared, Kind::Zombie, (18.5, -60.0, 8.5), Some((1, 0)), &mut rng);
        let open = make(&shared, Kind::Zombie, (12.5, -60.0, 40.5), Some((0, 2)), &mut rng);
        // A creature set down high in the air: it lands hurt by the blocks past three.
        let dropped = make(&shared, Kind::Cow, (4.5, -50.0, 4.5), Some((0, 0)), &mut rng);
        let (hidden, open) = {
            let ids = (hidden.id, open.id);
            shared.mobs.state().list.extend([Mob { baby: 0, gear: Vec::new(), ..hidden }, Mob { baby: 0, gear: Vec::new(), ..open }, Mob { baby: 0, ..dropped }]);
            ids
        };
        for t in 1..=60 {
            shared.mobs.tick(&shared, t);
        }
        {
            let state = shared.mobs.state();
            let of = |id: i32| state.list.iter().find(|m| m.id == id).unwrap();
            assert!(of(open).prey.is_some() && of(open).hunting, "28 blocks off in the open, it has seen the player");
            assert!(of(hidden).prey.is_none(), "behind its wall it has not");
            let cow = state.list.iter().find(|m| m.kind == Kind::Cow).unwrap();
            assert!(cow.on_ground && cow.health <= 10.0 - 6.0 && cow.health > 0.0, "{}", cow.health);
        }
        // Day comes: out in the open the zombies catch fire, and burn down.
        shared.set_day_time(6000);
        for t in 61..=100 {
            shared.mobs.tick(&shared, t);
        }
        assert!(shared.mobs.state().list.iter().filter(|m| m.kind == Kind::Zombie).all(|m| m.burning > 0 && m.health > 0.0));
        for t in 101..=700 {
            shared.mobs.tick(&shared, t);
        }
        assert!(!shared.mobs.state().list.iter().any(|m| m.kind == Kind::Zombie && m.dead == 0), "burnt away");
    }

    #[test]
    fn animals_follow_food_and_their_parents_hunt_flee_and_give_eggs_and_milk() {
        let shared = flat_with_a_player();
        shared.players.set_game_mode("Near", 0);
        let wheat = crate::drops::stack_of(crate::drops::item_named("wheat").unwrap(), 1);
        shared.players.give(Uuid::from_u128(1), &wheat);
        let held = shared.players.holding();
        assert!(held[0].2.iter().flatten().any(|i| *i == "wheat"), "{:?}", held[0].2);
        let mut rng = Rng(21);
        let mut add = |kind: Kind, at: (f64, f64), baby: u32| {
            let m = make(&shared, kind, (at.0, -60.0, at.1), Some((0, 0)), &mut rng);
            let id = m.id;
            shared.mobs.state().list.push(Mob { baby, timer: if kind == Kind::Chicken { 40 } else { 0 }, ..m });
            id
        };
        // A cow eight blocks from the player and their wheat; a pig that does not care for wheat.
        let cow = add(Kind::Cow, (20.5, 12.5), 0);
        let pig = add(Kind::Pig, (12.5, 20.5), 0);
        // A lamb seven blocks from the only grown sheep (within the eight the game's young
        // look for a parent in); a wolf with that sheep in sight.
        let sheep = add(Kind::Sheep, (40.5, 40.5), 0);
        let lamb = add(Kind::Sheep, (40.5, 47.5), GROW_TICKS);
        let wolf = add(Kind::Wolf, (52.5, 40.5), 0);
        // A creeper with a cat beside it, and a hen about to lay.
        let creeper = add(Kind::Creeper, (-20.5, -20.5), 0);
        let _cat = add(Kind::Cat, (-22.5, -20.5), 0);
        let _hen = add(Kind::Chicken, (30.5, -10.5), 0);
        let at = |id: i32| shared.mobs.state().list.iter().find(|m| m.id == id).map(|m| m.pos);
        let far = |a: (f64, f64, f64), b: (f64, f64)| (a.0 - b.0).hypot(a.2 - b.1);
        for t in 1..=120 {
            shared.mobs.tick(&shared, t);
        }
        assert!(far(at(cow).unwrap(), (12.0, 12.0)) < 3.5, "the cow came to the wheat: {:?}", at(cow));
        assert!(far(at(creeper).unwrap(), (-22.5, -20.5)) > 5.0, "the creeper ran from the cat: {:?}", at(creeper));
        assert!(shared.drops.positions().iter().any(|p| (p.0 - 30.5).abs() < 6.0 && (p.2 + 10.5).abs() < 6.0), "an egg was laid");
        // The wolf has been at the sheep (dead or hurt), and the lamb came toward where it was.
        let sheep_now = shared.mobs.state().list.iter().find(|m| m.id == sheep).map(|m| (m.health, m.dead));
        assert!(sheep_now.is_none_or(|(health, dead)| health < 8.0 || dead > 0), "{sheep_now:?}");
        // The lamb kept by its mother (who may have run from the wolf): nearer than the seven blocks it began.
        let (lamb_at, sheep_at) = (at(lamb), at(sheep));
        assert!(sheep_at.is_none() || sheep_now.is_some_and(|(_, dead)| dead > 0) || lamb_at.zip(sheep_at).is_some_and(|(l, s)| far(l, (s.0, s.2)) < 7.0), "{lamb_at:?} {sheep_at:?}");
        let _ = wolf;
        // Milk from the cow, stew from a mooshroom; a shorn mooshroom is a cow.
        assert_eq!(shared.mobs.milk(&shared, cow, "bucket"), Some("milk_bucket"));
        assert_eq!(shared.mobs.milk(&shared, pig, "bucket"), None);
        let mooshroom = add(Kind::Mooshroom, (0.5, 0.5), 0);
        assert!(shared.mobs.shear(&shared, mooshroom));
        assert!(at(mooshroom).is_none() && shared.mobs.state().list.iter().any(|m| m.kind == Kind::Cow && (m.pos.0 - 0.5).abs() < 0.1));
    }

    #[test]
    fn endermen_mind_a_stare_and_zombies_turn_villagers() {
        let config = crate::config::Config { world_dir: std::path::PathBuf::new(), world_type: "flat".to_owned(), online_mode: false, spawn_monsters: false, spawn_animals: false, ..Default::default() };
        let shared = Shared::new(config, Default::default()).unwrap();
        let slot = shared.players.reserve(Uuid::from_u128(1), "Near", 99).unwrap();
        let _ = slot.announce();
        slot.apply_move(&titan_protocol::packets::play::PlayerMove { position: Some((12.0, -60.0, 12.0)), rotation: None, on_ground: true });
        shared.players.set_game_mode("Near", 0);
        shared.set_day_time(18_000);
        shared.rules.set_difficulty("hard").unwrap();
        let mut rng = Rng(31);
        let mut add = |kind: Kind, at: (f64, f64)| {
            let m = make(&shared, kind, (at.0, -60.0, at.1), Some((0, 0)), &mut rng);
            let id = m.id;
            shared.mobs.state().list.push(Mob { baby: 0, gear: Vec::new(), ..m });
            id
        };
        // An enderman twenty blocks south of the player, who looks the other way.
        let enderman = add(Kind::Enderman, (12.5, 32.5));
        // A zombie with a villager beside it, far from the player and out of the zombie's sight of them.
        let zombie = add(Kind::Zombie, (44.5, -20.5));
        // They are down a pit two deep, or the villager would simply outrun the zombie (as villagers do).
        for (x, y) in [(46, -61), (46, -62), (47, -61), (47, -62)] {
            shared.edit_block((x, y, -21), 0).unwrap();
        }
        let villager = add(Kind::Villager, (46.5, -20.5));
        if let Some(v) = shared.mobs.state().list.iter_mut().find(|m| m.id == villager) {
            v.pos.1 = -62.0;
            v.name = Some("Bob".to_owned());
        }
        shared.mobs.with(zombie, |z| z.pos = (47.5, -62.0, -20.5));
        let look = |yaw: f32, pitch: f32| slot.apply_move(&titan_protocol::packets::play::PlayerMove { position: None, rotation: Some((yaw, pitch)), on_ground: true });
        look(180.0, 0.0);
        for t in 1..=40 {
            shared.mobs.tick(&shared, t);
        }
        let angry = |id: i32| shared.mobs.state().list.iter().find(|m| m.id == id).map(|m| m.angry > 0);
        assert_eq!(angry(enderman), Some(false), "not looked at, it minds its own business");
        // They turn and look it in the eye (its eyes are 2.55 up, theirs 1.62): it comes for them.
        let at = shared.mobs.state().list.iter().find(|m| m.id == enderman).map(|m| m.pos).unwrap();
        let (dx, dz) = (at.0 - 12.0, at.2 - 12.0);
        let far = dx.hypot(dz);
        look((-dx).atan2(dz).to_degrees() as f32, -(0.93f64).atan2(far).to_degrees() as f32);
        for t in 41..=60 {
            shared.mobs.tick(&shared, t);
        }
        assert_eq!(angry(enderman), Some(true), "stared at from {far} blocks");
        // The villager did not last: on hard it is a zombie villager now.
        for t in 61..=400 {
            shared.mobs.tick(&shared, t);
        }
        let state = shared.mobs.state();
        assert!(!state.list.iter().any(|m| m.id == villager && m.dead == 0), "the zombie got the villager");
        assert!(state.list.iter().any(|m| m.kind == Kind::ZombieVillager), "and it rose as one of them");
        assert!(state.list.iter().any(|m| m.kind == Kind::ZombieVillager && m.name.as_deref() == Some("Bob")), "and it kept its name");
    }

    #[test]
    fn villagers_sleep_hide_at_a_bell_breed_and_call_up_a_golem() {
        let shared = flat_with_a_player();
        let blocks = shared.world.blocks();
        let put = |p: (i32, i32, i32), name: &str| shared.edit_block(p, blocks.parse_state(name).unwrap()).unwrap();
        // Two beds and a bell, far from the player.
        put((40, -60, 40), "red_bed[facing=south,part=head]");
        put((40, -60, 39), "red_bed[facing=south,part=foot]");
        put((44, -60, 40), "red_bed[facing=south,part=head]");
        put((44, -60, 39), "red_bed[facing=south,part=foot]");
        put((48, -60, 48), "bell[attachment=floor,facing=north]");
        let mut rng = Rng(77);
        let mut ids = Vec::new();
        for x in [41.5, 42.5, 43.5] {
            let m = make(&shared, Kind::Villager, (x, -60.0, 44.5), Some((2, 2)), &mut rng);
            ids.push(m.id);
            let mut m = Mob { baby: 0, ..m };
            // They slept last night; the game's villagers call no golem otherwise.
            m.view.slept = Some(shared.world_ticks());
            shared.mobs.state().list.push(m);
        }
        let villager = |id: i32| shared.mobs.state().list.iter().find(|m| m.id == id).map(|m| (m.pos, m.asleep, m.bed, m.hide, m.food));
        // Three villagers together with no golem near, and one of them frightened: a golem is called up.
        // (Frightened just before the five-second check, while the three are still together.)
        for t in 1..=600 {
            if t % 100 == 99 {
                if let Some(m) = shared.mobs.state().list.iter_mut().find(|m| m.id == ids[0]) {
                    m.panic = m.panic.max(30);
                }
            }
            shared.advance_world();
            shared.mobs.tick(&shared, t);
            if shared.mobs.state().list.iter().any(|m| m.kind == Kind::IronGolem) {
                break;
            }
        }
        assert!(shared.mobs.state().list.iter().any(|m| m.kind == Kind::IronGolem), "a golem came");
        // At night two of them take the two beds and lie down in them.
        shared.set_day_time(13_000);
        for t in 601..=1800 {
            shared.advance_world();
            shared.mobs.tick(&shared, t);
        }
        let asleep: Vec<_> = ids.iter().filter_map(|&id| villager(id)).filter(|v| v.1).collect();
        assert_eq!(asleep.len(), 2, "{:?}", ids.iter().map(|&id| villager(id)).collect::<Vec<_>>());
        assert!(asleep.iter().all(|v| blocks.property(shared.world.block_at(v.2.unwrap().0, v.2.unwrap().1, v.2.unwrap().2).unwrap(), "occupied") == Some("true")));
        // Morning: up they get and the beds are free.
        shared.set_day_time(1_000);
        shared.mobs.tick(&shared, 1801);
        assert!(ids.iter().filter_map(|&id| villager(id)).all(|v| !v.1));
        assert_eq!(blocks.property(shared.world.block_at(40, -60, 40).unwrap(), "occupied"), Some("false"));
        // A bell rung sends them into hiding.
        shared.mobs.ring_bell(&shared, (48, -60, 48), 2);
        let heard: Vec<_> = ids.iter().filter_map(|&id| villager(id)).filter(|v| (v.0 .0 - 48.5).hypot(v.0 .2 - 48.5) < 31.0).collect();
        assert!(!heard.is_empty() && heard.iter().all(|v| v.3 > 0), "those within earshot hide");
        // Two with bread to spare, and a free bed: a baby.
        for &id in &ids[..2] {
            if let Some(m) = shared.mobs.state().list.iter_mut().find(|m| m.id == id) {
                m.food = 12;
                m.pos = (43.5, -60.0, 42.5);
            }
        }
        // (And one more for the villager that had none.)
        put((54, -60, 44), "blue_bed[facing=south,part=head]");
        put((54, -60, 43), "blue_bed[facing=south,part=foot]");
        put((50, -60, 44), "blue_bed[facing=south,part=head]");
        put((50, -60, 43), "blue_bed[facing=south,part=foot]");
        let before = shared.mobs.state().list.iter().filter(|m| m.kind == Kind::Villager).count();
        for t in 1802..=1860 {
            shared.advance_world();
            shared.mobs.tick(&shared, t);
        }
        let state = shared.mobs.state();
        assert_eq!(state.list.iter().filter(|m| m.kind == Kind::Villager).count(), before + 1, "a baby was born");
        assert!(state.list.iter().any(|m| m.kind == Kind::Villager && m.baby > 0));
    }

    #[test]
    fn bodies_push_apart_and_too_many_in_one_place_are_crushed() {
        let shared = flat();
        for x in [40.3, 40.5] {
            shared.mobs.summon(&shared, "cow", (x, -60.0, 40.5));
        }
        shared.mobs.crowd(&shared);
        let speeds: Vec<f64> = shared.mobs.state().list.iter().map(|m| m.vel.0).collect();
        // 0.2 apart: the way between them over its root, no more than 1 times that, by 0.05, from both.
        let push = 0.2 / 0.2f64.sqrt() * 0.05 * 2.0;
        assert!((speeds[0] + push).abs() < 1e-9 && (speeds[1] - push).abs() < 1e-9, "{speeds:?}");
        // Two are not a crowd, nor are 24; one more is.
        let hurt = |shared: &Shared| shared.mobs.state().list.iter().filter(|m| m.health < 10.0).count();
        for _ in 0..22 {
            shared.mobs.summon(&shared, "cow", (40.4, -60.0, 40.5));
        }
        for _ in 0..40 {
            shared.mobs.crowd(&shared);
        }
        assert_eq!(hurt(&shared), 0);
        shared.mobs.summon(&shared, "cow", (40.4, -60.0, 40.5));
        for _ in 0..40 {
            shared.mobs.crowd(&shared);
        }
        assert!(hurt(&shared) > 0);
        // With the rule at 0 nobody is.
        let shared = flat();
        shared.rules.set("max_entity_cramming", "0").unwrap();
        for _ in 0..40 {
            shared.mobs.summon(&shared, "cow", (40.4, -60.0, 40.5));
        }
        for _ in 0..40 {
            shared.mobs.crowd(&shared);
        }
        assert_eq!(hurt(&shared), 0);
    }

    #[test]
    fn anger_is_with_one_player_forgiven_in_death_or_universal() {
        let shared = flat();
        let wolf = |shared: &Shared| {
            shared.mobs.state().list.clear();
            shared.mobs.summon(shared, "wolf", (40.5, -60.0, 40.5));
            let id = shared.mobs.state().list[0].id;
            shared.mobs.hurt(shared, (41.5, -60.0, 40.5), (Some((Uuid::from_u128(1), 901)), "player_attack"), id, 1.0, f64::MAX);
            id
        };
        let (one, other) = (Uuid::from_u128(1), Uuid::from_u128(2));
        let after = |shared: &Shared, targets: &[(Uuid, (f64, f64, f64))]| {
            let mut state = shared.mobs.state();
            let State { list, rng, .. } = &mut *state;
            list[0].prey = None;
            (0..400).find_map(|t| prey_of(shared, &mut list[0], targets, (&Default::default(), &Default::default()), t, rng).map(|p| p.0))
        };
        let near = (43.5, -60.0, 40.5);
        wolf(&shared);
        assert_eq!(after(&shared, &[(other, near)]), None, "it has nothing against the other");
        assert_eq!(after(&shared, &[(other, near), (one, (45.5, -60.0, 40.5))]), Some(one));
        shared.mobs.player_died(&shared, other, near);
        assert!(shared.mobs.state().list[0].angry > 0);
        shared.mobs.player_died(&shared, one, near);
        assert_eq!(shared.mobs.state().list[0].angry, 0, "forgiven");
        shared.rules.set("forgive_dead_players", "false").unwrap();
        wolf(&shared);
        shared.mobs.player_died(&shared, one, near);
        assert!(shared.mobs.state().list[0].angry > 0, "not forgiven");
        shared.rules.set("universal_anger", "true").unwrap();
        wolf(&shared);
        assert_eq!(after(&shared, &[(other, near)]), Some(other), "anyone will do");
    }

    #[test]
    fn a_copper_golem_sorts_and_a_happy_ghast_takes_a_harness() {
        let shared = flat_with_a_player();
        let blocks = shared.world.blocks();
        let put = |p: (i32, i32, i32), name: &str| shared.edit_block(p, blocks.parse_state(name).unwrap()).unwrap();
        // A copper chest with twenty bread, a chest that already holds bread, and an empty one nearer.
        put((30, -60, 30), "copper_chest[facing=north]");
        put((36, -60, 30), "chest[facing=north]");
        put((33, -60, 33), "chest[facing=north]");
        let bread = crate::drops::item_named("bread").unwrap();
        let stone = crate::drops::item_named("stone").unwrap();
        let entities = shared.world.entities();
        entities.create_box((30, -60, 30), 27);
        entities.create_box((36, -60, 30), 27);
        entities.create_box((33, -60, 33), 27);
        let mut copper = vec![vec![0]; 27];
        copper[0] = crate::drops::stack_of(bread, 20);
        entities.set_chest((30, -60, 30), copper);
        let mut other = vec![vec![0]; 27];
        other[5] = crate::drops::stack_of(bread, 10);
        other[6] = crate::drops::stack_of(stone, 1);
        entities.set_chest((36, -60, 30), other);
        let mut rng = Rng(12);
        let golem = make(&shared, Kind::CopperGolem, (31.5, -60.0, 31.5), Some((1, 1)), &mut rng);
        shared.mobs.state().list.push(golem);
        for t in 1..=1200 {
            shared.mobs.tick(&shared, t);
        }
        let count = |pos: (i32, i32, i32)| entities.chest(pos).unwrap().iter().filter(|s| crate::container::item_of(s) == Some(bread)).map(|s| crate::drops::count_of(s)).sum::<u32>();
        assert_eq!((count((30, -60, 30)), count((36, -60, 30)), count((33, -60, 33))), (0, 30, 0), "all the bread went where bread was");
        // A harness on a grown happy ghast, and a player may get on.
        let ghast = make(&shared, Kind::HappyGhast, (0.5, -55.0, 0.5), None, &mut rng);
        let id = ghast.id;
        shared.mobs.state().list.push(Mob { baby: 0, ..ghast });
        assert_eq!(shared.mobs.ride(&shared, (Uuid::from_u128(1), 99), id, &touch::some_of("saddle", 1)), None, "not a saddle");
        assert_eq!(shared.mobs.ride(&shared, (Uuid::from_u128(1), 99), id, &touch::some_of("blue_harness", 1)), Some(true));
        assert_eq!(shared.mobs.ride(&shared, (Uuid::from_u128(1), 99), id, &crate::menu::Stack::EMPTY), Some(false));
        assert!(shared.mobs.state().list.iter().any(|m| m.id == id && m.gear.iter().any(|g| (g.0, g.1) == (BODY_SLOT, "blue_harness"))));
    }

    #[test]
    fn a_zombie_villager_is_cured_with_weakness_and_a_golden_apple_and_remembers_who_cured_it() {
        let shared = flat_with_a_player();
        let mut rng = Rng(41);
        let farmer = crate::trades::PROFESSIONS.iter().position(|p| *p == "farmer").unwrap() as u8;
        let mut trader = crate::trades::Trader::new(farmer, &mut |n| n - 1, &mut crate::trades::Plains);
        // (One never traded with would lose its job, with nowhere to work.)
        trader.xp = 2;
        let z = make(&shared, Kind::ZombieVillager, (6.5, -60.0, 6.5), Some((0, 0)), &mut rng);
        let id = z.id;
        shared.mobs.state().list.push(Mob { trader: Some(Box::new(trader.clone())), baby: 0, ..z });
        let amy = Uuid::from_u128(1);
        // Without weakness a golden apple does nothing.
        assert!(!shared.mobs.feed(&shared, id, "golden_apple", amy));
        shared.mobs.give_effect(&shared, id, crate::effects::Effect { id: crate::effects::id::WEAKNESS, amplifier: 0, ticks: 1800, how: 0 });
        assert!(shared.mobs.feed(&shared, id, "golden_apple", amy));
        assert!(!shared.mobs.feed(&shared, id, "golden_apple", amy), "already being cured");
        // Time passes: a villager again, the same farmer, and Amy gets the curing price.
        let wait = shared.mobs.state().list.iter().find(|m| m.id == id).unwrap().curing;
        assert!((3600..=6000).contains(&wait));
        if let Some(m) = shared.mobs.state().list.iter_mut().find(|m| m.id == id) {
            m.curing = 3;
        }
        shared.set_day_time(13_000);
        for t in 1..=5 {
            shared.mobs.tick(&shared, t);
        }
        let state = shared.mobs.state();
        assert!(!state.list.iter().any(|m| m.id == id && m.dead == 0), "the zombie villager is gone");
        let villager = state.list.iter().find(|m| m.kind == Kind::Villager).expect("a villager again");
        let back = villager.trader.as_ref().unwrap();
        assert_eq!((back.profession, back.offers.len()), (farmer, trader.offers.len()));
        let thinks = |who| villager.view.dealings.as_ref().unwrap().reputation(who);
        assert_eq!((thinks(amy), thinks(Uuid::from_u128(2))), (125, 0));
        let cheaper = back.for_player(125, None);
        let usual = back.for_player(0, None);
        assert!(cheaper.offers.iter().zip(&usual.offers).all(|(c, u)| c.price().1 <= u.price().1));
        assert!(cheaper.offers.iter().zip(&usual.offers).any(|(c, u)| c.price().1 < u.price().1), "a discount for the one who cured it");
        assert_eq!(Mind::from_game(&crate::nbt::Tag::Compound(Mind::of(villager).to_game(Kind::Villager))).dealings, villager.view.dealings);
    }

    #[test]
    fn a_farmer_harvests_and_sows_again_and_villagers_restock_at_work() {
        let shared = flat_with_a_player();
        shared.set_day_time(3000);
        let blocks = shared.world.blocks();
        let put = |p: (i32, i32, i32), name: &str| shared.edit_block(p, blocks.parse_state(name).unwrap()).unwrap();
        // A row of farmland with ripe wheat and carrots, and a composter to work at.
        for x in 30..34 {
            put((x, -61, 30), "farmland");
        }
        put((30, -60, 30), "wheat[age=7]");
        put((31, -60, 30), "carrots[age=7]");
        put((32, -60, 30), "carrots[age=3]");
        put((33, -60, 33), "composter");
        let farmer = crate::trades::PROFESSIONS.iter().position(|p| *p == "farmer").unwrap() as u8;
        let mut trader = crate::trades::Trader::new(farmer, &mut |n| n - 1, &mut crate::trades::Plains);
        for o in &mut trader.offers {
            o.uses = o.trade.max_uses;
        }
        let mut rng = Rng(3);
        let v = make(&shared, Kind::Villager, (33.5, -60.0, 32.5), Some((2, 2)), &mut rng);
        let id = v.id;
        shared.mobs.state().list.push(Mob { trader: Some(Box::new(trader)), baby: 0, work: Some((33, -60, 33)), ..v });
        for _ in 1..=3000 {
            let now = shared.advance_world();
            shared.mobs.tick(&shared, now);
            shared.drops.tick(&shared);
        }
        // (Close by its composter, as it keeps to the land about it.)
        let age = |x: i32| blocks.property(shared.world.block_at(x, -60, 30).unwrap(), "age");
        assert!(age(30) != Some("7") && age(31) != Some("7"), "the ripe ones picked: {:?}", (age(30), age(31)));
        assert_eq!(age(32), Some("3"), "the green one left");
        let state = shared.mobs.state();
        let m = state.list.iter().find(|m| m.id == id).unwrap();
        assert!(m.pack.iter().flatten().any(|s| crate::container::item_of(s).is_some()), "it kept some of them");
        assert!(m.trader.as_ref().unwrap().offers.iter().all(|o| o.uses == 0), "restocked at its composter");
        assert_eq!(m.view.dealings.as_ref().unwrap().restocks.min(1), 1);
    }

    #[test]
    fn a_happy_ghast_carries_four_and_a_dried_ghast_in_water_hatches() {
        let shared = flat_with_a_player();
        let mut rng = Rng(5);
        let g = make(&shared, Kind::HappyGhast, (0.5, -55.0, 0.5), None, &mut rng);
        let id = g.id;
        shared.mobs.state().list.push(Mob { baby: 0, ..g });
        let who = |n: u128| (Uuid::from_u128(n), 100 + n as i32);
        assert_eq!(shared.mobs.ride(&shared, who(1), id, &touch::some_of("red_harness", 1)), Some(true));
        for n in 1..=4 {
            assert_eq!(shared.mobs.ride(&shared, who(n), id, &crate::menu::Stack::EMPTY), Some(false), "rider {n}");
        }
        assert_eq!(shared.mobs.ride(&shared, who(5), id, &crate::menu::Stack::EMPTY), None, "four at most");
        assert!(shared.mobs.ridden_by(Uuid::from_u128(4)).is_some());
        // The one steering gets off: the next takes over.
        shared.mobs.dismount(&shared, Uuid::from_u128(1));
        assert!(shared.mobs.state().list.iter().any(|m| m.id == id && m.rider == Some(who(2)) && m.passengers.len() == 2));
        // A dried ghast in water: four steps, then a ghastling.
        let blocks = shared.world.blocks();
        shared.edit_block((10, -60, 10), blocks.parse_state("dried_ghast[waterlogged=true]").unwrap()).unwrap();
        for _ in 1..=4 {
            let now = shared.world.block_at(10, -60, 10).unwrap();
            assert!(crate::nature::changing::due(&shared, (10, -60, 10), now));
        }
        assert!(shared.mobs.state().list.iter().any(|m| m.kind == Kind::HappyGhast && m.baby > 0), "a ghastling");
        assert!(blocks.liquid_of(shared.world.block_at(10, -60, 10).unwrap()).is_some(), "the block is water now");
    }

    #[test]
    fn the_newer_creatures_are_known_by_the_games_names_and_numbers() {
        let all = [(Kind::PiglinBrute, "piglin_brute", 105), (Kind::Endermite, "endermite", 43), (Kind::Zoglin, "zoglin", 155), (Kind::SnowGolem, "snow_golem", 126), (Kind::Tadpole, "tadpole", 136), (Kind::Sniffer, "sniffer", 124), (Kind::HappyGhast, "happy_ghast", 60), (Kind::CopperGolem, "copper_golem", 28), (Kind::CamelHusk, "camel_husk", 20), (Kind::WanderingTrader, "wandering_trader", 147), (Kind::TraderLlama, "trader_llama", 140), (Kind::Giant, "giant", 61)];
        for (kind, name, id) in all {
            assert_eq!((Kind::of_structure(name), kind.name(), kind.entity_type()), (Some(kind), name, id));
            assert_eq!(entity_name_of(id), Some(name));
            assert!(crate::sounds::id(kind.ambient()).is_some(), "{name}: {}", kind.ambient());
        }
        let mut seen = std::collections::HashSet::new();
        assert!(ALL_KINDS.iter().all(|k| seen.insert(k.entity_type())), "two kinds share a number");
        assert!(Kind::PiglinBrute.hostile() && Kind::Zoglin.hostile() && Kind::Endermite.hostile() && !Kind::Sniffer.hostile() && !Kind::SnowGolem.hostile());
        assert!(Kind::HappyGhast.flies() && Kind::Tadpole.swims() && Kind::CamelHusk.rideable());
    }

    #[test]
    fn hoglins_turn_outside_the_nether_and_tadpoles_grow_into_frogs() {
        let shared = flat_with_a_player();
        let mut rng = Rng(9);
        let hoglin = make(&shared, Kind::Hoglin, (8.5, -60.0, 8.5), Some((0, 0)), &mut rng);
        let mut tadpole = make(&shared, Kind::Tadpole, (10.5, -60.0, 8.5), Some((0, 0)), &mut rng);
        tadpole.timer = 23_900;
        let mut endermite = make(&shared, Kind::Endermite, (6.5, -60.0, 8.5), None, &mut rng);
        endermite.timer = 2300;
        shared.mobs.state().list.extend([hoglin, tadpole, endermite]);
        for t in 1..=320 {
            shared.mobs.tick(&shared, t);
        }
        let kinds: Vec<Kind> = shared.mobs.state().list.iter().filter(|m| m.dead == 0).map(|m| m.kind).collect();
        assert!(kinds.contains(&Kind::Zoglin) && kinds.contains(&Kind::Frog), "{kinds:?}");
        assert!(!kinds.contains(&Kind::Hoglin) && !kinds.contains(&Kind::Tadpole) && !kinds.contains(&Kind::Endermite), "{kinds:?}");
    }

    #[test]
    fn a_wandering_trader_comes_with_llamas_and_wares_and_a_patrol_with_its_captain() {
        let shared = flat_with_a_player();
        let players = shared.players.positions();
        let mut rng = Rng(3);
        let mut list = Vec::new();
        // Not before its day is up.
        let mut visits = (2400, 100);
        trader_visit(&shared, &players, &mut list, &mut rng, &mut visits);
        assert!(list.is_empty() && visits.0 == 1200);
        for _ in 0..400 {
            visits = (1200, 100);
            trader_visit(&shared, &players, &mut list, &mut rng, &mut visits);
            if !list.is_empty() {
                break;
            }
        }
        assert_eq!(visits, (24_000, 25));
        assert_eq!(list[0].kind, Kind::WanderingTrader);
        assert!(list.iter().skip(1).all(|m| m.kind == Kind::TraderLlama) && list.len() >= 2, "{}", list.len());
        let wares = list[0].trader.as_ref().unwrap();
        assert!(wares.offers.len() >= 8 && wares.profession == crate::trades::WANDERING);
        let far = (list[0].pos.0 - 12.0).hypot(list[0].pos.2 - 12.0);
        assert!(far <= 70.0, "{far}");
        let trader = list[0].id;
        shared.mobs.state().list.append(&mut list);
        assert!(matches!(shared.mobs.trader(trader), Some(Some(_))));
        // The patrol: a few pillagers a little way off, the first with a banner on its head.
        shared.set_clock_total(crate::clock::OVERWORLD, 6 * 24_000);
        let mut patrol = Vec::new();
        send_patrol(&shared, &players, &mut patrol, &Default::default(), &mut rng);
        assert!((2..=5).contains(&patrol.len()) && patrol.iter().all(|m| m.kind == Kind::Pillager), "{}", patrol.len());
        assert!(patrol[0].gear.contains(&Piece::captains()) && patrol[1..].iter().all(|m| !m.gear.iter().any(|g| g.0 == 5)));
        let off = (patrol[0].pos.0 - 12.0).abs().max((patrol[0].pos.2 - 12.0).abs());
        assert!((23.0..=49.0).contains(&off), "{off}");
        // No structure brings its own monsters on a flat world.
        assert_eq!(shared.world.haunt_at((0, -60, 0)), None);
    }

    #[test]
    fn a_skeleton_rides_its_spider_and_baby_zombies_stay_babies() {
        let config = crate::config::Config { world_dir: std::path::PathBuf::new(), world_type: "flat".to_owned(), online_mode: false, spawn_monsters: false, spawn_animals: false, ..Default::default() };
        let shared = Shared::new(config, Default::default()).unwrap();
        shared.set_day_time(18_000);
        let mut rng = Rng(5);
        let mut list = vec![make(&shared, Kind::Spider, (0.5, -60.0, 0.5), Some((0, 0)), &mut rng)];
        let spider = list[0].id;
        ride_together(&shared, spider, Kind::Skeleton, true, &mut list, &mut rng);
        let skeleton = list[1].id;
        assert_eq!((list[1].kind, list[1].mount), (Kind::Skeleton, Some(spider)));
        // One zombie in twenty is a baby; a baby never grows up.
        let zombies: Vec<Mob> = (0..400).map(|_| make(&shared, Kind::Zombie, (30.5, -60.0, 30.5), Some((1, 1)), &mut rng)).collect();
        let babies = zombies.iter().filter(|m| m.baby == ALWAYS_A_BABY).count();
        assert!((8..40).contains(&babies), "{babies} of 400");
        let baby = zombies.into_iter().find(|m| m.baby == ALWAYS_A_BABY).unwrap();
        let baby_id = baby.id;
        list.push(baby);
        shared.mobs.state().list.extend(list);
        // A new arrival is told who rides whom.
        let mut seen = Vec::new();
        shared.mobs.join_packets(&mut seen).unwrap();
        let mut riding = Vec::new();
        titan_protocol::encode_typed(&mut riding, &titan_protocol::packets::play::SetPassengers { vehicle: spider, passengers: vec![skeleton] }).unwrap();
        assert!(seen.windows(riding.len()).any(|w| w == riding));
        // A player (in creative, so left alone) near enough that nothing wanders off for good.
        let slot = shared.players.reserve(Uuid::from_u128(1), "Near", 99).unwrap();
        let _ = slot.announce();
        slot.apply_move(&titan_protocol::packets::play::PlayerMove { position: Some((12.0, -60.0, 12.0)), rotation: None, on_ground: true });
        for t in 1..=100 {
            shared.mobs.tick(&shared, t);
            let state = shared.mobs.state();
            let at = |id: i32| state.list.iter().find(|m| m.id == id).map(|m| m.pos);
            if let (Some(mount), Some(rider)) = (at(spider), at(skeleton)) {
                // Wherever the spider has got to, the skeleton is on its back (as of the tick before).
                assert!((mount.0 - rider.0).hypot(mount.2 - rider.2) < 1.5, "tick {t}: {mount:?} and {rider:?}");
            }
        }
        assert_eq!(shared.mobs.state().list.iter().find(|m| m.id == baby_id).map(|m| m.baby), Some(ALWAYS_A_BABY));
        // The spider dies under it: the skeleton is on its own feet.
        shared.mobs.kill_for_tests(spider);
        for t in 101..=160 {
            shared.mobs.tick(&shared, t);
        }
        let state = shared.mobs.state();
        let rider = state.list.iter().find(|m| m.id == skeleton).expect("the skeleton lives on");
        assert_eq!(rider.mount, None);
    }

    #[test]
    fn creatures_come_in_their_varieties() {
        let shared = flat();
        let mut rng = Rng(11);
        // Sheep: mostly white, some of the other natural colours, told to the game with the colour in the low bits.
        let sheep: Vec<Mob> = (0..400).map(|_| make(&shared, Kind::Sheep, (0.5, -60.0, 0.5), None, &mut rng)).collect();
        let white = sheep.iter().filter(|m| m.look == 0).count();
        assert!((280..380).contains(&white), "{white} of 400 white");
        assert!(sheep.iter().all(|m| matches!(m.look, 0 | 6 | 7 | 8 | 12 | 15)));
        let black = sheep.iter().find(|m| m.look == 15).expect("a black sheep in 400");
        assert_eq!(variety_data(black), vec![DataEntry::Byte(SHEEP_WOOL, 15)]);
        // Cats are one of the ten ordinary coats, by the game's own numbering of them.
        let cat = make(&shared, Kind::Cat, (0.5, -60.0, 0.5), None, &mut rng);
        let name = variety_name(&cat).unwrap();
        assert!(name != "all_black" && crate::config_data::registry_entry_id("cat_variant", &name) == Some(cat.look), "{name}");
        assert_eq!(variety_data(&cat), vec![DataEntry::Listed(20, 21, cat.look)]);
        // A flat world is plains: temperate cows, pale wolves, brown-ish rabbits, red foxes.
        let cow = make(&shared, Kind::Cow, (0.5, -60.0, 0.5), None, &mut rng);
        assert_eq!(crate::config_data::registry_entry_name("cow_variant", cow.look).as_deref(), Some("temperate"));
        assert_eq!(variety_name(&make(&shared, Kind::Wolf, (0.5, -60.0, 0.5), None, &mut rng)).as_deref(), Some("pale"));
        assert_eq!(make(&shared, Kind::Fox, (0.5, -60.0, 0.5), None, &mut rng).look, 0);
        // By biome, as the game's lists have it.
        assert!(biome_is("snowy_taiga", "cold") && biome_is("taiga", "cold") && !biome_is("taiga", "cold for frogs"));
        assert!(biome_is("savanna_plateau", "warm") && biome_is("lukewarm_ocean", "warm") && !biome_is("lukewarm_ocean", "warm for frogs"));
        assert!(!biome_is("plains", "cold") && !biome_is("plains", "warm") && biome_is("grove", "snowy"));
        // Creatures without varieties say nothing more about themselves.
        assert!(variety_data(&make(&shared, Kind::Zombie, (0.5, -60.0, 0.5), None, &mut rng)).is_empty());
    }

    #[test]
    fn a_sheep_is_dyed_and_gives_wool_of_its_colour() {
        let shared = flat();
        shared.mobs.summon(&shared, "sheep", (0.5, -60.0, 0.5));
        let id = shared.mobs.state().list[0].id;
        assert!(shared.mobs.dye(&shared, id, Uuid::nil(), "red_dye"));
        assert!(!shared.mobs.dye(&shared, id, Uuid::nil(), "red_dye"), "already red");
        assert!(!shared.mobs.dye(&shared, id, Uuid::nil(), "bone_meal"));
        assert_eq!(shared.mobs.state().list[0].look, 14);
        assert!(shared.mobs.shear(&shared, id));
        let shown = variety_data(&shared.mobs.state().list[0]);
        assert_eq!(shown, vec![DataEntry::Byte(SHEEP_WOOL, 14 | 0x10)], "shorn, and still red underneath");
        let red = crate::drops::item_named("red_wool").unwrap();
        let mut fell = false;
        shared.drops.take_part(&shared.players, (0, -59, 0), |_, stack| {
            fell |= crate::container::item_of(stack) == Some(red);
            crate::drops::count_of(stack)
        });
        assert!(fell, "red wool fell");
    }

    fn flat() -> Shared {
        let config = crate::config::Config { world_dir: std::path::PathBuf::new(), world_type: "flat".to_owned(), online_mode: false, ..Default::default() };
        Shared::new(config, Default::default()).unwrap()
    }

    fn pig(pos: (f64, f64, f64)) -> Mob {
        Mob { id: 1, uuid: Uuid::from_u128(1), kind: Kind::Pig, pos, vel: (0.0, 0.0, 0.0), on_ground: false, hurt: 0, sent: pos, sent_yaw: 0.0, chatter: 100, path: Vec::new(), repath: 0, yaw: 0.0, health: 10.0, target: None, wait: 1000, panic: 0, dead: 0, dirty: false, cooldown: 0, hunting: false, fuse: 0, fuse_len: CREEPER_FUSE, power: CREEPER_POWER, love: 0, baby: 0, rest: 0, home: None, trader: None, look: 2, angry: 0, admire: 0, burst: 0, high: 0.0, size: 0, gear: Vec::new(), rider: None, saddled: false, tamed: false, temper: 0, charge: 0, sheared: false, owner: None, sitting: false, door: None, carried: None, hive: None, mount: None, bed: None, work: None, meet: None, asleep: false, searched: 0, food: 0, hide: 0, gossip: 0, passengers: Vec::new(), weak: 0, curing: 0, curer: None, carry: None, chest: None, pack: None, glow: 0, prey: None, unseen: 0, burning: 0, fall: 0.0, harm: 0.0, timer: 0, idle: 0, view: View::default(), props: Vec::new(), name: None, name_text: None, collar: RED, marks: Marks::default() }
    }

    #[test]
    fn a_creature_falls_lands_and_is_knocked_back_then_stops() {
        let shared = flat();
        let mut rng = Rng(7);
        // The flat world's grass is at -61, so feet rest at -60.
        let mut m = pig((0.5, -55.0, 0.5));
        for _ in 0..40 {
            step(&shared, &mut m, &mut rng);
        }
        assert_eq!((m.pos.1, m.on_ground), (-60.0, true), "it fell and landed on the grass");
        // A hit from the west throws it east and up (the game's knockback of 0.4); it
        // comes down and slides to a stop.
        let mut body = physics::Body { vel: m.vel, on_ground: true, ..Default::default() };
        physics::knockback(&mut body, 0.4, 1.0, 0.0, 0.0);
        // Standing, it was already being pulled down a little (0.0784), as in the game.
        assert!((body.vel.0 - 0.4).abs() < 1e-9 && (body.vel.1 - 0.3608).abs() < 1e-9, "{:?}", body.vel);
        m.vel = body.vel;
        m.on_ground = false;
        let mut top = m.pos.1;
        for _ in 0..40 {
            step(&shared, &mut m, &mut rng);
            top = top.max(m.pos.1);
        }
        assert!(top > -59.6, "it left the ground");
        assert!(m.pos.0 > 2.5 && m.pos.0 < 4.0, "knocked back about three blocks, as in the game: {}", m.pos.0);
        assert_eq!((m.pos.1, m.on_ground, m.vel.0), (-60.0, true, 0.0));
    }

    #[test]
    fn heads_and_bodies_turn_by_steps_the_short_way_round() {
        assert_eq!(turn_towards(0.0, 30.0, 10.0), 10.0);
        assert_eq!(turn_towards(350.0, 10.0, 90.0), 370.0, "across north, not back round");
        assert_eq!(turn_towards(10.0, -170.0, 45.0), -35.0);
        assert_eq!(turn_towards(5.0, 7.0, 10.0), 7.0);
    }

    #[test]
    fn what_creatures_bump_into_is_the_games_collision() {
        let shared = flat();
        let blocks = shared.world.blocks();
        let height = |spec: &str| height_of(blocks, blocks.parse_state(spec).unwrap());
        assert_eq!((height("stone"), height("oak_slab"), height("oak_slab[type=top]"), height("oak_fence"), height("cobblestone_wall")), (16, 8, 16, 24, 24));
        assert_eq!((height("dirt_path"), height("farmland"), height("white_carpet"), height("chest"), height("soul_sand")), (15, 15, 1, 14, 14));
        for nothing in ["torch", "rail", "redstone_wire", "wheat", "sugar_cane", "short_grass", "oak_sign", "oak_door[open=true]", "oak_fence_gate[open=true]"] {
            assert_eq!(height(nothing), 0, "{nothing}");
        }
        assert_eq!(height("oak_door"), 16);
    }

    /// Walks a creature towards a spot for a while; where it ended up.
    fn walk_to(shared: &Shared, from: (f64, f64, f64), to: (f64, f64), ticks: usize) -> Mob {
        let mut rng = Rng(7);
        let mut m = pig(from);
        m.on_ground = true;
        m.target = Some(to);
        m.hunting = true; // keeps going for the target
        for _ in 0..ticks {
            step(shared, &mut m, &mut rng);
            if ((m.pos.0 - to.0).powi(2) + (m.pos.2 - to.1).powi(2)).sqrt() < 0.5 {
                break;
            }
        }
        m
    }

    #[test]
    fn creatures_walk_over_torches_rails_and_crops_and_onto_slabs_and_paths() {
        let shared = flat();
        let blocks = shared.world.blocks();
        let put = |pos, spec: &str| shared.world.set_block(pos, blocks.parse_state(spec).unwrap(), |_| {}).unwrap();
        // Things underfoot that are no obstacle.
        put((2, -60, 0), "torch");
        put((3, -60, 0), "rail");
        put((4, -60, 0), "wheat");
        // A slab, then a full block from the slab, then down onto a path.
        put((6, -60, 0), "oak_slab");
        put((7, -60, 0), "stone");
        put((8, -61, 0), "dirt_path");
        let m = walk_to(&shared, (0.5, -60.0, 0.5), (9.5, 0.5), 400);
        assert!((m.pos.0 - 9.5).abs() < 0.6, "it got past them all: {:?}", m.pos);
        // A fence is too tall to step or jump onto: it goes round.
        let shared = flat();
        let blocks = shared.world.blocks();
        for z in -1..=1 {
            shared.world.set_block((3, -60, z), blocks.parse_state("oak_fence").unwrap(), |_| {}).unwrap();
        }
        let m = walk_to(&shared, (0.5, -60.0, 0.5), (6.5, 0.5), 400);
        assert!((m.pos.0 - 6.5).abs() < 0.6 && m.pos.1 < -59.5, "round the fence, not over it: {:?}", m.pos);
    }

    #[test]
    fn a_creature_in_water_floats_steadily_and_swims_out() {
        let shared = flat();
        let water = shared.world.blocks().parse_state("water").unwrap();
        // A pool two deep from x = 0 to 5, the ground beyond it at its rim.
        for x in 0..6 {
            for z in -2..=2 {
                for y in [-61, -62] {
                    shared.world.set_block((x, y, z), water, |_| {}).unwrap();
                }
            }
        }
        let mut rng = Rng(3);
        let mut m = pig((2.5, -61.5, 0.5));
        let mut heights = Vec::new();
        for _ in 0..80 {
            step(&shared, &mut m, &mut rng);
            heights.push(m.pos.1);
        }
        // It keeps its head up, bobbing a few hundredths as the game's creatures do.
        let settled = &heights[60..];
        let (low, high) = settled.iter().fold((f64::MAX, f64::MIN), |(l, h), &y| (l.min(y), h.max(y)));
        assert!(high - low < 0.08, "barely bobbing: {settled:?}");
        assert!(low > -61.0 && high < -60.2, "at the top of the water: {settled:?}");
        let m = walk_to(&shared, (2.5, -60.6, 0.5), (8.5, 0.5), 400);
        assert!((m.pos.0 - 8.5).abs() < 0.6 && (m.pos.1 - (-60.0)).abs() < 0.01, "out on the ground beyond: {:?}", m.pos);
    }

    #[test]
    fn a_creature_slides_along_a_wall_instead_of_stopping_at_a_corner() {
        let shared = flat();
        // A wall along x = 2, from z = -1 up to z = 0, and the creature off-centre heading past its end.
        shared.world.set_block((2, -60, 0), 1, |_| {}).unwrap();
        shared.world.set_block((2, -59, 0), 1, |_| {}).unwrap();
        let m = walk_to(&shared, (1.2, -60.0, 0.9), (4.5, 1.5), 200);
        assert!((m.pos.0 - 4.5).abs() < 0.6 && (m.pos.2 - 1.5).abs() < 0.6, "it got round the corner: {:?}", m.pos);
    }

    #[test]
    fn a_creature_walks_to_its_target_and_steps_up_a_block() {
        let shared = flat();
        let mut rng = Rng(7);
        shared.world.set_block((3, -60, 0), 1, |_| {}).unwrap(); // a stone step in the way
        let mut m = pig((0.5, -60.0, 0.5));
        m.on_ground = true;
        m.target = Some((3.5, 0.5));
        for _ in 0..120 {
            step(&shared, &mut m, &mut rng);
            if m.target.is_none() {
                break; // arrived
            }
        }
        assert!((m.pos.0 - 3.5).abs() < 0.4, "it got there: {}", m.pos.0);
        assert_eq!(m.pos.1, -59.0, "standing on the step");
    }

    #[test]
    fn paths_keep_clear_of_cactus_and_fire_and_big_drops_as_in_the_game() {
        let shared = flat();
        let blocks = shared.world.blocks();
        let put = |pos, spec: &str| shared.world.set_block(pos, blocks.parse_state(spec).unwrap(), |_| {}).unwrap();
        let walk = |from: (f64, f64, f64), to: (i32, i32, i32)| pathfind::find(&shared, &pathfind::Walker { on_ground: true, ..walker_of(&shared, &pig(from)) }, to, 0).unwrap();
        // A cactus in the way: the pig goes round, not past its sides (8 a cell more there).
        put((3, -60, 0), "cactus");
        let (path, reached) = walk((0.5, -60.0, 0.5), (6, -60, 0));
        assert!(reached && path.iter().all(|c| (c.0 - 3).abs() > 1 || c.2.abs() > 1), "{path:?}");
        // A row of fire across the way: an animal never steps into it.
        for z in -6..=6 {
            put((10, -60, z), "fire");
        }
        let (path, _) = walk((8.5, -60.0, 0.5), (12, -60, 0));
        assert!(path.iter().all(|c| c.0 != 10), "{path:?}");
        // A ledge five blocks high: it will not path down off it; three it will.
        for x in 20..=24 {
            for z in -2..=2 {
                for y in -61..=-57 {
                    put((x, y, z), "stone");
                }
            }
        }
        let (path, reached) = walk((22.5, -56.0, 0.5), (27, -60, 0));
        assert!(!reached, "five down is too far: {path:?}");
        for x in 30..=32 {
            for y in -61..=-59 {
                put((x, y, 0), "stone");
            }
        }
        let (path, reached) = walk((31.5, -58.0, 0.5), (34, -60, 0));
        assert!(reached, "three down is fine: {path:?}");
    }

    #[test]
    fn an_illusioner_hides_itself_and_on_hard_blinds_whom_it_hunts() {
        let shared = flat();
        let mut illusioner = pig((0.5, -60.0, 0.5));
        illusioner.kind = Kind::Illusioner;
        let (prey, other) = (Uuid::from_u128(5), Uuid::from_u128(6));
        let unseen = |m: &Mob| m.view.under.iter().find(|e| e.id == crate::effects::id::INVISIBILITY).map(|e| e.ticks);
        // It begins at once, stands a second casting, and is then unseen for a minute.
        let mut cast = Vec::new();
        for t in 0..60 {
            if illusioner_casts(&shared, &mut illusioner, prey, t) {
                cast.push(t);
            }
            if t == 18 {
                assert_eq!(unseen(&illusioner), None);
            }
        }
        assert_eq!(cast, (0..=20).collect::<Vec<i64>>(), "a second of casting, and no other spell on Normal");
        assert_eq!(unseen(&illusioner), Some(1200));
        assert_eq!(illusioner.view.blinded, None);
        // On Hard it then blinds whom it is after: once, until it goes after someone else.
        shared.rules.set_difficulty("hard").unwrap();
        let blinds = |m: &mut Mob, who: Uuid, from: i64| (from..from + 400).filter(|t| illusioner_casts(&shared, m, who, *t)).count();
        assert_eq!(blinds(&mut illusioner, prey, 60), 21);
        assert_eq!(illusioner.view.blinded, Some(prey));
        assert_eq!(blinds(&mut illusioner, prey, 500), 0, "not the same one twice, and still unseen");
        assert_eq!(blinds(&mut illusioner, other, 900), 21);
        // Seen again, it hides again.
        illusioner.view.under.clear();
        assert_eq!(blinds(&mut illusioner, other, 1400), 21);
        assert_eq!(unseen(&illusioner), Some(1200));
    }

    #[test]
    fn an_evoker_calls_vexes_then_sends_a_line_of_fangs() {
        let shared = flat();
        let mut rng = Rng(3);
        let mut evoker = pig((0.5, -60.0, 0.5));
        evoker.kind = Kind::Evoker;
        let player = (10.5, -60.0, 0.5);
        let (mut summons, mut fangs) = (Vec::new(), Vec::new());
        let mut vexes_at = None;
        let mut fangs_at = None;
        for t in 0..200 {
            let (before_vexes, before_fangs) = (summons.len(), fangs.len());
            evoker_casts(&shared, &mut evoker, player, t, summons.len(), &mut summons, &mut fangs, &mut rng);
            if summons.len() > before_vexes && vexes_at.is_none() {
                vexes_at = Some(t);
            }
            if fangs.len() > before_fangs && fangs_at.is_none() {
                fangs_at = Some(t);
            }
        }
        // Vexes first, a second after it starts; the summoning takes five seconds in all.
        assert_eq!((vexes_at, summons.len()), (Some(20), 3));
        assert_eq!(fangs_at, Some(121), "the next spell begins the tick after the last one ends");
        // A line of sixteen fangs towards a player ten blocks off, each a tick later than the last.
        assert_eq!(fangs.iter().map(|f| f.warmup).collect::<Vec<_>>(), (0..16).collect::<Vec<_>>());
        assert!(fangs.windows(2).all(|w| w[1].pos.0 > w[0].pos.0 && (w[1].pos.0 - w[0].pos.0 - 1.25).abs() < 1e-9));
        assert!(fangs.iter().all(|f| f.pos.1 == -60.0), "on the ground");
    }

    #[test]
    fn a_pillager_loads_holds_and_looses_as_the_games_does() {
        let shared = flat();
        let mut rng = Rng(9);
        let mut pillager = pig((0.5, -60.0, 0.5));
        pillager.kind = Kind::Pillager;
        let player = (6.5, -60.0, 0.5);
        let mut shots = Vec::new();
        let mut loading_from = None;
        for t in 0..200 {
            let before = pillager.view.crossbow;
            crossbowman(&shared, &mut pillager, player, "item.crossbow.shoot", &mut rng);
            if before == 0 && pillager.view.crossbow == 1 && loading_from.is_none() {
                loading_from = Some(t);
            }
            if before == 3 && pillager.view.crossbow == 0 {
                shots.push(t);
            }
        }
        // It stands to load once it has seen its target a quarter of a second (five ticks),
        // loads for 25 ticks, holds it one to two seconds, and looses.
        assert_eq!(loading_from, Some(4));
        assert!((4 + 25 + 20..=4 + 25 + 40).contains(&shots[0]), "{shots:?}");
        assert!(shots.len() >= 3 && shots.windows(2).all(|w| (46..=66).contains(&(w[1] - w[0]))), "{shots:?}");
    }

    #[test]
    fn a_creeper_swells_stands_and_calms_down_a_tick_at_a_time() {
        let shared = flat();
        let mut creeper = pig((0.5, -60.0, 0.5));
        creeper.kind = Kind::Creeper;
        creeper.target = Some((5.0, 0.5));
        // Four blocks off: not yet.
        assert!(!creeper_swell(&shared, &mut creeper, Some((4.5, -60.0, 0.5))));
        assert_eq!(creeper.fuse, 0);
        // Within three: it stops where it is and swells.
        for _ in 0..10 {
            assert!(!creeper_swell(&shared, &mut creeper, Some((2.5, -60.0, 0.5))));
        }
        assert_eq!((creeper.fuse, creeper.target), (10, None));
        // Backed off to five (within seven): it keeps swelling.
        for _ in 0..5 {
            creeper_swell(&shared, &mut creeper, Some((5.5, -60.0, 0.5)));
        }
        assert_eq!(creeper.fuse, 15);
        // Out past seven: it calms down a tick at a time, not all at once.
        for _ in 0..4 {
            creeper_swell(&shared, &mut creeper, Some((9.5, -60.0, 0.5)));
        }
        assert_eq!(creeper.fuse, 11);
        // Back within three: on from where it was, thirty in all and it goes off.
        let mut ticks = 0;
        while !creeper_swell(&shared, &mut creeper, Some((2.5, -60.0, 0.5))) {
            ticks += 1;
        }
        assert_eq!(ticks, 18);
    }

    #[test]
    fn a_creeper_summoned_with_nbt_keeps_its_fuse_and_blast_radius() {
        let shared = flat();
        let parse = |text: &str| crate::script::snbt::parse(text).unwrap();
        let summon = |nbt: &str| shared.mobs.summon_with(&shared, "creeper", (0.5, -60.0, 0.5), Some(&parse(nbt))).unwrap();
        // How long it takes is not how long is left: it is as calm as any other.
        let id = summon("{Fuse:10s,ExplosionRadius:6b}");
        shared.mobs.with(id, |m| {
            assert_eq!((m.fuse, m.fuse_len, m.power, m.marks.has(LIT)), (0, 10, 6.0, false));
            assert!((0..40).all(|_| !creeper_swell(&shared, m, None)), "nothing sets it off");
        });
        let saved = Kept::from_game(&whole_of(&shared, id), &mut Rng(1)).map(|k| k.mind.primed);
        assert!(saved.is_none(), "a wild one is not kept");
        // Lit, it goes off in that time; and it is the same one when it is read back.
        let id = summon("{Fuse:10s,ExplosionRadius:6b,ignited:1b,PersistenceRequired:1b}");
        let kept = Kept::from_game(&whole_of(&shared, id), &mut Rng(1)).unwrap();
        let mut m = back(&shared, kept, None, &mut Rng(1));
        assert_eq!((m.fuse_len, m.power, m.marks.has(LIT)), (10, 6.0, true));
        assert_eq!((1..40).find(|_| creeper_swell(&shared, &mut m, None)), Some(10));
        let id = summon("{}");
        let all = whole_of(&shared, id);
        assert_eq!((all.get("Fuse"), all.get("ExplosionRadius")), (Some(&crate::nbt::Tag::Short(30)), Some(&crate::nbt::Tag::Byte(3))), "as the game saves one");
    }

    fn whole_of(shared: &Shared, id: i32) -> crate::nbt::Tag {
        shared.mobs.nbt_of(id).unwrap()
    }

    #[test]
    fn a_skeleton_draws_shoots_and_circles_as_the_games_does() {
        let shared = flat();
        let mut rng = Rng(5);
        let mut skeleton = pig((0.5, -60.0, 0.5));
        skeleton.kind = Kind::Skeleton;
        let player = (8.5, -60.0, 0.5);
        let (mut shots, mut circled) = (Vec::new(), false);
        for t in 0..150 {
            let before = skeleton.view.attack_time;
            archer(&shared, &mut skeleton, player, "entity.skeleton.shoot", &mut rng);
            if skeleton.view.attack_time > before {
                shots.push(t);
            }
            circled |= skeleton.view.strafe.is_some_and(|s| s.2 == skeleton.speed() * 0.25);
        }
        // Drawn for a second before each shot, two seconds between on normal: shots at about 21, 82, 143.
        assert_eq!(shots.len(), 3, "{shots:?}");
        assert!((20..=22).contains(&shots[0]) && (60..=62).contains(&(shots[1] - shots[0])), "{shots:?}");
        assert!(circled, "within fifteen blocks and seen for a second, it circles");
    }

    #[test]
    fn a_zombie_reaches_as_far_as_the_games_does() {
        let mut zombie = pig((0.0, 64.0, 0.0));
        zombie.kind = Kind::Zombie;
        // Its box (0.6 wide) widened by 0.83 each way, against a player's 0.6: 1.43 across.
        assert!(within_melee(&zombie, &(1.42, 64.0, 0.0)) && !within_melee(&zombie, &(1.44, 64.0, 0.0)));
        // Square, not round: further on the diagonal.
        assert!(within_melee(&zombie, &(1.4, 64.0, 1.4)));
        // Not above its head or under its feet.
        assert!(within_melee(&zombie, &(0.5, 65.9, 0.0)) && !within_melee(&zombie, &(0.5, 66.0, 0.0)) && !within_melee(&zombie, &(0.5, 62.1, 0.0)));
    }

    #[test]
    fn creatures_wander_now_and_then_as_the_games_do_and_panic_when_hurt() {
        let shared = flat();
        let mut rng = Rng(11);
        let mut m = pig((0.5, -60.0, 0.5));
        m.wait = 0;
        m.on_ground = true;
        let (mut starts, mut still, mut farthest) = (0, 0, 0.0f64);
        for _ in 0..1200 {
            let before = m.target;
            let at = m.pos;
            step(&shared, &mut m, &mut rng);
            if let (None, Some(t)) = (before, m.target) {
                starts += 1;
                farthest = farthest.max((t.0 - m.pos.0).abs().max((t.1 - m.pos.2).abs()));
            }
            if m.pos == at {
                still += 1;
            }
        }
        // A chance in 120 a tick while idle: a handful of walks a minute, standing still between.
        assert!((3..=20).contains(&starts), "set off {starts} times");
        assert!(farthest <= 10.6, "never further than ten blocks: {farthest}");
        assert!(still > 400, "mostly standing about: {still} still ticks of 1200");
        // Hurt, it runs to spots close by for two seconds, faster than it walks.
        let mut m = pig((0.5, -60.0, 0.5));
        m.on_ground = true;
        m.panic = 40;
        let (mut fastest, mut run) = (0.0f64, 0.0);
        for _ in 0..40 {
            let at = m.pos;
            step(&shared, &mut m, &mut rng);
            let d = (m.pos.0 - at.0).hypot(m.pos.2 - at.2);
            fastest = fastest.max(d);
            run += d;
        }
        assert!(run > 4.0, "it ran about: {run} blocks");
        let walking = gait_speed(&m, Gait::Stroll).powi(2) / (1.0 - 0.546);
        assert!(fastest > walking * 1.2, "at a run: {fastest} against a walk of {walking}");
    }

    /// All that a creature is and was doing comes back, through a restart and through the game's files.
    #[test]
    fn what_a_creature_was_doing_is_kept() {
        let shared = flat_with_a_player();
        let mut rng = Rng(8);
        let who = Uuid::from_u128(1);
        let stack = |n: &str| crate::drops::stack_of(crate::drops::item_named(n).unwrap(), 3);
        let state = |n: &str| shared.world.blocks().state_of(n).unwrap();
        type Change<'a> = Box<dyn Fn(&mut Mob) + 'a>;
        let cases: Vec<(Kind, Change<'_>)> = vec![
            (Kind::Wolf, Box::new(|m| (m.tamed, m.owner, m.sitting, m.burning) = (true, Some(who), true, 60))),
            (Kind::Parrot, Box::new(|m| (m.tamed, m.owner, m.sitting) = (true, Some(who), true))),
            (Kind::Horse, Box::new(|m| m.temper = 35)),
            (Kind::Horse, Box::new(|m| m.tamed = true)),
            (Kind::Villager, Box::new(|m| (m.food, m.view.awaits) = (14, Some(who)))),
            (Kind::Slime, Box::new(|m| (m.size, m.health) = (4, 9.0))),
            (Kind::Enderman, Box::new(|m| m.carried = Some(state("grass_block")))),
            (Kind::Tadpole, Box::new(|m| m.timer = 1234)),
            (Kind::Piglin, Box::new(|m| (m.timer, m.baby) = (99, 0))),
            (Kind::Chicken, Box::new(|m| (m.timer, m.love, m.baby) = (777, 40, 0))),
            (Kind::Armadillo, Box::new(|m| (m.charge, m.rest) = (7000, 500))),
            (Kind::Wither, Box::new(|m| (m.charge, m.health) = (100, 150.0))),
            (Kind::Goat, Box::new(|m| m.view.quirk.horns_lost = 2)),
            (Kind::Shulker, Box::new(|m| m.view.quirk.face = 3)),
            (Kind::Turtle, Box::new(|m| (m.view.quirk.home, m.view.quirk.egg) = (Some((1, 2, 3)), true))),
            (Kind::Fox, Box::new(|m| m.view.trusts = vec![who])),
            (Kind::CopperGolem, Box::new(|m| m.carry = Some(stack("iron_ingot")))),
            (Kind::WanderingTrader, Box::new(|m| {
                m.trader = Some(Box::new(crate::trades::Trader::wandering(&mut |_| 0, &mut crate::trades::Plains)));
                (m.view.leaves, m.view.post) = (900, Some(((4, -60, 4), true)));
            })),
            (Kind::ZombieVillager, Box::new(|m| {
                m.trader = Some(Box::new(crate::trades::Trader::at_level(5, 2, &mut |_| 0, &mut crate::trades::Plains)));
                (m.look, m.curing, m.curer) = (3, 2000, Some(who));
            })),
        ];
        for (kind, change) in cases {
            let mut m = make(&shared, kind, (0.5, -60.0, 0.5), Some((0, 0)), &mut rng);
            m.marks.set |= STAYS;
            change(&mut m);
            let kept = Kept::of(&m);
            let (before, after) = (Mobs::default(), Mobs::default());
            before.state().away.insert((0, 0), vec![kept.clone()]);
            after.state().read_text(&before.state().to_text());
            let text = after.state().away[&(0, 0)][0].clone();
            let game = Kept::from_game(&crate::nbt::read_root(&crate::nbt::write_root(&kept.to_game())).unwrap(), &mut rng).unwrap();
            for (how, again) in [("creatures.txt", text), ("the game's file", game)] {
                // (The game writes out the voice it goes by; what it rides is written with that.)
                let game = how != "creatures.txt";
                let was = Mind { voice: if game { again.mind.voice } else { None }, on: kept.mind.on.filter(|_| !game), ..kept.mind.clone() };
                assert_eq!(again.mind, was, "{kind:?} by {how}");
                assert_eq!((again.carry.clone(), again.tamed, again.health), (kept.carry.clone(), kept.tamed, kept.health), "{kind:?} by {how}");
                assert!(kind != Kind::ZombieVillager || again.look == 3);
                let wares = |k: &Kept| k.trader.as_ref().map(|t| (t.profession, t.level, t.offers.iter().map(|o| o.trade.name.clone()).collect::<Vec<_>>()));
                assert_eq!(wares(&again), wares(&kept), "{kind:?} by {how}");
                // And it is so again once back in the world.
                let there = back(&shared, again, Some((0, 0)), &mut rng);
                assert_eq!(Kept::of(&there).mind, was, "{kind:?} back by {how}");
                assert_eq!(there.health, kept.health);
            }
        }
        // A wither goes nowhere because the last player left.
        assert!(make(&shared, Kind::Wither, (0.5, -60.0, 0.5), None, &mut rng).kept_home().is_some());
    }

    #[test]
    fn what_a_creature_has_in_mind_is_kept() {
        let mind = Mind { under: vec![crate::effects::Effect { id: 5, amplifier: 1, ticks: -1, how: 0 }, crate::effects::Effect { id: 9, amplifier: 0, ticks: 77, how: 0 }], note: Some(((4, -60, -9), 512)), fed: true, dry: 40, hive: None, out: 0, stung: 0, voice: None, mannequin: None, ..Mind::default() };
        assert_eq!(Mind::from_text("5,1,-1+9,0,77/4,-60,-9,512/1/40/-/0/0/-"), mind, "as an older Titan wrote it");
        assert_eq!(Mind::default().to_text(Kind::Pig), "-");
        let shared = flat_with_a_player();
        let mut rng = Rng(4);
        for (kind, mind) in [(Kind::Allay, Mind { fed: false, dry: 0, ..mind.clone() }), (Kind::Dolphin, Mind { note: None, ..mind.clone() }), (Kind::Bee, Mind { fed: false, dry: 0, note: None, hive: Some((3, -58, -7)), out: 33, stung: 600, ..mind })] {
            let mind = Mind { yaw: Some(90.0), ..mind };
            let mut m = make(&shared, kind, (0.5, -60.0, 0.5), Some((0, 0)), &mut rng);
            mind.clone().put(&mut m);
            let kept = Kept::of(&m);
            assert_eq!(kept.mind, mind);
            // Through `creatures.txt`, and as the game writes it.
            let (state, again) = (Mobs::default(), Mobs::default());
            state.state().away.insert((0, 0), vec![kept.clone()]);
            again.state().read_text(&state.state().to_text());
            assert_eq!(again.state().away[&(0, 0)][0].mind, mind);
            assert_eq!(Kept::from_game(&kept.to_game(), &mut rng).unwrap().mind, mind);
        }
    }

    #[test]
    fn creatures_float_up_and_sink_softly_under_effects() {
        let shared = flat_with_a_player();
        let mut rng = Rng(3);
        let mut fall = |effect: Option<u8>, from: f64, ticks: usize| {
            let mut m = pig((0.5, from, 0.5));
            m.wait = 10_000;
            m.view.under = effect.map(|id| crate::effects::Effect { id, amplifier: 0, ticks: -1, how: 0 }).into_iter().collect();
            for _ in 0..ticks {
                step(&shared, &mut m, &mut rng);
            }
            (m.pos.1, m.harm)
        };
        assert!(fall(None, -45.0, 60).1 > 5.0, "a fall hurts");
        // Slow falling: about half a block a tick at the most, and landing is soft.
        let (y, harm) = fall(Some(crate::effects::id::SLOW_FALLING), -45.0, 60);
        assert!((-58.0..-46.0).contains(&y) && harm == 0.0, "{y} {harm}");
        assert_eq!(fall(Some(crate::effects::id::SLOW_FALLING), -45.0, 400), (-60.0, 0.0));
        // Levitation settles at the game's near enough 0.9 blocks a second.
        let (y, harm) = fall(Some(crate::effects::id::LEVITATION), -60.0, 100);
        assert!((-57.0..-55.0).contains(&y) && harm == 0.0, "{y} {harm}");
    }

    #[test]
    fn swimmers_bats_and_vexes_go_at_the_games_pace() {
        let shared = flat_with_a_player();
        let blocks = shared.world.blocks();
        let water = blocks.state_of("water").unwrap();
        for (x, y, z) in (0..30).flat_map(|x| (-60..-56).flat_map(move |y| (0..3).map(move |z| (x, y, z)))) {
            shared.world.set_block((x, y, z), water, |_| {}).unwrap();
        }
        let mut rng = Rng(8);
        let mut fastest = |kind: Kind, hunting: bool, goal: Option<f64>| {
            let mut m = make(&shared, kind, (1.5, -58.5, 1.5), Some((0, 0)), &mut rng);
            m.view.ways.hangs = false;
            let mut top = 0.0f64;
            for _ in 0..60 {
                if let Some(x) = goal {
                    (m.target, m.high, m.hunting) = (Some((x, 1.5)), -59.0, hunting);
                }
                let at = m.pos;
                step(&shared, &mut m, &mut rng);
                top = top.max((m.pos.0 - at.0).hypot(m.pos.2 - at.2));
            }
            top
        };
        let cod = fastest(Kind::Cod, false, Some(28.5));
        let guardian = fastest(Kind::Guardian, false, Some(28.5));
        let axolotl = fastest(Kind::Axolotl, true, Some(28.5));
        assert!((0.06..0.08).contains(&cod) && (0.4..0.51).contains(&guardian) && (0.3..0.37).contains(&axolotl), "{cod} {guardian} {axolotl}");
        let vex = fastest(Kind::Vex, true, Some(300.0));
        let bat = fastest(Kind::Bat, false, None);
        assert!((0.45..0.6).contains(&vex) && (0.15..0.45).contains(&bat), "{vex} {bat}");
    }

    #[test]
    fn a_path_goes_round_a_wall_and_gives_up_when_boxed_in() {
        let shared = flat();
        // A wall two high across the way, with a gap at the far end.
        for z in -3..=1 {
            for y in [-60, -59] {
                shared.world.set_block((2, y, z), 1, |_| {}).unwrap();
            }
        }
        let walker = |pos: (f64, f64, f64)| walker_of(&shared, &pig(pos));
        let (path, reached) = pathfind::find(&shared, &pathfind::Walker { on_ground: true, ..walker((0.5, -60.0, 0.5)) }, (4, -60, 0), 0).expect("a way round");
        assert!(reached, "{path:?}");
        assert!(path.iter().all(|c| c.0 != 2 || c.2 > 1 || c.2 < -3), "it does not walk through the wall: {path:?}");
        assert!(path.len() > 6 && path[0] == (4, -60, 0) && *path.last().unwrap() == (0, -60, 0), "{path:?}");
        // Boxed in on all sides: it gets no nearer than where it is.
        for (x, z) in [(11, 10), (9, 10), (10, 11), (10, 9)] {
            for y in [-60, -59] {
                shared.world.set_block((x, y, z), 1, |_| {}).unwrap();
            }
        }
        let (path, reached) = pathfind::find(&shared, &pathfind::Walker { on_ground: true, ..walker((10.5, -60.0, 10.5)) }, (14, -60, 10), 0).unwrap();
        assert!(!reached && path == [(10, -60, 10)], "{path:?}");
    }

    #[test]
    fn kept_creatures_go_into_the_games_entity_files_and_come_back_from_them() {
        let dir = std::env::temp_dir().join(format!("titan-entities-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let farmer = crate::trades::PROFESSIONS.iter().position(|p| *p == "farmer").unwrap() as u8;
        let owner = Uuid::from_u128(77);
        let mobs = Mobs::default();
        {
            let mut state = mobs.state();
            let trader = crate::trades::Trader::at_level(farmer, 3, &mut |n| n - 1, &mut crate::trades::Plains);
            let villager = Kept { pack: None, lead: None, kind: Kind::Villager, pos: (40.5, 70.0, 50.5), health: 18.0, look: 3, trader: Some(Box::new(trader)), saddled: false, sheared: false, tamed: false, owner: None, bed: None, work: None, gear: Vec::new(), carry: None, baby: 0, name: None, collar: RED, uuid: Uuid::nil(), marks: Marks::default(), mind: Mind::default() };
            let wolf = Kept { pack: None, lead: None, kind: Kind::Wolf, pos: (-600.5, 64.0, 9.5), health: 8.0, look: 2, trader: None, saddled: false, sheared: false, tamed: true, owner: Some(owner), bed: None, work: None, gear: Vec::new(), carry: None, baby: 1200, name: None, collar: RED, uuid: Uuid::nil(), marks: Marks::default(), mind: Mind::default() };
            state.away.entry((2, 3)).or_default().push(villager);
            state.away.entry((-38, 0)).or_default().push(wolf);
            let horse = Kept { pack: None, lead: None, kind: Kind::Horse, pos: (44.5, 70.0, 50.5), health: 25.0, look: 258, trader: None, saddled: true, sheared: false, tamed: true, owner: Some(owner), bed: None, work: None, gear: vec![(6, "iron_horse_armor").into()], carry: None, baby: 0, name: None, collar: RED, uuid: Uuid::nil(), marks: Marks::default(), mind: Mind::default() };
            let sheep = Kept { pack: None, lead: None, kind: Kind::Sheep, pos: (46.5, 70.0, 50.5), health: 8.0, look: 14, trader: None, saddled: false, sheared: true, tamed: false, owner: None, bed: None, work: None, gear: Vec::new(), carry: None, baby: 0, name: None, collar: RED, uuid: Uuid::nil(), marks: Marks::default(), mind: Mind::default() };
            state.away.entry((2, 3)).or_default().extend([horse, sheep]);
        }
        mobs.save_for_the_game(&dir, Vec::new()).unwrap();
        assert!(crate::layout::land(&dir).join("entities").join("r.0.0.mca").exists() && crate::layout::land(&dir).join("entities").join("r.-2.0.mca").exists());
        if let Ok(keep) = std::env::var("KEEP_ENTITIES") {
            std::fs::copy(crate::layout::land(&dir).join("entities").join("r.0.0.mca"), keep).unwrap();
        }
        // A world from the game or Paper: no creatures.txt, only the game's files.
        let back = Mobs::default();
        back.load(&dir);
        let state = back.state();
        let all: Vec<&Kept> = state.away.values().flatten().collect();
        let villager = all.iter().find(|k| k.kind == Kind::Villager).unwrap();
        assert_eq!((villager.pos, villager.look, villager.health), ((40.5, 70.0, 50.5), 3, 18.0));
        let trader = villager.trader.as_ref().unwrap();
        assert_eq!((trader.profession, trader.level), (farmer, 3));
        let wolf = all.iter().find(|k| k.kind == Kind::Wolf).unwrap();
        assert_eq!((wolf.owner, wolf.tamed, wolf.baby), (Some(owner), true, 1200));
        drop(state);
        // Writing again with nothing changed leaves the files alone.
        let before = std::fs::metadata(crate::layout::land(&dir).join("entities").join("r.0.0.mca")).unwrap().modified().unwrap();
        std::thread::sleep(std::time::Duration::from_millis(20));
        mobs.save_for_the_game(&dir, Vec::new()).unwrap();
        assert_eq!(std::fs::metadata(crate::layout::land(&dir).join("entities").join("r.0.0.mca")).unwrap().modified().unwrap(), before);
        let _ = std::fs::remove_dir_all(&dir);
    }


    #[test]
    fn people_and_golems_are_kept_wherever_they_came_from() {
        let shared = flat_with_a_player();
        let mut rng = Rng(3);
        // (Out of an egg, or born, or built: none of a structure.)
        let kinds = [Kind::Villager, Kind::SnowGolem, Kind::CopperGolem, Kind::IronGolem, Kind::WanderingTrader, Kind::Allay, Kind::Shulker, Kind::Warden];
        let mut all: Vec<Mob> = kinds.iter().map(|k| make(&shared, *k, (300.5, -60.0, 300.5), None, &mut rng)).collect();
        let mut curing = make(&shared, Kind::ZombieVillager, (300.5, -60.0, 300.5), None, &mut rng);
        (curing.curing, curing.curer) = (3000, Some(Uuid::from_u128(7)));
        all.push(curing);
        // These may go: a hoglin nobody fed, a fish and a stray cat.
        all.extend([Kind::Hoglin, Kind::Cod, Kind::Cat].map(|k| make(&shared, k, (300.5, -60.0, 300.5), None, &mut rng)));
        shared.mobs.state().list.extend(all);
        shared.mobs.tick(&shared, 1);
        let mut state = shared.mobs.state();
        assert!(state.list.is_empty());
        let kept: Vec<Kind> = state.away.values().flatten().map(|k| k.kind).collect();
        assert_eq!(kept[..8], kinds);
        assert_eq!(kept[8..], [Kind::ZombieVillager]);
        // The cure goes on when it is back, from the world's files as well.
        let cured = state.away.values().flatten().find(|k| k.kind == Kind::ZombieVillager).unwrap().to_game();
        let again = Kept::from_game(&cured, &mut rng).expect("kept in the file");
        assert_eq!((again.mind.curing, again.mind.curer), (3000, Some(Uuid::from_u128(7))));
        assert!(wake(&shared, &mut state, (18, 18)));
        assert_eq!(state.list.len(), 9);
    }

    #[test]
    fn wild_animals_are_kept_where_they_are_left_and_monsters_are_not() {
        let shared = flat_with_a_player();
        let mut rng = Rng(3);
        let pig = make(&shared, Kind::Pig, (300.5, -60.0, 300.5), None, &mut rng);
        let zombie = make(&shared, Kind::Zombie, (-300.5, -60.0, 300.5), None, &mut rng);
        shared.mobs.state().list.extend([pig, zombie]);
        shared.mobs.tick(&shared, 1);
        let state = shared.mobs.state();
        assert!(state.list.is_empty(), "both too far from the player to stay");
        let kept: Vec<Kind> = state.away.values().flatten().map(|k| k.kind).collect();
        assert_eq!(kept, [Kind::Pig], "the pig is kept where it was, as the game keeps animals");
        assert!(state.away.contains_key(&(18, 18)));
        assert!(state.to_text().contains("C 18 18 pig"), "and saved");
    }

    #[test]
    fn a_pets_owner_hears_how_it_died() {
        use titan_protocol::text::TextPart;
        let shared = flat_with_a_player();
        let mut rng = Rng(3);
        let owner = Uuid::from_u128(1);
        let mut wolf = make(&shared, Kind::Wolf, (12.5, -60.0, 14.5), None, &mut rng);
        (wolf.tamed, wolf.owner, wolf.name, wolf.health, wolf.harm) = (true, Some(owner), Some("Rex".to_owned()), 1.0, 5.0);
        let mut cat = make(&shared, Kind::Cat, (14.5, -60.0, 12.5), None, &mut rng);
        (cat.tamed, cat.owner, cat.health) = (true, Some(owner), 1.0);
        let stray = make(&shared, Kind::Wolf, (10.5, -60.0, 12.5), None, &mut rng);
        let (cat_id, stray_id) = (cat.id, stray.id);
        shared.mobs.state().list.extend([wolf, cat, stray]);
        // A fall for the wolf, a player's blow for the cat, and one for the wolf nobody owns.
        shared.mobs.tick(&shared, 1);
        let by = (Uuid::from_u128(1), 99);
        let stick = crate::menu::Stack::new(crate::drops::item_named("stick").unwrap(), 1);
        shared.mobs.attack_with(&shared, (13.5, -60.0, 12.5), by, cat_id, 5.0, &stick, 0.0, 0.0);
        shared.mobs.state().list.iter_mut().find(|m| m.id == stray_id).unwrap().health = 1.0;
        shared.mobs.attack_with(&shared, (11.0, -60.0, 12.5), by, stray_id, 5.0, &stick, 0.0, 0.0);
        let told = shared.mobs.take_obituaries();
        assert_eq!(told, vec![(owner, TextPart::Plain("Rex".to_owned()), "fall", None), (owner, TextPart::Key("entity.minecraft.cat".to_owned()), "player_attack", Some(99))]);
        let (key, args) = crate::play::death_message_of(&shared, told[0].1.clone(), told[0].2, told[0].3);
        assert_eq!((key.as_str(), args), ("death.fell.accident.generic", vec![TextPart::Plain("Rex".to_owned())]));
        assert_eq!(crate::play::death_message_of(&shared, told[1].1.clone(), told[1].2, told[1].3).1[1], TextPart::Plain("Near".to_owned()), "killed by the player, by name");
    }

    #[test]
    fn young_get_their_parents_colours_mixed_as_the_game_mixes_them() {
        let mut rng = Rng(5);
        let colour = |name: &str| COLOURS.iter().position(|c| *c == name).unwrap() as u8;
        assert_eq!(mixed_colour(colour("red"), colour("yellow"), &mut rng), colour("orange"));
        assert_eq!(mixed_colour(colour("white"), colour("blue"), &mut rng), colour("light_blue"));
        assert_eq!(mixed_colour(colour("pink"), colour("purple"), &mut rng), colour("magenta"));
        // No dye is crafted from these two: one or the other, as it falls.
        let picks: std::collections::BTreeSet<u8> = (0..40).map(|_| mixed_colour(colour("red"), colour("blue") + 1, &mut rng)).collect();
        assert_eq!(picks, [colour("red"), colour("brown")].into_iter().collect());
    }

    #[test]
    fn named_creatures_and_dyed_collars_are_shown_kept_and_saved() {
        let shared = flat_with_a_player();
        let mut rng = Rng(3);
        let owner = Uuid::from_u128(9);
        let zombie = make(&shared, Kind::Zombie, (-300.5, -60.0, 300.5), None, &mut rng);
        let mut wolf = make(&shared, Kind::Wolf, (2.5, -60.0, 2.5), None, &mut rng);
        (wolf.tamed, wolf.owner) = (true, Some(owner));
        let (zombie_id, wolf_id) = (zombie.id, wolf.id);
        shared.mobs.state().list.extend([zombie, wolf]);
        assert!(shared.mobs.name(&shared, zombie_id, "Old Bones".to_owned()));
        // Only the owner dyes a pet's collar, and not with the colour it has.
        assert!(!shared.mobs.dye(&shared, wolf_id, Uuid::from_u128(5), "blue_dye"), "not theirs");
        assert!(!shared.mobs.dye(&shared, wolf_id, owner, "red_dye"), "red already");
        assert!(shared.mobs.dye(&shared, wolf_id, owner, "blue_dye"));
        {
            let state = shared.mobs.state();
            let wolf = state.list.iter().find(|m| m.id == wolf_id).unwrap();
            assert_eq!(wolf.collar, 11);
            assert!(variety_data(wolf).contains(&DataEntry::Int(21, 11)), "the collar shown");
            let zombie = state.list.iter().find(|m| m.id == zombie_id).unwrap();
            assert!(variety_data(zombie).contains(&DataEntry::Name(Some("Old Bones".to_owned()))), "the name shown");
        }
        // A named monster far from everyone is kept, not let go.
        shared.mobs.tick(&shared, 1);
        let text = {
            let state = shared.mobs.state();
            let kept = state.away.values().flatten().find(|k| k.kind == Kind::Zombie).expect("kept");
            assert_eq!(kept.name.as_deref(), Some("Old Bones"));
            state.to_text()
        };
        let mut back = State { bells: Vec::new(), knots: Default::default(), list: Vec::new(), rng: Rng(9), peopled: Default::default(), settled: Default::default(), away: Default::default(), spawners: Default::default(), trials: Default::default(), claimed: Default::default(), beds: Default::default(), awake: Default::default(), visits: (24_000, 25), patrol: 12_000, phantoms: 0, callers: Default::default(), ready: Default::default(), asked: Default::default(), queue: Vec::new(), foes: Default::default(), hearts: Default::default(), resin_wait: Default::default(), lovers: Default::default(), earned: Vec::new(), obituaries: Vec::new(), fangs: Vec::new() };
        back.read_text(&text);
        let zombie = back.away.values().flatten().find(|k| k.kind == Kind::Zombie).unwrap().clone();
        assert_eq!(zombie.name.as_deref(), Some("Old Bones"), "the name, spaces and all, read back");
        // And in the game's files: the name and collar, and a named creature is taken in
        // even with nothing else marking it to stay.
        let wolf = Kept { pack: None, lead: None, kind: Kind::Wolf, pos: (3.5, 70.0, 1.5), health: 20.0, look: 3, trader: None, saddled: false, sheared: false, tamed: true, owner: Some(owner), bed: None, work: None, gear: Vec::new(), carry: None, baby: 0, name: Some("Rex".to_owned()), collar: 11, uuid: Uuid::nil(), marks: Marks::default(), mind: Mind::default() };
        let mut rng = Rng(1);
        let tag = wolf.to_game();
        assert_eq!(tag.get("CollarColor"), Some(&crate::nbt::Tag::Byte(11)));
        let back = Kept::from_game(&tag, &mut rng).unwrap();
        assert_eq!((back.name.as_deref(), back.collar), (Some("Rex"), 11));
        let crate::nbt::Tag::Compound(mut fields) = zombie.to_game() else { panic!() };
        fields.retain(|(k, _)| k != "PersistenceRequired");
        assert!(Kept::from_game(&crate::nbt::Tag::Compound(fields), &mut rng).is_some_and(|k| k.name.as_deref() == Some("Old Bones")));
    }


    /// Creatures put away are back as soon as players are as near as they would have stayed for.
    #[test]
    fn creatures_far_off_are_back_without_walking_up_to_them() {
        let shared = flat_with_a_player();
        let kept = |x: f64| {
            shared.mobs.summon(&shared, "cow", (x, -60.0, 12.0));
            let m = shared.mobs.state().list.pop().unwrap();
            shared.world.block_at(cell(x), -60, 12);
            shared.mobs.state().put_away(&m);
        };
        kept(112.5);
        kept(212.5);
        assert_eq!(shared.mobs.state().away.len(), 2);
        shared.mobs.tick(&shared, PEOPLE_EVERY);
        let state = shared.mobs.state();
        assert_eq!(state.list.iter().map(|m| cell(m.pos.0) / 100).collect::<Vec<_>>(), [1], "the near one only");
        assert_eq!(state.away.len(), 1);
    }

    /// A creature that becomes another keeps its name, and an allay has no chest to leave.
    #[test]
    fn shorn_and_cured_creatures_keep_their_names() {
        let shared = flat_with_a_player();
        let put = |kind: &str, z: f64| {
            shared.mobs.summon(&shared, kind, (14.5, -60.0, z));
            let id = shared.mobs.state().list.last().unwrap().id;
            shared.mobs.with(id, |m| (m.name, m.baby) = (Some(kind.to_owned()), 0));
            id
        };
        let named = |name: &str| shared.mobs.state().list.iter().find(|m| m.name.as_deref() == Some(name)).map(|m| m.kind);
        let cow = put("mooshroom", 4.5);
        shared.mobs.with(cow, |m| m.health = 3.0);
        assert!(shared.mobs.shear(&shared, cow));
        assert_eq!(named("mooshroom"), Some(Kind::Cow));
        let ill = put("zombie_villager", 9.5);
        shared.mobs.with(ill, |m| (m.curing, m.marks.set) = (2, m.marks.set | NAME_SHOWN));
        for t in 1..=5 {
            shared.mobs.tick(&shared, t);
        }
        assert_eq!(named("zombie_villager"), Some(Kind::Villager));
        assert!(shared.mobs.state().list.iter().any(|m| m.kind == Kind::Villager && m.marks.has(NAME_SHOWN)));
        let allay = put("allay", 14.5);
        let dirt = crate::drops::item_named("dirt").unwrap();
        shared.mobs.with(allay, |m| m.pack = Some(vec![crate::drops::stack_of(dirt, 2)]));
        let _ = shared.drops.swept();
        shared.mobs.struck(&shared, allay, &Wound { from: (14.5, -60.0, 14.5), by: None, cause: "generic_kill", damage: 5000.0, reach: f64::MAX, push: 0.0, weapon: None, direct: None, other: None });
        assert_eq!(shared.drops.swept().iter().filter_map(|s| crate::container::item_of(s)).collect::<Vec<_>>(), [dirt]);
    }

    /// The wither's star falls when it dies, its birth and drowning do it no harm.
    #[test]
    fn a_wither_leaves_its_star_and_is_not_hurt_by_its_own_blast() {
        let shared = flat_with_a_player();
        shared.mobs.summon(&shared, "wither", (30.5, -60.0, 12.0));
        let id = shared.mobs.state().list[0].id;
        shared.mobs.with(id, |m| m.health = 200.0);
        crate::explosion::explode_as(&shared, (30.5, -57.0, 12.0), 7.0, crate::explosion::By::Monster, crate::explosion::Setter::Creature(id), "wither");
        let wound = |cause, damage| Wound { from: (30.5, -60.0, 12.0), by: Some((Uuid::from_u128(1), 99)), cause, damage, reach: f64::MAX, push: 0.0, weapon: None, direct: None, other: None };
        shared.mobs.struck(&shared, id, &wound("drown", 50.0));
        assert_eq!(shared.mobs.with(id, |m| m.health), Some(200.0));
        shared.mobs.with(id, |m| m.charge = 0);
        shared.mobs.struck(&shared, id, &wound("player_attack", 5000.0));
        for t in 1..60 {
            shared.mobs.tick(&shared, t);
        }
        assert!(shared.mobs.with(id, |_| ()).is_none(), "dead and gone");
        let star = crate::drops::item_named("nether_star");
        assert!(shared.drops.swept().iter().any(|d| crate::container::item_of(d) == star), "its star");
    }

    #[test]
    fn the_creatures_of_the_nether_are_saved_in_its_folder_and_come_back() {
        let dir = std::env::temp_dir().join(format!("titan-nether-mobs-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let config = crate::config::Config { world_dir: dir.clone(), world_type: "flat".to_owned(), online_mode: false, plugins: false, ..Default::default() };
        let overworld = Shared::new(config.clone(), Default::default()).unwrap().with_nether().unwrap();
        let nether = overworld.other().unwrap();
        let strider = Kept { pack: None, lead: None, kind: Kind::Strider, pos: (20.5, 40.0, 20.5), health: 15.0, look: 2, trader: None, saddled: true, sheared: false, tamed: false, owner: None, bed: None, work: None, gear: Vec::new(), carry: None, baby: 0, name: None, collar: RED, uuid: Uuid::nil(), marks: Marks::default(), mind: Mind::default() };
        nether.mobs.state().away.entry((1, 1)).or_default().push(strider);
        let folder = nether.folder().unwrap();
        assert_eq!(folder, dir.join(crate::layout::NETHER));
        nether.mobs.save(&folder).unwrap();
        drop((nether, overworld));
        let overworld = Shared::new(config, Default::default()).unwrap().with_nether().unwrap();
        let nether = overworld.other().unwrap();
        assert!(nether.mobs.state().away.values().flatten().any(|k| k.kind == Kind::Strider && k.saddled), "the saddled strider is back");
        assert!(overworld.mobs.state().away.is_empty(), "and only in the nether");
        let _ = std::fs::remove_dir_all(&dir);
    }


    #[test]
    fn a_creatures_variety_gear_and_a_villagers_offers_go_to_the_game_and_back() {
        let mut roll = |n: usize| n - 1;
        let librarian = crate::trades::PROFESSIONS.iter().position(|p| *p == "librarian").unwrap() as u8;
        let mut trader = crate::trades::Trader::at_level(librarian, 2, &mut roll, &mut crate::trades::Plains);
        trader.offers[0].uses = 3;
        let villager = Kept { pack: None, lead: None, kind: Kind::Villager, pos: (1.5, 70.0, 1.5), health: 20.0, look: 4, trader: Some(Box::new(trader.clone())), saddled: false, sheared: false, tamed: false, owner: None, bed: None, work: None, gear: Vec::new(), carry: None, baby: 0, name: None, collar: RED, uuid: Uuid::nil(), marks: Marks::default(), mind: Mind::default() };
        let sheep = Kept { pack: None, lead: None, kind: Kind::Sheep, pos: (2.5, 70.0, 1.5), health: 8.0, look: 14, trader: None, saddled: false, sheared: true, tamed: false, owner: None, bed: None, work: None, gear: Vec::new(), carry: None, baby: 0, name: None, collar: RED, uuid: Uuid::nil(), marks: Marks::default(), mind: Mind::default() };
        let cat = Kept { pack: None, lead: None, kind: Kind::Cat, pos: (3.5, 70.0, 1.5), health: 10.0, look: 3, trader: None, saddled: false, sheared: false, tamed: true, owner: Some(Uuid::from_u128(9)), bed: None, work: None, gear: Vec::new(), carry: None, baby: 0, name: None, collar: RED, uuid: Uuid::nil(), marks: Marks::default(), mind: Mind::default() };
        let horse = Kept { pack: None, lead: None, kind: Kind::Horse, pos: (4.5, 70.0, 1.5), health: 25.0, look: 258, trader: None, saddled: true, sheared: false, tamed: true, owner: Some(Uuid::from_u128(9)), bed: None, work: None, gear: vec![(6, "iron_horse_armor").into()], carry: None, baby: 0, name: None, collar: RED, uuid: Uuid::nil(), marks: Marks::default(), mind: Mind::default() };
        let panda = Kept { pack: None, lead: None, kind: Kind::Panda, pos: (5.5, 70.0, 1.5), health: 20.0, look: 1 | 6 << 8, trader: None, saddled: false, sheared: false, tamed: false, owner: None, bed: None, work: None, gear: Vec::new(), carry: None, baby: 0, name: None, collar: RED, uuid: Uuid::nil(), marks: Marks::default(), mind: Mind::default() };
        let zombie = Kept { pack: None, lead: None, kind: Kind::Zombie, pos: (6.5, 70.0, 1.5), health: 20.0, look: 0, trader: None, saddled: false, sheared: false, tamed: false, owner: None, bed: None, work: None, gear: vec![(0, "iron_sword").into(), (5, "golden_helmet").into()], carry: None, baby: 0, name: None, collar: RED, uuid: Uuid::nil(), marks: Marks::default(), mind: Mind::default() };
        let mut rng = Rng(1);
        for k in [villager, sheep, cat, horse, panda] {
            let back = Kept::from_game(&crate::nbt::read_root(&crate::nbt::write_root(&k.to_game())).unwrap(), &mut rng).unwrap();
            assert_eq!((back.look, back.sheared, back.saddled, &back.gear), (k.look, k.sheared, k.saddled, &k.gear), "{:?}", k.kind);
            if let Some(t) = &k.trader {
                let b = back.trader.as_ref().unwrap();
                assert_eq!((b.level, b.offers.len(), b.offers[0].uses), (t.level, t.offers.len(), 3), "its own offers, not new ones");
                assert_eq!(b.offers.iter().map(|o| &o.trade.name).collect::<Vec<_>>(), t.offers.iter().map(|o| &o.trade.name).collect::<Vec<_>>());
                assert_eq!(b.offers[0].result, t.offers[0].result, "the enchanted book and all");
            }
        }
        // A monster with gear but nothing marking it to stay is not taken in from the game's files.
        let tag = zombie.to_game();
        assert!(Kept::from_game(&tag, &mut rng).is_some(), "ours are marked to stay");
    }

}
