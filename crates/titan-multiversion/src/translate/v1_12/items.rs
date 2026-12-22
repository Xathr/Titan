//! Items and text between 1.13 and 1.12.2.
//!
//! 1.13 numbers every kind of item on its own (a white and a red wool are two items) and keeps a
//! tool's wear in its data as "Damage"; 1.12.2 numbers an item and gives it a second number, its
//! "damage", which is either its wear or which kind it is (a wool's colour). Some data moved
//! too: enchantments are named in 1.13 and numbered in 1.12.2 (and listed as "ench"), an item's
//! name is a text component in 1.13 and plain text with colour codes in 1.12.2, a map's number
//! is its damage in 1.12.2, a spawn egg is one item holding the creature's name, and the colours
//! of a banner's patterns are counted the other way round.
//!
//! Items 1.12.2 does not have are shown as the nearest it does; they keep a note of what they
//! were, so one a player moves about in creative mode comes back as it was.

use super::super::data_1_12 as d;
use super::super::v1_16_4::lookup;
use crate::proto::buf::{Reader, Result, Writer};
use crate::proto::nbt::{self, Tag};

/// The note an item 1.12.2 lacks carries: the 1.13 item it was.
const ORIGINAL: &str = "Titan|Item";
const SPAWN_EGG: i32 = 383;
const FILLED_MAP: &str = "filled_map";
const SHIELD: i32 = 442;
const BANNER: i32 = 425;

/// 1.13 item → 1.12.2's number and damage.
pub fn item_id(id: i32) -> (i32, i32) {
    let v = lookup(&d::ITEMS, id, 1 << 4);
    (v >> 4, v & 15)
}

/// 1.12.2's number and damage → the 1.13 item, if 1.12.2 has one by those numbers.
fn item_from(id: i32, damage: i32) -> Option<i32> {
    if !(0..16).contains(&damage) {
        return None;
    }
    let key = u16::try_from(id << 4 | damage).ok()?;
    d::ITEMS_REVERSE.binary_search_by_key(&key, |e| e.0).ok().map(|i| i32::from(d::ITEMS_REVERSE[i].1))
}

fn is_filled_map(id: i32) -> bool {
    super::super::data_1_13::OLD_ITEM_NAMES.get(id as usize).is_some_and(|n| *n == FILLED_MAP)
}

/// A text component as 1.12.2 plain text with colour codes.
pub fn legacy_text(json: &str) -> String {
    match serde_json::from_str::<serde_json::Value>(json) {
        Ok(v) => {
            let mut out = String::new();
            legacy_part(&v, &mut out, &Style::default());
            out
        }
        Err(_) => json.to_string(),
    }
}

#[derive(Clone, Default)]
struct Style {
    colour: Option<char>,
    bold: bool,
    italic: bool,
    underlined: bool,
    strikethrough: bool,
    obfuscated: bool,
}

const COLOURS: [&str; 16] = ["black", "dark_blue", "dark_green", "dark_aqua", "dark_red", "dark_purple", "gold", "gray", "dark_gray", "blue", "green", "aqua", "red", "light_purple", "yellow", "white"];

