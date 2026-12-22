//! Bundles: what is put in one and taken out (after the game's `BundleItem` and
//! `BundleContents`).

use crate::menu::Stack;
use crate::nbt::Tag;

/// A share of a bundle: so many parts of so many.
type Share = (u128, u128);

fn plus(a: Share, b: Share) -> Share {
    let (top, bottom) = (a.0 * b.1 + b.0 * a.1, a.1 * b.1);
    let (mut x, mut y) = (top, bottom);
    while y != 0 {
        (x, y) = (y, x % y);
    }
    (top / x.max(1), bottom / x.max(1))
}

pub fn is(stack: &Stack) -> bool {
    !stack.is_empty() && crate::drops::item_name(stack.item).is_some_and(|n| n == "bundle" || n.ends_with("_bundle"))
}

/// What is in a bundle, the last put in first.
pub fn contents(bundle: &Stack) -> Vec<Stack> {
    let parts = crate::components::to_nbt(&bundle.data);
    let list = parts.iter().find(|(k, _)| k.trim_start_matches("minecraft:") == "bundle_contents").map(|(_, t)| crate::script::snbt::entries(t)).unwrap_or_default();
    list.iter().filter_map(crate::playerdata::item_from_tag).map(|raw| Stack::from_raw(&raw)).filter(|s| !s.is_empty()).collect()
}

fn fill(bundle: &mut Stack, items: &[Stack]) {
    let mut parts = crate::components::to_nbt(&bundle.data);
    parts.retain(|(k, _)| k.trim_start_matches("minecraft:") != "bundle_contents");
    if !items.is_empty() {
        let list = items.iter().filter_map(|s| crate::playerdata::item_tag(0, &s.to_raw())).map(|t| match t {
            Tag::Compound(fields) => Tag::Compound(fields.into_iter().filter(|(k, _)| k != "Slot").collect()),
            other => other,
        });
        parts.push(("minecraft:bundle_contents".to_owned(), Tag::List(list.collect())));
    }
    bundle.data = crate::components::from_nbt(Some(&Tag::Compound(parts)));
}

/// How much of a bundle one of these takes up.
fn weight(item: &Stack, deep: u8) -> Share {
    if is(item) {
        return if deep > 8 { (1, 1) } else { plus((1, 16), full(&contents(item), deep + 1)) };
    }
    let bees = item.data.len() > 2 && crate::components::to_nbt(&item.data).iter().any(|(k, v)| k.trim_start_matches("minecraft:") == "bees" && !crate::script::snbt::entries(v).is_empty());
    if bees { (1, 1) } else { (1, item.max().max(1) as u128) }
}

fn full(items: &[Stack], deep: u8) -> Share {
    items.iter().fold((0, 1), |sum, item| {
        let one = weight(item, deep);
        plus(sum, (one.0 * item.count.max(0) as u128, one.1))
    })
}

/// How many more of a thing go into a bundle holding `items`.
fn room(items: &[Stack], item: &Stack) -> i32 {
    if item.is_empty() || crate::drops::item_name(item.item).is_some_and(|n| n.ends_with("shulker_box")) {
        return 0;
    }
    let (now, one) = (full(items, 0), weight(item, 0));
    let left = now.1.saturating_sub(now.0);
    i32::try_from(left * one.1 / (now.1 * one.0).max(1)).unwrap_or(0)
}

/// How many of a stack a bundle would take.
pub fn takes(bundle: &Stack, item: &Stack) -> i32 {
    room(&contents(bundle), item).min(item.count)
}

/// Puts what fits of `item` into a bundle. Returns how many went in.
pub fn put(bundle: &mut Stack, item: &mut Stack) -> i32 {
    let mut items = contents(bundle);
    let count = room(&items, item).min(item.count);
    if count <= 0 {
        return 0;
    }
    let mut moved = item.split(count);
    if let Some(i) = items.iter().position(|s| moved.max() > 1 && s.same(&moved)) {
        moved.count += items.remove(i).count;
    }
    items.insert(0, moved);
    fill(bundle, &items);
    count
}

/// Takes a stack out of a bundle: the chosen one, or the last put in.
pub fn take(bundle: &mut Stack, chosen: i32) -> Option<Stack> {
    let mut items = contents(bundle);
    if items.is_empty() {
        return None;
    }
    let out = items.remove(usize::try_from(chosen).ok().filter(|i| *i < items.len()).unwrap_or(0));
    fill(bundle, &items);
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn some(name: &str, count: i32) -> Stack {
        Stack::new(crate::drops::item_named(name).unwrap(), count)
    }

    #[test]
    fn a_bundle_holds_a_stack_in_all() {
        let mut bundle = some("bundle", 1);
        let mut stone = some("stone", 40);
        assert_eq!(put(&mut bundle, &mut stone), 40);
        let mut pearls = some("ender_pearl", 16);
        assert_eq!(put(&mut bundle, &mut pearls), 6, "a pearl takes four places");
        assert_eq!(pearls.count, 10);
        let mut more = some("stone", 5);
        assert_eq!(put(&mut bundle, &mut more), 0);
        assert_eq!(contents(&bundle), vec![some("ender_pearl", 6), some("stone", 40)]);
        assert_eq!(take(&mut bundle, 1), Some(some("stone", 40)));
        assert_eq!(put(&mut bundle, &mut some("shulker_box", 1)), 0);
        // One bundle in another takes a sixteenth and what is in it.
        let mut outer = some("red_bundle", 1);
        assert_eq!(put(&mut outer, &mut bundle), 1);
        assert_eq!(put(&mut outer, &mut some("stone", 64)), 36);
        assert_eq!(take(&mut outer, -1), Some(some("stone", 36)));
        let mut inner = take(&mut outer, -1).unwrap();
        assert_eq!(take(&mut inner, -1), Some(some("ender_pearl", 6)));
        assert_eq!(inner, some("bundle", 1));
        assert!(take(&mut inner, -1).is_none());
    }
}
