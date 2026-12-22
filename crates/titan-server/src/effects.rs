//! Status effects and potions.
//!
//! A player's effects (speed, regeneration, poison and the rest) are kept
//! with their health, tick down, and do what the game's do: heal or hurt now
//! and then, make them hungry or fed, change how hard they hit and how much a
//! hit hurts them, and change how fast they walk (sent to their game as
//! attributes). Potions carry their kind on the item, as the game writes it;
//! drinking one, being hit by a splash, eating a golden apple and the like
//! give effects, and milk takes them all away.

use titan_protocol::packets::play::DataEntry;

use crate::nbt::Tag;
use crate::things::{self, Core, Fields, Keeper, Names, Thing};
use titan_protocol::WriteExt;

/// Every effect, by its id in the `minecraft:mob_effect` registry.
pub const EFFECTS: [&str; 41] = [
    "speed", "slowness", "haste", "mining_fatigue", "strength", "instant_health", "instant_damage", "jump_boost", "nausea", "regeneration", "resistance",
    "fire_resistance", "water_breathing", "invisibility", "blindness", "night_vision", "hunger", "weakness", "poison", "wither", "health_boost", "absorption",
    "saturation", "glowing", "levitation", "luck", "unluck", "slow_falling", "conduit_power", "dolphins_grace", "bad_omen", "hero_of_the_village", "darkness",
    "trial_omen", "raid_omen", "wind_charged", "weaving", "oozing", "infested", "breath_of_the_nautilus", "freezing",
];

pub mod id {
    pub const SPEED: u8 = 0;
    pub const BREATH_OF_THE_NAUTILUS: u8 = 39;
    pub const SLOWNESS: u8 = 1;
    pub const HASTE: u8 = 2;
    pub const MINING_FATIGUE: u8 = 3;
    pub const STRENGTH: u8 = 4;
    pub const INSTANT_HEALTH: u8 = 5;
    pub const INSTANT_DAMAGE: u8 = 6;
    pub const REGENERATION: u8 = 9;
    pub const RESISTANCE: u8 = 10;
    pub const FIRE_RESISTANCE: u8 = 11;
    pub const HUNGER: u8 = 16;
    pub const WEAKNESS: u8 = 17;
    pub const POISON: u8 = 18;
    pub const WITHER: u8 = 19;
    pub const HEALTH_BOOST: u8 = 20;
    pub const ABSORPTION: u8 = 21;
    pub const SATURATION: u8 = 22;
    pub const JUMP_BOOST: u8 = 7;
    pub const LEVITATION: u8 = 24;
    pub const LUCK: u8 = 25;
    pub const UNLUCK: u8 = 26;
    pub const SLOW_FALLING: u8 = 27;
    pub const BLINDNESS: u8 = 14;
    pub const INVISIBILITY: u8 = 13;
    pub const FREEZING: u8 = 40;
    pub const GLOWING: u8 = 23;
}

/// Every potion, by its id in the `minecraft:potion` registry, with what it
/// gives: (effect, ticks, amplifier).
/// A potion: its name and what it gives, (effect, ticks, amplifier) each.
pub type Potion = (&'static str, &'static [(u8, i32, u8)]);

pub const POTIONS: [Potion; 48] = [
    ("water", &[]),
    ("mundane", &[]),
    ("thick", &[]),
    ("awkward", &[]),
    ("night_vision", &[(15, 3600, 0)]),
    ("long_night_vision", &[(15, 9600, 0)]),
    ("invisibility", &[(13, 3600, 0)]),
    ("long_invisibility", &[(13, 9600, 0)]),
    ("leaping", &[(7, 3600, 0)]),
    ("long_leaping", &[(7, 9600, 0)]),
    ("strong_leaping", &[(7, 1800, 1)]),
    ("fire_resistance", &[(11, 3600, 0)]),
    ("long_fire_resistance", &[(11, 9600, 0)]),
    ("swiftness", &[(0, 3600, 0)]),
    ("long_swiftness", &[(0, 9600, 0)]),
    ("strong_swiftness", &[(0, 1800, 1)]),
    ("slowness", &[(1, 1800, 0)]),
    ("long_slowness", &[(1, 4800, 0)]),
    ("strong_slowness", &[(1, 400, 3)]),
    ("turtle_master", &[(1, 400, 3), (10, 400, 2)]),
    ("long_turtle_master", &[(1, 800, 3), (10, 800, 2)]),
    ("strong_turtle_master", &[(1, 400, 5), (10, 400, 3)]),
    ("water_breathing", &[(12, 3600, 0)]),
    ("long_water_breathing", &[(12, 9600, 0)]),
    ("healing", &[(5, 1, 0)]),
    ("strong_healing", &[(5, 1, 1)]),
    ("harming", &[(6, 1, 0)]),
    ("strong_harming", &[(6, 1, 1)]),
    ("poison", &[(18, 900, 0)]),
    ("long_poison", &[(18, 1800, 0)]),
    ("strong_poison", &[(18, 432, 1)]),
    ("regeneration", &[(9, 900, 0)]),
    ("long_regeneration", &[(9, 1800, 0)]),
    ("strong_regeneration", &[(9, 450, 1)]),
    ("strength", &[(4, 3600, 0)]),
    ("long_strength", &[(4, 9600, 0)]),
    ("strong_strength", &[(4, 1800, 1)]),
    ("weakness", &[(17, 1800, 0)]),
    ("long_weakness", &[(17, 4800, 0)]),
    ("luck", &[(25, 6000, 0)]),
    ("slow_falling", &[(27, 1800, 0)]),
    ("long_slow_falling", &[(27, 4800, 0)]),
    ("wind_charged", &[(35, 3600, 0)]),
    ("weaving", &[(36, 3600, 0)]),
    ("oozing", &[(37, 3600, 0)]),
    ("infested", &[(38, 3600, 0)]),
    ("freezing", &[(40, 900, 0)]),
    ("long_freezing", &[(40, 1800, 0)]),
];

