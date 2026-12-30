//! What creatures hold and wear: real items, enchantments and all. What they come with
//! (`Mob.populateDefaultEquipmentSlots` and its overrides), what they pick up, what of it
//! falls when they die, and what it does in a fight.

use super::*;
use crate::menu::Stack;

/// How likely a creature's things are to fall, unless it says otherwise.
pub(super) const USUAL: f32 = 0.085;
/// What it picked up falls for certain, whoever killed it, as it is.
pub(super) const KEPT: f32 = 2.0;

pub(super) const MAIN: u8 = 0;
const OFF: u8 = 1;
pub(super) const HEAD: u8 = 5;

/// One thing a creature has on it: the slot (as [`SLOT_NAMES`] has them), the item's name, and the
/// rest only where there is something to say, since nearly all of it is plain.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Piece(pub u8, pub &'static str, Option<Box<More>>);

#[derive(Clone, Debug, PartialEq)]
struct More {
    stack: Stack,
    chance: f32,
}

impl From<(u8, &'static str)> for Piece {
    fn from((slot, name): (u8, &'static str)) -> Self {
        Self(slot, name, None)
    }
}

impl Piece {
    /// `None` for an empty stack.
    pub fn of(slot: u8, stack: Stack, chance: f32) -> Option<Self> {
        if stack.is_empty() {
            return None;
        }
        let name = crate::drops::item_name(stack.item)?;
        let plain = stack.count == 1 && matches!(stack.data[..], [] | [0, 0]) && chance == USUAL;
        Some(Self(slot, name, (!plain).then(|| Box::new(More { stack, chance }))))
    }

    /// A patrol's or raid's captain's banner, which falls for certain.
    pub fn captains() -> Self {
        Self(HEAD, CAPTAIN_BANNER, Some(Box::new(More { stack: Stack::from_raw(&ominous_banner()), chance: KEPT })))
    }

    /// Whether this is the illagers' ominous banner.
    pub fn ominous_banner(&self) -> bool {
        self.0 == HEAD && self.1 == CAPTAIN_BANNER && self.stack().to_raw() == ominous_banner()
    }

    pub fn stack(&self) -> Stack {
        match &self.2 {
            Some(more) => more.stack.clone(),
            None => crate::drops::item_named(self.1).map_or(Stack::EMPTY, |item| Stack::new(item, 1)),
        }
    }

    pub fn chance(&self) -> f32 {
        self.2.as_ref().map_or(USUAL, |m| m.chance)
    }

    fn enchanted(&self) -> bool {
        self.2.as_ref().is_some_and(|m| !crate::enchant::on(&m.stack).is_empty())
    }

    /// `slot:name`, and where there is more to it, the stack in hex and its chance.
    pub fn to_text(&self) -> String {
        match &self.2 {
            None => format!("{}:{}", self.0, self.1),
            Some(m) => format!("{}:{}:{}:{}", self.0, self.1, m.stack.to_raw().iter().map(|b| format!("{b:02x}")).collect::<String>(), m.chance),
        }
    }

    pub fn from_text(text: &str) -> Option<Self> {
        let parts: Vec<&str> = text.split(':').collect();
        let slot = parts.first()?.parse().ok()?;
        let name = crate::drops::item_named(parts.get(1)?).and_then(crate::drops::item_name)?;
        let more = parts.get(2).zip(parts.get(3)).and_then(|(hex, chance)| {
            let raw: Option<Vec<u8>> = (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(hex.get(i..i + 2)?, 16).ok()).collect();
            Self::of(slot, Stack::from_raw(&raw?), chance.parse().ok()?)
        });
        // (Banners were kept by name alone once.)
        Some(more.unwrap_or_else(|| if name == CAPTAIN_BANNER { Self::captains() } else { Self(slot, name, None) }))
    }
}

/// `equipment` and `drop_chances`, as the game saves them.
pub(super) fn to_game(gear: &[Piece], saddled: bool) -> Vec<(String, crate::nbt::Tag)> {
    use crate::nbt::Tag;
    let named = |p: &Piece| SLOT_NAMES.get(usize::from(p.0)).map(|s| (*s).to_owned());
    let mut worn: Vec<(String, Tag)> = gear
        .iter()
        .filter_map(|p| {
            let Tag::Compound(mut item) = crate::playerdata::item_tag(0, &p.stack().to_raw())? else { return None };
            item.retain(|(k, _)| k != "Slot");
            Some((named(p)?, Tag::Compound(item)))
        })
        .collect();
    if saddled && !worn.iter().any(|(s, _)| s == "saddle") {
        worn.push(("saddle".to_owned(), crate::nbt::compound([("id", Tag::String("minecraft:saddle".into())), ("count", Tag::Int(1))])));
    }
    let chances: Vec<(String, Tag)> = gear.iter().filter(|p| p.chance() != USUAL).filter_map(|p| Some((named(p)?, Tag::Float(p.chance())))).collect();
    [("equipment", worn), ("drop_chances", chances)].into_iter().filter(|(_, l)| !l.is_empty()).map(|(k, l)| (k.to_owned(), Tag::Compound(l))).collect()
}

/// What a saved creature holds and wears, and whether it is saddled.
pub(super) fn from_game(tag: &crate::nbt::Tag) -> (Vec<Piece>, bool) {
    use crate::nbt::Tag;
    let (mut gear, mut saddled) = (Vec::new(), false);
    let chances = tag.get("drop_chances");
    if let Some(Tag::Compound(slots)) = tag.get("equipment") {
        for (slot, item) in slots {
            let Some(stack) = crate::playerdata::item_from_tag(item).map(|raw| Stack::from_raw(&raw)) else { continue };
            let saddle = slot == "saddle" && crate::uses::says(&stack, "equippable").is_some_and(|how| how.get("slot").and_then(Tag::as_str) == Some("saddle"));
            saddled |= saddle;
            // (An ordinary one is not kept as a thing of its own.)
            if saddle && stack == super::touch::some_of("saddle", 1) {
                continue;
            }
            if let Some(i) = SLOT_NAMES.iter().position(|s| s == slot) {
                let chance = chances.and_then(|c| c.get(slot)).and_then(crate::script::snbt::number).map_or(USUAL, |c| c as f32);
                gear.extend(Piece::of(i as u8, stack, chance));
            }
        }
    }
    (gear, saddled)
}

/// How hard the world is on players at a spot, from 0 to 1 (`DifficultyInstance.getSpecialMultiplier`).
pub(super) fn hardness(shared: &Shared, at: (f64, f64, f64)) -> f64 {
    ((crate::dwell::hard_at(shared, at.0, at.2) - 2.0) / 2.0).clamp(0.0, 1.0)
}

impl crate::enchant::Dice for Rng {
    fn below(&mut self, bound: u32) -> u32 {
        (self.next() % u64::from(bound.max(1))) as u32
    }

    fn unit(&mut self) -> f32 {
        Rng::unit(self) as f32
    }
}

fn zombie(kind: Kind) -> bool {
    matches!(kind, Kind::Zombie | Kind::Husk | Kind::ZombieVillager)
}

fn skeleton(kind: Kind) -> bool {
    matches!(kind, Kind::Skeleton | Kind::Stray | Kind::Bogged | Kind::Parched)
}

/// What a new creature holds and wears: archers their bows, illagers and piglins their weapons,
/// and (the oftener the harder) zombies and skeletons armour, with now and then an enchantment.
pub(super) fn equipment(kind: Kind, difficulty: u8, hard: f64, rng: &mut Rng) -> Vec<Piece> {
    let mut gear: Vec<Piece> = Vec::new();
    if zombie(kind) || skeleton(kind) {
        armour(difficulty, hard, &mut gear, rng);
    }
    let held = match kind {
        _ if zombie(kind) => (rng.unit() < if difficulty == 3 { 0.05 } else { 0.01 }).then(|| match rng.next() % 6 {
            0 => "iron_sword",
            1 => "iron_spear",
            _ => "iron_shovel",
        }),
        Kind::Skeleton | Kind::Stray | Kind::Bogged | Kind::Parched | Kind::Illusioner => Some("bow"),
        Kind::Pillager => Some("crossbow"),
        Kind::Vindicator => Some("iron_axe"),
        Kind::Vex => Some("iron_sword"),
        Kind::WitherSkeleton => Some("stone_sword"),
        Kind::PiglinBrute => Some("golden_axe"),
        Kind::ZombifiedPiglin => Some(if rng.next() % 20 == 0 { "golden_spear" } else { "golden_sword" }),
        Kind::Piglin => Some(match rng.next() % 20 {
            0..=9 => "crossbow",
            10 => "golden_spear",
            _ => "golden_sword",
        }),
        Kind::Frostbite => (rng.unit() > 0.75).then_some("ice_ball"),
        Kind::Drowned => (rng.unit() > 0.9).then(|| if rng.next() % 16 < 10 { "trident" } else { "fishing_rod" }),
        Kind::Fox => (rng.unit() < 0.2).then(|| match rng.unit() {
            n if n < 0.05 => "emerald",
            n if n < 0.2 => "egg",
            n if n < 0.4 => if rng.next() % 2 == 0 { "rabbit_foot" } else { "rabbit_hide" },
            n if n < 0.6 => "wheat",
            n if n < 0.8 => "leather",
            _ => "feather",
        }),
        _ => None,
    };
    gear.extend(held.map(|name| Piece::from((MAIN, name))));
    if kind == Kind::Piglin {
        for (slot, name) in [(HEAD, "golden_helmet"), (4, "golden_chestplate"), (3, "golden_leggings"), (2, "golden_boots")] {
            if rng.unit() < 0.1 {
                gear.push((slot, name).into());
            }
        }
    }
    // Some come with enchanted things.
    if zombie(kind) || skeleton(kind) || matches!(kind, Kind::Drowned | Kind::Frostbite | Kind::ZombifiedPiglin | Kind::Piglin | Kind::Pillager | Kind::Vindicator | Kind::Vex) {
        for p in &mut gear {
            if rng.unit() < hard * if p.0 == MAIN { 0.25 } else { 0.5 } {
                enchant(p, hard, rng);
            }
        }
    }
    if kind == Kind::Pillager && rng.next() % 300 == 0 {
        if let Some(p) = gear.iter_mut().find(|p| p.0 == MAIN) {
            with_provider(p, "pillager_spawn_crossbow", hard, rng);
        }
    }
    let certain = |slot: u8, name: &str, chance: f32| crate::drops::item_named(name).and_then(|i| Piece::of(slot, Stack::new(i, 1), chance));
    match kind {
        Kind::Drowned if rng.unit() < 0.03 => gear.extend(certain(OFF, "nautilus_shell", KEPT)),
        Kind::Vex => gear.iter_mut().for_each(|p| *p = certain(p.0, p.1, 0.0).unwrap_or_else(|| p.clone())),
        // A fox lets go of what it has in its mouth, whatever kills it.
        Kind::Fox => gear.iter_mut().for_each(|p| *p = certain(p.0, p.1, KEPT).unwrap_or_else(|| p.clone())),
        // Pumpkins at Halloween.
        _ if (zombie(kind) || skeleton(kind) || matches!(kind, Kind::Drowned | Kind::Frostbite | Kind::ZombifiedPiglin | Kind::WitherSkeleton)) && halloween() && !gear.iter().any(|p| p.0 == HEAD) && rng.unit() < 0.25 => {
            gear.extend(certain(HEAD, if rng.unit() < 0.1 { "jack_o_lantern" } else { "carved_pumpkin" }, 0.0));
        }
        _ => {}
    }
    gear
}

/// Armour from leather to diamond, from the head down (`Mob.populateDefaultEquipmentSlots`).
fn armour(difficulty: u8, hard: f64, gear: &mut Vec<Piece>, rng: &mut Rng) {
    const PIECES: [[&str; 4]; 6] = [
        ["leather_helmet", "leather_chestplate", "leather_leggings", "leather_boots"],
        ["copper_helmet", "copper_chestplate", "copper_leggings", "copper_boots"],
        ["golden_helmet", "golden_chestplate", "golden_leggings", "golden_boots"],
        ["chainmail_helmet", "chainmail_chestplate", "chainmail_leggings", "chainmail_boots"],
        ["iron_helmet", "iron_chestplate", "iron_leggings", "iron_boots"],
        ["diamond_helmet", "diamond_chestplate", "diamond_leggings", "diamond_boots"],
    ];
    if rng.unit() >= 0.15 * hard {
        return;
    }
    let tier = (rng.next() % 3) as usize + (0..3).filter(|_| rng.unit() < 0.1087).count();
    let stop = if difficulty == 3 { 0.1 } else { 0.25 };
    for (i, piece) in PIECES[tier].iter().enumerate() {
        if i > 0 && rng.unit() < stop {
            break;
        }
        gear.push((HEAD - i as u8, *piece).into());
    }
}

/// The game's enchantment providers as its own files have them; a data pack's file of the
/// same name takes its place (`data/<pack>/enchantment_provider/…`).
const PROVIDERS: [(&str, &str); 6] = [
    ("mob_spawn_equipment", r##"{"type":"by_cost_with_difficulty","enchantments":"#on_mob_spawn_equipment","max_cost_span":17,"min_cost":5}"##),
    ("pillager_spawn_crossbow", r#"{"type":"single","enchantment":"piercing","level":1}"#),
    ("raid/pillager_post_wave_3", r#"{"type":"single","enchantment":"quick_charge","level":1}"#),
    ("raid/pillager_post_wave_5", r#"{"type":"single","enchantment":"quick_charge","level":2}"#),
    ("raid/vindicator", r#"{"type":"single","enchantment":"sharpness","level":1}"#),
    ("raid/vindicator_post_wave_5", r#"{"type":"single","enchantment":"sharpness","level":2}"#),
];

/// A whole number a provider gives: a number, or one drawn between two.
fn drawn(v: &serde_json::Value, rng: &mut Rng) -> i32 {
    let whole = |v: &serde_json::Value| v.as_i64().or_else(|| v.as_f64().map(|f| f as i64));
    if let Some(n) = whole(v).or_else(|| whole(&v["value"])) {
        return n as i32;
    }
    let (low, high) = (whole(&v["min_inclusive"]).unwrap_or(0), whole(&v["max_inclusive"]).unwrap_or(0));
    (low + (rng.next() % ((high - low).max(0) as u64).saturating_add(1)) as i64) as i32
}

/// What one of the game's enchantment providers makes of a thing, `hard` being how hard the
/// place is (0 to 1): one enchantment at a level (`single`), or what so many levels buy from
/// a list (`by_cost`, and `by_cost_with_difficulty`, which is worth more the harder it is).
pub(super) fn provided(name: &str, stack: &Stack, hard: f64, rng: &mut Rng) -> Stack {
    let own;
    let provider = match crate::extras::get().rule("enchantment_provider", &format!("minecraft:{name}")) {
        Some(theirs) => theirs,
        None => {
            let Some(ours) = PROVIDERS.iter().find(|p| p.0 == name).and_then(|p| serde_json::from_str::<serde_json::Value>(p.1).ok()) else { return stack.clone() };
            own = ours;
            &own
        }
    };
    // The list it chooses from: a tag, a name, or several names.
    let options = || match &provider["enchantments"] {
        serde_json::Value::String(spec) => crate::enchant::options(spec),
        serde_json::Value::Array(names) => names.iter().filter_map(|n| crate::enchant::named(n.as_str()?)).map(|e| e.id).collect(),
        _ => Vec::new(),
    };
    let chosen = match provider["type"].as_str().unwrap_or("").trim_start_matches("minecraft:") {
        "single" => match provider["enchantment"].as_str().and_then(crate::enchant::named) {
            Some(e) => vec![(e.id, drawn(&provider["level"], rng).max(1))],
            None => Vec::new(),
        },
        "by_cost" => {
            let cost = drawn(&provider["cost"], rng);
            crate::enchant::select(rng, stack, cost, &options())
        }
        "by_cost_with_difficulty" => {
            let span = provider["max_cost_span"].as_f64().unwrap_or(0.0);
            let cost = drawn(&provider["min_cost"], rng) + (rng.next() % ((hard * span) as u64 + 1)) as i32;
            crate::enchant::select(rng, stack, cost, &options())
        }
        _ => Vec::new(),
    };
    if chosen.is_empty() { stack.clone() } else { crate::enchant::apply(stack, &chosen) }
}

/// The game's `mob_spawn_equipment`: worth five levels, and up to seventeen more the harder it is.
fn enchant(p: &mut Piece, hard: f64, rng: &mut Rng) {
    with_provider(p, "mob_spawn_equipment", hard, rng);
}

/// Puts what a provider gives on a piece of gear.
fn with_provider(p: &mut Piece, name: &str, hard: f64, rng: &mut Rng) {
    let enchanted = provided(name, &p.stack(), hard, rng);
    *p = Piece::of(p.0, enchanted, p.chance()).unwrap_or_else(|| p.clone());
}

/// What the rider of a skeleton horse trap holds and wears: a bow and at least an iron helmet, both enchanted.
pub(super) fn for_trap(m: &mut Mob, hard: f64, rng: &mut Rng) {
    for (slot, name) in [(0, "bow"), (5, "iron_helmet")] {
        if !m.gear.iter().any(|g| g.0 == slot) {
            m.gear.extend(crate::drops::item_named(name).and_then(|i| Piece::of(slot, Stack::new(i, 1), 0.085)));
        }
    }
    for p in m.gear.iter_mut().filter(|g| matches!(g.0, 0 | 5)) {
        enchant(p, hard, rng);
    }
}

/// Whether it is the last of October.
fn halloween() -> bool {
    let days = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64 / 86_400);
    let (_, month, day) = crate::logging::civil_from_days(days);
    !cfg!(test) && (month, day) == (10, 31)
}

/// Whether one that has just come picks things up (`Mob.canPickUpLoot` and its overrides).
/// Piglins, villagers, dolphins and foxes do by default, adults of pandas, and zombies and
/// skeletons of every kind roll against how hard the world is. (Pillagers only do when loaded
/// from a save; summoned illagers and allays do not by default.)
pub(super) fn picks_up(kind: Kind, adult: bool, hard: f64, rng: &mut Rng) -> bool {
    match kind {
        Kind::Piglin | Kind::PiglinBrute | Kind::Villager | Kind::Dolphin | Kind::Fox => true,
        Kind::Panda => adult,
        Kind::Zombie
        | Kind::Husk
        | Kind::ZombieVillager
        | Kind::Drowned
        | Kind::Frostbite
        | Kind::ZombifiedPiglin
        | Kind::Skeleton
        | Kind::Stray
        | Kind::Bogged
        | Kind::Parched
        | Kind::WitherSkeleton => rng.unit() < 0.55 * hard,
        _ => false,
    }
}

/// What the raid makes of a raider's weapon (`Raider.applyRaidBuffs`), and its captain's banner.
pub(super) fn for_raid(m: &mut Mob, wave: u32, odds: f64, captain: bool, rng: &mut Rng) {
    if rng.unit() < odds {
        let provider = match (m.kind, wave) {
            (Kind::Vindicator, 6..) => Some("raid/vindicator_post_wave_5"),
            (Kind::Vindicator, _) => Some("raid/vindicator"),
            (Kind::Pillager, 6..) => Some("raid/pillager_post_wave_5"),
            (Kind::Pillager, 4..) => Some("raid/pillager_post_wave_3"),
            _ => None,
        };
        if let Some((name, p)) = provider.zip(m.gear.iter_mut().find(|p| p.0 == MAIN)) {
            with_provider(p, name, 0.0, rng);
        }
    }
    if captain {
        m.gear.retain(|p| p.0 != HEAD);
        m.gear.push(Piece::captains());
    }
}

/// Dresses a creature in what an equipment table gives (`EquipmentUser.equip`).
pub(super) fn dress_from(shared: &Shared, m: &mut Mob, table: &str, chance: f32) {
    let mut filled = Vec::new();
    for stack in crate::script::loot::gift(shared, table, m.pos) {
        let mut stack = Stack::from_raw(&stack);
        let Some(slot) = slot_for(&stack).filter(|s| !filled.contains(s)) else { continue };
        if slot > OFF {
            stack.count = 1;
        }
        filled.push(slot);
        m.gear.retain(|p| p.0 != slot);
        m.gear.extend(Piece::of(slot, stack, chance));
    }
    if !filled.is_empty() {
        shared.players.broadcast(frame(&gear_packet(m)));
    }
}

/// The slot an item is worn in by its `equippable` component (`LivingEntity.getEquipmentSlotForItem`),
/// by Titan's numbers for the game's slot names.
pub(super) fn equipped_slot(stack: &Stack) -> Option<u8> {
    let how = crate::uses::says(stack, "equippable")?;
    match how.get("slot")?.as_str()? {
        "mainhand" => Some(MAIN),
        "offhand" => Some(OFF),
        "feet" => Some(2),
        "legs" => Some(3),
        "chest" => Some(4),
        "head" => Some(5),
        "body" => Some(6),
        "saddle" => Some(7),
        _ => None,
    }
}

/// The slot an item goes in on something with hands and a head. (`None`: it is for another kind of
/// creature, a horse's armour, say.)
fn slot_for(stack: &Stack) -> Option<u8> {
    let _ = crate::drops::item_name(stack.item).filter(|_| !stack.is_empty())?;
    match equipped_slot(stack) {
        Some(slot) if slot <= HEAD => Some(slot),
        Some(_) => None,
        None if stack.is_empty() => None,
        None => Some(MAIN),
    }
}

/// Whether a kind may wear something in a slot (`LivingEntity.canUseSlot`).
fn can_use_slot(m: &Mob, slot: u8) -> bool {
    if matches!(m.kind, Kind::Nautilus | Kind::ZombieNautilus) && matches!(slot, 6 | 7) {
        m.dead == 0 && m.baby == 0 && m.tamed
    } else {
        true
    }
}

/// Whether a dispenser may put something in a slot of a creature (`Mob.canDispenserEquipIntoSlot`).
fn dispenser_slot(m: &Mob, slot: u8) -> bool {
    match m.kind {
        Kind::Allay => false,
        Kind::Fox | Kind::Dolphin | Kind::Panda => slot == MAIN && m.marks.has(PICKS_UP),
        _ => m.marks.has(PICKS_UP),
    }
}

/// A dispenser puts something on a creature that picks things up, where it has nothing yet
/// (`LivingEntity.canEquipWithDispenser`, `EquipmentDispenseItemBehavior`).
pub(super) fn dressed_by_dispenser(shared: &Shared, m: &mut Mob, stack: &Stack) -> bool {
    if m.dead != 0 {
        return false;
    }
    let Some(how) = crate::uses::says(stack, "equippable") else { return false };
    let dispensable = crate::uses::yes(&how, "dispensable", true);
    if !dispensable || how.get("allowed_entities").is_some_and(|set| !crate::uses::among(set, "entity_type", m.kind.name())) {
        return false;
    }
    // Body wear and saddles are put on by `touch::dispensed`; only what a creature's own slots
    // hold is dressed here.
    let Some(slot) = equipped_slot(stack).filter(|slot| *slot <= HEAD) else { return false };
    if !can_use_slot(m, slot) || !dispenser_slot(m, slot) || m.gear.iter().any(|g| g.0 == slot) {
        return false;
    }
    m.gear.extend(Piece::of(slot, stack.clone(), KEPT));
    m.marks.set |= STAYS;
    super::script::show_gear(shared, m, &[]);
    if let Some(sound) = how.get("equip_sound").and_then(|t| crate::uses::sound_of(Some(t))).and_then(|n| crate::sounds::id(&n)) {
        shared.players.broadcast_near(frame(&EntitySound { sound, source: sound_source::NEUTRAL, entity_id: m.id, volume: 1.0, pitch: 1.0 }), cell(m.pos.0), cell(m.pos.2));
    }
    true
}

/// The armour points (and toughness) of what a creature wears.
pub(super) fn armor_of(gear: &[Piece]) -> (f32, f32) {
    let sum = |name: &str| gear.iter().filter(|p| p.0 != MAIN).map(|p| crate::attributes::adds(&p.stack(), SLOT_NAMES[usize::from(p.0).min(7)], name)).sum::<f64>();
    (sum("armor") as f32, sum("armor_toughness") as f32)
}

impl Mob {
    /// Its armour and toughness: its own, and what it wears.
    pub(super) fn armour(&self) -> (f32, f32) {
        let born = match (self.marks.armor, self.kind) {
            (Some(own), _) => own as f32,
            (None, Kind::MagmaCube) => f32::from(self.size) * 3.0,
            (None, Kind::Rabbit) if super::ways::killer(self) => 8.0,
            (None, kind) => kind.attr().armor as f32,
        };
        // (A shut shulker's comes on top.)
        let own = born + if self.kind == Kind::Shulker && self.burst == 0 { 20.0 } else { 0.0 };
        let (points, toughness) = armor_of(&self.gear);
        let born = self.marks.own(super::own::ARMOR_TOUGHNESS).unwrap_or(0.0) as f32;
        ((own + points).min(30.0), (born + toughness).min(20.0))
    }

    pub(super) fn held(&self) -> Option<&Piece> {
        self.gear.iter().find(|p| p.0 == MAIN)
    }

    pub(super) fn holds(&self, name: &str) -> bool {
        self.held().is_some_and(|p| p.1 == name)
    }

    /// What it holds, if there is an enchantment on it.
    pub(super) fn enchanted_weapon(&self) -> Option<Stack> {
        self.held().filter(|p| p.enchanted()).map(Piece::stack)
    }

    pub(super) fn wears_enchanted(&self) -> bool {
        self.gear.iter().any(|p| p.0 != MAIN && p.enchanted())
    }

    /// How it fights: an archer whose bow is gone, or who holds a sword instead, with its hands.
    pub(super) fn style(&self) -> Style {
        match self.kind.style() {
            Style::Arrows(_) if bow_user(self.kind) && self.kind != Kind::Illusioner && !self.holds("bow") => Style::Melee(2.0),
            s => s,
        }
    }
}

/// What the weapon a creature holds adds to its blows.
pub(super) fn weapon_bonus(gear: &[Piece]) -> f32 {
    gear.iter().find(|p| p.0 == MAIN).map_or(0.0, |p| crate::attributes::adds(&p.stack(), "mainhand", "attack_damage") as f32)
}

/// The packet showing what a creature holds and wears.
pub(super) fn gear_packet(m: &Mob) -> titan_protocol::packets::play::SetEquipment {
    let entries = m.gear.iter().map(|p| (p.0, p.stack().to_raw())).collect();
    titan_protocol::packets::play::SetEquipment { entity_id: m.id, entries }
}

/// The sun on what shades its head (or nothing, and it burns): it wears a little, and breaks in the end.
pub(super) fn shaded(shared: &Shared, m: &mut Mob, rng: &mut Rng) -> bool {
    let Some(i) = m.gear.iter().position(|p| p.0 == HEAD) else { return false };
    if rng.next() % 2 == 0 {
        wear(shared, m, i, 1);
    }
    true
}

/// Wears one of its things, or mends it for less than nothing; if it breaks, everyone sees that.
fn wear(shared: &Shared, m: &mut Mob, i: usize, by: i32) {
    use crate::wear::Wear;
    let p = &m.gear[i];
    let (slot, chance, stack) = (p.0, p.chance(), p.stack());
    if crate::iteminfo::uses(&stack).is_none() {
        return;
    }
    let done = match by {
        1.. => crate::wear::wear(shared, &stack.to_raw(), by as u32),
        _ => Wear::Worn(crate::enchant::with_damage(&stack, crate::enchant::damage(&stack).saturating_sub(by.unsigned_abs())).to_raw()),
    };
    match done {
        Wear::Same => {}
        Wear::Worn(raw) => m.gear[i] = Piece::of(slot, Stack::from_raw(&raw), chance).unwrap_or_else(|| m.gear[i].clone()),
        Wear::Broken => {
            m.gear.remove(i);
            let event = match slot {
                MAIN => 47,
                OFF => 48,
                2..=5 => 54 - slot,
                _ => 65,
            };
            shared.players.broadcast_near(frame(&EntityEvent { entity_id: m.id, event }), cell(m.pos.0), cell(m.pos.2));
            shared.players.broadcast_near(frame(&titan_protocol::packets::play::SetEquipment { entity_id: m.id, entries: vec![(slot, vec![0])] }), cell(m.pos.0), cell(m.pos.2));
        }
    }
}

/// Picks up what lies by it, if it is one that does and wants it (`Mob.aiStep`, `pickUpItem`).
pub(super) fn look_about(shared: &Shared, m: &mut Mob, rng: &mut Rng) {
    let half = m.kind.attr().width / 2.0 + 1.0;
    for (id, raw, thrower) in shared.drops.lying(m.pos, half, m.kind.attr().height) {
        let stack = Stack::from_raw(&raw);
        if !wants(m, &stack) {
            continue;
        }
        if let Some((slot, old)) = take_up(m, &stack, rng) {
            shared.drops.taken_by(&shared.players, id, m.id, slot > OFF);
            // A thrown item a creature picks up: whoever threw it earns the advancement.
            if let Some(who) = thrower
                && let Some(item) = crate::container::item_of(&raw).and_then(crate::drops::item_name)
                && !(m.kind == Kind::Piglin && Mobs::piglin_safe_armor(shared, who))
            {
                shared.mobs.did(super::Deed { who, trigger: "thrown_item_picked_up_by_entity", creature: Some(m.kind.name()), variety: None, item: Some(item), baby: m.baby != 0, passenger: None });
            }
            if let Some(old) = old {
                shared.drops.spawn(&shared.players, shared.next_entity_id(), m.pos, old.to_raw());
            }
            shown_on(shared, m, slot);
        }
    }
}

/// A piglin done looking over what it carries puts it on if it is better than what it has.
pub(super) fn puts_on(shared: &Shared, m: &mut Mob, rng: &mut Rng) {
    let Some(stack) = m.carry.take() else { return };
    match take_up(m, &Stack::from_raw(&stack), rng) {
        Some((slot, old)) => {
            if let Some(old) = old {
                shared.drops.spawn(&shared.players, shared.next_entity_id(), m.pos, old.to_raw());
            }
            shown_on(shared, m, slot);
        }
        None => m.carry = Some(stack),
    }
}

/// Saves a creature that has just lost the last of its health, if it holds what does that (a
/// totem of undying): it is used up, and the creature gets what it gives.
pub(super) fn saved(shared: &Shared, m: &mut Mob, cause: &str) -> bool {
    if m.health > 0.0 || crate::powers::harm_is(shared, cause, "bypasses_invulnerability") {
        return false;
    }
    let Some((at, stack, how)) = [MAIN, OFF].into_iter().find_map(|hand| {
        let at = m.gear.iter().position(|p| p.0 == hand)?;
        let stack = m.gear[at].stack();
        let how = crate::uses::says(&stack, "death_protection")?;
        Some((at, stack, how))
    }) else {
        return false;
    };
    shared.players.broadcast_near(frame(&EntityEvent { entity_id: m.id, event: 35 }), cell(m.pos.0), cell(m.pos.2));
    let old = m.gear.remove(at);
    let hand = old.0;
    m.gear.extend(Piece::of(hand, Stack { count: stack.count - 1, ..stack }, old.chance()));
    script::show_gear(shared, m, &[hand]);
    m.health = 1.0;
    let kind = m.kind.name();
    if let Some(to) = crate::uses::does_to_one(shared, m.pos, how.get("death_effects"), &mut m.view.under, kind) {
        m.pos = to;
        m.dirty = true;
    }
    true
}

/// What a fox does about its mouth (`Fox.aiStep`, `FoxSearchForItemsGoal`): goes to what lies
/// near when it has nothing in it, takes up what it comes on (food rather than anything else),
/// and eats food half a minute later. `idle` where it is after nobody and running from nothing.
pub(super) fn fox_mouth(shared: &Shared, m: &mut Mob, idle: bool, rng: &mut Rng) {
    m.view.eaten = m.view.eaten.saturating_add(1);
    let food = |s: &Stack| crate::iteminfo::food_of(s.item).is_some();
    let held = m.gear.iter().find(|p| p.0 == MAIN).map(Piece::stack);
    if held.as_ref().is_some_and(food) && idle && m.on_ground {
        if m.view.eaten > 600 {
            m.gear.retain(|p| p.0 != MAIN);
            m.view.eaten = 0;
            if let Some(eaten) = held {
                // What it does to a player it does to a fox; a bowl or bottle stays in its mouth.
                if let Some(left) = crate::uses::says(&eaten, "use_remainder").and_then(|t| crate::playerdata::item_from_tag(&crate::uses::whole(t))) {
                    m.gear.extend(Piece::of(MAIN, Stack::from_raw(&left), KEPT));
                }
                let kind = m.kind.name();
                let to = crate::uses::does_to_one(shared, m.pos, crate::uses::says(&eaten, "consumable").as_ref().and_then(|t| t.get("on_consume_effects")), &mut m.view.under, kind);
                if let Some(to) = to {
                    crate::uses::whisked(shared, "entity.fox.teleport", sound_source::NEUTRAL, m.pos, to);
                    (m.pos, m.vel, m.fall, m.target) = (to, (0.0, 0.0, 0.0), 0.0, None);
                    m.path.clear();
                    m.on_ground = false;
                    m.dirty = true;
                }
            }
            script::show_gear(shared, m, &[MAIN]);
            return;
        } else if m.view.eaten > 560 && rng.unit() < 0.1 {
            if let Some(sound) = crate::sounds::id("entity.fox.eat") {
                shared.players.broadcast_near(frame(&EntitySound { sound, source: sound_source::NEUTRAL, entity_id: m.id, volume: 1.0, pitch: 1.0 }), cell(m.pos.0), cell(m.pos.2));
            }
            shared.players.broadcast_near(frame(&EntityEvent { entity_id: m.id, event: 45 }), cell(m.pos.0), cell(m.pos.2));
        }
    }
    if !shared.rules.on(crate::gamerules::rule::MOB_GRIEFING) {
        return;
    }
    for (id, raw, thrower) in shared.drops.lying(m.pos, m.kind.attr().width / 2.0 + 1.0, m.kind.attr().height) {
        let stack = Stack::from_raw(&raw);
        let held = m.gear.iter().find(|p| p.0 == MAIN).map(Piece::stack);
        if held.as_ref().is_some_and(|h| m.view.eaten == 0 || !food(&stack) || food(h)) {
            continue;
        }
        shared.drops.taken_by(&shared.players, id, m.id, true);
        if let Some(who) = thrower
            && let Some(item) = crate::container::item_of(&raw).and_then(crate::drops::item_name)
        {
            shared.mobs.did(super::Deed { who, trigger: "thrown_item_picked_up_by_entity", creature: Some(m.kind.name()), variety: None, item: Some(item), baby: m.baby != 0, passenger: None });
        }
        if let Some(old) = held {
            // What it had it spits out ahead of it.
            let (sin, cos) = f64::from(m.yaw).to_radians().sin_cos();
            shared.drops.spawn_moving(&shared.players, shared.next_entity_id(), (m.pos.0 - sin, m.pos.1 + 1.0, m.pos.2 + cos), (0.0, 0.0, 0.0), old.to_raw(), 40);
            if let Some(sound) = crate::sounds::id("entity.fox.spit") {
                shared.players.broadcast_near(frame(&EntitySound { sound, source: sound_source::NEUTRAL, entity_id: m.id, volume: 1.0, pitch: 1.0 }), cell(m.pos.0), cell(m.pos.2));
            }
        }
        m.gear.retain(|p| p.0 != MAIN);
        m.gear.extend(Piece::of(MAIN, Stack { count: 1, ..stack }, KEPT));
        m.view.eaten = 0;
        script::show_gear(shared, m, &[MAIN]);
        return;
    }
    if idle && m.gear.iter().all(|p| p.0 != MAIN) && (m.view.fetching || rng.next() % 10 == 0) {
        let found = shared.drops.nearest_wanted(m.pos, 8.0, |_| true);
        m.view.fetching = found.is_some();
        if let Some((_, at)) = found {
            (m.target, m.view.goal, m.view.speed_mod) = (Some((at.0, at.2)), Some(at), Some(1.2));
        }
    } else {
        m.view.fetching = false;
    }
}

/// Everyone sees, and hears, it put something on.
fn shown_on(shared: &Shared, m: &Mob, slot: u8) {
    shared.players.broadcast_near(frame(&gear_packet(m)), cell(m.pos.0), cell(m.pos.2));
    let sound = m.gear.iter().find(|p| p.0 == slot && slot > OFF).and_then(|p| {
        let made = match p.1.split('_').next()? {
            "golden" => "gold",
            "chainmail" => "chain",
            of => of,
        };
        crate::sounds::id(&format!("item.armor.equip_{made}"))
    });
    if let Some(sound) = sound {
        shared.players.broadcast_near(frame(&EntitySound { sound, source: sound_source::HOSTILE, entity_id: m.id, volume: 1.0, pitch: 1.0 }), cell(m.pos.0), cell(m.pos.2));
    }
}

fn wants(m: &Mob, stack: &Stack) -> bool {
    let name = crate::drops::item_name(stack.item).unwrap_or_default();
    match m.kind {
        Kind::WitherSkeleton => !matches!(name, "bow" | "crossbow") && !name.ends_with("_spear"),
        Kind::Drowned => name != "glow_ink_sac" && !name.ends_with("_spear"),
        Kind::PiglinBrute => name == "golden_axe",
        Kind::Piglin => {
            let repellent = matches!(name, "soul_torch" | "soul_wall_torch" | "soul_lantern" | "soul_campfire")
                || crate::script::packs::in_tag("item", "piglin_repellents", name);
            let ignored = m.baby > 0 && crate::script::packs::in_tag("item", "ignored_by_piglin_babies", name);
            !repellent && !ignored && name != "glow_ink_sac"
        }
        _ if skeleton(m.kind) => !name.ends_with("_spear"),
        _ => name != "glow_ink_sac" && !(m.baby > 0 && m.mount.is_some() && matches!(name, "egg" | "brown_egg" | "blue_egg")),
    }
}

/// Puts something on or in its hand if that is better than what is there (`Mob.equipItemIfPossible`):
/// the slot it went in, and what it let go of, if that falls.
pub(super) fn take_up(m: &mut Mob, stack: &Stack, rng: &mut Rng) -> Option<(u8, Option<Stack>)> {
    let mut slot = slot_for(stack)?;
    let at = |m: &Mob, slot: u8| m.gear.iter().position(|p| p.0 == slot);
    let better = |m: &Mob, slot: u8| at(m, slot).is_none_or(|i| replaces(m, stack, &m.gear[i].stack(), slot));
    if slot > OFF && !better(m, slot) {
        slot = MAIN;
        if at(m, slot).is_some() {
            return None;
        }
    } else if !better(m, slot) {
        return None;
    }
    let old = at(m, slot).map(|i| m.gear.remove(i)).filter(|p| ((rng.unit() - 0.1).max(0.0) as f32) < p.chance()).map(|p| p.stack());
    let mut stack = stack.clone();
    if slot > OFF {
        stack.count = 1;
    }
    m.gear.extend(Piece::of(slot, stack, KEPT));
    // It stays from now on, however far players go.
    m.marks.set |= STAYS;
    Some((slot, old))
}

/// Whether something is better than what is in its place.
fn replaces(m: &Mob, new: &Stack, old: &Stack, slot: u8) -> bool {
    let name = |s: &Stack| crate::drops::item_name(s.item).unwrap_or_default();
    let liked = |s: &Stack| match m.kind {
        Kind::Drowned => name(s) == "trident",
        Kind::Frostbite => name(s) == "ice_ball",
        Kind::Pillager => name(s) == "crossbow",
        Kind::Piglin => matches!(name(s), "crossbow" | "golden_spear") || piglin_loves(name(s)),
        k => skeleton(k) && name(s) == "bow",
    };
    if slot > OFF && crate::powers::has(old, "prevent_armor_change") || slot == OFF {
        return false;
    }
    if (slot == MAIN || m.kind == Kind::Piglin) && liked(new) != liked(old) {
        return liked(new);
    }
    let of = |s: &Stack, attribute: &str| crate::attributes::adds(s, SLOT_NAMES[usize::from(slot)], attribute);
    for attribute in if slot == MAIN { &["attack_damage"][..] } else { &["armor", "armor_toughness"] } {
        let (a, b) = (of(new, attribute), of(old, attribute));
        if a != b {
            return a > b;
        }
    }
    let worth = |s: &Stack| (crate::enchant::on(s).len(), std::cmp::Reverse(crate::enchant::damage(s)), crate::enchant::name(s).is_some());
    worth(new) > worth(old)
}

/// One about to die, and who does it, as they are before it.
pub(super) struct Last {
    pub killer: Option<crate::script::Being>,
    pub victim: crate::script::Being,
}

/// What falls of what a dead creature had on it (`Mob.dropCustomDeathLoot`). Nothing may be held of
/// the creatures.
pub(super) fn fall(shared: &Shared, gear: &[Piece], at: (f64, f64, f64), by_player: bool, last: Option<&Last>) {
    for p in gear {
        let preserved = p.chance() > 1.0;
        let stack = p.stack();
        if p.chance() == 0.0 || !(by_player || preserved) || crate::powers::has(&stack, "prevent_equipment_drop") {
            continue;
        }
        let chance = match last {
            Some(Last { killer: Some(killer), victim }) => crate::powers::drop_chance(shared, killer, victim, f64::from(p.chance())),
            _ => f64::from(p.chance()),
        };
        if shared.drops.roll() >= chance {
            continue;
        }
        // What it came with is the worse for wear.
        let stack = match crate::iteminfo::uses(&stack).filter(|_| !preserved) {
            Some(max) => {
                let left = crate::enchant::chance(1 + crate::enchant::chance(max.saturating_sub(3).max(1)));
                crate::enchant::with_damage(&stack, max - left)
            }
            None => stack,
        };
        shared.drops.spawn(&shared.players, shared.next_entity_id(), at, stack.to_raw());
    }
}

/// A shot a creature has let fly, sent once the creatures are let go of (what an enchanted bow does
/// may ask about them).
pub(super) struct Shot {
    pub by: i32,
    pub from: (f64, f64, f64),
    pub at: (f64, f64, f64),
    /// The bow or crossbow, or the trident itself.
    pub weapon: Stack,
    pub effect: Option<crate::effects::Effect>,
}

pub(super) fn loose(shared: &Shared, s: Shot) {
    use crate::arrows::{Launch, aim, scattered, send};
    let name = crate::drops::item_name(s.weapon.item).filter(|_| !s.weapon.is_empty()).unwrap_or_default();
    let Some(arrow) = crate::drops::item_named("arrow") else { return };
    let straight = aim(s.from, s.at, 1.0);
    // A frostbite's ice ball, a snow golem's snowball.
    if let Some(kind) = crate::throwables::Kind::of_item(name) {
        let off = if name == "snowball" { 12.0 } else { 14.0 - 4.0 * f64::from(shared.rules.difficulty()) };
        return shared.throws.hurl(shared, kind, s.by, s.from, scattered(shared, straight, 1.6, off), Stack { count: 1, ..s.weapon }.to_raw());
    }
    // A witch's potion.
    if name == "splash_potion" {
        let far = (s.at.0 - s.from.0).hypot(s.at.2 - s.from.2);
        let vel = scattered(shared, straight, if far <= 2.0 { 0.45 } else { 0.75 }, 8.0);
        return shared.splashes.hurl(shared, (s.by, None), s.from, vel, s.weapon.to_raw());
    }
    let off = 14.0 - 4.0 * f64::from(shared.rules.difficulty());
    if name == "trident" {
        return send(shared, Launch { owner: s.by, ..Launch::of(s.weapon, s.from, scattered(shared, straight, 1.6, off)) });
    }
    // Multishot looses three, spread out.
    let many = if name == "crossbow" { crate::powers::of_item(shared, &s.weapon, "projectile_count", 1.0, None).clamp(1.0, 64.0) as usize } else { 1 };
    let spread = crate::weapons::spread(many, crate::powers::of_item(shared, &s.weapon, "projectile_spread", 0.0, None));
    for angle in spread {
        let (sin, cos) = angle.to_radians().sin_cos();
        let way = (straight.0 * cos - straight.2 * sin, straight.1, straight.0 * sin + straight.2 * cos);
        // As hard as the difficulty has it (`setBaseDamageFromMob`).
        let base = 2.0 + f64::from(shared.rules.difficulty()) * 0.11 + (shared.drops.roll() - shared.drops.roll()) * 0.574_25;
        send(shared, Launch { base, owner: s.by, effect: s.effect, weapon: s.weapon.clone(), bolt: name == "crossbow", ..Launch::of(Stack::new(arrow, 1), s.from, scattered(shared, way, 1.6, off)) });
    }
}

/// How many ticks its crossbow takes to load.
pub(super) fn loading_time(shared: &Shared, m: &Mob) -> u16 {
    m.enchanted_weapon().map_or(25, |w| (crate::powers::of_item(shared, &w, "crossbow_charge_time", 1.25, None) * 20.0).floor().max(1.0) as u16)
}

impl Mobs {
    pub(super) fn shots(&self) -> std::sync::MutexGuard<'_, Vec<Shot>> {
        self.loosed.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// What a creature has in the six slots players have too, if any of it is enchanted: a dead one's as well.
    pub fn enchanted_gear(&self, id: i32) -> Option<[Stack; 6]> {
        let state = self.state();
        let m = state.list.iter().find(|m| m.id == id).filter(|m| m.gear.iter().any(Piece::enchanted))?;
        Some(std::array::from_fn(|i| m.gear.iter().find(|p| usize::from(p.0) == i).map_or(Stack::EMPTY, Piece::stack)))
    }

    /// Wears what is in one of a creature's slots.
    pub fn wear_gear(&self, shared: &Shared, id: i32, slot: u8, by: i32) {
        self.with(id, |m| {
            if let Some(i) = m.gear.iter().position(|p| p.0 == slot).filter(|_| by != 0) {
                wear(shared, m, i, by);
            }
        });
    }
}

#[cfg(test)]
#[path = "gear_tests.rs"]
mod tests;
