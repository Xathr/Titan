//! What creatures do with what is used on them: buckets, brushes, shears, body armour,
//! chests on donkeys, food that heals or tames (the `mobInteract` of each kind in the game),
//! and the same from a dispenser.

use super::copper::heard;
use super::*;
use crate::menu::Stack;
use crate::nbt::Tag;

/// Where a donkey keeps whether it has a chest, and a llama how strong it is.
const HAS_CHEST: u8 = 19;
const LLAMA_STRENGTH: u8 = 20;
/// Where a snow golem keeps its pumpkin and a bogged whether it is shorn.
const PUMPKIN: u8 = 16;
const SHORN: u8 = 16;
const IGNITED: u8 = 18;
const LOCKED: u8 = 17;
/// A creature's health in its data, by which players see an iron golem's cracks.
const HEALTH: u8 = 9;

/// A player's hand held out to a creature.
pub struct Reach<'a> {
    pub who: Uuid,
    pub held: &'a Stack,
    pub sneaking: bool,
    pub creative: bool,
}

/// What came of it for what is in the hand.
#[derive(Debug, Clone, PartialEq)]
pub enum Took {
    Nothing,
    One,
    /// One is used up and this is given back.
    Swapped(Stack),
    /// A tool wears by this much.
    Wear(i32),
    /// It hands this over, for an empty hand.
    Given(Stack),
    /// The creature's own window opens.
    Opened,
}

/// The game's tag of what a kind eats.
pub(super) fn food_tag(kind: Kind) -> Option<&'static str> {
    Some(match kind {
        Kind::Cow | Kind::Mooshroom => "cow_food",
        Kind::Sheep => "sheep_food",
        Kind::Pig => "pig_food",
        Kind::Chicken => "chicken_food",
        Kind::Rabbit => "rabbit_food",
        Kind::Fox => "fox_food",
        Kind::Horse | Kind::Donkey | Kind::Mule | Kind::SkeletonHorse => "horse_food",
        Kind::ZombieHorse => "zombie_horse_food",
        Kind::Llama | Kind::TraderLlama => "llama_food",
        Kind::Sniffer => "sniffer_food",
        Kind::HappyGhast => "happy_ghast_food",
        Kind::Goat => "goat_food",
        Kind::Panda => "panda_food",
        Kind::Ocelot => "ocelot_food",
        Kind::Cat => "cat_food",
        Kind::Wolf => "wolf_food",
        Kind::Frog | Kind::Tadpole => "frog_food",
        Kind::Turtle => "turtle_food",
        Kind::Camel => "camel_food",
        Kind::CamelHusk => "camel_husk_food",
        Kind::Armadillo => "armadillo_food",
        Kind::Axolotl => "axolotl_food",
        Kind::Bee => "bee_food",
        Kind::Strider => "strider_food",
        Kind::Hoglin => "hoglin_food",
        Kind::Nautilus | Kind::ZombieNautilus => "nautilus_food",
        Kind::SulfurCube => "sulfur_cube_food",
        _ => return None,
    })
}

/// Whether there are babies of a kind (those a spawn egg used on one gives).
fn has_young(kind: Kind) -> bool {
    use Kind::{Drowned, Frog, Hoglin, Husk, Piglin, Tadpole, Villager, Zoglin, Zombie, ZombieVillager, ZombifiedPiglin};
    kind.grows() && kind != Tadpole && kind != Frog || matches!(kind, Villager | Zombie | Husk | Drowned | ZombieVillager | ZombifiedPiglin | Piglin | Zoglin | Hoglin)
}

/// A baby out of a spawn egg, taking after the one the egg was used on.
#[allow(clippy::too_many_arguments)]
fn offspring(shared: &Shared, kind: Kind, at: (f64, f64, f64), look: i32, collar: u8, owner: Option<Uuid>, egg: &Stack, rng: &mut Rng) -> Mob {
    let mut young = make(shared, kind, at, None, rng);
    let grows = !matches!(kind, Kind::Zombie | Kind::Husk | Kind::Drowned | Kind::ZombieVillager | Kind::ZombifiedPiglin | Kind::Piglin | Kind::Zoglin);
    young.baby = if grows { GROW_TICKS } else { ALWAYS_A_BABY };
    young.name = crate::enchant::name(egg).or(young.name);
    if young.name.is_some() {
        young.marks.set |= STAYS;
    }
    if grows && kind != Kind::Villager {
        (young.look, young.collar) = (look, collar);
        // Only a grown sheep is ever shorn.
        young.sheared = false;
    }
    if let Some(owner) = owner {
        (young.tamed, young.owner) = (true, Some(owner));
        young.home = Some((cell(at.0) >> 4, cell(at.2) >> 4));
        shared.players.broadcast_near(frame(&tame_data(&young)), cell(at.0), cell(at.2));
    }
    show(shared, &young, vec![baby_data(&young)]);
    show_variety(shared, &young);
    if kind == Kind::Villager {
        show_villager(shared, &young);
    }
    young
}

/// Whether a kind eats this. (Asked often, of what players hold, so the tags are read once.)
pub(super) fn eats(kind: Kind, food: &str) -> bool {
    use std::collections::{HashMap, HashSet};
    static FOODS: std::sync::OnceLock<HashMap<&'static str, HashSet<String>>> = std::sync::OnceLock::new();
    let foods = FOODS.get_or_init(|| {
        let names = |tag: &str| crate::script::packs::game_item_tag(tag).unwrap_or_default().into_iter().filter_map(crate::drops::item_name).map(str::to_owned).collect();
        ALL_KINDS.iter().filter_map(|k| food_tag(*k)).map(|tag| (tag, names(tag))).collect()
    });
    food_tag(kind).and_then(|tag| foods.get(tag)).is_some_and(|list| list.contains(food))
}

/// What food does for a horse and its like: health, seconds a foal grows, temper, and whether it breeds.
fn horse_meal(kind: Kind, food: &str) -> Option<(f32, u32, u8, bool)> {
    if matches!(kind, Kind::Llama | Kind::TraderLlama) {
        return Some(match food {
            "wheat" => (2.0, 10, 3, false),
            "hay_block" => (10.0, 90, 6, true),
            _ => return None,
        });
    }
    Some(match food {
        "wheat" => (2.0, 20, 3, false),
        "sugar" => (1.0, 30, 3, false),
        "hay_block" => (20.0, 180, 0, false),
        "apple" | "carrot" => (3.0, 60, 3, false),
        "red_mushroom" => (3.0, 0, 3, false),
        "golden_carrot" => (4.0, 60, 5, true),
        "golden_apple" | "enchanted_golden_apple" => (10.0, 240, 10, true),
        _ => return None,
    })
}

/// Horses, donkeys, llamas and their dead kin.
pub(super) fn horse(kind: Kind) -> bool {
    matches!(kind, Kind::Horse | Kind::Donkey | Kind::Mule | Kind::SkeletonHorse | Kind::ZombieHorse | Kind::Llama | Kind::TraderLlama)
}

fn nautilus(kind: Kind) -> bool {
    matches!(kind, Kind::Nautilus | Kind::ZombieNautilus)
}

/// Whether a kind can have a chest put on it.
pub(super) fn carries_chest(kind: Kind) -> bool {
    matches!(kind, Kind::Donkey | Kind::Mule | Kind::Llama | Kind::TraderLlama)
}

/// Whether a kind wears something on its body.
pub(super) fn body_wear(kind: Kind) -> bool {
    matches!(kind, Kind::Horse | Kind::ZombieHorse | Kind::Llama | Kind::TraderLlama | Kind::Nautilus | Kind::ZombieNautilus | Kind::Wolf | Kind::HappyGhast)
}

fn takes_saddle(kind: Kind) -> bool {
    matches!(kind, Kind::Horse | Kind::SkeletonHorse | Kind::ZombieHorse | Kind::Donkey | Kind::Mule | Kind::Pig | Kind::Strider | Kind::Camel | Kind::CamelHusk) || nautilus(kind)
}