/// The `potion_contents` item component's id.
const POTION_CONTENTS: u32 = 54;

pub fn effect_id(name: &str) -> Option<u8> {
    let name = name.strip_prefix("minecraft:").unwrap_or(name);
    EFFECTS.iter().position(|e| *e == name).map(|i| i as u8)
}

pub fn effect_name(id: u8) -> Option<&'static str> {
    EFFECTS.get(usize::from(id)).copied()
}

/// The potions, by number.
pub fn potion_names() -> impl Iterator<Item = &'static str> {
    POTIONS.iter().map(|p| p.0)
}

pub fn potion_id(name: &str) -> Option<u32> {
    let name = name.strip_prefix("minecraft:").unwrap_or(name);
    POTIONS.iter().position(|p| p.0 == name).map(|i| i as u32)
}

fn read_varint(bytes: &[u8], at: &mut usize) -> Option<u32> {
    let mut value = 0u32;
    for i in 0..5 {
        let b = *bytes.get(*at)?;
        *at += 1;
        value |= u32::from(b & 0x7F) << (7 * i);
        if b & 0x80 == 0 {
            return Some(value);
        }
    }
    None
}

/// A stack of one potion-like item (`potion`, `splash_potion`, `lingering_potion`
/// or `tipped_arrow`) of the potion `potion`, as the client writes stacks.
pub fn is_water(stack: &crate::menu::Stack) -> bool {
    potion_of(&stack.to_raw()).and_then(|(_, p)| POTIONS.get(p as usize)).is_some_and(|p| p.0 == "water")
}

/// A potion of some kind.
pub fn potion_stack(item: &str, potion: &str, count: u32) -> Option<Vec<u8>> {
    let item = crate::drops::item_named(item)?;
    let potion = potion_id(potion)?;
    let mut out = Vec::new();
    out.write_varint(count as i32);
    out.write_varint(item);
    out.write_varint(1); // one component added
    out.write_varint(0); // none taken away
    out.extend_from_slice(&potion_component(potion));
    Some(out)
}

/// The `potion_contents` component of the potion numbered `potion`: its id, then its value.
pub fn potion_component(potion: u32) -> Vec<u8> {
    let mut out = Vec::new();
    out.write_varint(POTION_CONTENTS as i32);
    out.write_bool(true);
    out.write_varint(potion as i32);
    out.write_bool(false); // no colour of its own
    out.write_varint(0); // no effects of its own
    out.write_bool(false); // no name of its own
    out
}

/// The item and potion of a stack, if it carries a potion.
pub fn potion_of(stack: &[u8]) -> Option<(i32, u32)> {
    let mut at = 0;
    let count = read_varint(stack, &mut at)?;
    if count == 0 {
        return None;
    }
    let item = read_varint(stack, &mut at)? as i32;
    let added = read_varint(stack, &mut at)?;
    let _removed = read_varint(stack, &mut at)?;
    // Only the potion is understood; it comes first when it is there.
    if added == 0 || read_varint(stack, &mut at)? != POTION_CONTENTS {
        return None;
    }
    let has = *stack.get(at)? != 0;
    at += 1;
    if has { Some((item, read_varint(stack, &mut at)?)) } else { None }
}

/// What the potion in a stack gives.
pub fn effects_of_stack(stack: &[u8]) -> Vec<Effect> {
    potion_of(stack).map_or_else(Vec::new, |(_, p)| effects_of(p))
}

/// What a potion gives.
pub fn effects_of(potion: u32) -> Vec<Effect> {
    POTIONS.get(potion as usize).map_or_else(Vec::new, |p| p.1.iter().map(|&(id, ticks, amp)| Effect { id, amplifier: amp, ticks }).collect())
}

pub fn potion_name(potion: u32) -> Option<&'static str> {
    POTIONS.get(potion as usize).map(|p| p.0)
}

/// The potion's colour, for the splash it makes (`PotionContents.getColor`).
pub fn potion_colour(potion: u32) -> i32 {
    colour_of(&effects_of(potion))
}

