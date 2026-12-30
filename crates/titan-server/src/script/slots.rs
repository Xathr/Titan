//! Slots as commands name them (the game's `SlotRanges`), and slot sources (`SlotSources`):
//! slots written out, or named by a data pack, that take in several ranges, only the slots
//! whose items pass a test, only so many, or what is in the items there.

use super::deeds::{block_stacks, put_block_stack, put_stack, stacks_of};
use super::snbt::Reader;
use super::{Being, Cell, Res, Source, Who, bare, full, word};
use crate::nbt::Tag;
use serde_json::Value;

/// How deep one source may lie within another.
const DEEPEST: u8 = 32;

/// The slots of a name, by the game's numbers for them.
pub fn named(name: &str) -> Res<Vec<usize>> {
    let bad = || format!("! There is no slot {name}");
    for (group, first, count) in [("container.", 0, 54), ("hotbar.", 0, 9), ("inventory.", 9, 27), ("enderchest.", 200, 27), ("mob.inventory.", 300, 8), ("horse.", 500, 15), ("player.crafting.", 500, 4)] {
        match name.strip_prefix(group) {
            Some("*") => return Ok((first..first + count).collect()),
            Some("chest") if group == "horse." => return Ok(vec![499]),
            Some(which) => return which.parse::<usize>().ok().filter(|i| *i < count).map(|i| vec![first + i]).ok_or_else(bad),
            None => {}
        }
    }
    Ok(match name {
        "contents" => vec![0],
        "weapon" | "weapon.mainhand" => vec![98],
        "weapon.offhand" => vec![99],
        "weapon.*" => vec![98, 99],
        "armor.feet" => vec![100],
        "armor.legs" => vec![101],
        "armor.chest" => vec![102],
        "armor.head" => vec![103],
        "armor.body" => vec![105],
        "armor.*" => vec![103, 102, 101, 100, 105],
        "saddle" => vec![106],
        "player.cursor" => vec![499],
        _ => return Err(bad()),
    })
}

/// The slots a command is about.
pub enum Slots {
    Named(Vec<usize>),
    Written(Value),
}

/// Slots named or written out, and how they were.
pub fn read(src: &Source, r: &mut Reader<'_>) -> Res<(Slots, String)> {
    r.space();
    let from = r.at;
    if matches!(r.peek(), Some('{' | '[')) {
        let written = super::packs::to_json(&r.tag()?);
        check(src, &written, 0)?;
        return Ok((Slots::Written(written), r.text[from..r.at].to_owned()));
    }
    let name = word(r, "The slot")?;
    let slots = match named(name) {
        Ok(slots) => Slots::Named(slots),
        Err(e) => Slots::Written(src.shared.script.packs().slots(name).map(|_| Value::String(name.to_owned())).ok_or(e)?),
    };
    Ok((slots, name.to_owned()))
}

/// Whether a source is one that can be read.
fn check(src: &Source, v: &Value, deep: u8) -> Res<()> {
    let bad = |what: &str| Err(format!("! Those slots could not be read: {what}"));
    if deep > DEEPEST {
        return bad("they lie too deep within each other");
    }
    let within = || check(src, &v["slot_source"], deep + 1);
    match v {
        Value::String(name) => src.shared.script.packs().slots(name).map(|_| ()).ok_or_else(|| format!("! There is no slot source {name}")),
        Value::Array(terms) => terms.iter().try_for_each(|t| check(src, t, deep + 1)),
        Value::Object(_) => match v["type"].as_str().map(bare) {
            Some("empty") => Ok(()),
            Some("group") if !v["terms"].is_null() => check(src, &v["terms"], deep + 1),
            Some("slot_range") => named(v["slots"].as_str().unwrap_or("")).map(|_| ()),
            Some("limit_slots") if v["limit"].as_i64().is_some_and(|n| n > 0) => within(),
            Some("filtered") if v["item_filter"].is_object() => within(),
            Some("contents") if v["component"].as_str().is_some_and(|c| matches!(bare(c), "container" | "bundle_contents" | "charged_projectiles")) => within(),
            Some(other) => bad(other),
            None => bad("the type is missing"),
        },
        _ => bad("a source is an object, a list or a name"),
    }
}