/// Whether something is made to go in a slot (`body`, `saddle`) of this kind
/// (`LivingEntity.isEquippableInSlot`).
pub(super) fn suits(kind: Kind, stack: &Stack, slot: &str) -> bool {
    made_for(kind.name(), stack, slot)
}

pub fn made_for(kind: &str, stack: &Stack, slot: &str) -> bool {
    crate::uses::says(stack, "equippable").is_some_and(|how| how.get("slot").and_then(Tag::as_str) == Some(slot) && how.get("allowed_entities").is_none_or(|set| crate::uses::among(set, "entity_type", kind)))
}

/// The saddle it wears: an ordinary one, unless it was given something else for one.
pub(super) fn saddle_of(m: &Mob) -> Stack {
    if !m.saddled || m.kind == Kind::HappyGhast {
        return Stack::EMPTY;
    }
    m.gear.iter().find(|g| g.0 == SADDLE_SLOT).map_or_else(|| some_of("saddle", 1), Piece::stack)
}

/// Whether a kind has room for something in that slot now (`canUseSlot`, and nothing there yet).
fn room_in(m: &Mob, slot: u8) -> bool {
    let trained = if matches!(slot, BODY_SLOT | SADDLE_SLOT) { m.baby == 0 && (m.tamed || !(horse(m.kind) || nautilus(m.kind))) } else { true };
    trained && !m.gear.iter().any(|g| g.0 == slot) && !(slot == SADDLE_SLOT && m.saddled)
}

/// The sound of something going on a creature, by what it says.
fn sounds_on(shared: &Shared, m: &Mob, slot: u8, stack: &Stack) {
    // (A pig's, a strider's and a camel's saddle have their own.)
    if slot == SADDLE_SLOT && !horse(m.kind) && !nautilus(m.kind) && takes_saddle(m.kind) {
        return heard(shared, m, m.kind.saddle_sound());
    }
    if let Some(sound) = crate::uses::says(stack, "equippable").and_then(|how| crate::uses::sound_of(how.get("equip_sound"))) {
        heard(shared, m, &sound);
    }
}

/// How many columns a llama's chest has (its strength, above its colour in `look`).
pub(super) fn strength(look: i32) -> i32 {
    match look >> 8 & 0xFF {
        0 => 3,
        n => n.min(5),
    }
}

/// Columns of three in a creature's pack.
fn columns(m: &Mob) -> usize {
    match m.kind {
        _ if m.pack.is_none() || !carries_chest(m.kind) => 0,
        Kind::Llama | Kind::TraderLlama => strength(m.look) as usize,
        _ => 5,
    }
}

/// What players are told of a kind's own ways that these change.
pub(super) fn look(m: &Mob) -> Vec<DataEntry> {
    let mut out = cube::look(m);
    out.extend(allay::look(m));
    out.extend(dolphin::look(m));
    match m.kind {
        Kind::SnowGolem if m.sheared => out.push(DataEntry::Byte(PUMPKIN, 0)),
        Kind::Bogged if m.sheared => out.push(DataEntry::Bool(SHORN, true)),
        Kind::Llama | Kind::TraderLlama => out.push(DataEntry::Int(LLAMA_STRENGTH, strength(m.look))),
        Kind::Creeper if m.marks.has(LIT) => out.push(DataEntry::Bool(IGNITED, true)),
        Kind::IronGolem if m.health < m.most_health() => out.push(DataEntry::Float(HEALTH, m.health)),
        _ => {}
    }
    if carries_chest(m.kind) && m.pack.is_some() {
        out.push(DataEntry::Bool(HAS_CHEST, true));
    }
    if m.marks.has(AGE_LOCKED) && m.kind.grows() {
        out.push(DataEntry::Bool(LOCKED, true));
    }
    out
}

/// A few hearts or puffs of smoke over an animal being tamed.
fn tame_event(shared: &Shared, m: &Mob, tamed: bool) {
    shared.players.broadcast_near(frame(&EntityEvent { entity_id: m.id, event: if tamed { 7 } else { 6 } }), cell(m.pos.0), cell(m.pos.2));
}

fn show(shared: &Shared, m: &Mob, entries: Vec<DataEntry>) {
    shared.players.broadcast_near(frame(&SetEntityData { entity_id: m.id, entries }), cell(m.pos.0), cell(m.pos.2));
}

/// Someone has taken care of it, so it stays when they go.
fn keep(m: &mut Mob) {
    m.marks.set |= STAYS;
}

fn drop_at(shared: &Shared, m: &Mob, up: f64, stack: Stack) {
    if !stack.is_empty() {
        shared.drops.spawn(&shared.players, shared.next_entity_id(), (m.pos.0, m.pos.1 + up, m.pos.2), stack.to_raw());
    }
}

/// Drops what one of the game's tables gives (a data pack may have changed it) at a creature;
/// where the table is not to be had, what the game's own would give.
fn drop_from(shared: &Shared, m: &Mob, up: f64, table: &str, otherwise: Stack) {
    match crate::script::loot::named(table, &crate::script::loot::Case::at(shared, m.pos)) {
        Some(stacks) => {
            for stack in stacks {
                shared.drops.spawn(&shared.players, shared.next_entity_id(), (m.pos.0, m.pos.1 + up, m.pos.2), stack);
            }
        }
        None => drop_at(shared, m, up, otherwise),
    }
}

/// What an armadillo sheds now and then, of itself (`gameplay/armadillo_shed`).
pub(super) fn shed(shared: &Shared, m: &Mob) {
    drop_from(shared, m, 0.0, "gameplay/armadillo_shed", some_of("armadillo_scute", 1));
    heard(shared, m, "entity.armadillo.scute_drop");
}

pub(super) fn some_of(name: &str, count: i32) -> Stack {
    crate::drops::item_named(name).map_or(Stack::EMPTY, |i| Stack::new(i, count))
}

/// Puts something on a creature, to be kept if it dies, with the sound of it.
pub(super) fn put_on(shared: &Shared, m: &mut Mob, slot: u8, one: Stack) {
    sounds_on(shared, m, slot, &one);
    m.gear.retain(|g| g.0 != slot);
    let plain = slot == SADDLE_SLOT && one == some_of("saddle", 1);
    if !plain {
        m.gear.extend(Piece::of(slot, one, gear::KEPT));
    }
    if slot == SADDLE_SLOT && takes_saddle(m.kind) {
        m.saddled = true;
        shared.players.broadcast(frame(&saddle_packet(m)));
    } else {
        if m.kind == Kind::HappyGhast && slot == BODY_SLOT {
            m.saddled = true;
        }
        script::show_gear(shared, m, &[]);
    }
    keep(m);
    m.home = Some((cell(m.pos.0) >> 4, cell(m.pos.2) >> 4));
}

/// Takes the first thing shears can take off it, by the slots' order: what it was
/// (`Mob.attemptToShearEquipment`).
fn undress(shared: &Shared, m: &mut Mob, creative: bool) -> Option<Stack> {
    const NAMES: [&str; 8] = ["mainhand", "offhand", "feet", "legs", "chest", "head", "body", "saddle"];
    let (slot, off, how) = (0..8u8).find_map(|slot| {
        let stack = if slot == SADDLE_SLOT && m.saddled { saddle_of(m) } else { m.gear.iter().find(|g| g.0 == slot).map_or(Stack::EMPTY, Piece::stack) };
        let how = crate::uses::says(&stack, "equippable")?;
        let fits = how.get("slot").and_then(Tag::as_str) == Some(NAMES[usize::from(slot)]) && crate::uses::yes(&how, "can_be_sheared", false);
        (fits && (creative || !crate::powers::has(&stack, "prevent_armor_change"))).then_some((slot, stack, how))
    })?;
    m.gear.retain(|g| g.0 != slot);
    if slot == SADDLE_SLOT && m.saddled {
        m.saddled = false;
        shared.players.broadcast(frame(&saddle_packet(m)));
    } else {
        if m.kind == Kind::HappyGhast && slot == BODY_SLOT {
            m.saddled = false;
        }
        script::show_gear(shared, m, &[slot]);
    }
    drop_at(shared, m, m.kind.attr().height, off.clone());
    if let Some(sound) = crate::uses::sound_of(how.get("shearing_sound")) {
        heard(shared, m, &sound);
    }
    Some(off)
}