/// The colour of effects together.
pub fn colour_of(effects: &[Effect]) -> i32 {
    const COLOURS: [(u8, i32); 22] = [
        (0, 3402751), (1, 9154528), (4, 16762624), (5, 16262179), (6, 11101546), (7, 16646020), (9, 13458603), (10, 9520880), (11, 16750848), (12, 10017472),
        (13, 0xF6F6F6), (15, 12779366), (17, 0x484D48), (18, 8889187), (25, 5882118), (27, 15978425), (35, 12438015), (36, 7891290), (37, 6087250), (38, 9214860),
        (40, 0xADD8E6), (24, 0xCEFFFF),
    ];
    if effects.is_empty() {
        return 0x385DC6;
    }
    let (mut r, mut g, mut b, mut n) = (0i32, 0i32, 0i32, 0i32);
    for e in effects {
        let c = COLOURS.iter().find(|c| c.0 == e.id).map_or(0x385DC6, |c| c.1);
        let weight = i32::from(e.amplifier) + 1;
        r += ((c >> 16) & 0xFF) * weight;
        g += ((c >> 8) & 0xFF) * weight;
        b += (c & 0xFF) * weight;
        n += weight;
    }
    ((r / n) << 16) | ((g / n) << 8) | (b / n)
}

/// One effect: which, how strong (0 for level I) and how many ticks are left (-1: for ever).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Effect {
    pub id: u8,
    pub amplifier: u8,
    pub ticks: i32,
}

/// Not an effect: so many points of health (its ticks) for a player, at once.
pub const HEAL: u8 = 254;

impl Effect {
    pub fn to_nbt(self) -> Option<Tag> {
        Some(crate::nbt::compound([("id", Tag::String(format!("minecraft:{}", effect_name(self.id)?))), ("amplifier", Tag::Byte(self.amplifier as i8)), ("duration", Tag::Int(self.ticks)), ("show_icon", Tag::Byte(1))]))
    }

    pub fn from_nbt(tag: &Tag) -> Option<Self> {
        let whole = |key: &str| tag.get(key).and_then(crate::script::snbt::number).unwrap_or(0.0) as i32;
        Some(Self { id: effect_id(tag.get("id")?.as_str()?)?, amplifier: whole("amplifier") as u8, ticks: whole("duration") })
    }
}

/// What a tick of effects did to the player.
#[derive(Default, Debug, PartialEq)]
pub struct Outcome {
    pub heal: f32,
    /// Damage that cannot kill (poison) and that can (wither, harming).
    pub poison: f32,
    pub harm: f32,
    pub exhaustion: f32,
    pub food: i32,
    /// Effects that ran out (to tell the client).
    pub ended: Vec<u8>,
}

/// A player's effects.
#[derive(Default, Debug, Clone)]
pub struct Active {
    list: Vec<Effect>,
    /// Ticks the player has had each effect, for the ones that act now and then.
    age: u64,
}

impl Active {
    pub fn list(&self) -> &[Effect] {
        &self.list
    }

    pub fn amplifier(&self, id: u8) -> Option<u8> {
        self.list.iter().find(|e| e.id == id).map(|e| e.amplifier)
    }

    pub fn has(&self, id: u8) -> bool {
        self.list.iter().any(|e| e.id == id)
    }

    /// Takes on an effect as the game does: a stronger one replaces a weaker,
    /// a longer one of the same strength a shorter. Instant ones act at once
    /// and are not kept. Returns whether it is now in force (to tell the client).
    pub fn add(&mut self, effect: Effect, out: &mut Outcome) -> bool {
        match effect.id {
            HEAL => {
                out.heal += effect.ticks as f32;
                return false;
            }
            id::INSTANT_HEALTH => {
                out.heal += (4 << effect.amplifier.min(10)) as f32;
                return false;
            }
            id::INSTANT_DAMAGE => {
                out.harm += (6 << effect.amplifier.min(10)) as f32;
                return false;
            }
            id::SATURATION if effect.ticks <= 1 => {
                out.food += i32::from(effect.amplifier) + 1;
                return false;
            }
            _ => {}
        }
        match self.list.iter_mut().find(|e| e.id == effect.id) {
            Some(e) if effect.amplifier > e.amplifier || (effect.amplifier == e.amplifier && (effect.ticks > e.ticks || effect.ticks < 0)) => *e = effect,
            Some(_) => return false,
            None => self.list.push(effect),
        }
        true
    }

    /// One effect gone. Returns whether it was there.
    pub fn remove(&mut self, id: u8) -> bool {
        let before = self.list.len();
        self.list.retain(|e| e.id != id);
        self.list.len() != before
    }

    /// Every effect gone (milk, death). Returns those that were there.
    pub fn clear(&mut self) -> Vec<u8> {
        self.list.drain(..).map(|e| e.id).collect()
    }

    /// `ticks` ticks pass.
    pub fn tick(&mut self, ticks: u32, out: &mut Outcome) {
        for _ in 0..ticks {
            self.age += 1;
            for e in &self.list {
                let every = |base: u64| (base >> e.amplifier.min(5)).max(1);
                match e.id {
                    id::REGENERATION if self.age % every(50) == 0 => out.heal += 1.0,
                    id::POISON if self.age % every(25) == 0 => out.poison += 1.0,
                    id::WITHER if self.age % every(40) == 0 => out.harm += 1.0,
                    id::HUNGER => out.exhaustion += 0.005 * f32::from(e.amplifier + 1),
                    id::SATURATION => out.food += i32::from(e.amplifier) + 1,
                    _ => {}
                }
            }
            for e in &mut self.list {
                if e.ticks > 0 {
                    e.ticks -= 1;
                }
            }
            let ended: Vec<u8> = self.list.iter().filter(|e| e.ticks == 0).map(|e| e.id).collect();
            self.list.retain(|e| e.ticks != 0);
            out.ended.extend(ended);
        }
    }