fn legacy_part(v: &serde_json::Value, out: &mut String, parent: &Style) {
    match v {
        serde_json::Value::String(s) => {
            write_styled(s, parent, out);
        }
        serde_json::Value::Array(parts) => {
            for p in parts {
                legacy_part(p, out, parent);
            }
        }
        serde_json::Value::Object(o) => {
            let mut style = parent.clone();
            if let Some(c) = o.get("color").and_then(|c| c.as_str()) {
                style.colour = COLOURS.iter().position(|n| *n == c).and_then(|i| char::from_digit(i as u32, 16)).or(style.colour);
            }
            for (key, flag) in [("bold", &mut style.bold), ("italic", &mut style.italic), ("underlined", &mut style.underlined), ("strikethrough", &mut style.strikethrough), ("obfuscated", &mut style.obfuscated)] {
                if let Some(b) = o.get(key).and_then(|b| b.as_bool()) {
                    *flag = b;
                }
            }
            let text = o.get("text").or_else(|| o.get("fallback").filter(|_| !o.contains_key("with"))).and_then(|t| t.as_str()).map(str::to_string).or_else(|| {
                let key = o.get("translate")?.as_str()?;
                let with: Vec<String> = o.get("with").and_then(|w| w.as_array()).map(|w| {
                    w.iter()
                        .map(|a| {
                            let mut s = String::new();
                            legacy_part(a, &mut s, &Style::default());
                            s
                        })
                        .collect()
                }).unwrap_or_default();
                Some(if with.is_empty() { key.to_string() } else { format!("{key} {}", with.join(" ")) })
            });
            if let Some(text) = text {
                write_styled(&text, &style, out);
            }
            if let Some(extra) = o.get("extra") {
                legacy_part(extra, out, &style);
            }
        }
        other => write_styled(&other.to_string(), parent, out),
    }
}

fn write_styled(text: &str, style: &Style, out: &mut String) {
    if text.is_empty() {
        return;
    }
    let plain = style.colour.is_none() && !style.bold && !style.italic && !style.underlined && !style.strikethrough && !style.obfuscated;
    if !plain || !out.is_empty() {
        out.push('§');
        out.push(style.colour.unwrap_or('r'));
        for (on, code) in [(style.obfuscated, 'k'), (style.bold, 'l'), (style.strikethrough, 'm'), (style.underlined, 'n'), (style.italic, 'o')] {
            if on {
                out.push('§');
                out.push(code);
            }
        }
    }
    out.push_str(text);
}

/// 1.12.2 text with colour codes as a text component for 1.13.
pub fn text_from_legacy(text: &str) -> String {
    serde_json::json!({ "text": text }).to_string()
}

fn enchantments_down(list: &Tag) -> Tag {
    let mut out = Vec::new();
    for e in list.as_list().into_iter().flatten() {
        let name = e.get("id").and_then(Tag::as_str).unwrap_or("");
        let name = name.strip_prefix("minecraft:").unwrap_or(name);
        let Some(i) = d::ENCHANTMENT_NAMES.iter().position(|n| *n == name) else { continue };
        let id = d::ENCHANTMENTS.get(i).copied().unwrap_or(-1);
        if id < 0 {
            continue;
        }
        let level = e.get("lvl").and_then(Tag::as_i32).unwrap_or(1);
        out.push(Tag::Compound(vec![("id".into(), Tag::Short(id)), ("lvl".into(), Tag::Short(level as i16))]));
    }
    Tag::List(out)
}

fn enchantments_up(list: &Tag) -> Tag {
    let mut out = Vec::new();
    for e in list.as_list().into_iter().flatten() {
        let Some(id) = e.get("id").and_then(Tag::as_i32) else { continue };
        let Some(i) = d::ENCHANTMENTS.iter().position(|v| i32::from(*v) == id) else { continue };
        let Some(name) = d::ENCHANTMENT_NAMES.get(i) else { continue };
        let level = e.get("lvl").and_then(Tag::as_i32).unwrap_or(1);
        out.push(Tag::Compound(vec![("id".into(), Tag::String(format!("minecraft:{name}"))), ("lvl".into(), Tag::Short(level as i16))]));
    }
    Tag::List(out)
}

/// A banner's (or shield's) pattern colours, counted the other way round.
fn flip_patterns(tag: &mut Tag) {
    let Some(entity) = tag.get_mut("BlockEntityTag") else { return };
    if let Some(Tag::Int(base)) = entity.get_mut("Base") {
        *base = 15 - *base;
    }
    for p in entity.get_mut("Patterns").and_then(Tag::as_list_mut).into_iter().flatten() {
        if let Some(Tag::Int(c)) = p.get_mut("Color") {
            *c = 15 - *c;
        }
    }
}

fn is_empty(tag: &Tag) -> bool {
    matches!(tag, Tag::Compound(e) if e.is_empty())
}

