//! Workstations that make something: the stonecutter, the smithing table,
//! the grindstone and the anvil. Each has input slots and a result slot.

use std::sync::OnceLock;

use crate::iteminfo::durability;
use crate::menu::Stack;

/// Which workstation a window belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Station {
    Anvil,
    Grindstone,
    Stonecutter,
    Smithing,
    /// A window whose slots only hold items (loom, cartography table, ...).
    Plain,
    /// A villager's trading window: two payments and what they buy.
    Merchant,
    /// An enchanting table: the item, and the lapis it takes.
    Enchanting,
}

impl Station {
    pub fn of(block: &str) -> Self {
        match block {
            "anvil" | "chipped_anvil" | "damaged_anvil" => Self::Anvil,
            "grindstone" => Self::Grindstone,
            "stonecutter" => Self::Stonecutter,
            "smithing_table" => Self::Smithing,
            "enchanting_table" => Self::Enchanting,
            _ => Self::Plain,
        }
    }

    pub fn makes_something(self) -> bool {
        !matches!(self, Self::Plain | Self::Enchanting)
    }
}

/// A smithing upgrade: the templates, bases and additions it takes, and what it makes.
type Upgrade = (Vec<i32>, Vec<i32>, Vec<i32>, i32);

struct Data {
    /// Stonecutter: the items that can go in, what comes out and how many.
    cuts: Vec<(Vec<i32>, i32, i32)>,
    /// Smithing: templates, bases, additions and the result.
    upgrades: Vec<Upgrade>,
}

fn data() -> &'static Data {
    static DATA: OnceLock<Data> = OnceLock::new();
    DATA.get_or_init(|| {
        let ids = |s: &str| s.split(',').filter_map(|i| i.trim().parse::<i32>().ok()).collect::<Vec<_>>();
        let (mut cuts, mut upgrades) = (Vec::new(), Vec::new());
        for line in include_str!("../data/stations.txt").lines() {
            let parts: Vec<&str> = line[1..].split('|').map(str::trim).collect();
            match (line.as_bytes().first(), parts.as_slice()) {
                (Some(b'c'), [from, to]) => {
                    let mut to = to.split(' ').filter_map(|n| n.parse::<i32>().ok());
                    if let (Some(result), Some(count)) = (to.next(), to.next()) {
                        cuts.push((ids(from), result, count));
                    }
                }
                (Some(b'm'), [template, base, addition, result]) => {
                    if let Ok(result) = result.parse() {
                        upgrades.push((ids(template), ids(base), ids(addition), result));
                    }
                }
                _ => {}
            }
        }
        Data { cuts, upgrades }
    })
}

/// What a stonecutter offers for an item, in the order the client lists it.
pub fn cuts(item: i32) -> Vec<(i32, i32)> {
    data().cuts.iter().filter(|(from, _, _)| from.contains(&item)).map(|(_, result, count)| (*result, *count)).collect()
}

const DAMAGE: u8 = 3;
const CUSTOM_NAME: u8 = 6;

fn read_varint(bytes: &[u8]) -> Option<(u32, usize)> {
    let (mut value, mut at) = (0u32, 0);
    loop {
        let b = *bytes.get(at)?;
        value |= u32::from(b & 0x7F) << (7 * at);
        at += 1;
        if b & 0x80 == 0 {
            return Some((value, at));
        }
        if at > 4 {
            return None;
        }
    }
}

fn write_varint(out: &mut Vec<u8>, mut v: u32) {
    while v >= 0x80 {
        out.push((v & 0x7F) as u8 | 0x80);
        v >>= 7;
    }
    out.push(v as u8);
}

/// What the inputs make, and what it costs in levels (anvil only).
/// `pick` is the stonecutter's chosen option; `rename` the anvil's text box.
pub fn result(station: Station, inputs: &[Stack], pick: i32, rename: Option<&str>) -> (Stack, i32) {
    let none = (Stack::EMPTY, 0);
    let slot = |i: usize| inputs.get(i).cloned().unwrap_or(Stack::EMPTY);
    match station {
        // A villager's window works out its result from the villager's offers.
        Station::Plain | Station::Merchant | Station::Enchanting => none,
        Station::Stonecutter => {
            let input = slot(0);
            if input.is_empty() {
                return none;
            }
            match usize::try_from(pick).ok().and_then(|p| cuts(input.item).get(p).copied()) {
                Some((item, count)) => (Stack::new(item, count), 0),
                None => none,
            }
        }
        Station::Smithing => {
            let (template, base, addition) = (slot(0), slot(1), slot(2));
            if template.is_empty() || base.is_empty() || addition.is_empty() {
                return none;
            }
            match data().upgrades.iter().find(|(t, b, a, _)| t.contains(&template.item) && b.contains(&base.item) && a.contains(&addition.item)) {
                // The upgraded item keeps its wear, name and enchantments.
                Some((_, _, _, item)) => (Stack { item: *item, count: 1, data: base.data.clone() }, 0),
                None => trim(&template, &base, &addition).map_or(none, |made| (made, 0)),
            }
        }
        Station::Grindstone => grindstone(&slot(0), &slot(1)),
        Station::Anvil => anvil(&slot(0), &slot(1), rename).map_or(none, |(made, cost, _)| (made, cost)),
    }
}