/// What shears take from it. (The wool, mushrooms and pumpkin; not what it wears.)
fn shorn(shared: &Shared, m: &mut Mob, rng: &mut Rng) -> bool {
    match m.kind {
        Kind::SnowGolem if !m.sheared => {
            m.sheared = true;
            heard(shared, m, "entity.snow_golem.shear");
            drop_from(shared, m, 1.7, "shearing/snow_golem", some_of("carved_pumpkin", 1));
            show(shared, m, vec![DataEntry::Byte(PUMPKIN, 0)]);
        }
        Kind::Bogged if !m.sheared => {
            m.sheared = true;
            heard(shared, m, "entity.bogged.shear");
            // (Two mushrooms, each brown or red, by the game's table for it.)
            match crate::script::loot::named("shearing/bogged", &crate::script::loot::Case::at(shared, m.pos)) {
                Some(stacks) => stacks.into_iter().for_each(|stack| shared.drops.spawn(&shared.players, shared.next_entity_id(), (m.pos.0, m.pos.1 + 1.7, m.pos.2), stack)),
                None => (0..2).for_each(|_| drop_at(shared, m, 1.7, some_of(if rng.next() % 2 == 0 { "brown_mushroom" } else { "red_mushroom" }, 1))),
            }
            show(shared, m, vec![DataEntry::Bool(SHORN, true)]);
        }
        _ => return false,
    }
    true
}

/// The game's name for the bucket a creature goes into, and the sounds of it going in and out.
pub fn bucket_of(kind: &str) -> Option<(&'static str, &'static str, &'static str)> {
    Some(match kind {
        "cod" => ("cod_bucket", "item.bucket.fill_fish", "item.bucket.empty_fish"),
        "salmon" => ("salmon_bucket", "item.bucket.fill_fish", "item.bucket.empty_fish"),
        "pufferfish" => ("pufferfish_bucket", "item.bucket.fill_fish", "item.bucket.empty_fish"),
        "tropical_fish" => ("tropical_fish_bucket", "item.bucket.fill_fish", "item.bucket.empty_fish"),
        "axolotl" => ("axolotl_bucket", "item.bucket.fill_axolotl", "item.bucket.empty_axolotl"),
        "tadpole" => ("tadpole_bucket", "item.bucket.fill_tadpole", "item.bucket.empty_tadpole"),
        "sulfur_cube" => ("sulfur_cube_bucket", "item.bucket.fill_sulfur_cube", "item.bucket.empty_sulfur_cube"),
        _ => return None,
    })
}

/// The creature a bucket holds, if it holds one.
pub fn in_bucket(item: &str) -> Option<&str> {
    item.strip_suffix("_bucket").filter(|kind| bucket_of(kind).is_some())
}

const AXOLOTLS: [&str; 5] = ["lucy", "wild", "gold", "cyan", "blue"];

/// The bucket with a creature in it, keeping all that makes it that one.
fn bucketed(m: &Mob) -> Stack {
    let mut parts = Vec::new();
    if let Some(name) = &m.name {
        parts.push(("custom_name".to_owned(), Tag::String(name.clone())));
    }
    let mut kept = vec![("Health".to_owned(), Tag::Float(m.health))];
    for (bit, name) in [(NO_AI, "NoAI"), (SILENT, "Silent"), (GLOWING, "Glowing"), (INVULNERABLE, "Invulnerable"), (NO_GRAVITY, "NoGravity")] {
        if m.marks.has(bit) {
            kept.push((name.to_owned(), Tag::Byte(1)));
        }
    }
    let word = |w: &str| Tag::String(w.to_owned());
    match m.kind {
        Kind::Axolotl | Kind::Tadpole | Kind::SulfurCube => {
            // (A tadpole's age counts up to when it is a frog.)
            let age = if m.kind == Kind::Tadpole { m.timer as i32 } else { -(m.baby.min(GROW_TICKS) as i32) };
            kept.push(("Age".to_owned(), Tag::Int(age)));
            kept.push(("AgeLocked".to_owned(), Tag::Byte(i8::from(m.marks.has(AGE_LOCKED)))));
            if m.kind == Kind::Axolotl {
                parts.push(("axolotl/variant".to_owned(), word(AXOLOTLS[m.look.clamp(0, 4) as usize])));
            }
        }
        Kind::TropicalFish => {
            let colour = |n: i32| word(crate::components::DYES[(n & 15) as usize]);
            let pattern = crate::components::FISH_PATTERNS.iter().find(|p| p.1 == m.look & 0xFFFF).map_or("kob", |p| p.0);
            parts.push(("tropical_fish/pattern".to_owned(), word(pattern)));
            parts.push(("tropical_fish/base_color".to_owned(), colour(m.look >> 16)));
            parts.push(("tropical_fish/pattern_color".to_owned(), colour(m.look >> 24)));
        }
        _ => {}
    }
    if let Some(tag) = m.gear.iter().find(|g| g.0 == BODY_SLOT).and_then(|g| crate::playerdata::item_tag(0, &g.stack().to_raw())) {
        parts.push(("sulfur_cube_content".to_owned(), tag));
    }
    parts.push(("bucket_entity_data".to_owned(), Tag::Compound(kept)));
    let item = bucket_of(m.kind.name()).and_then(|b| crate::drops::item_named(b.0)).unwrap_or(0);
    Stack { data: crate::components::from_nbt(Some(&Tag::Compound(parts))), ..Stack::new(item, 1) }
}

/// Why a suspicious stew does what it does: the flower it was made with.
fn flower_stew(flower: &str) -> Option<Stack> {
    let (effect, ticks) = match flower {
        "allium" => ("fire_resistance", 60),
        "azure_bluet" | "open_eyeblossom" => ("blindness", 220),
        "blue_orchid" | "dandelion" | "golden_dandelion" => ("saturation", 7),
        "closed_eyeblossom" => ("nausea", 140),
        "cornflower" => ("jump_boost", 100),
        "lily_of_the_valley" => ("poison", 220),
        "orange_tulip" | "pink_tulip" | "red_tulip" | "white_tulip" => ("weakness", 140),
        "oxeye_daisy" => ("regeneration", 140),
        "poppy" | "torchflower" => ("night_vision", 100),
        "wither_rose" => ("wither", 140),
        _ => return None,
    };
    let list = vec![crate::nbt::compound([("id", Tag::String(format!("minecraft:{effect}"))), ("duration", Tag::Int(ticks))])];
    let data = crate::components::from_nbt(Some(&crate::nbt::compound([("suspicious_stew_effects", Tag::List(list))])));
    Some(Stack { data, ..some_of("suspicious_stew", 1) })
}

impl Mobs {
    /// A player used what they hold (or their bare hand) on a creature. `None` if it does
    /// nothing to it that is told here.
    pub fn touch(&self, shared: &Shared, by: &Reach<'_>, entity: i32) -> Option<Took> {
        self.touched(shared, by, entity).or_else(|| self.dressed_by_hand(shared, by.held, entity).then_some(Took::One))
    }

    /// What says so is put on whoever it is used on, where they have nothing yet
    /// (`Equippable.equipOnTarget`).
    fn dressed_by_hand(&self, shared: &Shared, held: &Stack, entity: i32) -> bool {
        let Some(how) = crate::uses::says(held, "equippable").filter(|how| crate::uses::yes(how, "equip_on_interact", false)) else { return false };
        let (Some(slot), Some(at)) = (how.get("slot").and_then(Tag::as_str), gear::equipped_slot(held)) else { return false };
        self.with(entity, |m| {
            // (Nobody rides a saddled one off with a harness in hand: see `ride`.)
            let may = m.dead == 0 && suits(m.kind, held, slot) && room_in(m, at);
            if may {
                put_on(shared, m, at, Stack { count: 1, ..held.clone() });
            }
            may
        }).unwrap_or(false)
    }

