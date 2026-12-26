//! Players' attributes, as the game's `AttributeMap` has them: how fast they walk, dig and
//! swing, how hard they hit, how far they reach and the rest. Each has a base and modifiers
//! laid on it by what they hold and wear, its enchantments, potion effects, their game mode
//! and `/attribute`. A player's own game moves, digs and shows its attack meter by these, so
//! it is told whenever one changes.

use std::collections::BTreeMap;
use std::collections::HashMap;
use std::sync::OnceLock;

use uuid::Uuid;

use crate::nbt::Tag;
use crate::state::Shared;

/// An attribute of the game: its name, what a player has of it before anything else, the
/// least and most it can come to, and whether games are told of it. (In the order of the
/// game's own numbers for them.)
pub struct Known {
    pub name: &'static str,
    pub usual: f64,
    pub least: f64,
    pub most: f64,
    pub told: bool,
}

const fn k(name: &'static str, usual: f64, least: f64, most: f64, told: bool) -> Known {
    Known { name, usual, least, most, told }
}

pub static ALL: [Known; 40] = [
    k("air_drag_modifier", 1.0, 0.0, 2048.0, true),
    k("armor", 0.0, 0.0, 30.0, true),
    k("armor_toughness", 0.0, 0.0, 20.0, true),
    k("attack_damage", 1.0, 0.0, 2048.0, false),
    k("attack_knockback", 0.0, 0.0, 5.0, false),
    k("attack_speed", 4.0, 0.0, 1024.0, true),
    k("below_name_distance", 10.0, 0.0, 512.0, true),
    k("block_break_speed", 1.0, 0.0, 1024.0, true),
    k("block_interaction_range", 4.5, 0.0, 64.0, true),
    k("bounciness", 0.0, 0.0, 1.0, true),
    k("burning_time", 1.0, 0.0, 1024.0, true),
    k("camera_distance", 4.0, 0.0, 32.0, true),
    k("explosion_knockback_resistance", 0.0, 0.0, 1.0, true),
    k("entity_interaction_range", 3.0, 0.0, 64.0, true),
    k("fall_damage_multiplier", 1.0, 0.0, 100.0, true),
    k("flying_speed", 0.4, 0.0, 1024.0, true),
    k("follow_range", 32.0, 0.0, 2048.0, false),
    k("friction_modifier", 1.0, 0.0, 2048.0, true),
    k("gravity", 0.08, -1.0, 1.0, true),
    k("jump_strength", 0.42f32 as f64, 0.0, 32.0, true),
    k("knockback_resistance", 0.0, -2.0, 1.0, false),
    k("luck", 0.0, -1024.0, 1024.0, true),
    k("max_absorption", 0.0, 0.0, 2048.0, true),
    k("max_health", 20.0, 1.0, 1024.0, true),
    k("mining_efficiency", 0.0, 0.0, 1024.0, true),
    k("movement_efficiency", 0.0, 0.0, 1.0, true),
    k("movement_speed", 0.1f32 as f64, 0.0, 1024.0, true),
    k("name_tag_distance", 64.0, 0.0, 512.0, true),
    k("oxygen_bonus", 0.0, 0.0, 1024.0, true),
    k("safe_fall_distance", 3.0, -1024.0, 1024.0, true),
    k("scale", 1.0, 0.0625, 16.0, true),
    k("sneaking_speed", 0.3, 0.0, 1.0, true),
    k("spawn_reinforcements", 0.0, 0.0, 1.0, false),
    k("step_height", 0.6, 0.0, 10.0, true),
    k("submerged_mining_speed", 0.2, 0.0, 20.0, true),
    k("sweeping_damage_ratio", 0.0, 0.0, 1.0, true),
    k("tempt_range", 10.0, 0.0, 2048.0, false),
    k("water_movement_efficiency", 0.0, 0.0, 1.0, true),
    k("waypoint_transmit_range", 6.0e7, 0.0, 6.0e7, false),
    k("waypoint_receive_range", 6.0e7, 0.0, 6.0e7, false),
];