    /// A hit, made lighter by resistance (a fifth for each level).
    pub fn resisted(&self, damage: f32) -> f32 {
        match self.amplifier(id::RESISTANCE) {
            Some(amp) => damage * (1.0 - 0.2 * f32::from(amp + 1)).max(0.0),
            None => damage,
        }
    }

    /// How much harder a player hits: strength adds 3 a level, weakness takes 4.
    pub fn attack_bonus(&self) -> f32 {
        let strength = self.amplifier(id::STRENGTH).map_or(0.0, |a| 3.0 * f32::from(a + 1));
        let weakness = self.amplifier(id::WEAKNESS).map_or(0.0, |a| 4.0 * f32::from(a + 1));
        strength - weakness
    }

    /// How much faster blocks break: haste 20% a level, mining fatigue far slower.
    pub fn dig_speed(&self) -> f32 {
        let haste = self.amplifier(id::HASTE).map_or(1.0, |a| 1.0 + 0.2 * f32::from(a + 1));
        let fatigue = match self.amplifier(id::MINING_FATIGUE) {
            None => 1.0,
            Some(0) => 0.3,
            Some(1) => 0.09,
            Some(2) => 0.0027,
            Some(_) => 0.000_81,
        };
        haste * fatigue
    }

    /// What the effects lay on the player's attributes.
    pub fn laid(&self) -> Vec<(&'static str, crate::attributes::Laid)> {
        const EACH: [(u8, &str, &str, f64, i32); 12] = [
            (id::SPEED, "movement_speed", "speed", 0.2f32 as f64, 2),
            (id::SLOWNESS, "movement_speed", "slowness", -0.15f32 as f64, 2),
            (id::HASTE, "attack_speed", "haste", 0.1f32 as f64, 2),
            (id::MINING_FATIGUE, "attack_speed", "mining_fatigue", -0.1f32 as f64, 2),
            (id::STRENGTH, "attack_damage", "strength", 3.0, 0),
            (id::JUMP_BOOST, "safe_fall_distance", "jump_boost", 1.0, 0),
            (id::INVISIBILITY, "waypoint_transmit_range", "waypoint_transmit_range_hide", -1.0, 2),
            (id::WEAKNESS, "attack_damage", "weakness", -4.0, 0),
            (id::HEALTH_BOOST, "max_health", "health_boost", 4.0, 0),
            (id::ABSORPTION, "max_absorption", "absorption", 4.0, 0),
            (id::LUCK, "luck", "luck", 1.0, 0),
            (id::UNLUCK, "luck", "unluck", -1.0, 0),
        ];
        EACH.iter().filter_map(|(id, attribute, name, each, how)| Some((*attribute, (format!("minecraft:effect.{name}"), each * (f64::from(self.amplifier(*id)?) + 1.0), *how)))).collect()
    }
}

/// An attribute: the game's number for it, its base, and what is laid on it (id, amount, how).
pub type Attribute = (i32, f64, Vec<(String, f64, i32)>);

/// Tells games of an entity's attributes.
pub fn attribute_packet(entity_id: i32, list: &[Attribute]) -> Vec<u8> {
    let mut body = Vec::new();
    body.write_varint(entity_id);
    body.write_varint(list.len() as i32);
    for (attribute, base, laid) in list {
        body.write_varint(*attribute);
        body.write_f64(*base);
        body.write_varint(laid.len() as i32);
        for (id, amount, op) in laid {
            body.write_string(id);
            body.write_f64(*amount);
            body.write_varint(*op);
        }
    }
    let mut out = Vec::new();
    titan_protocol::encode_frame(&mut out, UPDATE_ATTRIBUTES, &body).expect("encodes");
    out
}

/// Clientbound packet ids: an effect taken on or gone, and attributes.
const UPDATE_MOB_EFFECT: i32 = 0x88;
const REMOVE_MOB_EFFECT: i32 = 0x50;
const UPDATE_ATTRIBUTES: i32 = 0x87;

/// The packet that shows an effect (its icon, and its particles to the player).
pub fn show(entity_id: i32, e: &Effect) -> Vec<u8> {
    let mut body = Vec::new();
    body.write_varint(entity_id);
    body.write_varint(i32::from(e.id));
    body.write_varint(i32::from(e.amplifier));
    body.write_varint(e.ticks);
    body.write_u8(2 | 4); // particles and an icon
    let mut out = Vec::new();
    titan_protocol::encode_frame(&mut out, UPDATE_MOB_EFFECT, &body).expect("encodes");
    out
}

/// The packet that takes an effect's icon away.
pub fn hide(entity_id: i32, effect: u8) -> Vec<u8> {
    let mut body = Vec::new();
    body.write_varint(entity_id);
    body.write_varint(i32::from(effect));
    let mut out = Vec::new();
    titan_protocol::encode_frame(&mut out, REMOVE_MOB_EFFECT, &body).expect("encodes");
    out
}