    fn touched(&self, shared: &Shared, by: &Reach<'_>, entity: i32) -> Option<Took> {
        let mut state = self.state();
        let State { list, rng, lovers, .. } = &mut *state;
        let m = list.iter_mut().find(|m| m.id == entity && m.dead == 0)?;
        let held = by.held;
        let name = crate::drops::item_name(held.item).filter(|_| !held.is_empty()).unwrap_or("");
        let mine = m.owner == Some(by.who);
        let one = || Stack { count: 1, ..held.clone() };
        let grown = m.baby == 0;
        let ridden = m.rider.is_some();
        // What it wears comes off with shears.
        let may_undress = if m.kind == Kind::Wolf { mine } else { !ridden };
        if let Some(off) = (name == "shears" && !by.sneaking && may_undress).then(|| undress(shared, m, by.creative)).flatten() {
            shared.mobs.did(super::Deed { who: by.who, trigger: "player_sheared_equipment", creature: Some(m.kind.name()), variety: None, item: crate::drops::item_name(off.item), baby: m.baby != 0, passenger: None });
            return Some(Took::Wear(1));
        }
        if name == "golden_dandelion" && (!grown || m.kind == Kind::Tadpole) && m.kind.grows() && !crate::script::packs::in_tag("entity_type", "cannot_be_age_locked", m.kind.name()) {
            m.marks.set ^= AGE_LOCKED;
            let locked = m.marks.has(AGE_LOCKED);
            if locked {
                keep(m);
            }
            show(shared, m, vec![DataEntry::Bool(LOCKED, locked)]);
            heard(shared, m, if locked { "item.golden_dandelion.use" } else { "item.golden_dandelion.unuse" });
            crate::particles::show(shared, if locked { "pause_mob_growth" } else { "reset_mob_growth" }, (m.pos.0, m.pos.1 + m.kind.attr().height, m.pos.2), (0.3, 0.1, 0.3), 0.0, 15);
            return Some(Took::One);
        }
        if name == "shears" && shorn(shared, m, rng) {
            return Some(Took::Wear(1));
        }
        if lure::trusts(shared, m, by.who, name, rng) {
            return Some(Took::One);
        }
        if m.kind == Kind::SulfurCube && (m.view.cube.fuse.is_some() || grown) {
            if m.view.cube.fuse.is_some() {
                return None;
            }
            if matches!(name, "flint_and_steel" | "fire_charge") && cube::prime(shared, m, false) {
                heard(shared, m, if name == "fire_charge" { "item.firecharge.use" } else { "item.flintandsteel.use" });
                return Some(if name == "fire_charge" { Took::One } else { Took::Wear(1) });
            }
            if name == "shears" && cube::shorn(shared, m) {
                return Some(Took::Wear(1));
            }
            if cube::swallows(name) {
                let took = cube::swallow(shared, m, held);
                if took {
                    shared.mobs.did(super::Deed { who: by.who, trigger: "player_interacted_with_entity", creature: Some("sulfur_cube"), variety: None, item: Some(name), baby: m.baby != 0, passenger: None });
                }
                return Some(if took { Took::One } else { Took::Nothing });
            }
        }
        if m.kind == Kind::SulfurCube && !grown && eats(m.kind, name) && !m.marks.has(AGE_LOCKED) {
            m.baby = m.baby.saturating_sub((m.baby / 10).max(1)).max(1);
            heard(shared, m, "entity.small_sulfur_cube.eat");
            crate::particles::show(shared, "happy_villager", (m.pos.0, m.pos.1 + 0.3, m.pos.2), (0.2, 0.2, 0.2), 0.0, 3);
            return Some(Took::One);
        }
        // An egg of its own kind: a baby beside it.
        if name.strip_suffix("_spawn_egg") == Some(m.kind.name()) && has_young(m.kind) {
            let (kind, at, look, collar) = (m.kind, m.pos, m.look, m.collar);
            let owner = m.owner.filter(|_| m.tamed && matches!(kind, Kind::Wolf | Kind::Cat));
            let young = offspring(shared, kind, at, look, collar, owner, held, rng);
            list.push(young);
            return Some(Took::One);
        }
        // Into a bucket of water (a sulfur cube, into an empty one).
        if let Some((_, fill, _)) = bucket_of(m.kind.name()).filter(|_| name == if m.kind == Kind::SulfurCube { "bucket" } else { "water_bucket" }) {
            heard(shared, m, fill);
            if let Some((item, _, _)) = bucket_of(m.kind.name()) {
                shared.mobs.did(super::Deed { who: by.who, trigger: "filled_bucket", creature: None, variety: None, item: Some(item), baby: m.baby != 0, passenger: None });
            }
            let bucket = bucketed(m);
            let id = m.id;
            list.retain(|m| m.id != id);
            shared.players.broadcast(frame(&RemoveEntities { entity_ids: vec![id] }));
            return Some(Took::Swapped(bucket));
        }
        if horse(m.kind) {
            return on_horse(shared, m, by, name, one(), rng, lovers);
        }
        if nautilus(m.kind) {
            return on_nautilus(shared, m, by, name, one(), rng);
        }
        if allay::doubles(shared, m, name) {
            let other = allay::double(shared, m, rng);
            list.push(other);
            return Some(Took::One);
        }
        // A panda on its back gets up when it is touched, whatever with (`Panda.mobInteract`).
        if m.kind == Kind::Panda && super::quirks::panda_gets_up(shared, m) {
            return Some(Took::Nothing);
        }
        match m.kind {
            Kind::Allay => allay::touched(shared, m, by),
            Kind::Dolphin if crate::script::packs::in_tag("item", "fishes", name) => {
                heard(shared, m, "entity.dolphin.eat");
                if grown {
                    dolphin::set_fed(shared, m, true);
                } else if !m.marks.has(AGE_LOCKED) {
                    m.baby = m.baby.saturating_sub((m.baby / 10).max(1)).max(1);
                    crate::particles::show(shared, "happy_villager", (m.pos.0, m.pos.1 + 0.3, m.pos.2), (0.2, 0.2, 0.2), 0.0, 3);
                }
                Some(Took::One)
            }
            Kind::Armadillo if name == "brush" && grown => {
                shared.mobs.did(super::Deed { who: by.who, trigger: "player_interacted_with_entity", creature: Some("armadillo"), variety: None, item: Some("brush"), baby: false, passenger: None });
                drop_from(shared, m, 0.4, "brush/armadillo", some_of("armadillo_scute", 1));
                heard(shared, m, "entity.armadillo.brush");
                Some(Took::Wear(16))
            }
            Kind::IronGolem if name == "iron_ingot" && m.health < m.most_health() => {
                m.health = (m.health + 25.0).min(m.most_health());
                show(shared, m, vec![DataEntry::Float(HEALTH, m.health)]);
                heard(shared, m, "entity.iron_golem.repair");
                Some(Took::One)
            }
            Kind::Creeper if crate::script::packs::in_tag("item", "creeper_igniters", name) => {
                m.marks.set |= LIT;
                crate::happen::later(crate::happen::Of::CreeperLit, || about![m.id]);
                show(shared, m, vec![DataEntry::Bool(IGNITED, true)]);
                heard(shared, m, if name == "fire_charge" { "item.firecharge.use" } else { "item.flintandsteel.use" });
                Some(if name == "fire_charge" { Took::One } else { Took::Wear(1) })
            }
            Kind::Wolf if m.tamed && mine && grown => {
                let worn = m.gear.iter().position(|g| g.0 == BODY_SLOT);
                match worn {
                    None if suits(m.kind, held, "body") => {
                        put_on(shared, m, BODY_SLOT, one());
                        Some(Took::One)
                    }
                    Some(i) if name == "armadillo_scute" && m.sitting => {
                        let stack = m.gear[i].stack();
                        let worn = crate::enchant::damage(&stack);
                        if worn == 0 {
                            return None;
                        }
                        let step = crate::iteminfo::uses(&stack).unwrap_or(64) / 8;
                        let left = worn.saturating_sub(step);
                        m.gear.remove(i);
                        m.gear.extend(Piece::of(BODY_SLOT, crate::enchant::with_damage(&stack, left), gear::KEPT));
                        script::show_gear(shared, m, &[]);
                        heard(shared, m, "item.wolf_armor.repair");
                        shared.mobs.did(super::Deed { who: by.who, trigger: "player_interacted_with_entity", creature: Some("wolf"), variety: None, item: Some("armadillo_scute"), baby: m.baby != 0, passenger: None });
                        Some(Took::One)
                    }
                    _ => None,
                }
            }
            Kind::HappyGhast if grown && suits(m.kind, held, "body") && !m.saddled => {
                put_on(shared, m, BODY_SLOT, one());
                Some(Took::One)
            }
            Kind::Mooshroom if grown && name == "bowl" => {
                let stew = m.carry.take().map(|raw| Stack::from_raw(&raw));
                heard(shared, m, if stew.is_some() { "entity.mooshroom.suspicious_milk" } else { "entity.mooshroom.milk" });
                Some(Took::Swapped(stew.unwrap_or_else(|| some_of("mushroom_stew", 1))))
            }
            // A brown one fed a flower gives the stew that flower makes.
            Kind::Mooshroom if grown && m.look == 1 && flower_stew(name).is_some() => {
                if m.carry.is_some() {
                    crate::particles::show(shared, "smoke", (m.pos.0, m.pos.1 + 0.7, m.pos.2), (0.5, 0.0, 0.5), 0.2, 2);
                    return Some(Took::Nothing);
                }
                m.carry = flower_stew(name).map(|s| s.to_raw());
                heard(shared, m, "entity.mooshroom.eat");
                crate::particles::show(shared, "happy_villager", (m.pos.0, m.pos.1 + 0.7, m.pos.2), (0.5, 0.0, 0.5), 0.2, 4);
                Some(Took::One)
            }
            Kind::Parrot => on_parrot(shared, m, by, name, rng),
            Kind::Tadpole if eats(m.kind, name) && !m.marks.has(AGE_LOCKED) => {
                // Each ball of slime takes a tenth off what is left.
                m.timer += (24_000u32.saturating_sub(m.timer) / 10).max(1);
                heard(shared, m, "entity.frog.eat");
                crate::particles::show(shared, "happy_villager", (m.pos.0, m.pos.1 + 0.3, m.pos.2), (0.2, 0.2, 0.2), 0.0, 3);
                Some(Took::One)
            }
            _ => None,
        }
    }