/// The game's number for an attribute, by its name.
pub fn id_of(name: &str) -> Option<usize> {
    let name = name.trim_start_matches("minecraft:").trim_start_matches("generic.").trim_start_matches("player.");
    ALL.iter().position(|k| k.name == name)
}

/// What is laid on an attribute: its id, how much, and how (0 added, 1 a share of the base,
/// 2 a share of the whole).
pub type Laid = (String, f64, i32);

/// The base and modifiers of one attribute.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Instance {
    pub base: Option<f64>,
    pub laid: Vec<Laid>,
}

impl Instance {
    /// What it comes to (`AttributeInstance.calculateValue`).
    pub fn value(&self, usual: f64) -> f64 {
        let of = |op: i32| self.laid.iter().filter(move |l| l.2 == op).map(|l| l.1);
        let base = self.base.unwrap_or(usual) + of(0).sum::<f64>();
        of(2).fold(base + of(1).map(|a| base * a).sum::<f64>(), |v, a| v * (1.0 + a))
    }

    /// One of the same id takes the place of the one before.
    pub fn lay(&mut self, laid: Laid) {
        self.laid.retain(|l| l.0 != laid.0);
        self.laid.push(laid);
    }
}

/// Everything a player has that is not as usual, by the attributes' numbers.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Sheet(pub BTreeMap<usize, Instance>);

impl Sheet {
    pub fn value(&self, name: &str) -> f64 {
        let Some(id) = id_of(name) else { return 0.0 };
        let known = &ALL[id];
        self.0.get(&id).map_or(known.usual, |i| i.value(known.usual).clamp(known.least, known.most))
    }

    pub fn lay(&mut self, name: &str, laid: Laid) {
        if let Some(id) = id_of(name) {
            self.0.entry(id).or_default().lay(laid);
        }
    }

    /// What games are told where this differs from what they last heard: all of each attribute that changed.
    fn news(&self, before: &Self, only: Option<&[&str]>) -> Vec<crate::effects::Attribute> {
        let ids: std::collections::BTreeSet<usize> = self.0.keys().chain(before.0.keys()).copied().collect();
        ids.into_iter()
            .filter(|id| ALL[*id].told && self.0.get(id) != before.0.get(id) && only.is_none_or(|o| o.contains(&ALL[*id].name)))
            .map(|id| {
                let now = self.0.get(&id).cloned().unwrap_or_default();
                (id as i32, now.base.unwrap_or(ALL[id].usual), now.laid)
            })
            .collect()
    }
}

/// What others need to know of a player's attributes: the rest is only for their own game.
const SEEN: [&str; 3] = ["scale", "max_health", "name_tag_distance"];

/// The packet that tells a game of all there is of someone else's.
pub fn seen_packet(sheet: &Sheet, entity_id: i32) -> Option<Vec<u8>> {
    let list = sheet.news(&Sheet::default(), Some(&SEEN));
    (!list.is_empty()).then(|| crate::effects::attribute_packet(entity_id, &list))
}

/// A slot things are held or worn in: the game's name for it and its place in a player's inventory
/// (`None` is the hand, which moves along the hotbar).
pub const SLOTS: [(&str, Option<u8>); 6] = [("mainhand", None), ("offhand", Some(45)), ("feet", Some(8)), ("legs", Some(7)), ("chest", Some(6)), ("head", Some(5))];

/// Whether a group of slots (`EquipmentSlotGroup`) takes in a slot.
pub fn takes_in(group: &str, slot: &str) -> bool {
    match group {
        "any" => true,
        "hand" => matches!(slot, "mainhand" | "offhand"),
        "armor" => matches!(slot, "feet" | "legs" | "chest" | "head" | "body"),
        one => one == slot,
    }
}

/// What an item lays on whoever has it on them: the group of slots, the attribute, and what.
type Given = (String, usize, Laid);

