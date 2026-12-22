//! What enchantments do, by the game's own data for them (`data/enchantment_effects.txt`,
//! made by titan-datagen).

use std::collections::HashMap;
use std::sync::OnceLock;

use serde_json::Value;

use crate::attributes::Sheet;
use crate::menu::Stack;

/// What one enchantment does, and where it has to be for that.
pub struct Power {
    pub slots: Vec<String>,
    pub effects: Value,
}

fn table() -> &'static HashMap<i32, Power> {
    static TABLE: OnceLock<HashMap<i32, Power>> = OnceLock::new();
    TABLE.get_or_init(|| {
        include_str!("../data/enchantment_effects.txt")
            .lines()
            .filter_map(|line| {
                let (name, json) = line.split_once(' ')?;
                let mut json: Value = serde_json::from_str(json).ok()?;
                let slots = json["slots"].as_array()?.iter().filter_map(|s| s.as_str().map(str::to_owned)).collect();
                Some((crate::enchant::named(name)?.id, Power { slots, effects: json["effects"].take() }))
            })
            .collect()
    })
}

pub fn of(id: i32) -> Option<&'static Power> {
    table().get(&id)
}

/// Lays on what a stack's enchantments do to attributes, for one in this slot.
pub fn attributes(stack: &Stack, slot: &str, sheet: &mut Sheet) {
    for (id, level) in crate::enchant::on(stack) {
        let Some(power) = of(id).filter(|p| p.slots.iter().any(|s| crate::attributes::takes_in(s, slot))) else { continue };
        for a in power.effects["attributes"].as_array().into_iter().flatten() {
            let text = |key: &str| a[key].as_str().unwrap_or("");
            let how = match text("operation") {
                "add_value" => 0,
                "add_multiplied_base" => 1,
                _ => 2,
            };
            sheet.lay(text("attribute"), (format!("{}/{slot}", crate::script::full(text("id"))), crate::script::loot::by_level(&a["amount"], level), how));
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn every_enchantment_of_the_games_is_known() {
        assert_eq!(super::table().len(), crate::enchant::all().len());
    }
}
