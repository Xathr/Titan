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
}

impl Station {
    pub fn of(block: &str) -> Self {
        match block {
            "anvil" | "chipped_anvil" | "damaged_anvil" => Self::Anvil,
            "grindstone" => Self::Grindstone,
            "stonecutter" => Self::Stonecutter,
            "smithing_table" => Self::Smithing,
            _ => Self::Plain,
        }
    }

    pub fn makes_something(self) -> bool {
        self != Self::Plain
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

/// The damage and name of a stack, if those are all the extra data it has.
fn read(stack: &Stack) -> Option<(u32, Option<String>)> {
    let data = &stack.data;
    let (added, a) = read_varint(data)?;
    let (removed, b) = read_varint(&data[a..])?;
    if removed != 0 {
        return None;
    }
    let mut at = a + b;
    let (mut damage, mut name) = (0, None);
    for _ in 0..added {
        let (kind, used) = read_varint(&data[at..])?;
        at += used;
        match u8::try_from(kind).ok()? {
            DAMAGE => {
                let (value, used) = read_varint(&data[at..])?;
                damage = value;
                at += used;
            }
            CUSTOM_NAME => {
                // A plain text name: a string tag.
                if *data.get(at)? != 8 {
                    return None;
                }
                let len = usize::from(u16::from_be_bytes([*data.get(at + 1)?, *data.get(at + 2)?]));
                name = Some(String::from_utf8(data.get(at + 3..at + 3 + len)?.to_vec()).ok()?);
                at += 3 + len;
            }
            _ => return None,
        }
    }
    (at == data.len()).then_some((damage, name))
}

/// One of `item` with this much damage and this name.
fn build(item: i32, damage: u32, name: Option<&str>) -> Stack {
    let mut data = Vec::new();
    write_varint(&mut data, u32::from(damage > 0) + u32::from(name.is_some()));
    data.push(0);
    if let Some(name) = name {
        data.push(CUSTOM_NAME);
        data.push(8);
        data.extend_from_slice(&(name.len() as u16).to_be_bytes());
        data.extend_from_slice(name.as_bytes());
    }
    if damage > 0 {
        data.push(DAMAGE);
        write_varint(&mut data, damage);
    }
    Stack { item, count: 1, data }
}

/// What the inputs make, and what it costs in levels (anvil only).
/// `pick` is the stonecutter's chosen option; `rename` the anvil's text box.
pub fn result(station: Station, inputs: &[Stack], pick: i32, rename: Option<&str>) -> (Stack, i32) {
    let none = (Stack::EMPTY, 0);
    let slot = |i: usize| inputs.get(i).cloned().unwrap_or(Stack::EMPTY);
    match station {
        // A villager's window works out its result from the villager's offers.
        Station::Plain | Station::Merchant => none,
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
                None => none,
            }
        }
        Station::Grindstone => {
            let (a, b) = (slot(0), slot(1));
            let (Some(max), true) = (durability(a.item), !a.is_empty() && a.item == b.item) else { return none };
            let (Some((da, name)), Some((db, _))) = (read(&a), read(&b)) else { return none };
            // Two worn tools make one with their uses added, and 5% on top.
            let left = (max - da.min(max)) + (max - db.min(max)) + max * 5 / 100;
            (build(a.item, max.saturating_sub(left), name.as_deref()), 0)
        }
        Station::Anvil => {
            let (a, b) = (slot(0), slot(1));
            if a.is_empty() {
                return none;
            }
            let Some((da, old_name)) = read(&a) else { return none };
            let wanted = rename.map(str::trim).filter(|n| !n.is_empty() && n.len() <= 50);
            let renamed = wanted.is_some() && wanted != old_name.as_deref();
            let name = if renamed { wanted } else { old_name.as_deref() };
            if b.is_empty() {
                return if renamed { (Stack { count: a.count, ..build(a.item, da, name) }, 1) } else { none };
            }
            let Some(max) = durability(a.item) else { return none };
            if crate::iteminfo::mends(a.item, b.item) {
                // Each piece of the material gives a quarter of the tool's life back.
                let units = material_units(max, da, b.count);
                if units == 0 {
                    return none;
                }
                let repaired = da.saturating_sub(units as u32 * (max / 4).max(1));
                return (build(a.item, repaired, name), units + i32::from(renamed));
            }
            if a.item != b.item {
                return none;
            }
            let Some((db, _)) = read(&b) else { return none };
            if da == 0 && !renamed {
                return none;
            }
            // The second tool's uses go into the first, and 12% on top.
            let repaired = da.saturating_sub((max - db.min(max)) + max * 12 / 100);
            (build(a.item, repaired, name), 2 + i32::from(renamed))
        }
    }
}

/// How many pieces of material mending takes: enough to finish the job, or all there are.
fn material_units(max: u32, damage: u32, have: i32) -> i32 {
    let each = (max / 4).max(1);
    (damage.div_ceil(each) as i32).min(have).max(0)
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
        Station::Plain | Station::Merchant => {}
        Station::Stonecutter => inputs.iter_mut().take(1).for_each(one_less),
        Station::Smithing => inputs.iter_mut().for_each(one_less),
        Station::Anvil if inputs.len() >= 2 && crate::iteminfo::mends(inputs[0].item, inputs[1].item) => {
            // Only as much material as the mending took.
            let used = match (durability(inputs[0].item), read(&inputs[0])) {
                (Some(max), Some((damage, _))) => material_units(max, damage, inputs[1].count),
                _ => inputs[1].count,
            };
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
        contents[5] = build(crate::drops::item_named("iron_pickaxe").unwrap(), 17, Some("Digger")).to_raw();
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