/// The items' own (`data/item_attributes.txt`, made by titan-datagen): the item, then for each
/// the slots, attribute, id, how much and how.
fn own(item: i32) -> &'static [Given] {
    static TABLE: OnceLock<HashMap<i32, Vec<Given>>> = OnceLock::new();
    TABLE
        .get_or_init(|| {
            include_str!("../data/item_attributes.txt")
                .lines()
                .filter_map(|line| {
                    let words: Vec<&str> = line.split(' ').collect();
                    let list = words[1..].chunks_exact(5).filter_map(|w| Some((w[0].to_owned(), id_of(w[1])?, (format!("minecraft:{}", w[2]), w[3].parse().ok()?, w[4].parse().ok()?)))).collect();
                    Some((crate::drops::item_named(words[0])?, list))
                })
                .collect()
        })
        .get(&item)
        .map_or(&[], Vec::as_slice)
}

/// What a stack lays on whoever has it: what its own data says, or else what the item always does.
fn given(stack: &crate::menu::Stack) -> Vec<Given> {
    // (Most stacks have no data of their own.)
    if !matches!(stack.data[..], [] | [0, 0]) {
        let components = Tag::Compound(crate::components::to_nbt(&stack.data));
        if let Some(Tag::List(list)) = components.get("minecraft:attribute_modifiers") {
            return list.iter().filter_map(read).collect();
        }
        if components.get("!minecraft:attribute_modifiers").is_some() {
            return Vec::new();
        }
    }
    own(stack.item).to_vec()
}

/// How much an item in a slot adds to an attribute, from nothing.
pub fn adds(stack: &crate::menu::Stack, slot: &str, attribute: &str) -> f64 {
    let Some(id) = id_of(attribute) else { return 0.0 };
    let laid = given(stack).into_iter().filter(|(group, of, _)| *of == id && takes_in(group, slot)).map(|(.., laid)| laid).collect();
    Instance { base: Some(0.0), laid }.value(0.0)
}

fn read(m: &Tag) -> Option<Given> {
    let text = |key: &str| m.get(key).and_then(Tag::as_str);
    let how = match text("operation")? {
        "add_value" => 0,
        "add_multiplied_base" => 1,
        "add_multiplied_total" => 2,
        _ => return None,
    };
    Some((text("slot").unwrap_or("any").to_owned(), id_of(text("type")?)?, (crate::script::full(text("id")?), m.get("amount").and_then(crate::script::snbt::number)?, how)))
}