    /// The first creature in a block a dispenser can do this to: put on it what it wears, a
    /// chest on a donkey, shears to its wool, a brush to an armadillo.
    pub fn dispensed(&self, shared: &Shared, at: (i32, i32, i32), stack: &Stack) -> bool {
        let name = crate::drops::item_name(stack.item).unwrap_or("");
        let one = Stack { count: 1, ..stack.clone() };
        let dispensable = crate::uses::says(stack, "equippable").is_some_and(|how| crate::uses::yes(&how, "dispensable", true));
        let mut state = self.state();
        let State { list, rng, .. } = &mut *state;
        let inside = |m: &Mob| {
            let (half, tall) = (m.kind.attr().width / 2.0, m.kind.attr().height);
            let (x, y, z) = (f64::from(at.0), f64::from(at.1), f64::from(at.2));
            m.dead == 0 && m.pos.0 + half > x && m.pos.0 - half < x + 1.0 && m.pos.2 + half > z && m.pos.2 - half < z + 1.0 && m.pos.1 + tall > y && m.pos.1 < y + 1.0
        };
        for m in list.iter_mut().filter(|m| inside(m)) {
            let done = match name {
                "shears" => cube::shorn(shared, m) || shorn(shared, m, rng),
                "brush" if m.kind == Kind::Armadillo && m.baby == 0 => {
                    drop_from(shared, m, 0.4, "brush/armadillo", some_of("armadillo_scute", 1));
                    heard(shared, m, "entity.armadillo.brush");
                    true
                }
                "chest" if carries_chest(m.kind) && m.tamed && m.pack.is_none() => {
                    give_chest(shared, m);
                    true
                }
                _ if takes_saddle(m.kind) && suits(m.kind, stack, "saddle") && dispensable && room_in(m, SADDLE_SLOT) => {
                    put_on(shared, m, SADDLE_SLOT, one.clone());
                    true
                }
                _ if body_wear(m.kind) && suits(m.kind, stack, "body") && dispensable && room_in(m, BODY_SLOT) => {
                    put_on(shared, m, BODY_SLOT, one.clone());
                    true
                }
                // Whoever picks things up can be dressed too.
                _ => gear::dressed_by_dispenser(shared, m, &one),
            };
            if done {
                return true;
            }
        }
        // The sheep and mooshrooms shorn as by hand.
        let wool = (name == "shears").then(|| list.iter().find(|m| inside(m) && (m.kind == Kind::Sheep && !m.sheared || m.kind == Kind::Mooshroom) && m.baby == 0).map(|m| m.id)).flatten();
        drop(state);
        wool.is_some_and(|id| self.shear(shared, id))
    }

    /// A creature out of a bucket, as it was when it went in.
    pub fn out_of_bucket(&self, shared: &Shared, at: (i32, i32, i32), bucket: &Stack) -> bool {
        let Some((kind, full)) = crate::drops::item_name(bucket.item).and_then(|n| Some((Kind::of_structure(in_bucket(n)?)?, n))) else { return false };
        let parts = crate::components::to_nbt(&bucket.data);
        let part = |key: &str| parts.iter().find(|(k, _)| k.trim_start_matches("minecraft:") == key).map(|(_, v)| v);
        let mut state = self.state();
        let State { list, rng, .. } = &mut *state;
        let mut m = make(shared, kind, (f64::from(at.0) + 0.5, f64::from(at.1), f64::from(at.2) + 0.5), Some((at.0 >> 4, at.2 >> 4)), rng);
        keep(&mut m);
        if let Some(kept) = part("bucket_entity_data") {
            let number = |key: &str| kept.get(key).and_then(crate::script::snbt::number);
            if let Some(health) = number("Health").filter(|h| h.is_finite()) {
                m.health = (health as f32).clamp(0.5, m.most_health());
            }
            for (bit, name) in [(NO_AI, "NoAI"), (SILENT, "Silent"), (GLOWING, "Glowing"), (INVULNERABLE, "Invulnerable"), (NO_GRAVITY, "NoGravity"), (AGE_LOCKED, "AgeLocked")] {
                if number(name).is_some_and(|n| n != 0.0) {
                    m.marks.set |= bit;
                }
            }
            match number("Age") {
                Some(age) if kind == Kind::Tadpole => m.timer = age.clamp(0.0, 24_000.0) as u32,
                Some(age) if age < 0.0 => m.baby = (-age).min(f64::from(GROW_TICKS)) as u32,
                _ => {}
            }
        }
        let word = |key: &str| part(key).and_then(Tag::as_str).map(|w| w.trim_start_matches("minecraft:").to_owned());
        if let Some(i) = word("axolotl/variant").and_then(|w| AXOLOTLS.iter().position(|a| *a == w)) {
            m.look = i as i32;
        }
        if let Some(pattern) = word("tropical_fish/pattern").and_then(|w| crate::components::FISH_PATTERNS.iter().find(|p| p.0 == w).map(|p| p.1)) {
            let colour = |key: &str| word(key).and_then(|w| crate::components::DYES.iter().position(|d| *d == w)).unwrap_or(0) as i32;
            m.look = pattern | colour("tropical_fish/base_color") << 16 | colour("tropical_fish/pattern_color") << 24;
        }
        m.name = part("custom_name").map(crate::script::rich::plain).filter(|n| !n.is_empty());
        if kind == Kind::SulfurCube {
            m.size = cube::size_of(m.baby > 0);
            m.health = m.health.min(cube_health(kind, m.size));
            if let Some(block) = part("sulfur_cube_content").and_then(crate::playerdata::item_from_tag) {
                cube::swallow(shared, &mut m, &Stack::from_raw(&block));
            }
        }
        let mut entries = variety_data(&m);
        if kind == Kind::SulfurCube {
            entries.push(cube::from_bucket());
            entries.push(DataEntry::Int(SLIME_SIZE, i32::from(m.size)));
        }
        if m.baby > 0 {
            entries.push(baby_data(&m));
        }
        if !entries.is_empty() {
            show(shared, &m, entries);
        }
        if let Some((_, _, sound)) = in_bucket(full).and_then(bucket_of) {
            heard(shared, &m, sound);
        }
        list.push(m);
        true
    }