/// An item's number, damage and data for 1.12.2.
pub fn down(id: i32, mut tag: Option<Tag>) -> (i32, i32, Option<Tag>) {
    let (old, mut damage) = item_id(id);
    if let Some(t) = tag.as_mut() {
        if let Some(w) = t.remove("Damage").and_then(|v| v.as_i32()) {
            damage = w;
        }
        if let Some(e) = t.remove("Enchantments") {
            t.insert("ench", enchantments_down(&e));
        }
        if let Some(e) = t.remove("StoredEnchantments") {
            t.insert("StoredEnchantments", enchantments_down(&e));
        }
        if let Some(name) = t.get_mut("display").and_then(|d| d.get_mut("Name")) {
            if let Tag::String(s) = name {
                *s = legacy_text(s);
            }
        }
        if old == BANNER || old == SHIELD {
            flip_patterns(t);
        }
        if is_filled_map(id) {
            if let Some(map) = t.remove("map").and_then(|v| v.as_i32()) {
                damage = map;
            }
        }
    }
    if old == SPAWN_EGG {
        if let Ok(i) = d::SPAWN_EGGS.binary_search_by_key(&(id as u16), |e| e.0) {
            let t = tag.get_or_insert_with(Tag::compound);
            if t.get("EntityTag").is_none() {
                t.insert("EntityTag", Tag::compound());
            }
            if let Some(e) = t.get_mut("EntityTag") {
                e.insert("id", Tag::String(d::SPAWN_EGGS[i].1.to_string()));
            }
        }
    }
    if d::ITEMS_STAND_IN.binary_search(&(id as u16)).is_ok() {
        tag.get_or_insert_with(Tag::compound).insert(ORIGINAL, Tag::Int(id));
    }
    if tag.as_ref().is_some_and(is_empty) {
        tag = None;
    }
    (old, damage, tag)
}

/// A 1.12.2 item's number, damage and data → 1.13's number and data.
pub fn up(id: i32, damage: i32, mut tag: Option<Tag>) -> (i32, Option<Tag>) {
    let mut new = None;
    if let Some(t) = tag.as_mut() {
        if let Some(original) = t.remove(ORIGINAL).and_then(|v| v.as_i32()) {
            new = Some(original);
        }
        if let Some(e) = t.remove("ench") {
            t.insert("Enchantments", enchantments_up(&e));
        }
        if let Some(e) = t.remove("StoredEnchantments") {
            t.insert("StoredEnchantments", enchantments_up(&e));
        }
        if let Some(Tag::String(s)) = t.get_mut("display").and_then(|d| d.get_mut("Name")) {
            *s = text_from_legacy(s);
        }
        if id == BANNER || id == SHIELD {
            flip_patterns(t);
        }
    }
    if id == SPAWN_EGG && new.is_none() {
        let creature = tag.as_ref().and_then(|t| t.get("EntityTag")).and_then(|e| e.get("id")).and_then(Tag::as_str).map(str::to_string);
        if let Some(creature) = creature {
            new = d::SPAWN_EGGS.iter().find(|e| e.1 == creature && d::ITEMS_STAND_IN.binary_search(&e.0).is_err()).map(|e| i32::from(e.0));
        }
    }
    let new = match new {
        Some(n) => n,
        None => match item_from(id, damage) {
            Some(n) => n,
            None => {
                // a tool's wear (or a map's number): the plain item, with the number in its data
                let n = item_from(id, 0).unwrap_or(1);
                if damage != 0 {
                    let key = if is_filled_map(n) { "map" } else { "Damage" };
                    tag.get_or_insert_with(Tag::compound).insert(key, Tag::Int(damage));
                }
                n
            }
        },
    };
    if tag.as_ref().is_some_and(is_empty) {
        tag = None;
    }
    (new, tag)
}