/// One slot: whose it is, its number, and where in the item there (a component that holds items,
/// and which of them), however many items deep.
#[derive(Clone, Debug, PartialEq)]
pub struct Spot {
    own: bool,
    slot: usize,
    within: Vec<(String, usize)>,
}

/// Something with slots, by the game's numbers.
pub enum Shelf<'a> {
    Block(Cell),
    Being(&'a Being),
}

impl Shelf<'_> {
    /// Where [`stacks_of`] has one of an entity's slots.
    fn place(b: &Being, slot: usize) -> Option<usize> {
        let worn = match slot {
            98..=103 => Some(slot + 202),
            105 | 106 => Some(slot + 201),
            _ => None,
        };
        match b.who {
            Who::Player => match slot {
                0..=35 => Some(slot + 100),
                200..=226 => Some(slot),
                _ => worn.filter(|s| *s <= 305),
            },
            Who::Creature => worn,
            Who::Prop if b.kind == "armor_stand" => worn.filter(|s| *s <= 305),
            Who::Prop if slot == 0 && (b.kind.ends_with("item_frame") || b.kind == "item_display") => Some(0),
            Who::Thing if b.kind == "item" => (slot == 0).then_some(300),
            Who::Thing => Some(slot),
            _ => None,
        }
    }

    /// All its slots that `wanted` has, with what is in them (`[0]` for nothing).
    pub fn look(&self, src: &Source, wanted: &[usize]) -> Vec<(usize, Vec<u8>)> {
        let empty = || vec![0u8];
        match self {
            Shelf::Block(at) => {
                let all = block_stacks(src, *at).unwrap_or_default();
                wanted.iter().filter_map(|s| Some((*s, all.get(*s)?.clone()))).collect()
            }
            Shelf::Being(b) => {
                let home = b.home(src);
                let (have, pack) = (stacks_of(src, b), if b.who == Who::Creature { home.mobs.pack(b.id) } else { None });
                let store = if b.who == Who::Thing { home.vehicles.storage(b.id).and_then(|s| home.world.entities().chest(s.0)).map_or(0, |all| all.len()) } else { 0 };
                wanted.iter().filter_map(|s| {
                    if b.who == Who::Player && (500..=503).contains(s) {
                        return Some((*s, home.players.slot_of(b.uuid, (s - 499) as u8).unwrap_or_else(empty)));
                    }
                    if let (Some((first, chest, pack)), 300..) = (&pack, *s) {
                        if *s == 499 {
                            return chest.clone().map(|c| (499, c));
                        }
                        return Some((*s, pack.get(s.checked_sub(*first)?)?.clone()));
                    }
                    let at = Self::place(b, *s)?;
                    (b.who != Who::Thing || b.kind == "item" || at < store).then(|| (*s, have.get(&at).cloned().unwrap_or_else(empty)))
                }).collect()
            }
        }
    }

    pub fn put(&self, src: &Source, slot: usize, stack: &[u8]) -> bool {
        match self {
            Shelf::Block(at) => put_block_stack(src, *at, slot, stack),
            Shelf::Being(b) => {
                let home = b.home(src);
                match (b.who, slot) {
                    (Who::Player, 500..=503) => {
                        home.players.set_slot(b.uuid, (slot - 499) as u8, stack.to_vec());
                        true
                    }
                    (Who::Creature, 300..) => home.mobs.put_in_pack(&home, b.id, slot, stack),
                    _ => Self::place(b, slot).is_some_and(|at| put_stack(src, b, at, stack)),
                }
            }
        }
    }

    /// The slots meant, with what is in each.
    pub fn find(&self, src: &Source, slots: &Slots) -> Vec<(Spot, Vec<u8>)> {
        match slots {
            Slots::Named(which) => self.look(src, which).into_iter().map(|(slot, stack)| (Spot { own: false, slot, within: Vec::new() }, stack)).collect(),
            Slots::Written(v) => self.pick(src, v, 0),
        }
    }

    fn pick(&self, src: &Source, v: &Value, deep: u8) -> Vec<(Spot, Vec<u8>)> {
        if deep > DEEPEST {
            return Vec::new();
        }
        let packs = src.shared.script.packs();
        let from = || self.pick(src, &v["slot_source"], deep + 1);
        match v {
            Value::String(name) => packs.slots(name).map(|v| self.pick(src, &v, deep + 1)).unwrap_or_default(),
            Value::Array(terms) => terms.iter().flat_map(|t| self.pick(src, t, deep + 1)).collect(),
            _ => match v["type"].as_str().map_or("", bare) {
                "group" => self.pick(src, &v["terms"], deep + 1),
                "slot_range" => {
                    let which = named(v["slots"].as_str().unwrap_or("")).unwrap_or_default();
                    // (`this` is whoever gives the command.)
                    let own = v["source"].as_str() == Some("this");
                    let found = match (&src.being, v["source"].as_str()) {
                        (Some(me), Some("this")) => Shelf::Being(me).look(src, &which),
                        (_, None | Some("container")) => self.look(src, &which),
                        _ => Vec::new(),
                    };
                    found.into_iter().map(|(slot, stack)| (Spot { own, slot, within: Vec::new() }, stack)).collect()
                }
                "filtered" => {
                    let mut found = from();
                    found.retain(|(_, stack)| super::loot::item(&v["item_filter"], stack, &packs));
                    found
                }
                "limit_slots" => {
                    let mut found = from();
                    found.truncate(v["limit"].as_u64().map_or(0, |n| n as usize));
                    found
                }
                "contents" => {
                    let name = full(v["component"].as_str().unwrap_or(""));
                    from().into_iter().flat_map(|(spot, stack)| {
                        let inside = contents(&stack, &name);
                        inside.into_iter().enumerate().map(|(i, stack)| {
                            let mut spot = spot.clone();
                            spot.within.push((name.clone(), i));
                            (spot, stack)
                        }).collect::<Vec<_>>()
                    }).collect()
                }
                _ => Vec::new(),
            },
        }
    }

    /// Puts a stack in a slot found.
    pub fn fill(&self, src: &Source, spot: &Spot, stack: &[u8]) -> bool {
        let shelf = match &src.being {
            Some(me) if spot.own => &Shelf::Being(me),
            _ => self,
        };
        if spot.within.is_empty() {
            return shelf.put(src, spot.slot, stack);
        }
        let Some((_, outer)) = shelf.look(src, &[spot.slot]).pop() else { return false };
        repacked(&outer, &spot.within, stack).is_some_and(|outer| shelf.put(src, spot.slot, &outer))
    }
}