    /// What a mount's window shows, when this player may open it: how many columns of chest it
    /// has, and its saddle, body wear and pack. `riding` only for the one they are on.
    pub fn mount_store(&self, entity: i32) -> Option<MountStore> {
        let state = self.state();
        let m = state.list.iter().find(|m| m.id == entity && m.dead == 0 && m.baby == 0)?;
        if !(horse(m.kind) || nautilus(m.kind) || matches!(m.kind, Kind::Camel | Kind::CamelHusk)) || !(m.tamed || matches!(m.kind, Kind::Camel | Kind::CamelHusk)) {
            return None;
        }
        Some(MountStore { columns: columns(m), stacks: mount_stacks(m), saddle: takes_saddle(m.kind), body: body_wear(m.kind), kind: m.kind.name(), pos: m.pos, rider: m.rider.map(|r| r.0) })
    }

    /// The pockets of a creature commands reach: the first one's number, the chest it carries
    /// (where it could have one) and what is in them.
    #[allow(clippy::type_complexity)]
    pub fn pack(&self, id: i32) -> Option<(usize, Option<Vec<u8>>, Vec<Vec<u8>>)> {
        self.with(id, |m| {
            let chested = matches!(m.kind, Kind::Donkey | Kind::Mule | Kind::Llama | Kind::TraderLlama);
            if !chested && !matches!(m.kind, Kind::Villager | Kind::WanderingTrader) {
                return None;
            }
            let room = if chested { columns(m) * 3 } else { 8 };
            let mut all = m.pack.clone().unwrap_or_default();
            all.resize(room, vec![0]);
            let chest = chested.then(|| if m.pack.is_some() { some_of("chest", 1).to_raw() } else { vec![0] });
            Some((if chested { 500 } else { 300 }, chest, all))
        }).flatten()
    }

    /// Puts a stack in one of them (499 is the chest itself).
    pub fn put_in_pack(&self, shared: &Shared, id: i32, slot: usize, stack: &[u8]) -> bool {
        let Some((first, chest, mut all)) = self.pack(id) else { return false };
        let empty = crate::drops::count_of(stack) == 0;
        self.with(id, |m| {
            if slot == 499 {
                // (Nothing but a chest goes there; with it goes what was in it.)
                let is_chest = crate::container::item_of(stack) == crate::drops::item_named("chest");
                if chest.is_none() || !(empty || is_chest) {
                    return false;
                }
                if empty != m.pack.is_none() {
                    m.pack = (!empty).then(Vec::new);
                    show(shared, m, vec![DataEntry::Bool(HAS_CHEST, !empty)]);
                }
            } else {
                let Some(there) = slot.checked_sub(first).and_then(|i| all.get_mut(i)) else { return false };
                *there = if empty { vec![0] } else { stack.to_vec() };
                m.pack = Some(all);
            }
            keep(m);
            true
        }).unwrap_or(false)
    }

    /// Puts back what a mount's window holds after a click. False, with nothing changed, if it
    /// is not as it `was` when the click was worked out.
    pub fn store_mount(&self, shared: &Shared, entity: i32, was: &[Vec<u8>], stacks: &[Vec<u8>]) -> bool {
        self.with(entity, |m| {
            if mount_stacks(m) != was {
                return false;
            }
            let saddle = stacks.first().map_or(Stack::EMPTY, |s| Stack::from_raw(s));
            if saddle != saddle_of(m) {
                if saddle.is_empty() {
                    m.gear.retain(|g| g.0 != SADDLE_SLOT);
                    m.saddled = false;
                    shared.players.broadcast(frame(&saddle_packet(m)));
                } else {
                    put_on(shared, m, SADDLE_SLOT, saddle);
                }
            }
            let body = stacks.get(1).map_or(Stack::EMPTY, |s| Stack::from_raw(s));
            let was = m.gear.iter().find(|g| g.0 == BODY_SLOT).map_or(Stack::EMPTY, Piece::stack);
            if body != was {
                m.gear.retain(|g| g.0 != BODY_SLOT);
                if !body.is_empty() {
                    sounds_on(shared, m, BODY_SLOT, &body);
                }
                m.gear.extend(Piece::of(BODY_SLOT, body, gear::KEPT));
                script::show_gear(shared, m, &[BODY_SLOT]);
            }
            if m.pack.is_some() {
                m.pack = Some(stacks.iter().skip(2).cloned().collect());
            }
            keep(m);
            true
        })
        .unwrap_or(false)
    }
}

/// What a mount's window shows: its saddle, what it wears and what it carries.
fn mount_stacks(m: &Mob) -> Vec<Vec<u8>> {
    let mut stacks = vec![saddle_of(m).to_raw()];
    stacks.push(m.gear.iter().find(|g| g.0 == BODY_SLOT).map_or_else(|| vec![0], |g| g.stack().to_raw()));
    stacks.extend(m.pack.iter().flat_map(|p| p.iter().cloned()).chain(std::iter::repeat(vec![0])).take(columns(m) * 3));
    stacks
}

/// A mount's window: see [`Mobs::mount_store`].
pub struct MountStore {
    pub columns: usize,
    pub stacks: Vec<Vec<u8>>,
    pub saddle: bool,
    pub body: bool,
    pub kind: &'static str,
    pub pos: (f64, f64, f64),
    pub rider: Option<Uuid>,
}

/// A wolf's armour wears by the harm it took, cracking as it goes.
pub(super) fn armour_worn(shared: &Shared, m: &mut Mob, at: usize, by: u32) {
    let stack = m.gear.remove(at).stack();
    let most = crate::iteminfo::uses(&stack).unwrap_or(64);
    let (was, now) = (crate::enchant::damage(&stack), crate::enchant::damage(&stack) + by);
    // Its looks change at a quarter, a half and three quarters worn (the game's `Crackiness`).
    let cracks = |worn: u32| [0.95, 0.69, 0.32].iter().filter(|left| 1.0 - f64::from(worn) / f64::from(most) < **left).count();
    if now >= most {
        heard(shared, m, "item.wolf_armor.break");
        script::show_gear(shared, m, &[BODY_SLOT]);
        return;
    }
    if cracks(now) != cracks(was) {
        heard(shared, m, "item.wolf_armor.crack");
        if let (Some(particle), Some(options)) = (crate::particles::id("item"), crate::particles::options(shared, "item", &["armadillo_scute"])) {
            crate::particles::show_with(shared, particle, options, (m.pos.0, m.pos.1 + 1.0, m.pos.2), (0.2, 0.1, 0.2), 0.1, 20);
        }
    }
    m.gear.extend(Piece::of(BODY_SLOT, crate::enchant::with_damage(&stack, now), gear::KEPT));
    script::show_gear(shared, m, &[]);
}

fn give_chest(shared: &Shared, m: &mut Mob) {
    m.pack = Some(Vec::new());
    keep(m);
    m.home = Some((cell(m.pos.0) >> 4, cell(m.pos.2) >> 4));
    heard(shared, m, if m.kind == Kind::Donkey { "entity.donkey.chest" } else if m.kind == Kind::Mule { "entity.mule.chest" } else { "entity.llama.chest" });
    show(shared, m, vec![DataEntry::Bool(HAS_CHEST, true)]);
}