/// What a player is like, for their attributes.
pub struct Look {
    pub entity_id: i32,
    /// What is in each of [`SLOTS`].
    pub gear: [crate::menu::Stack; 6],
    pub creative: bool,
    pub sprinting: bool,
    pub sneaking: bool,
    /// What their potion effects lay on them.
    pub effects: Vec<(&'static str, Laid)>,
}

/// Works out all of a player's attributes.
fn work_out(shared: &Shared, who: Uuid, look: &Look) -> Sheet {
    let mut sheet = Sheet(shared.script.attributes_of(who));
    for (stack, (slot, _)) in look.gear.iter().zip(SLOTS) {
        if stack.is_empty() {
            continue;
        }
        for (group, attribute, laid) in given(stack) {
            if takes_in(&group, slot) {
                sheet.0.entry(attribute).or_default().lay(laid);
            }
        }
        crate::powers::attributes(stack, slot, &mut sheet);
    }
    shared.powers.wears(who, &look.gear);
    shared.powers.standing(who, &mut sheet);
    for (attribute, laid) in &look.effects {
        sheet.lay(attribute, laid.clone());
    }
    if look.creative {
        sheet.lay("block_interaction_range", ("minecraft:creative_mode_block_range".to_owned(), 0.5, 0));
        sheet.lay("entity_interaction_range", ("minecraft:creative_mode_entity_range".to_owned(), 2.0, 0));
    }
    if look.sprinting {
        sheet.lay("movement_speed", ("minecraft:sprinting".to_owned(), f64::from(0.3f32), 2));
    }
    if look.sneaking {
        sheet.lay("waypoint_transmit_range", ("minecraft:waypoint_transmit_range_crouch".to_owned(), -1.0, 2));
    }
    sheet
}

/// Works out a player's attributes afresh, and tells the games that go by them.
pub fn refresh(shared: &Shared, who: Uuid) {
    let Some(look) = shared.players.look_of(who) else { return };
    let sheet = work_out(shared, who, &look);
    let Some(before) = shared.players.set_sheet(who, &sheet) else { return };
    let own = sheet.news(&before, None);
    if !own.is_empty() {
        shared.players.send_to(look.entity_id, crate::effects::attribute_packet(look.entity_id, &own).into());
    }
    let seen = sheet.news(&before, Some(&SEEN));
    if !seen.is_empty() {
        shared.players.broadcast_except(crate::effects::attribute_packet(look.entity_id, &seen).into(), look.entity_id);
    }
    // The flight speed in the abilities packet follows the attribute, not
    // just the /speed multiplier: tell the player when it has moved.
    if sheet.value("flying_speed") != before.value("flying_speed") {
        shared.players.send_abilities(look.entity_id);
    }
}

/// Once a tick: whoever holds, wears or does something else than a tick ago.
pub fn tick(shared: &Shared) {
    for who in shared.players.changed_looks() {
        refresh(shared, who);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gear_effects_and_commands_come_together_as_in_the_game() {
        let shared = crate::script::tests::flat(None);
        let who = crate::script::tests::player(&shared, "Amy", (0.5, -60.0, 0.5));
        let item = |n: &str| crate::menu::Stack::new(crate::drops::item_named(n).unwrap(), 1);
        let value = |n: &str| shared.players.attribute(who, n);
        assert_eq!((value("attack_damage"), value("attack_speed"), value("armor"), value("entity_interaction_range")), (1.0, 4.0, 0.0, 3.0));
        shared.players.set_slot(who, 36, item("diamond_sword").to_raw());
        for (slot, name) in [(5, "netherite_helmet"), (6, "diamond_chestplate")] {
            shared.players.set_slot(who, slot, item(name).to_raw());
        }
        tick(&shared);
        assert_eq!((value("attack_damage"), value("armor"), value("armor_toughness")), (7.0, 11.0, 5.0));
        assert!((value("attack_speed") - 1.6).abs() < 1e-6 && (value("knockback_resistance") - 0.1).abs() < 1e-6);
        // Efficiency is a square and one more, aqua affinity five times as fast under water.
        let pick = crate::enchant::replace(&item("diamond_pickaxe"), &[(crate::enchant::named("efficiency").unwrap().id, 5)]);
        shared.players.set_slot(who, 36, pick.to_raw());
        let helmet = crate::enchant::replace(&item("iron_helmet"), &[(crate::enchant::named("aqua_affinity").unwrap().id, 1), (crate::enchant::named("respiration").unwrap().id, 3)]);
        shared.players.set_slot(who, 5, helmet.to_raw());
        tick(&shared);
        assert_eq!((value("mining_efficiency"), value("oxygen_bonus")), (26.0, 3.0));
        assert!((value("submerged_mining_speed") - 1.0).abs() < 1e-6);
        // What a command says of an item goes over what it always does.
        crate::script::tests::say(&shared, "item replace entity Amy weapon.mainhand with stick[attribute_modifiers=[{type:\"attack_damage\",id:\"a:b\",amount:9.0,operation:\"add_value\",slot:\"mainhand\"},{type:\"scale\",id:\"a:c\",amount:1.0,operation:\"add_multiplied_base\",slot:\"offhand\"}]]").unwrap();
        crate::script::tests::say(&shared, "attribute Amy max_health base set 40").unwrap();
        tick(&shared);
        assert_eq!((value("attack_damage"), value("scale"), value("max_health"), value("mining_efficiency")), (10.0, 1.0, 40.0, 0.0));
        assert_eq!(crate::script::tests::say(&shared, "attribute Amy attack_damage get"), Ok(10));
    }
}