/// Copies a 1.13 item (number, count, data) as a 1.12.2 one (number, count, damage, data).
pub fn item_down(r: &mut Reader, w: &mut Writer) -> Result<()> {
    let id = r.i16()?;
    if id < 0 {
        w.i16(-1);
        return Ok(());
    }
    let count = r.i8()?;
    let tag = nbt::read_named_optional(r)?;
    let (old, damage, tag) = down(i32::from(id), tag);
    w.i16(old as i16).i8(count).i16(damage as i16);
    write_tag(w, tag.as_ref());
    Ok(())
}

/// Copies a 1.12.2 item as a 1.13 one.
pub fn item_up(r: &mut Reader, w: &mut Writer) -> Result<()> {
    let id = r.i16()?;
    if id < 0 {
        w.i16(-1);
        return Ok(());
    }
    let count = r.i8()?;
    let damage = r.i16()?;
    let tag = nbt::read_named_optional(r)?;
    let (new, tag) = up(i32::from(id), i32::from(damage), tag);
    w.i16(new as i16).i8(count);
    write_tag(w, tag.as_ref());
    Ok(())
}

pub fn write_tag(w: &mut Writer, tag: Option<&Tag>) {
    match tag {
        Some(t) => nbt::write_named(w, t),
        None => {
            w.u8(0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn named(name: &str) -> i32 {
        super::super::super::data_1_13::OLD_ITEM_NAMES.iter().position(|n| *n == name).unwrap() as i32
    }

    #[test]
    fn coloured_wool_becomes_wool_with_its_colour_and_back() {
        let red = named("red_wool");
        assert_eq!(item_id(red), (35, 14));
        assert_eq!(up(35, 14, None), (red, None));
    }

    #[test]
    fn a_worn_sword_keeps_its_wear_and_enchantments() {
        let sword = named("diamond_sword");
        let tag = Tag::Compound(vec![
            ("Damage".into(), Tag::Int(120)),
            ("Enchantments".into(), Tag::List(vec![Tag::Compound(vec![("id".into(), Tag::String("minecraft:sharpness".into())), ("lvl".into(), Tag::Short(3))])])),
            ("display".into(), Tag::Compound(vec![("Name".into(), Tag::String(r#"{"text":"Edge","color":"red"}"#.into()))])),
        ]);
        let (id, damage, tag) = down(sword, Some(tag));
        assert_eq!((id, damage), (276, 120));
        let tag = tag.unwrap();
        assert_eq!(tag.get("ench").unwrap().as_list().unwrap()[0].get("id"), Some(&Tag::Short(16)));
        assert_eq!(tag.get("display").unwrap().get("Name").unwrap().as_str(), Some("§cEdge"));
        let (back, tag) = up(276, 120, Some(tag));
        assert_eq!(back, sword);
        let tag = tag.unwrap();
        assert_eq!(tag.get("Damage"), Some(&Tag::Int(120)));
        assert_eq!(tag.get("Enchantments").unwrap().as_list().unwrap()[0].get("id").unwrap().as_str(), Some("minecraft:sharpness"));
    }

    #[test]
    fn spawn_eggs_hold_their_creature() {
        let egg = named("zombie_spawn_egg");
        let (id, _, tag) = down(egg, None);
        assert_eq!(id, 383);
        let tag = tag.unwrap();
        assert_eq!(tag.get("EntityTag").unwrap().get("id").unwrap().as_str(), Some("minecraft:zombie"));
        assert_eq!(up(383, 0, Some(tag)).0, egg);
    }

    #[test]
    fn an_item_1_12_lacks_comes_back_as_it_was() {
        let trident = named("trident");
        let (id, damage, tag) = down(trident, None);
        assert_ne!(id, 0);
        assert_eq!(up(id, damage, tag), (trident, None));
    }

    #[test]
    fn text_keeps_its_colours() {
        assert_eq!(legacy_text(r#"{"text":"","extra":[{"text":"A","color":"gold","bold":true},"b"]}"#), "§6§lA§rb");
        assert_eq!(legacy_text(r#"{"text":"plain"}"#), "plain");
    }
}