fn on_horse(shared: &Shared, m: &mut Mob, by: &Reach<'_>, name: &str, one: Stack, rng: &mut Rng, lovers: &mut std::collections::HashMap<i32, Uuid>) -> Option<Took> {
    let grown = m.baby == 0;
    if grown && m.tamed && by.sneaking {
        return Some(Took::Opened);
    }
    if m.rider.is_some() || name.is_empty() {
        return None;
    }
    if let Some((heal, seconds, temper, breeds)) = horse_meal(m.kind, name).filter(|_| eats(m.kind, name)) {
        let mut used = false;
        if breeds && m.tamed && grown && m.rest == 0 && m.love == 0 && !matches!(m.kind, Kind::Mule | Kind::SkeletonHorse | Kind::ZombieHorse) {
            m.love = LOVE_TICKS;
            lovers.insert(m.id, by.who);
            shared.players.broadcast_near(frame(&EntityEvent { entity_id: m.id, event: 18 }), cell(m.pos.0), cell(m.pos.2));
            used = true;
        }
        if m.health < m.most_health() {
            m.health = (m.health + heal).min(m.most_health());
            show(shared, m, vec![DataEntry::Float(9, m.health)]);
            used = true;
        }
        if !grown && seconds > 0 && !m.marks.has(AGE_LOCKED) && m.baby != ALWAYS_A_BABY {
            m.baby = m.baby.saturating_sub(seconds * 20).max(1);
            crate::particles::show(shared, "happy_villager", (m.pos.0, m.pos.1 + 0.8, m.pos.2), (0.4, 0.3, 0.4), 0.0, 4);
            used = true;
        }
        let most = if matches!(m.kind, Kind::Llama | Kind::TraderLlama) { 30 } else { 100 };
        if temper > 0 && (used || !m.tamed) && m.temper < most {
            m.temper = (m.temper + temper).min(most);
            used = true;
        }
        if used {
            let who = m.kind.name();
            heard(shared, m, &format!("entity.{}.eat", if who == "trader_llama" { "llama" } else if who.ends_with("_horse") { "horse" } else { who }));
        }
        return Some(if used { Took::One } else { Took::Nothing });
    }
    if !grown {
        return None;
    }
    if !m.tamed {
        // It rears up at anything else held out to it.
        habits::rears(shared, m);
        let who = m.kind.name();
        if !matches!(m.kind, Kind::SkeletonHorse | Kind::ZombieHorse) {
            heard(shared, m, &format!("entity.{}.angry", if who == "trader_llama" { "llama" } else { who }));
        }
        return Some(Took::Nothing);
    }
    if name == "chest" && carries_chest(m.kind) && m.pack.is_none() {
        give_chest(shared, m);
        return Some(Took::One);
    }
    if body_wear(m.kind) && suits(m.kind, &one, "body") && !m.gear.iter().any(|g| g.0 == BODY_SLOT) {
        put_on(shared, m, BODY_SLOT, one);
        return Some(Took::One);
    }
    let _ = rng;
    None
}

fn on_nautilus(shared: &Shared, m: &mut Mob, by: &Reach<'_>, name: &str, one: Stack, rng: &mut Rng) -> Option<Took> {
    if m.baby > 0 {
        return None;
    }
    if m.tamed && by.sneaking {
        return Some(Took::Opened);
    }
    // A fish in a bucket leaves the water.
    let took = || if name.ends_with("_bucket") { Took::Swapped(some_of("water_bucket", 1)) } else { Took::One };
    if eats(m.kind, name) {
        if !m.tamed {
            let tamed = rng.next() % 3 == 0;
            if tamed {
                m.tamed = true;
                m.owner = Some(by.who);
                shared.mobs.did(super::Deed { who: by.who, trigger: "tame_animal", creature: Some(m.kind.name()), variety: super::variety_name(m), item: None, baby: m.baby != 0, passenger: None });
                m.target = None;
                m.path.clear();
                keep(m);
                shared.players.broadcast(frame(&tame_data(m)));
            }
            tame_event(shared, m, tamed);
            heard(shared, m, if m.kind == Kind::Nautilus { "entity.nautilus.eat" } else { "entity.zombie_nautilus.eat" });
            return Some(took());
        }
        if m.health < m.most_health() {
            m.health = (m.health + 2.0).min(m.most_health());
            return Some(took());
        }
        return None;
    }
    if m.tamed && suits(m.kind, &one, "body") && !m.gear.iter().any(|g| g.0 == BODY_SLOT) {
        put_on(shared, m, BODY_SLOT, one);
        return Some(Took::One);
    }
    None
}