/// `GrindstoneMenu.createResult`: an item (or two of a kind, their uses put
/// together with 5% on top) with all but its curses taken off.
/// An armour trim (`SmithingTrimRecipe`): a trim template, a piece of armour
/// and a material (an ingot, a gem, quartz, redstone, amethyst, resin) give
/// the piece with that pattern in that material, as the `trim` component.
fn trim(template: &Stack, base: &Stack, addition: &Stack) -> Option<Stack> {
    const TRIM: i32 = 59;
    let pattern = crate::drops::item_name(template.item)?.strip_suffix("_armor_trim_smithing_template")?;
    let armour = crate::drops::item_name(base.item)?;
    if !["_helmet", "_chestplate", "_leggings", "_boots"].iter().any(|p| armour.ends_with(p)) {
        return None;
    }
    let material = match crate::drops::item_name(addition.item)? {
        "amethyst_shard" => "amethyst",
        "copper_ingot" => "copper",
        "diamond" => "diamond",
        "emerald" => "emerald",
        "gold_ingot" => "gold",
        "iron_ingot" => "iron",
        "lapis_lazuli" => "lapis",
        "netherite_ingot" => "netherite",
        "quartz" => "quartz",
        "redstone" => "redstone",
        "resin_brick" => "resin",
        _ => return None,
    };
    let material = crate::config_data::registry_entry_id("trim_material", material)?;
    let pattern = crate::config_data::registry_entry_id("trim_pattern", pattern)?;
    // The patch the piece had (how many components it adds and takes away,
    // then those added, then those taken away), with the trim added first.
    let (added, a) = read_varint(&base.data).unwrap_or((0, 0));
    let (removed, b) = base.data.get(a..).and_then(read_varint).unwrap_or((0, 0));
    let entries = base.data.get(a + b..).unwrap_or(&[]);
    let mut data = Vec::new();
    write_varint(&mut data, added + 1);
    write_varint(&mut data, removed);
    write_varint(&mut data, TRIM as u32);
    write_varint(&mut data, material as u32 + 1);
    write_varint(&mut data, pattern as u32 + 1);
    data.extend_from_slice(entries);
    Some(Stack { item: base.item, count: 1, data })
}

fn grindstone(a: &Stack, b: &Stack) -> (Stack, i32) {
    use crate::enchant;
    let none = (Stack::EMPTY, 0);
    let (one, other) = match (a.is_empty(), b.is_empty()) {
        (true, true) => return none,
        (false, true) => (a, None),
        (true, false) => (b, None),
        (false, false) if a.item == b.item && durability(a.item).is_some() => (a, Some(b)),
        _ => return none,
    };
    if !enchant::understood(one) || other.is_some_and(|o| !enchant::understood(o)) {
        return none;
    }
    let curse = |list: Vec<(i32, i32)>| list.into_iter().filter(|(id, _)| enchant::in_tag(*id, "curse")).collect::<Vec<_>>();
    let mut kept = curse(enchant::of(one));
    let mut made = one.clone();
    if let Some(other) = other {
        // Nothing to do for two plain, unworn items.
        let max = durability(one.item).unwrap_or(0);
        let left = (max - enchant::damage(one).min(max)) + (max - enchant::damage(other).min(max)) + max * 5 / 100;
        made = enchant::with_damage(&Stack { count: 1, ..made }, max.saturating_sub(left));
        for c in curse(enchant::of(other)) {
            if !kept.iter().any(|k| k.0 == c.0) {
                kept.push(c);
            }
        }
    } else if enchant::of(one).len() == kept.len() {
        return none;
    }
    let mut made = enchant::replace(&made, &kept);
    // An enchanted book with nothing left on it is a plain book again.
    if crate::drops::item_name(made.item) == Some("enchanted_book") && kept.is_empty() {
        made = Stack::new(crate::drops::item_named("book").unwrap_or(made.item), made.count);
    }
    // The anvil's cost starts again, from what is left.
    let cost = kept.iter().fold(0, |c, _| c * 2 + 1);
    (enchant::with_repair_cost(&made, cost), 0)
}