/// What eating something gives besides food (golden apples and the like),
/// each with its chance out of 100.
pub fn of_food(item: &str) -> &'static [(u8, i32, u8, u32)] {
    match item {
        "golden_apple" => &[(id::REGENERATION, 100, 1, 100), (id::ABSORPTION, 2400, 0, 100)],
        "enchanted_golden_apple" => &[(id::REGENERATION, 400, 1, 100), (id::ABSORPTION, 2400, 3, 100), (id::RESISTANCE, 6000, 0, 100), (id::FIRE_RESISTANCE, 6000, 0, 100)],
        "rotten_flesh" => &[(id::HUNGER, 600, 0, 80)],
        "chicken" => &[(id::HUNGER, 600, 0, 30)],
        "spider_eye" => &[(id::POISON, 100, 0, 100)],
        "poisonous_potato" => &[(id::POISON, 100, 0, 60)],
        "pufferfish" => &[(id::POISON, 1200, 1, 100), (id::HUNGER, 300, 2, 100), (8, 300, 0, 100)],
        _ => &[],
    }
}

/// A thrown splash (or lingering) potion in flight.
struct Thrown {
    core: Core,
    stack: Vec<u8>,
    thrower: (i32, Option<uuid::Uuid>),
    lingering: bool,
    age: u32,
}

crate::things::has_core!(Thrown);

impl Thing for Thrown {
    fn core(&self) -> &Core {
        &self.core
    }

    fn core_mut(&mut self) -> &mut Core {
        &mut self.core
    }

    fn kind(&self) -> &'static str {
        if self.lingering { "lingering_potion" } else { "splash_potion" }
    }

    fn size(&self) -> (f64, f64) {
        (0.25, 0.25)
    }

    fn owner(&self) -> (i32, Option<uuid::Uuid>) {
        self.thrower
    }

    fn detail(&self) -> i32 {
        self.thrower.0
    }

    fn write(&self, _: &crate::state::Shared, who: &Names, f: &mut Fields) {
        things::item_field(f, "Item", &self.stack);
        f.extend(self.thrower.1.or_else(|| who.uuid(self.thrower.0)).map(|u| ("Owner".to_owned(), crate::script::uuid_tag(u))));
    }

    fn read(&mut self, _: &crate::state::Shared, who: &Names, t: &Tag) {
        self.stack = things::item(t, "Item").unwrap_or_else(|| crate::drops::stack_of(crate::drops::item_named(Thing::kind(self)).unwrap_or(0), 1));
        self.thrower = who.owner(t, "Owner");
    }

    fn looks(&self, out: &mut Vec<DataEntry>) -> u8 {
        out.push(DataEntry::Raw(8, things::serial::STACK, self.stack.clone()));
        0
    }
}

impl Keeper for Splashes {
    fn each(&self, f: &mut dyn FnMut(&mut dyn Thing) -> bool) {
        let _ = self.list.lock().unwrap_or_else(|e| e.into_inner()).iter_mut().all(|t| f(t));
    }

    fn take(&self, _: &crate::state::Shared, id: i32) -> bool {
        let mut list = self.list.lock().unwrap_or_else(|e| e.into_inner());
        list.iter().position(|t| t.id == id).map(|i| list.remove(i)).is_some()
    }

    fn make(&self, _: &crate::state::Shared, kind: &'static str, core: Core, set: &mut dyn FnMut(&mut dyn Thing) -> bool) -> bool {
        let lingering = kind == "lingering_potion";
        if !lingering && kind != "splash_potion" {
            return false;
        }
        let mut t = Thrown { core, stack: vec![0], thrower: (0, None), lingering, age: 0 };
        if set(&mut t) {
            self.list.lock().unwrap_or_else(|e| e.into_inner()).push(t);
        }
        true
    }
}

/// The potions in flight in a dimension.
#[derive(Default)]
pub struct Splashes {
    list: std::sync::Mutex<Vec<Thrown>>,
}

impl Splashes {
    /// Throws `stack` (one splash or lingering potion) from `eyes` the way the player looks.
    pub fn throw(&self, shared: &crate::state::Shared, thrower: i32, eyes: (f64, f64, f64), yaw: f32, pitch: f32, stack: Vec<u8>) {
        let (yaw, pitch) = (f64::from(yaw).to_radians(), f64::from(pitch - 20.0).to_radians());
        let speed = 0.5;
        let vel = (-yaw.sin() * pitch.cos() * speed, -pitch.sin() * speed, yaw.cos() * pitch.cos() * speed);
        let lingering = potion_of(&stack).and_then(|(item, _)| crate::drops::item_name(item)) == Some("lingering_potion");
        let thrower = (thrower, shared.players.uuid_of_entity(thrower));
        let mut thrown = Thrown { core: Core::new(shared, (eyes.0, eyes.1 - 0.1, eyes.2), vel), stack, thrower, lingering, age: 0 };
        things::born(shared, &mut thrown);
        if let Some(sound) = crate::sounds::id(if lingering { "entity.lingering_potion.throw" } else { "entity.splash_potion.throw" }) {
            shared.players.broadcast_near(crate::players::frame(&titan_protocol::packets::play::Sound { sound, source: titan_protocol::packets::play::sound_source::PLAYERS, pos: eyes, volume: 0.5, pitch: 0.4 }), eyes.0.floor() as i32, eyes.2.floor() as i32);
        }
        self.list.lock().unwrap_or_else(|e| e.into_inner()).push(thrown);
    }