fn on_parrot(shared: &Shared, m: &mut Mob, by: &Reach<'_>, name: &str, rng: &mut Rng) -> Option<Took> {
    if !m.tamed && crate::script::packs::in_tag("item", "parrot_food", name) {
        heard(shared, m, "entity.parrot.eat");
        let tamed = rng.next() % 10 == 0;
        if tamed {
            m.tamed = true;
            m.owner = Some(by.who);
            shared.mobs.did(super::Deed { who: by.who, trigger: "tame_animal", creature: Some(m.kind.name()), variety: None, item: None, baby: m.baby != 0, passenger: None });
            keep(m);
            shared.players.broadcast(frame(&tame_data(m)));
        }
        tame_event(shared, m, tamed);
        return Some(Took::One);
    }
    // Biscuits are the death of them.
    if crate::script::packs::in_tag("item", "parrot_poisonous_food", name) {
        parrot::poisoned(shared, m);
        return Some(Took::One);
    }
    if m.tamed && m.on_ground && m.owner == Some(by.who) {
        m.sitting = !m.sitting;
        m.path.clear();
        m.target = None;
        shared.players.broadcast(frame(&tame_data(m)));
        return Some(Took::Nothing);
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    const ME: Uuid = Uuid::from_u128(1);

    fn some(name: &str) -> Stack {
        let stack = some_of(name, 1);
        assert!(!stack.is_empty(), "{name}");
        stack
    }

    fn placed(shared: &Shared, name: &str) -> i32 {
        shared.mobs.summon(shared, name, (4.5, -60.0, 4.5));
        shared.mobs.state().list.last().unwrap().id
    }

    fn touch(shared: &Shared, id: i32, name: &str, sneaking: bool) -> Option<Took> {
        let held = if name.is_empty() { Stack::EMPTY } else { some(name) };
        shared.mobs.touch(shared, &Reach { who: ME, held: &held, sneaking, creative: false }, id)
    }

    fn with<R>(shared: &Shared, id: i32, f: impl FnOnce(&mut Mob) -> R) -> R {
        shared.mobs.with(id, f).expect("it is still there")
    }

    #[test]
    fn a_spawn_egg_used_on_its_kind_gives_a_baby() {
        let shared = crate::mobs::tests::flat_with_a_player();
        for name in ["cow", "zombie", "villager", "wolf"] {
            let id = placed(&shared, name);
            let egg = format!("{name}_spawn_egg");
            assert_eq!(touch(&shared, id, &egg, false), Some(Took::One), "{name}");
            let kind = with(&shared, id, |m| m.kind);
            let state = shared.mobs.state();
            assert!(state.list.last().is_some_and(|m| m.kind == kind && m.baby > 0 && m.id != id), "{name}");
        }
        let creeper = placed(&shared, "creeper");
        assert_eq!(touch(&shared, creeper, "creeper_spawn_egg", false), None);
        assert_eq!(touch(&shared, creeper, "cow_spawn_egg", false), None);
    }

    fn tick(shared: &Shared) {
        shared.mobs.tick(shared, shared.world_ticks());
    }

    #[test]
    fn every_sound_told_of_here_is_one_the_game_has() {
        for file in [include_str!("touch.rs"), include_str!("cube.rs"), include_str!("../dispenser.rs")] {
            let words = file.split('"').skip(1).step_by(2);
            for name in words.filter(|w| ["entity.", "item.", "block."].iter().any(|p| w.starts_with(p)) && !w.contains(['{', ' ', '%']) && w.matches('.').count() > 1) {
                assert!(crate::sounds::id(name).is_some(), "{name}");
            }
        }
        for sort in ["bouncy", "fast_sliding", "explosive", "fast_flat", "high_resistance", "hot", "light", "regular", "slow_bouncy", "slow_flat", "slow_sliding", "sticky"] {
            assert!(crate::sounds::id(&format!("entity.sulfur_cube.{sort}.hit")).is_some() && crate::sounds::id(&format!("entity.sulfur_cube.{sort}.push")).is_some(), "{sort}");
        }
    }

    #[test]
    fn a_creature_comes_out_of_its_bucket_as_it_went_in() {
        let shared = crate::mobs::tests::flat_with_a_player();
        for (kind, look) in [("axolotl", 4), ("tropical_fish", 257 | 3 << 16 | 14 << 24)] {
            let id = placed(&shared, kind);
            with(&shared, id, |m| {
                m.look = look;
                m.health = 2.0;
                m.name = Some("Bob".to_owned());
            });
            let Some(Took::Swapped(bucket)) = touch(&shared, id, "water_bucket", false) else { panic!("{kind} goes into a bucket") };
            assert!(shared.mobs.with(id, |_| ()).is_none());
            assert_eq!(crate::drops::item_name(bucket.item), Some(bucket_of(kind).unwrap().0));
            // (As it is saved and read again too.)
            let bucket = Stack::from_raw(&crate::playerdata::item_from_tag(&crate::playerdata::item_tag(0, &bucket.to_raw()).unwrap()).unwrap());
            assert!(shared.mobs.out_of_bucket(&shared, (4, -60, 4), &bucket));
            let state = shared.mobs.state();
            let m = state.list.last().unwrap();
            assert_eq!((m.kind.name(), m.look, m.health, m.name.as_deref()), (kind, look, 2.0, Some("Bob")));
        }
    }

    #[test]
    fn a_donkey_carries_a_chest_that_is_kept_and_falls_when_it_dies() {
        let shared = crate::mobs::tests::flat_with_a_player();
        let id = placed(&shared, "donkey");
        assert_ne!(touch(&shared, id, "chest", false), Some(Took::One), "a wild one takes none");
        with(&shared, id, |m| m.tamed = true);
        assert_eq!(touch(&shared, id, "chest", false), Some(Took::One));
        assert_eq!(touch(&shared, id, "", true), Some(Took::Opened));
        let mut stacks = shared.mobs.mount_store(id).unwrap().stacks;
        assert_eq!(stacks.len(), 17);
        let was = stacks.clone();
        stacks[0] = some("saddle").to_raw();
        stacks[9] = Stack { count: 5, ..some("diamond") }.to_raw();
        shared.mobs.store_mount(&shared, id, &was, &stacks);
        assert_eq!(shared.mobs.mount_store(id).unwrap().stacks, stacks);
        // Saved both ways it is kept.
        let kept = with(&shared, id, |m| Kept::of(m));
        assert_eq!(Kept::from_game(&kept.to_game(), &mut Rng(1)).unwrap().pack.unwrap()[7], stacks[9]);
        let text = kept.extra_text();
        let mut back = Kept { pack: None, ..kept.clone() };
        back.read_extra(&text.split(' ').collect::<Vec<_>>());
        assert_eq!(back.pack, kept.pack);
        shared.mobs.hurt(&shared, (4.5, -60.0, 4.5), (None, "generic_kill"), id, 1000.0, f64::MAX);
        let mut fell: Vec<_> = shared.drops.swept().iter().filter_map(|d| crate::drops::item_name(crate::container::item_of(d)?)).filter(|n| *n != "leather").collect();
        fell.sort_unstable();
        assert_eq!(fell, ["chest", "diamond", "saddle"]);
    }

    #[test]
    fn a_wolfs_armour_takes_its_harm_and_wears() {
        let shared = crate::mobs::tests::flat_with_a_player();
        let id = placed(&shared, "wolf");
        with(&shared, id, |m| (m.tamed, m.owner) = (true, Some(ME)));
        assert_eq!(touch(&shared, id, "wolf_armor", false), Some(Took::One));
        let before = with(&shared, id, |m| m.health);
        shared.mobs.hurt(&shared, (5.5, -60.0, 4.5), (None, "mob_attack"), id, 4.0, f64::MAX);
        let (health, worn) = with(&shared, id, |m| (m.health, m.gear.iter().find(|g| g.0 == BODY_SLOT).map(|g| crate::enchant::damage(&g.stack()))));
        assert_eq!((health, worn), (before, Some(4)));
        with(&shared, id, |m| m.hurt = 0);
        shared.mobs.hurt(&shared, (5.5, -60.0, 4.5), (None, "mob_attack"), id, 100.0, f64::MAX);
        assert!(with(&shared, id, |m| m.health == before && m.gear.is_empty()));
    }

    #[test]
    fn a_scute_repairs_wolf_armour_and_is_noted_before_it_is_whole() {
        let shared = crate::mobs::tests::flat_with_a_player();
        let id = placed(&shared, "wolf");
        with(&shared, id, |m| (m.tamed, m.owner, m.sitting) = (true, Some(ME), true));
        assert_eq!(touch(&shared, id, "wolf_armor", false), Some(Took::One));
        shared.mobs.take_deeds();
        // Undamaged armour takes no scute and tells of no repair.
        assert_eq!(touch(&shared, id, "armadillo_scute", false), None);
        assert!(shared.mobs.take_deeds().is_empty());
        // Half-worn armour takes four scutes; each repair earns the advancement, not just the last.
        with(&shared, id, |m| {
            let previous = m.gear[0].stack();
            m.gear[0] = Piece::of(BODY_SLOT, crate::enchant::with_damage(&previous, 32), gear::KEPT).unwrap();
        });
        for want in [24, 16, 8, 0] {
            assert_eq!(touch(&shared, id, "armadillo_scute", false), Some(Took::One));
            assert_eq!(with(&shared, id, |m| crate::enchant::damage(&m.gear[0].stack())), want);
            assert!(shared.mobs.take_deeds().iter().any(|d| d.who == ME
                && d.trigger == "player_interacted_with_entity"
                && d.creature == Some("wolf")
                && d.item == Some("armadillo_scute")
                && !d.baby), "{want}");
        }
    }

    #[test]
    fn a_golden_dandelion_keeps_a_baby_small() {
        let shared = crate::mobs::tests::flat_with_a_player();
        let id = placed(&shared, "cow");
        assert_eq!(touch(&shared, id, "golden_dandelion", false), None);
        with(&shared, id, |m| m.baby = 100);
        assert_eq!(touch(&shared, id, "golden_dandelion", false), Some(Took::One));
        for _ in 0..20 {
            tick(&shared);
        }
        assert_eq!(with(&shared, id, |m| m.baby), 100);
        assert_eq!(touch(&shared, id, "golden_dandelion", false), Some(Took::One));
        for _ in 0..20 {
            tick(&shared);
        }
        assert!(with(&shared, id, |m| m.baby) < 100);
    }

    #[test]
    fn a_sulfur_cube_swallows_a_block_and_is_kicked_about() {
        let shared = crate::mobs::tests::flat_with_a_player();
        let id = placed(&shared, "sulfur_cube");
        assert_eq!(touch(&shared, id, "oak_planks", false), Some(Took::One));
        assert_eq!(touch(&shared, id, "oak_planks", false), Some(Took::Nothing));
        for _ in 0..10 {
            tick(&shared);
        }
        let (health, at) = with(&shared, id, |m| (m.health, m.pos));
        shared.mobs.hurt(&shared, (at.0 - 1.0, at.1, at.2), (None, "mob_attack"), id, 4.0, f64::MAX);
        let mut top: f64 = -60.0;
        for _ in 0..40 {
            tick(&shared);
            top = top.max(with(&shared, id, |m| m.pos.1));
        }
        let (now, went) = with(&shared, id, |m| (m.health, m.pos.0 - at.0));
        assert_eq!(now, health);
        assert!(went > 2.0 && top > -59.8, "went {went}, rose to {top}");
        // Shears take it out again, and TNT in its place can be lit.
        assert_eq!(touch(&shared, id, "shears", false), Some(Took::Wear(1)));
        assert_eq!(touch(&shared, id, "tnt", false), Some(Took::One));
        assert_eq!(touch(&shared, id, "flint_and_steel", false), Some(Took::Wear(1)));
        for _ in 0..125 {
            tick(&shared);
        }
        assert!(shared.mobs.with(id, |_| ()).is_none(), "it went off");
    }
}
