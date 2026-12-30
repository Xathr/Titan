//! Workstations that make something: the stonecutter, the smithing table,
//! the grindstone and the anvil. Each has input slots and a result slot.

use std::sync::Arc;

use crate::crafting::{Kind, Recipe, Table};
use crate::iteminfo::uses;
use crate::menu::Stack;

/// Which workstation a window belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Station {
    Anvil,
    Grindstone,
    Stonecutter,
    Smithing,
    /// A banner, a dye and perhaps a pattern to go by, and the banner with it on.
    Loom,
    /// A map, what is done to it (paper, glass or an empty map), and what comes of that.
    Cartography,
    /// A window whose slots only hold items.
    Plain,
    /// A villager's trading window: two payments and what they buy.
    Merchant,
    /// An enchanting table: the item, and the lapis it takes.
    Enchanting,
    /// A beacon: what it is paid with.
    Beacon,
}

impl Station {
    pub fn of(block: &str) -> Self {
        match block {
            "anvil" | "chipped_anvil" | "damaged_anvil" => Self::Anvil,
            "grindstone" => Self::Grindstone,
            "stonecutter" => Self::Stonecutter,
            "smithing_table" => Self::Smithing,
            "enchanting_table" => Self::Enchanting,
            "beacon" => Self::Beacon,
            "loom" => Self::Loom,
            "cartography_table" => Self::Cartography,
            _ => Self::Plain,
        }
    }

    pub fn makes_something(self) -> bool {
        !matches!(self, Self::Plain | Self::Enchanting | Self::Beacon)
    }
}

/// What a stonecutter offers for an item, in the order the client lists it.
pub fn cuts(item: i32) -> Vec<Arc<Recipe>> {
    let table = crate::crafting::table();
    table.cuts.iter().map(|i| &table.list[*i]).filter(|r| matches!(&r.kind, Kind::Cut(from) if from.has(item))).cloned().collect()
}

/// The recipe a stonecutter or smithing table goes by for what is in it, and what it makes.
pub fn recipe(station: Station, inputs: &[Stack], pick: i32) -> Option<(Arc<Recipe>, Stack)> {
    match (station, inputs) {
        (Station::Stonecutter, [input, ..]) if !input.is_empty() => {
            let r = usize::try_from(pick).ok().and_then(|p| cuts(input.item).get(p).cloned())?;
            let made = r.made.stack();
            Some((r, made))
        }
        (Station::Smithing, [template, base, addition, ..]) => {
            let table = crate::crafting::table();
            table.smithing.iter().find_map(|i| Some((table.list[*i].clone(), table.list[*i].smiths(template, base, addition)?)))
        }
        _ => None,
    }
}

fn write_varint(out: &mut Vec<u8>, mut v: u32) {
    while v >= 0x80 {
        out.push((v & 0x7F) as u8 | 0x80);
        v >>= 7;
    }
    out.push(v as u8);
}