    /// One flies out of a dispenser, or from a creature's hand.
    pub fn hurl(&self, shared: &crate::state::Shared, thrower: (i32, Option<uuid::Uuid>), from: (f64, f64, f64), vel: (f64, f64, f64), stack: Vec<u8>) {
        let lingering = potion_of(&stack).and_then(|(item, _)| crate::drops::item_name(item)) == Some("lingering_potion");
        let mut thrown = Thrown { core: Core::new(shared, from, vel), stack, thrower, lingering, age: 0 };
        things::born(shared, &mut thrown);
        self.list.lock().unwrap_or_else(|e| e.into_inner()).push(thrown);
    }

    /// One tick: potions fly and fall, and break on what they hit.
    pub fn tick(&self, shared: &crate::state::Shared) {
        let mut list = self.list.lock().unwrap_or_else(|e| e.into_inner());
        if list.is_empty() {
            return;
        }
        let blocks = shared.world.blocks();
        let mut broken = Vec::new();
        let (bodies, crystals) = (everybody(shared), shared.fight.boxes());
        for (i, t) in list.iter_mut().enumerate() {
            if !t.awake(shared) {
                continue;
            }
            t.age += 1;
            let next = (t.pos.0 + t.vel.0, t.pos.1 + t.vel.1, t.pos.2 + t.vel.2);
            let cell = (next.0.floor() as i32, next.1.floor() as i32, next.2.floor() as i32);
            let solid = shared.world.block_at_resident(cell.0, cell.1, cell.2).is_none_or(|s| !blocks.is_air(s) && !crate::mobs::walk_through(blocks.name_of(s)));
            // (Whoever threw it is missed for the first ticks.)
            let mine = |who: Who| t.age < 5 && match who { Who::Player(u) => Some(u) == t.thrower.1, Who::Creature(id) => id == t.thrower.0 };
            let within = |p: (f64, f64, f64), wide: f64, high: f64| (p.0 - next.0).abs() < wide / 2.0 + 0.4 && (p.2 - next.2).abs() < wide / 2.0 + 0.4 && next.1 > p.1 - 0.4 && next.1 < p.1 + high + 0.3;
            let on = bodies.iter().find(|b| !mine(b.0) && within(b.1, b.2, b.3)).map(|b| b.1);
            let part = crystals.iter().find(|b| within(b.1, b.2, b.3)).map(|b| b.0);
            if solid || on.is_some() || part.is_some() || t.lost(shared) {
                broken.push((i, on, part));
                continue;
            }
            t.pos = next;
            t.vel = (t.vel.0 * 0.99, t.vel.1 * 0.99 - if t.floats() { 0.0 } else { 0.05 }, t.vel.2 * 0.99);
        }
        let gone: Vec<_> = broken.into_iter().rev().map(|(i, on, part)| (list.swap_remove(i), on, part)).collect();
        drop(list);
        for (t, on, part) in gone {
            if let Some(part) = part {
                shared.fight.shot(shared, part, t.thrower.1.map(|u| (u, t.thrower.0)), 0.0, false);
            }
            shatter(shared, &t, on);
        }
    }
}

/// Whoever effects can be laid on.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Who {
    Player(uuid::Uuid),
    Creature(i32),
}

/// Where effects come from: who is behind them, what brought them, and where that was.
pub struct Source {
    pub by: (i32, Option<uuid::Uuid>),
    pub what: &'static str,
    pub at: (f64, f64, f64),
}

/// Somebody effects can be laid on: where they are, and how wide and high.
pub type Body = (Who, (f64, f64, f64), f64, f64);

/// Everybody effects can be laid on.
pub fn everybody(shared: &crate::state::Shared) -> Vec<Body> {
    let players = shared.players.solid_bodies().into_iter().map(|p| (Who::Player(p.0), p.1, 0.6, if p.2 { 1.5 } else { 1.8 }));
    players.chain(shared.mobs.boxes().into_iter().map(|b| (Who::Creature(b.0), b.1, b.2, b.3))).collect()
}

/// Whether a kind of creature can come under an effect (`LivingEntity.canBeAffected`).
pub fn takes(kind: &str, effect: u8) -> bool {
    let tag = match effect_name(effect) {
        Some("infested") => "immune_to_infested",
        Some("freezing") => "immune_to_freezing",
        Some("oozing") => "immune_to_oozing",
        Some("regeneration") => "immune_to_regeneration",
        Some("poison") => "immune_to_poison",
        Some("wither") => "immune_to_wither",
        Some("weakness") => "immune_to_weakness",
        _ => return true,
    };
    !crate::script::packs::in_tag("entity_type", tag, kind)
}

/// Whether any of them can be laid on somebody.
pub fn any_for(shared: &crate::state::Shared, who: Who, effects: &[Effect]) -> bool {
    match who {
        Who::Player(_) => !effects.is_empty(),
        Who::Creature(id) => shared.mobs.seen_one(id).is_some_and(|m| effects.iter().any(|e| takes(m.kind, e.id))),
    }
}