/// The items a component of an item holds, each in its place.
fn contents(stack: &[u8], name: &str) -> Vec<Vec<u8>> {
    let Some(tag) = crate::playerdata::item_tag(0, stack) else { return Vec::new() };
    let Some(held) = tag.get("components").and_then(|c| c.get(name)).and_then(Tag::as_list) else { return Vec::new() };
    let mut out = Vec::new();
    for (i, one) in held.iter().enumerate() {
        // (A container says which slot each is in.)
        let (at, item) = match one.get("item") {
            Some(item) if name == "minecraft:container" => (one.get("slot").and_then(Tag::as_int).map_or(i, |s| s.clamp(0, 255) as usize), item),
            _ => (i, one),
        };
        if out.len() <= at {
            out.resize(at + 1, vec![0]);
        }
        out[at] = crate::playerdata::item_from_tag(item).unwrap_or_else(|| vec![0]);
    }
    out
}

/// An item with another in one of the places within it.
fn repacked(outer: &[u8], within: &[(String, usize)], stack: &[u8]) -> Option<Vec<u8>> {
    let ((name, at), deeper) = within.split_first()?;
    let mut held = contents(outer, name);
    let there = held.get_mut(*at)?;
    *there = if deeper.is_empty() { stack.to_vec() } else { repacked(there, deeper, stack)? };
    let item = |s: &Vec<u8>| -> Option<Tag> {
        let Tag::Compound(mut f) = crate::playerdata::item_tag(0, s).filter(|_| crate::drops::count_of(s) > 0)? else { return None };
        f.retain(|(k, _)| k != "Slot");
        Some(Tag::Compound(f))
    };
    let list = held.iter().enumerate().filter_map(|(i, s)| {
        let item = item(s)?;
        Some(if name == "minecraft:container" { crate::nbt::compound([("slot", Tag::Int(i as i32)), ("item", item)]) } else { item })
    }).collect();
    let mut tag = crate::playerdata::item_tag(0, outer)?;
    super::snbt::merge(&mut tag, &crate::nbt::compound([("components", Tag::Compound(vec![(name.clone(), Tag::List(list))]))]));
    crate::playerdata::item_from_tag(&tag)
}