/// `AnvilMenu.createResult`: repairing with material or a second item,
/// putting enchantments together (from an item or a book), and naming. The
/// result, its cost in levels, and how much material it used (0: all of the
/// second item).
pub fn anvil(a: &Stack, b: &Stack, rename: Option<&str>) -> Option<(Stack, i32, i32)> {
    use crate::enchant;
    if a.is_empty() || !enchant::understood(a) || (!b.is_empty() && !enchant::understood(b)) {
        return None;
    }
    let mut result = a.clone();
    let mut enchantments = enchant::of(a);
    let mut price = 0;
    let base = enchant::repair_cost(a) + if b.is_empty() { 0 } else { enchant::repair_cost(b) };
    let mut material = 0;
    if !b.is_empty() {
        let book = crate::drops::item_name(b.item) == Some("enchanted_book");
        let max = durability(a.item);
        if let (Some(max), true) = (max, crate::iteminfo::mends(a.item, b.item)) {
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
                let mut fits = target_is_book || e.supports(a.item);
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
                price += fee * level;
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
    let wanted = rename.map(str::trim).filter(|n| n.len() <= 50);
    let mut naming = 0;
    match wanted {
        Some("") if old.is_some() => {
            naming = 1;
            result = enchant::with_name(&result, None);
        }
        Some(name) if !name.is_empty() && Some(name) != old.as_deref() => {
            naming = 1;
            result = enchant::with_name(&result, Some(name));
        }
        _ => {}
    }
    price += naming;
    let mut cost = base + price;
    if price <= 0 {
        return None;
    }
    if naming == price && naming > 0 && cost >= 40 {
        cost = 39;
    }
    // Too expensive (except in creative, which the caller allows for).
    if cost >= 40 {
        return None;
    }
    let mut repair = enchant::repair_cost(&result);
    if !b.is_empty() {
        repair = repair.max(enchant::repair_cost(b));
    }
    if naming != price || naming == 0 {
        repair = repair * 2 + 1;
    }
    result = enchant::replace(&enchant::with_repair_cost(&result, repair), &enchantments);
    Some((result, cost, material))
}

/// Uses up the inputs after the result was taken.
pub fn take(station: Station, inputs: &mut [Stack]) {
    let one_less = |s: &mut Stack| {
        s.count -= 1;
        if s.count <= 0 {
            *s = Stack::EMPTY;
        }
    };
    match station {
        Station::Plain | Station::Merchant | Station::Enchanting => {}
        Station::Stonecutter => inputs.iter_mut().take(1).for_each(one_less),
        Station::Smithing => inputs.iter_mut().for_each(one_less),
        Station::Anvil if inputs.len() >= 2 && crate::iteminfo::mends(inputs[0].item, inputs[1].item) => {
            // Only as much material as the mending took.
            let used = anvil(&inputs[0], &inputs[1], None).map_or(inputs[1].count, |(_, _, used)| used);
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
pub fn recipes_packet() -> Vec<u8> {
    fn string(out: &mut Vec<u8>, s: &str) {
        write_varint(out, s.len() as u32);
        out.extend_from_slice(s.as_bytes());
    }
    fn items(out: &mut Vec<u8>, ids: &[i32]) {
        write_varint(out, ids.len() as u32);
        for id in ids {
            write_varint(out, *id as u32);
        }
    }
    let d = data();
    let mut sets: Vec<(&str, Vec<i32>)> = vec![("smithing_template", Vec::new()), ("smithing_base", Vec::new()), ("smithing_addition", Vec::new())];
    for (template, base, addition, _) in &d.upgrades {
        sets[0].1.extend(template);
        sets[1].1.extend(base);
        sets[2].1.extend(addition);
    }
    // And what armour trims take: the trim templates, the pieces of armour, the materials.
    for id in 0..4096 {
        let Some(name) = crate::drops::item_name(id) else { continue };
        if name.ends_with("_armor_trim_smithing_template") {
            sets[0].1.push(id);
        } else if ["_helmet", "_chestplate", "_leggings", "_boots"].iter().any(|p| name.ends_with(p)) {
            sets[1].1.push(id);
        } else if matches!(name, "amethyst_shard" | "copper_ingot" | "diamond" | "emerald" | "gold_ingot" | "iron_ingot" | "lapis_lazuli" | "netherite_ingot" | "quartz" | "redstone" | "resin_brick") {
            sets[2].1.push(id);
        }
    }
    for (name, kind) in [("furnace_input", 0), ("blast_furnace_input", 1), ("smoker_input", 2)] {
        sets.push((name, crate::smelting::inputs(kind)));
    }
    let mut out = Vec::new();
    write_varint(&mut out, sets.len() as u32);
    for (name, mut ids) in sets {
        ids.sort_unstable();
        ids.dedup();
        string(&mut out, &format!("minecraft:{name}"));
        items(&mut out, &ids);
    }
    write_varint(&mut out, d.cuts.len() as u32);
    for (from, result, count) in &d.cuts {
        // The ingredient as a list of items (one more than its length, then the items).
        write_varint(&mut out, from.len() as u32 + 1);
        for id in from {
            write_varint(&mut out, *id as u32);
        }
        // What the button shows: an item stack.
        out.push(5);
        write_varint(&mut out, *result as u32);
        write_varint(&mut out, *count as u32);
        out.extend_from_slice(&[0, 0]);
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
        assert!(options.contains(&(item("stone_slab"), 2)));
        assert!(options.contains(&(item("stone_stairs"), 1)));
        let pick = options.iter().position(|o| *o == (item("stone_slab"), 2)).unwrap() as i32;
        assert_eq!(result(Station::Stonecutter, &[Stack::new(item("stone"), 5)], pick, None).0, Stack::new(item("stone_slab"), 2));
        assert!(result(Station::Stonecutter, &[Stack::new(item("stone"), 5)], -1, None).0.is_empty(), "nothing chosen yet");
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
        let (made, cost) = result(Station::Anvil, &[sword.clone(), book(sharp, 3)], 0, None);
        assert_eq!((enchant::level(&made, "sharpness"), cost > 0), (3, true));
        // Two books of the same level make the next level.
        let (both, _) = result(Station::Anvil, &[book(sharp, 3), book(sharp, 3)], 0, None);
        assert_eq!(enchant::level(&both, "sharpness"), 4);
        // Sharpness and smite do not go together.
        assert!(result(Station::Anvil, &[made.clone(), book(smite, 1)], 0, None).0.is_empty());
        // The grindstone takes it off again.
        let (plain, _) = result(Station::Grindstone, &[made, Stack::EMPTY], 0, None);
        assert!(enchant::of(&plain).is_empty() && plain.item == item("diamond_sword"));
    }

    #[test]
    fn a_smithing_table_trims_armour() {
        let inputs = [Stack::new(item("coast_armor_trim_smithing_template"), 1), Stack::new(item("iron_chestplate"), 1), Stack::new(item("gold_ingot"), 1)];
        let (made, _) = result(Station::Smithing, &inputs, 0, None);
        assert_eq!(made.item, item("iron_chestplate"));
        // One component added (the trim, 59), none taken away: gold (4th material, +1) and coast (2nd pattern, +1).
        let gold = crate::config_data::registry_entry_id("trim_material", "gold").unwrap() as u8;
        let coast = crate::config_data::registry_entry_id("trim_pattern", "coast").unwrap() as u8;
        assert_eq!(made.data, vec![1, 0, 59, gold + 1, coast + 1]);
        assert!(result(Station::Smithing, &[inputs[0].clone(), Stack::new(item("stone"), 1), inputs[2].clone()], 0, None).0.is_empty());
    }

    #[test]
    fn a_smithing_table_upgrades_diamond_to_netherite_and_keeps_the_wear() {
        let worn = build(item("diamond_sword"), 100, None);
        let inputs = [Stack::new(item("netherite_upgrade_smithing_template"), 1), worn.clone(), Stack::new(item("netherite_ingot"), 1)];
        let (made, _) = result(Station::Smithing, &inputs, 0, None);
        assert_eq!((made.item, made.data), (item("netherite_sword"), worn.data));
        let mut used = inputs.to_vec();
        take(Station::Smithing, &mut used);
        assert!(used.iter().all(Stack::is_empty));
        assert!(result(Station::Smithing, &[inputs[0].clone(), Stack::new(item("stone"), 1), inputs[2].clone()], 0, None).0.is_empty());
    }

    #[test]
    fn a_grindstone_and_an_anvil_join_two_worn_tools() {
        let pick = item("iron_pickaxe");
        let max = durability(pick).unwrap();
        let (a, b) = (build(pick, max - 50, None), build(pick, max - 30, None));
        let (ground, _) = result(Station::Grindstone, &[a.clone(), b.clone()], 0, None);
        assert_eq!(read(&ground), Some((max - (80 + max * 5 / 100), None)));
        let (mended, cost) = result(Station::Anvil, &[a.clone(), b], 0, None);
        assert_eq!((read(&mended), cost), (Some((max - 50 - (30 + max * 12 / 100), None)), 2));
        // A name alone costs one level, and comes back out of the stack.
        let (named, cost) = result(Station::Anvil, &[a.clone(), Stack::EMPTY], 0, Some("Digger"));
        assert_eq!((read(&named), cost), (Some((max - 50, Some("Digger".to_owned()))), 1));
        assert!(result(Station::Anvil, &[a, Stack::EMPTY], 0, None).0.is_empty(), "nothing to do");
    }

    #[test]
    fn an_anvil_mends_with_the_right_material_and_uses_only_what_it_needs() {
        let pick = item("iron_pickaxe");
        let max = durability(pick).unwrap();
        let worn = build(pick, max / 2, None);
        let (mended, cost) = result(Station::Anvil, &[worn.clone(), Stack::new(item("iron_ingot"), 10)], 0, None);
        assert_eq!((read(&mended), cost), (Some((0, None)), 3), "each ingot gives a quarter back, rounded down, so half takes three");
        let mut inputs = vec![worn.clone(), Stack::new(item("iron_ingot"), 10)];
        take(Station::Anvil, &mut inputs);
        assert!(inputs[0].is_empty());
        assert_eq!(inputs[1].count, 7);
        assert!(result(Station::Anvil, &[worn, Stack::new(item("diamond"), 3)], 0, None).0.is_empty(), "diamonds do not mend iron");
    }

    #[test]
    fn the_recipes_packet_lists_every_cut() {
        let body = recipes_packet();
        assert_eq!(body[0], 6, "six item sets");
        assert!(body.len() > 2000);
    }
}

/// The `minecraft:container` data component: what a shulker box item holds.
const CONTAINER: u32 = 78;

/// How many bytes the extra data at the start of `bytes` takes, if it is
/// only what the server understands (nothing, wear, a name).
fn patch_len(bytes: &[u8]) -> Option<usize> {
    let (added, mut at) = read_varint(bytes)?;
    let (removed, used) = read_varint(&bytes[at..])?;
    at += used;
    if removed != 0 {
        return None;
    }
    for _ in 0..added {
        let (kind, used) = read_varint(&bytes[at..])?;
        at += used;
        match u8::try_from(kind).ok()? {
            DAMAGE => at += read_varint(&bytes[at..])?.1,
            CUSTOM_NAME => {
                if *bytes.get(at)? != 8 {
                    return None;
                }
                at += 3 + usize::from(u16::from_be_bytes([*bytes.get(at + 1)?, *bytes.get(at + 2)?]));
            }
            _ => return None,
        }
    }
    (at <= bytes.len()).then_some(at)
}

/// A shulker box item holding `contents`: one plain item if it is empty.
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

/// What a shulker box item holds: `slots` stacks. `None` if the item carries
/// something the server cannot read (it is then left alone, not emptied).
pub fn unpack_box(stack: &[u8], slots: usize) -> Option<Vec<Vec<u8>>> {
    let empty = || vec![vec![0u8]; slots];
    let (count, mut at) = read_varint(stack)?;
    if count == 0 {
        return Some(empty());
    }
    at += read_varint(&stack[at..])?.1;
    let (added, used) = read_varint(&stack[at..])?;
    at += used;
    let (removed, used) = read_varint(&stack[at..])?;
    at += used;
    if removed != 0 || added > 1 {
        return None;
    }
    if added == 0 {
        return Some(empty());
    }
    let (kind, used) = read_varint(&stack[at..])?;
    at += used;
    if kind != CONTAINER {
        return None;
    }
    let (n, used) = read_varint(&stack[at..])?;
    at += used;
    let mut out = empty();
    for slot in 0..n as usize {
        let present = *stack.get(at)?;
        at += 1;
        if present == 0 {
            continue;
        }
        let (item, used) = read_varint(&stack[at..])?;
        at += used;
        let (count, used) = read_varint(&stack[at..])?;
        at += used;
        let len = patch_len(&stack[at..])?;
        if let Some(place) = out.get_mut(slot) {
            *place = Stack { item: item as i32, count: count as i32, data: stack[at..at + len].to_vec() }.to_raw();
        }
        at += len;
    }
    (at == stack.len()).then_some(out)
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
}