/// Lays an effect on somebody. One that acts at once acts so much of its strength (`scale`).
pub fn lay(shared: &crate::state::Shared, who: Who, e: Effect, scale: f64, from: &Source) {
    let points = |base: i32| (scale * f64::from(base << e.amplifier.min(20)) + 0.5) as i32;
    let turned = match who {
        Who::Creature(id) => shared.mobs.seen_one(id).is_some_and(|m| crate::script::packs::in_tag("entity_type", "inverted_healing_and_harm", m.kind)),
        Who::Player(_) => false,
    };
    let (heals, harms) = (e.id == id::INSTANT_HEALTH, e.id == id::INSTANT_DAMAGE);
    if (heals && !turned) || (harms && turned) {
        match who {
            Who::Player(uuid) => {
                shared.players.give_effect(uuid, Effect { id: HEAL, amplifier: 0, ticks: points(4) });
            }
            Who::Creature(id) => shared.mobs.heal(id, points(4) as f32),
        }
    } else if heals || harms {
        let (amount, cause) = (points(6) as f32, "indirect_magic");
        match who {
            Who::Player(uuid) => shared.players.strike(uuid, crate::players::Blow { amount, cause, by: from.by.0, direct: Some(from.what), ..Default::default() }),
            Who::Creature(id) => {
                shared.mobs.harm(shared, id, amount, cause, from.by.1.filter(|u| shared.players.entity_id_of(*u).is_some()).map(|u| (u, from.by.0)), Some(from.at));
            }
        }
    } else {
        match who {
            Who::Player(uuid) => {
                shared.players.give_effect(uuid, e);
            }
            Who::Creature(id) => shared.mobs.give_effect(shared, id, e),
        }
    }
}

/// A thrown potion breaks (`AbstractThrownPotion.onHit`): whoever is within four blocks takes its
/// effects, fewer the further away, or a lingering one leaves its cloud. `on` is whoever it hit.
fn shatter(shared: &crate::state::Shared, t: &Thrown, on: Option<(f64, f64, f64)>) {
    use crate::players::frame;
    use titan_protocol::packets::play::LevelEvent;
    shared.players.broadcast(frame(&titan_protocol::packets::play::RemoveEntities { entity_ids: vec![t.id] }));
    let potion = potion_of(&t.stack).map_or(0, |p| p.1);
    let effects = effects_of_stack(&t.stack);
    let at = t.cell();
    let from = Source { by: t.thrower, what: Thing::kind(t), at: t.pos };
    // How far a body is from it, each side of the bottle and the body being let in a little.
    let gap = |p: (f64, f64, f64), width: f64, height: f64| {
        let flat = |d: f64| (d.abs() - width / 2.0 - 0.425).max(0.0);
        let up = if t.pos.1 < p.1 { p.1 - t.pos.1 - 0.55 } else { t.pos.1 - p.1 - height - 0.3 }.max(0.0);
        (flat(p.0 - t.pos.0), up, flat(p.2 - t.pos.2))
    };
    let near: Vec<(Who, f64)> = everybody(shared)
        .into_iter()
        .filter_map(|(who, p, width, height)| {
            let (x, y, z) = gap(p, width, height);
            let far = (x * x + y * y + z * z).sqrt();
            (y < 2.0 && far < 4.0).then_some((who, 1.0 - far / 4.0))
        })
        .collect();
    if POTIONS.get(potion as usize).is_some_and(|p| p.0 == "water") {
        // Water puts out fires, and burns those that cannot bear it.
        for (dx, dy, dz) in [(0, 0, 0), (0, -1, 0), (1, 0, 0), (-1, 0, 0), (0, 0, 1), (0, 0, -1)] {
            douse(shared, (at.0 + dx, at.1 + dy, at.2 + dz));
        }
        for (who, _) in &near {
            match who {
                Who::Player(uuid) => shared.players.ignite(*uuid, crate::players::DOUSE),
                Who::Creature(id) => {
                    if shared.mobs.seen_one(*id).is_some_and(|m| matches!(m.kind, "enderman" | "blaze" | "snow_golem" | "strider")) {
                        shared.mobs.harm(shared, *id, 1.0, "indirect_magic", None, Some(t.pos));
                    }
                    shared.mobs.douse(shared, *id);
                }
            }
        }
    }
    if t.lingering && !effects.is_empty() {
        shared.clouds.linger(shared, on.unwrap_or(t.pos), potion, t.thrower);
    } else if !t.lingering {
        for (who, scale) in near {
            for e in &effects {
                let instant = matches!(e.id, id::INSTANT_HEALTH | id::INSTANT_DAMAGE);
                let ticks = if e.ticks < 0 { -1 } else { (scale * f64::from(e.ticks) + 0.5) as i32 };
                if instant || !(0..=20).contains(&ticks) {
                    lay(shared, who, Effect { ticks, ..*e }, scale, &from);
                }
            }
        }
    }
    let instant = effects.iter().any(|e| matches!(e.id, id::INSTANT_HEALTH | id::INSTANT_DAMAGE | id::SATURATION));
    // (The colour, then the sound.)
    for (event, data) in if instant { [(2007, potion_colour(potion)), (1054, 0)] } else { [(2002, potion_colour(potion)), (1053, 0)] } {
        shared.players.broadcast_near(frame(&LevelEvent { event, pos: at, data }), at.0, at.2);
    }
}