/// The patterns a loom offers (their numbers), in the order the client lists them: those any
/// banner may have, or the one the pattern lying in it is for.
pub fn patterns_for(item: &Stack) -> Vec<i32> {
    static TAGS: std::sync::OnceLock<Vec<(&'static str, Vec<i32>)>> = std::sync::OnceLock::new();
    let tags = TAGS.get_or_init(|| {
        let text = include_str!("../data/tags.txt").split_once("[banner_pattern]\n").map_or("", |t| t.1);
        text.lines().take_while(|l| !l.starts_with('[')).map(|l| {
            let mut words = l.split(' ');
            (words.next().unwrap_or(""), words.filter_map(|w| w.parse().ok()).collect())
        }).collect()
    });
    let tag = if item.is_empty() {
        "no_item_required".to_owned()
    } else {
        // (One pattern, several, or a list with a name.)
        match crate::uses::says(item, "provides_banner_patterns") {
            Some(crate::nbt::Tag::String(one)) if one.starts_with('#') => crate::script::bare(one.trim_start_matches('#')).to_owned(),
            Some(set) => {
                let one = |t: &crate::nbt::Tag| t.as_str().and_then(|n| crate::config_data::registry_entry_id("banner_pattern", crate::script::bare(n)));
                return set.as_list().map_or_else(|| one(&set).into_iter().collect(), |l| l.iter().filter_map(one).collect());
            }
            None => return Vec::new(),
        }
    };
    let mut all = tags.iter().find(|t| t.0 == tag).map_or_else(Vec::new, |t| t.1.clone());
    // And what the packs add to it.
    if crate::extras::get().has_tags("banner_pattern") {
        for (name, ids) in crate::extras::get().tags("banner_pattern", &|n| crate::config_data::registry_entry_id("banner_pattern", n)) {
            if name == tag {
                all.extend(ids.into_iter().filter(|i| !all.contains(i)).collect::<Vec<_>>());
            }
        }
    }
    all
}

/// Whether a thing may lie in an input slot of a loom or cartography table.
pub fn fits(station: Station, i: usize, item: &Stack) -> bool {
    let Some(name) = crate::drops::item_name(item.item) else { return false };
    match (station, i) {
        (Station::Loom, 0) => name.ends_with("_banner"),
        (Station::Loom, 1) => crate::crafting::dye(item.item).is_some(),
        (Station::Loom, _) => crate::script::packs::in_tag("item", "loom_patterns", name) && crate::iteminfo::has(item, "provides_banner_patterns"),
        (Station::Cartography, 0) => crate::maps::id_of(&item.to_raw()).is_some(),
        (Station::Cartography, _) => matches!(name, "paper" | "map" | "glass_pane"),
        (Station::Smithing, _) => crate::crafting::table().smithed_with(i, item),
        (Station::Stonecutter, _) => crate::crafting::table().cut(item),
        _ => true,
    }
}

/// What a map becomes on a cartography table (`setupResultSlot`): of more land with paper,
/// as it is for good with a pane of glass, two of it with an empty map. `maps` is what is
/// known of the maps there: the number of each, its scale and whether it is locked.
pub fn charted(map: &Stack, with: &Stack, maps: &[(i32, u8, bool)]) -> Stack {
    if map.is_empty() || with.is_empty() {
        return Stack::EMPTY;
    }
    let Some((_, scale, locked)) = crate::maps::id_of(&map.to_raw()).and_then(|id| maps.iter().find(|m| m.0 == id)).copied() else { return Stack::EMPTY };
    let one = Stack { count: 1, ..map.clone() };
    match crate::drops::item_name(with.item) {
        Some("paper") if !locked && scale < 4 && crate::drops::item_name(map.item) == Some("filled_map") => crate::crafting::map_to_finish(&one, 1),
        Some("glass_pane") if !locked => crate::crafting::map_to_finish(&one, 0),
        Some("map") => Stack { count: 2, ..one },
        _ => Stack::EMPTY,
    }
}

/// What the inputs make, and what it costs in levels (anvil only).
/// `pick` is the stonecutter's chosen option; `rename` the anvil's text box.
/// `free` is a creative player's: any enchantment goes on anything, at any cost.
pub fn result(station: Station, inputs: &[Stack], pick: i32, rename: Option<&str>, free: bool) -> (Stack, i32) {
    let none = (Stack::EMPTY, 0);
    let slot = |i: usize| inputs.get(i).cloned().unwrap_or(Stack::EMPTY);
    match station {
        // A villager's window works out its result from the villager's offers.
        // What a cartography table makes goes by the map too ([`charted`]).
        Station::Plain | Station::Merchant | Station::Enchanting | Station::Beacon | Station::Cartography => none,
        Station::Loom => {
            let (banner, dye) = (slot(0), slot(1));
            let pattern = usize::try_from(pick).ok().and_then(|p| patterns_for(&slot(2)).get(p).copied());
            pattern.filter(|_| !banner.is_empty() && !dye.is_empty()).and_then(|p| crate::crafting::woven(&banner, &dye, p)).map_or(none, |made| (made, 0))
        }
        Station::Stonecutter | Station::Smithing => recipe(station, inputs, pick).map_or(none, |(_, made)| (made, 0)),
        Station::Grindstone => grindstone(&slot(0), &slot(1)),
        Station::Anvil => anvil(&slot(0), &slot(1), rename, free).map_or(none, |(made, cost, _)| (made, cost)),
    }
}

/// `GrindstoneMenu.createResult`: an item (or two of a kind, their uses put
/// together with 5% on top) with all but its curses taken off.
fn grindstone(a: &Stack, b: &Stack) -> (Stack, i32) {
    use crate::enchant;
    let none = (Stack::EMPTY, 0);
    // (Two of a kind that do not wear must be the same in all, and come out as two.)
    let twins = uses(a).is_none() && a.max() > 1 && a.count == 1 && a == b;
    let (one, other) = match (a.is_empty(), b.is_empty()) {
        (true, true) => return none,
        (false, true) => (a, None),
        (true, false) => (b, None),
        (false, false) if a.item == b.item && (uses(a).is_some() || twins) => (a, Some(b)),
        _ => return none,
    };
    if a.count > 1 || b.count > 1 {
        return none;
    }
    if !enchant::understood(one) || other.is_some_and(|o| !enchant::understood(o)) {
        return none;
    }
    let curse = |list: Vec<(i32, i32)>| list.into_iter().filter(|(id, _)| enchant::in_tag(*id, "curse")).collect::<Vec<_>>();
    let mut kept = curse(enchant::of(one));
    let mut made = one.clone();
    if let Some(other) = other {
        // Nothing to do for two plain, unworn items.
        let max = uses(one).unwrap_or(0);
        let left = (max - enchant::damage(one).min(max)) + (max - enchant::damage(other).min(max)) + max * 5 / 100;
        made = if twins { Stack { count: 2, ..made } } else { enchant::with_damage(&Stack { count: 1, ..made }, max.saturating_sub(left)) };
        for c in curse(enchant::of(other)) {
            if !kept.iter().any(|k| k.0 == c.0) {
                kept.push(c);
            }
        }
    } else if enchant::of(one).is_empty() {
        return none;
    }
    let mut made = enchant::replace(&made, &kept);
    // An enchanted book with nothing left on it is a plain book again.
    if crate::drops::item_name(made.item) == Some("enchanted_book") && kept.is_empty() {
        made = Stack::new(crate::drops::item_named("book").unwrap_or(made.item), made.count);
    }
    // The anvil's cost starts again, from what is left.
    let cost = kept.iter().fold(0i32, |c, _| c.saturating_mul(2).saturating_add(1));
    (enchant::with_repair_cost(&made, cost), 0)
}

/// The experience in what a grindstone takes off: between half and all of what the enchantments
/// are worth at the least (`getExperienceAmount`). `roll` is from 0 to 1.
pub fn ground_off(inputs: &[Stack], roll: f64) -> u32 {
    use crate::enchant;
    let worth: i32 = inputs.iter().flat_map(enchant::of).filter(|(id, _)| !enchant::in_tag(*id, "curse")).filter_map(|(id, level)| Some(enchant::get(id)?.min_cost(level))).sum();
    let half = (worth.max(0) as u32).div_ceil(2);
    half + ((roll * f64::from(half)) as u32).min(half.saturating_sub(1))
}

/// Whether a smithing table has something in each slot and nothing to make of it: its arrow is
/// crossed out.
pub fn at_a_loss(inputs: &[Stack], made: &Stack) -> bool {
    made.is_empty() && inputs.iter().take(3).all(|s| !s.is_empty())
}

/// `AnvilMenu.createResult`: repairing with material or a second item,
/// putting enchantments together (from an item or a book), and naming. The
/// result, its cost in levels, and how many of the second item it uses up.
pub fn anvil(a: &Stack, b: &Stack, rename: Option<&str>, free: bool) -> Option<(Stack, i32, i32)> {
    use crate::enchant;
    if a.is_empty() || !enchant::understood(a) || (!b.is_empty() && !enchant::understood(b)) {
        return None;
    }
    let mut result = a.clone();
    let mut enchantments = enchant::of(a);
    let mut price = 0i32;
    let base = enchant::repair_cost(a).max(0).saturating_add(if b.is_empty() { 0 } else { enchant::repair_cost(b).max(0) });
    let mut material = 0;
    if !b.is_empty() {
        let book = crate::drops::item_name(b.item) == Some("enchanted_book");
        let max = uses(a);
        if let (Some(max), true) = (max, crate::iteminfo::mended_by(a, b)) {
            // Each piece of the material gives a quarter of the tool's life back.
            let mut damage = enchant::damage(&result);
            let mut repair = damage.min(max / 4);
            if repair == 0 {
                return None;
            }
            while repair > 0 && material < b.count {
                damage -= repair;
                price += 1;
                material += 1;
                repair = damage.min(max / 4);
            }
            result = enchant::with_damage(&result, damage);
        } else {
            if !book && (a.item != b.item || max.is_none()) {
                return None;
            }
            if let (Some(max), false) = (max, book) {
                // The second item's uses go into the first, and 12% on top.
                let left = (max - enchant::damage(a).min(max)) + (max - enchant::damage(b).min(max)) + max * 12 / 100;
                let damage = max.saturating_sub(left);
                if damage < enchant::damage(&result) {
                    result = enchant::with_damage(&result, damage);
                    price += 2;
                }
            }
            let (mut any_fits, mut any_clashes) = (false, false);
            let target_is_book = crate::drops::item_name(a.item) == Some("enchanted_book");
            for (id, level) in enchant::of(b) {
                let Some(e) = enchant::get(id) else { continue };
                let current = enchantments.iter().find(|(i, _)| *i == id).map_or(0, |(_, l)| *l);
                let level = if current == level { level + 1 } else { level.max(current) };
                let mut fits = free || target_is_book || e.supports(a.item);
                for (other, _) in &enchantments {
                    if *other != id && enchant::get(*other).is_some_and(|o| !e.compatible(o)) {
                        fits = false;
                        price += 1;
                    }
                }
                if !fits {
                    any_clashes = true;
                    continue;
                }
                any_fits = true;
                let level = level.min(e.max_level);
                match enchantments.iter_mut().find(|(i, _)| *i == id) {
                    Some(existing) => existing.1 = level,
                    None => enchantments.push((id, level)),
                }
                let fee = if book { (e.anvil_cost / 2).max(1) } else { e.anvil_cost };
                price = price.saturating_add(fee.saturating_mul(level));
                if a.count > 1 {
                    price = 40;
                }
            }
            if any_clashes && !any_fits {
                return None;
            }
        }
    }
    // Naming: a new name, or taking the old one off with an empty box.
    let old = enchant::name(a);
    let wanted = rename.filter(|n| n.encode_utf16().count() <= 50);
    let mut naming = 0;
    match wanted {
        Some(name) if name.trim().is_empty() => {
            if old.is_some() {
                naming = 1;
                result = enchant::with_name(&result, None);
            }
        }
        Some(name) if Some(name) != old.as_deref() => {
            naming = 1;
            result = enchant::with_name(&result, Some(name));
        }
        _ => {}
    }
    price = price.saturating_add(naming);
    let mut cost = base.saturating_add(price);
    if price <= 0 {
        return None;
    }
    if naming == price && naming > 0 && cost >= 40 {
        cost = 39;
    }
    // Too expensive, except in creative.
    if cost >= 40 && !free {
        return None;
    }
    // (Something beside an item that was only named is left there.)
    let used = if naming == price && naming > 0 { 0 } else if material > 0 { material } else { b.count };
    let mut repair = enchant::repair_cost(&result);
    if !b.is_empty() {
        repair = repair.max(enchant::repair_cost(b));
    }
    if naming != price || naming == 0 {
        repair = repair.saturating_mul(2).saturating_add(1);
    }
    result = enchant::replace(&enchant::with_repair_cost(&result, repair), &enchantments);
    Some((result, cost, used))
}

/// Uses up the inputs after the result was taken (`rename` and `free` as [`result`] had them).
pub fn take(station: Station, inputs: &mut [Stack], rename: Option<&str>, free: bool) {
    let one_less = |s: &mut Stack| {
        s.count -= 1;
        if s.count <= 0 {
            *s = Stack::EMPTY;
        }
    };
    match station {
        Station::Plain | Station::Merchant | Station::Enchanting | Station::Beacon => {}
        Station::Stonecutter => inputs.iter_mut().take(1).for_each(one_less),
        // (The pattern to go by is not used up.)
        Station::Loom | Station::Cartography => inputs.iter_mut().take(2).for_each(one_less),
        Station::Smithing => inputs.iter_mut().for_each(one_less),
        Station::Anvil if inputs.len() >= 2 => {
            // Only as much material as the mending took.
            let used = anvil(&inputs[0], &inputs[1], rename, free).map_or(inputs[1].count, |(_, _, used)| used);
            inputs[0] = Stack::EMPTY;
            inputs[1].count -= used;
            if inputs[1].count <= 0 {
                inputs[1] = Stack::EMPTY;
            }
        }
        Station::Grindstone | Station::Anvil => inputs.iter_mut().for_each(|s| *s = Stack::EMPTY),
    }
}

/// The body of the packet that tells a client what stonecutters cut and what
/// may go in each smithing and furnace slot.
pub fn recipes_packet(table: &Table) -> Vec<u8> {
    fn string(out: &mut Vec<u8>, s: &str) {
        write_varint(out, s.len() as u32);
        out.extend_from_slice(s.as_bytes());
    }
    let mut sets: [(&str, Vec<i32>); 9] = ["smithing_template", "smithing_base", "smithing_addition", "furnace_input", "blast_furnace_input", "smoker_input", "campfire_input", "brewing_input", "brewing_reagent"].map(|n| (n, Vec::new()));
    for r in table.smithing.iter().map(|i| &table.list[*i]) {
        let (template, base, addition) = match &r.kind {
            Kind::Upgrade { template, base, addition } => (template.as_ref(), base, addition.as_ref()),
            Kind::Trim { template, base, addition, .. } => (Some(template), base, Some(addition)),
            _ => continue,
        };
        for (set, takes) in sets.iter_mut().zip([template, Some(base), addition]) {
            set.1.extend(takes.into_iter().flat_map(|t| &t.items));
        }
    }
    for place in 0..4 {
        sets[3 + place].1.extend(table.cooked(place));
    }
    for r in crate::effects::recipes() {
        sets[7].1.push(r.input.0);
        sets[8].1.push(r.reagent);
    }
    let mut out = Vec::new();
    write_varint(&mut out, sets.len() as u32);
    for (name, mut ids) in sets {
        ids.sort_unstable();
        ids.dedup();
        string(&mut out, &format!("minecraft:{name}"));
        write_varint(&mut out, ids.len() as u32);
        ids.iter().for_each(|id| write_varint(&mut out, *id as u32));
    }
    write_varint(&mut out, table.cuts.len() as u32);
    for r in table.cuts.iter().map(|i| &table.list[*i]) {
        let Kind::Cut(from) = &r.kind else { continue };
        crate::recipebook::holders(&mut out, from);
        crate::recipebook::stack_shown(&mut out, r.made.item.unwrap_or(0), r.made.count, &r.made);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(name: &str) -> i32 {
        crate::drops::item_named(name).unwrap()
    }

    #[test]
    fn a_stonecutter_offers_what_the_game_does() {
        let options = cuts(item("stone"));
        let at = |name: &str, count| options.iter().position(|r| (r.made.item, r.made.count) == (Some(item(name)), count));
        assert!(at("stone_stairs", 1).is_some());
        let pick = at("stone_slab", 2).unwrap() as i32;
        assert_eq!(result(Station::Stonecutter, &[Stack::new(item("stone"), 5)], pick, None, false).0, Stack::new(item("stone_slab"), 2));
        assert!(result(Station::Stonecutter, &[Stack::new(item("stone"), 5)], -1, None, false).0.is_empty(), "nothing chosen yet");
        assert!(cuts(item("dirt")).is_empty());
    }

    pub(super) fn build(item: i32, damage: u32, name: Option<&str>) -> Stack {
        crate::enchant::with_name(&crate::enchant::with_damage(&Stack::new(item, 1), damage), name)
    }

    /// The damage and name of a stack.
    fn read(stack: &Stack) -> Option<(u32, Option<String>)> {
        crate::enchant::understood(stack).then(|| (crate::enchant::damage(stack), crate::enchant::name(stack)))
    }

    #[test]
    fn an_anvil_puts_enchantments_together_and_a_grindstone_takes_them_off() {
        use crate::enchant;
        let sharp = enchant::named("sharpness").unwrap().id;
        let smite = enchant::named("smite").unwrap().id;
        let sword = Stack::new(item("diamond_sword"), 1);
        let book = |id, level| enchant::apply(&Stack::new(item("book"), 1), &[(id, level)]);
        // A book's enchantment goes on the sword, at a cost.
        let (made, cost) = result(Station::Anvil, &[sword.clone(), book(sharp, 3)], 0, None, false);
        assert_eq!((enchant::level(&made, "sharpness"), cost > 0), (3, true));
        // Two books of the same level make the next level.
        let (both, _) = result(Station::Anvil, &[book(sharp, 3), book(sharp, 3)], 0, None, false);
        assert_eq!(enchant::level(&both, "sharpness"), 4);
        // Sharpness and smite do not go together.
        assert!(result(Station::Anvil, &[made.clone(), book(smite, 1)], 0, None, false).0.is_empty());
        // The grindstone takes it off again.
        let (plain, _) = result(Station::Grindstone, &[made, Stack::EMPTY], 0, None, false);
        assert!(enchant::of(&plain).is_empty() && plain.item == item("diamond_sword"));
    }

    #[test]
    fn a_smithing_table_trims_armour() {
        let inputs = [Stack::new(item("coast_armor_trim_smithing_template"), 1), Stack::new(item("iron_chestplate"), 1), Stack::new(item("gold_ingot"), 1)];
        let (made, _) = result(Station::Smithing, &inputs, 0, None, false);
        assert_eq!(made.item, item("iron_chestplate"));
        // One component added (the trim, 59), none taken away: gold (4th material, +1) and coast (2nd pattern, +1).
        let gold = crate::config_data::registry_entry_id("trim_material", "gold").unwrap() as u8;
        let coast = crate::config_data::registry_entry_id("trim_pattern", "coast").unwrap() as u8;
        assert_eq!(made.data, vec![1, 0, 59, gold + 1, coast + 1]);
        assert!(result(Station::Smithing, &[inputs[0].clone(), Stack::new(item("stone"), 1), inputs[2].clone()], 0, None, false).0.is_empty());
    }

    #[test]
    fn a_smithing_table_upgrades_diamond_to_netherite_and_keeps_the_wear() {
        let worn = build(item("diamond_sword"), 100, None);
        let inputs = [Stack::new(item("netherite_upgrade_smithing_template"), 1), worn.clone(), Stack::new(item("netherite_ingot"), 1)];
        let (made, _) = result(Station::Smithing, &inputs, 0, None, false);
        assert_eq!((made.item, made.data), (item("netherite_sword"), worn.data));
        let mut used = inputs.to_vec();
        take(Station::Smithing, &mut used, None, false);
        assert!(used.iter().all(Stack::is_empty));
        assert!(result(Station::Smithing, &[inputs[0].clone(), Stack::new(item("stone"), 1), inputs[2].clone()], 0, None, false).0.is_empty());
    }

    #[test]
    fn a_grindstone_and_an_anvil_join_two_worn_tools() {
        let pick = item("iron_pickaxe");
        let max = crate::iteminfo::durability(pick).unwrap();
        let (a, b) = (build(pick, max - 50, None), build(pick, max - 30, None));
        let (ground, _) = result(Station::Grindstone, &[a.clone(), b.clone()], 0, None, false);
        assert_eq!(read(&ground), Some((max - (80 + max * 5 / 100), None)));
        let (mended, cost) = result(Station::Anvil, &[a.clone(), b], 0, None, false);
        assert_eq!((read(&mended), cost), (Some((max - 50 - (30 + max * 12 / 100), None)), 2));
        // A name alone costs one level, and comes back out of the stack.
        let (named, cost) = result(Station::Anvil, &[a.clone(), Stack::EMPTY], 0, Some("Digger"), false);
        assert_eq!((read(&named), cost), (Some((max - 50, Some("Digger".to_owned()))), 1));
        assert!(result(Station::Anvil, &[a, Stack::EMPTY], 0, None, false).0.is_empty(), "nothing to do");
    }

    #[test]
    fn an_anvil_mends_with_the_right_material_and_uses_only_what_it_needs() {
        let pick = item("iron_pickaxe");
        let max = crate::iteminfo::durability(pick).unwrap();
        let worn = build(pick, max / 2, None);
        let (mended, cost) = result(Station::Anvil, &[worn.clone(), Stack::new(item("iron_ingot"), 10)], 0, None, false);
        assert_eq!((read(&mended), cost), (Some((0, None)), 3), "each ingot gives a quarter back, rounded down, so half takes three");
        let mut inputs = vec![worn.clone(), Stack::new(item("iron_ingot"), 10)];
        take(Station::Anvil, &mut inputs, None, false);
        assert!(inputs[0].is_empty());
        assert_eq!(inputs[1].count, 7);
        assert!(result(Station::Anvil, &[worn, Stack::new(item("diamond"), 3)], 0, None, false).0.is_empty(), "diamonds do not mend iron");
    }

    #[test]
    fn an_anvil_keeps_what_naming_did_not_use_and_lets_creative_players_off() {
        let pick = build(item("iron_pickaxe"), 0, None);
        // Two unworn picks and a name: only the name is paid for, and the second pick stays.
        let mut inputs = vec![pick.clone(), pick.clone()];
        let (named, cost) = result(Station::Anvil, &inputs, 0, Some("Digger"), false);
        assert_eq!((read(&named), cost), (Some((0, Some("Digger".to_owned()))), 1));
        take(Station::Anvil, &mut inputs, Some("Digger"), false);
        assert!(inputs[0].is_empty() && inputs[1] == pick);
        // Fifty letters are fifty letters, however many bytes they take.
        let name = "é".repeat(50);
        assert!(!result(Station::Anvil, &[pick.clone(), Stack::EMPTY], 0, Some(&name), false).0.is_empty());
        assert!(result(Station::Anvil, &[pick.clone(), Stack::EMPTY], 0, Some(&"é".repeat(51)), false).0.is_empty());
        // Too dear for most, not in creative; and any enchantment goes on anything there.
        let dear = crate::enchant::with_repair_cost(&build(item("iron_pickaxe"), 100, None), i32::MAX);
        let with = [dear, Stack::new(item("iron_ingot"), 1)];
        assert!(result(Station::Anvil, &with, 0, None, false).0.is_empty());
        assert!(!result(Station::Anvil, &with, 0, None, true).0.is_empty());
        let sharp = crate::enchant::named("sharpness").unwrap().id;
        let book = crate::enchant::apply(&Stack::new(item("book"), 1), &[(sharp, 1)]);
        assert!(result(Station::Anvil, &[pick.clone(), book.clone()], 0, None, false).0.is_empty());
        assert_eq!(crate::enchant::of(&result(Station::Anvil, &[pick.clone(), book], 0, None, true).0), [(sharp, 1)]);
        // A grindstone takes what is only cursed, and gives it back so.
        let curse = crate::enchant::named("vanishing_curse").unwrap().id;
        let cursed = crate::enchant::apply(&pick, &[(curse, 1)]);
        assert_eq!(crate::enchant::of(&result(Station::Grindstone, &[cursed, Stack::EMPTY], 0, None, false).0), [(curse, 1)]);
        assert!(result(Station::Grindstone, &[pick, Stack::EMPTY], 0, None, false).0.is_empty());
    }

    #[test]
    fn the_recipes_packet_lists_every_cut() {
        let table = crate::crafting::table();
        assert_eq!(table.packet[0], 9, "nine item sets");
        assert!(table.packet.len() > 2000);
    }
}

/// The `minecraft:container` data component: what a shulker box item holds.
#[cfg(test)]
const CONTAINER: u32 = 78;

/// A shulker box item holding `contents`: one plain item if it is empty.
#[cfg(test)]
pub fn pack_box(item: i32, contents: &[Vec<u8>]) -> Vec<u8> {
    let mut out = Vec::new();
    out.push(1);
    write_varint(&mut out, item as u32);
    if contents.iter().all(|s| s.first().is_none_or(|c| *c == 0)) {
        out.extend_from_slice(&[0, 0]);
        return out;
    }
    out.extend_from_slice(&[1, 0]);
    write_varint(&mut out, CONTAINER);
    write_varint(&mut out, contents.len() as u32);
    // Each slot: whether it holds anything, then the item, how many, and its extra data.
    for stack in contents {
        let held = Stack::from_raw(stack);
        if held.is_empty() {
            out.push(0);
        } else {
            out.push(1);
            write_varint(&mut out, held.item as u32);
            write_varint(&mut out, held.count as u32);
            out.extend_from_slice(&held.data);
        }
    }
    out
}

/// What a shulker box item (or a chest given with things in it) holds: `slots` stacks. `None` if
/// the item carries something the server cannot read (it is then left alone, not emptied).
pub fn unpack_box(stack: &[u8], slots: usize) -> Option<Vec<Vec<u8>>> {
    let mut out = vec![vec![0u8]; slots];
    let stack = Stack::from_raw(stack);
    if !stack.is_empty() && !stack.data.is_empty() && crate::components::patch_length(&stack.data) != Some(stack.data.len()) {
        return None;
    }
    if let Some(Some(held)) = crate::components::own(&stack.data, "container") {
        for one in crate::script::snbt::entries(&held) {
            let at = one.get("slot").and_then(crate::nbt::Tag::as_int).and_then(|n| usize::try_from(n).ok());
            if let Some((place, item)) = at.and_then(|n| out.get_mut(n)).zip(one.get("item").and_then(crate::playerdata::item_from_tag)) {
                *place = item;
            }
        }
    }
    Some(out)
}

#[cfg(test)]
mod box_tests {
    use super::*;

    #[test]
    fn a_shulker_box_item_carries_what_was_in_it() {
        let shulker = crate::drops::item_named("shulker_box").unwrap();
        let mut contents = vec![vec![0u8]; 27];
        contents[0] = Stack::new(1, 64).to_raw();
        contents[5] = super::tests::build(crate::drops::item_named("iron_pickaxe").unwrap(), 17, Some("Digger")).to_raw();
        let packed = pack_box(shulker, &contents);
        assert_eq!(unpack_box(&packed, 27), Some(contents));
        // An empty box is a plain item, and unpacks to nothing.
        let plain = pack_box(shulker, &vec![vec![0u8]; 27]);
        assert_eq!(plain, Stack::new(shulker, 1).to_raw());
        assert_eq!(unpack_box(&plain, 27), Some(vec![vec![0u8]; 27]));
        // Something unknown inside is not guessed at.
        let mut odd = packed.clone();
        let last = odd.len() - 1;
        odd[last] = 99;
        odd.push(1);
        assert_eq!(unpack_box(&odd, 27), None);
    }

    #[test]
    fn a_grindstone_gives_back_experience_but_not_for_curses() {
        let with = |list: &[(&str, i32)]| crate::enchant::apply(&Stack::new(crate::drops::item_named("diamond_sword").unwrap(), 1), &list.iter().map(|(n, l)| (crate::enchant::named(n).unwrap().id, *l)).collect::<Vec<_>>());
        // Sharpness V is worth 45 at the least: 23 to 45 points.
        let sword = with(&[("sharpness", 5), ("vanishing_curse", 1)]);
        assert_eq!((ground_off(&[sword.clone(), Stack::EMPTY], 0.0), ground_off(&[sword, Stack::EMPTY], 0.9999)), (23, 45));
        assert_eq!(ground_off(&[with(&[("vanishing_curse", 1)]), Stack::EMPTY], 0.5), 0);
        assert!(at_a_loss(&[Stack::new(1, 1), Stack::new(1, 1), Stack::new(1, 1)], &Stack::EMPTY));
    }
}