/// Water splashed on a block puts out what burns there.
fn douse(shared: &crate::state::Shared, p: (i32, i32, i32)) {
    let blocks = shared.world.blocks();
    let Some(state) = shared.world.block_at_resident(p.0, p.1, p.2) else { return };
    let name = blocks.name_of(state);
    let event = |event: i32| shared.players.broadcast_near(crate::players::frame(&titan_protocol::packets::play::LevelEvent { event, pos: p, data: 0 }), p.0, p.2);
    if matches!(name, "fire" | "soul_fire") {
        event(1009);
        let _ = shared.edit_block(p, 0);
    } else if blocks.property(state, "lit") == Some("true") && (name.ends_with("campfire") || name.ends_with("candle") || name.ends_with("candle_cake")) {
        if name.ends_with("campfire") {
            event(1009);
        } else {
            crate::sounds::play(shared, "block.candle.extinguish", titan_protocol::packets::play::sound_source::BLOCKS, (f64::from(p.0) + 0.5, f64::from(p.1) + 0.5, f64::from(p.2) + 0.5), 1.0, 1.0);
        }
        let _ = shared.edit_block(p, blocks.changed(state, &[("lit", "false")]));
    }
}

/// The brewing stand's recipes, from `data/brewing.txt`.
pub struct Recipe {
    pub input: (i32, u32),
    pub reagent: i32,
    pub output: (i32, u32),
}

pub fn recipes() -> &'static [Recipe] {
    static RECIPES: std::sync::OnceLock<Vec<Recipe>> = std::sync::OnceLock::new();
    RECIPES.get_or_init(|| {
        include_str!("../data/brewing.txt")
            .lines()
            .filter(|l| !l.starts_with('#'))
            .filter_map(|l| {
                let p: Vec<&str> = l.split_whitespace().collect();
                let item = |n: &str| crate::drops::item_named(n);
                Some(Recipe { input: (item(p.first()?)?, potion_id(p.get(1)?)?), reagent: item(p.get(2)?)?, output: (item(p.get(3)?)?, potion_id(p.get(4)?)?) })
            })
            .collect()
    })
}

/// Whether any brew is made with this item.
pub fn reagent(item: i32) -> bool {
    recipes().iter().any(|r| r.reagent == item)
}

/// What brewing `bottle` with `reagent` makes, if anything.
pub fn brew(bottle: &[u8], reagent: i32) -> Option<Vec<u8>> {
    let (item, potion) = potion_of(bottle)?;
    let r = recipes().iter().find(|r| r.input == (item, potion) && r.reagent == reagent)?;
    let name = crate::drops::item_name(r.output.0)?;
    potion_stack(name, POTIONS[r.output.1 as usize].0, 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn potions_are_written_and_read_back() {
        let stack = potion_stack("potion", "strong_healing", 1).unwrap();
        let (item, potion) = potion_of(&stack).unwrap();
        assert_eq!((crate::drops::item_name(item), POTIONS[potion as usize].0), (Some("potion"), "strong_healing"));
        assert_eq!(effects_of_stack(&stack), vec![Effect { id: id::INSTANT_HEALTH, amplifier: 1, ticks: 1 }]);
        assert!(potion_of(&crate::drops::stack_of(crate::drops::item_named("stone").unwrap(), 1)).is_none());
    }

    #[test]
    fn the_stand_brews_as_the_game_does() {
        assert!(recipes().len() > 250);
        let water = potion_stack("potion", "water", 1).unwrap();
        let wart = crate::drops::item_named("nether_wart").unwrap();
        let awkward = brew(&water, wart).unwrap();
        assert_eq!(POTIONS[potion_of(&awkward).unwrap().1 as usize].0, "awkward");
        let sugar = crate::drops::item_named("sugar").unwrap();
        let swift = brew(&awkward, sugar).unwrap();
        assert_eq!(POTIONS[potion_of(&swift).unwrap().1 as usize].0, "swiftness");
        let gunpowder = crate::drops::item_named("gunpowder").unwrap();
        let splash = brew(&swift, gunpowder).unwrap();
        assert_eq!(crate::drops::item_name(potion_of(&splash).unwrap().0), Some("splash_potion"));
        assert!(brew(&water, sugar).is_some(), "water and sugar make a mundane potion");
        assert!(brew(&water, crate::drops::item_named("dirt").unwrap()).is_none());
    }

    #[test]
    fn effects_heal_hurt_and_run_out() {
        let mut a = Active::default();
        let mut out = Outcome::default();
        assert!(a.add(Effect { id: id::REGENERATION, amplifier: 1, ticks: 100 }, &mut out));
        assert!(!a.add(Effect { id: id::REGENERATION, amplifier: 0, ticks: 1000 }, &mut out), "a weaker one does not replace it");
        a.tick(100, &mut out);
        assert_eq!(out.heal, 4.0, "regeneration II heals a point every 25 ticks");
        assert_eq!(out.ended, vec![id::REGENERATION]);
        assert!(a.list().is_empty());
        let mut out = Outcome::default();
        a.add(Effect { id: id::INSTANT_DAMAGE, amplifier: 1, ticks: 1 }, &mut out);
        assert_eq!(out.harm, 12.0);
        a.add(Effect { id: id::RESISTANCE, amplifier: 1, ticks: 100 }, &mut out);
        assert!((a.resisted(10.0) - 6.0).abs() < 1e-5);
        a.add(Effect { id: id::STRENGTH, amplifier: 0, ticks: 100 }, &mut out);
        assert_eq!(a.attack_bonus(), 3.0);
        assert_eq!(a.clear().len(), 2);
    }
}
