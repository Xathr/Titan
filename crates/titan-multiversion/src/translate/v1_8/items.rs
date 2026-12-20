//! Items between 1.9 and 1.8.
//!
//! 1.9 tells potions and spawn eggs apart by their data (the potion's name, the creature's
//! name); 1.8 by their damage, as it did before. Splash potions were the same item as other
//! potions in 1.8, with a bit set in the damage. The items 1.9 added are shown as the nearest
//! 1.8 has, and keep a note of what they were (the same note the newer steps use).

use super::super::data_1_8 as d;
use super::super::legacy::write_tag;
use crate::proto::buf::{Reader, Result, Writer};
use crate::proto::nbt::{self, Tag};

const ORIGINAL: &str = "Titan|Old";
const POTION: i16 = 373;
const SPAWN_EGG: i16 = 383;
const SPLASH_POTION: i16 = 438;
const LINGERING_POTION: i16 = 441;
const SPLASH: i16 = 16384;
const DRINKABLE: i16 = 8192;

/// 1.9's potions by name and the damage 1.8 gives each (as a drinkable potion).
const POTIONS: [(&str, i16); 37] = [
    ("water", 0), ("mundane", 8192), ("thick", 32), ("awkward", 16), ("night_vision", 8198), ("long_night_vision", 8262), ("invisibility", 8206),
    ("long_invisibility", 8270), ("leaping", 8203), ("long_leaping", 8267), ("strong_leaping", 8235), ("fire_resistance", 8195), ("long_fire_resistance", 8259),
    ("swiftness", 8194), ("long_swiftness", 8258), ("strong_swiftness", 8226), ("slowness", 8202), ("long_slowness", 8266), ("water_breathing", 8205),
    ("long_water_breathing", 8269), ("healing", 8197), ("strong_healing", 8229), ("harming", 8204), ("strong_harming", 8236), ("poison", 8196),
    ("long_poison", 8260), ("strong_poison", 8228), ("regeneration", 8193), ("long_regeneration", 8257), ("strong_regeneration", 8225), ("strength", 8201),
    ("long_strength", 8265), ("strong_strength", 8233), ("weakness", 8200), ("long_weakness", 8264), ("luck", 0), ("empty", 0),
];

/// A block 1.9 added, as id << 4 | metadata → 1.8's.
pub fn block(v: u32) -> u32 {
    let (id, meta) = (v >> 4, v & 15);
    match id {
        198 => 50 << 4 | 5,                                       // end rod: a torch
        199 | 200 => 35 << 4 | 10,                                // chorus: purple wool
        201 => 155 << 4,                                          // purpur: quartz
        202 => 155 << 4 | [2, 3, 4, 2][(meta >> 2) as usize & 3], // purpur pillar: quartz pillar
        203 => 156 << 4 | meta,                                   // purpur stairs: quartz stairs
        204 => 43 << 4 | 7,                                       // purpur slabs: quartz slabs
        205 => 44 << 4 | (meta & 8) | 7,
        206 => 121 << 4,                                          // end bricks: end stone
        207 => 141 << 4 | [0, 2, 5, 7][meta as usize & 3],       // beetroots: carrots
        208 => 2 << 4,                                            // grass path: grass
        209 => 0,                                                 // end gateway
        210 | 211 => 137 << 4 | meta,                             // command blocks
        212 => 79 << 4,                                           // frosted ice: ice
        255 => 1 << 4,                                            // structure block
        _ => v,
    }
}

/// An item 1.9 added → 1.8's (None: the same).
fn stand_in(id: i16, damage: i16) -> Option<(i16, i16)> {
    Some(match id {
        198..=212 | 255 => {
            let b = block((id as u32) << 4 | (damage as u32 & 15));
            ((b >> 4) as i16, (b & 15) as i16)
        }
        426 => (399, 0), // end crystal: nether star
        432 | 433 | 434 => (260, 0),
        435 => (295, 0),
        436 => (282, 0),
        437 => (373, 0),
        439 | 440 => (262, 0),
        442 => (268, 0), // shield: a wooden sword, which 1.8 blocks with
        443 => (299, 0),
        444..=448 => (333, 0),
        _ => return None,
    })
}

fn potion_damage(tag: Option<&Tag>) -> i16 {
    let name = tag.and_then(|t| t.get("Potion")).and_then(Tag::as_str).unwrap_or("water");
    let name = name.strip_prefix("minecraft:").unwrap_or(name);
    POTIONS.iter().find(|(n, _)| *n == name).map_or(0, |(_, d)| *d)
}

fn potion_name(damage: i16) -> &'static str {
    let drinkable = (damage & !SPLASH) | if damage & 0x3f != 0 { DRINKABLE } else { 0 };
    POTIONS.iter().find(|(_, d)| *d == drinkable || *d == damage).map_or("water", |(n, _)| *n)
}

/// An item's id, damage and data as 1.8 has them.
pub fn down(id: i16, damage: i16, mut tag: Option<Tag>) -> (i16, i16, Option<Tag>) {
    let (new_id, new_damage) = match id {
        POTION => (POTION, potion_damage(tag.as_ref())),
        SPLASH_POTION | LINGERING_POTION => (POTION, (potion_damage(tag.as_ref()) & !DRINKABLE) | SPLASH),
        SPAWN_EGG => {
            let name = tag.as_ref().and_then(|t| t.get("EntityTag")).and_then(|e| e.get("id")).and_then(Tag::as_str).unwrap_or("Pig");
            (SPAWN_EGG, d::ENTITY_IDS.iter().find(|(n, _)| *n == name).map_or(90, |(_, i)| *i))
        }
        _ => match stand_in(id, damage) {
            Some(shown) => shown,
            None => (id, damage),
        },
    };
    if new_id != id {
        tag.get_or_insert_with(Tag::compound).insert(ORIGINAL, Tag::Int(i32::from(id) << 16 | i32::from(damage as u16)));
    }
    (new_id, new_damage, tag)
}

/// A 1.8 item back as 1.9 has it.
pub fn up(mut id: i16, mut damage: i16, mut tag: Option<Tag>) -> (i16, i16, Option<Tag>) {
    if let Some(original) = tag.as_mut().and_then(|t| t.remove(ORIGINAL)).and_then(|v| v.as_i32()) {
        id = (original >> 16) as i16;
        damage = original as i16;
        return (id, damage, tag.filter(|t| !matches!(t, Tag::Compound(e) if e.is_empty())));
    }
    match id {
        POTION => {
            let name = potion_name(damage);
            if damage & SPLASH != 0 {
                id = SPLASH_POTION;
            }
            tag.get_or_insert_with(Tag::compound).insert("Potion", Tag::String(format!("minecraft:{name}")));
            damage = 0;
        }
        SPAWN_EGG => {
            if let Some((name, _)) = d::ENTITY_IDS.iter().find(|(_, i)| *i == damage) {
                let t = tag.get_or_insert_with(Tag::compound);
                if t.get("EntityTag").is_none() {
                    t.insert("EntityTag", Tag::compound());
                }
                if let Some(e) = t.get_mut("EntityTag") {
                    e.insert("id", Tag::String((*name).to_string()));
                }
            }
            damage = 0;
        }
        _ => {}
    }
    (id, damage, tag)
}

pub fn item_down(r: &mut Reader, w: &mut Writer) -> Result<()> {
    let id = r.i16()?;
    if id < 0 {
        w.i16(-1);
        return Ok(());
    }
    let count = r.i8()?;
    let damage = r.i16()?;
    let tag = nbt::read_named_optional(r)?;
    let (id, damage, tag) = down(id, damage, tag);
    w.i16(id).i8(count).i16(damage);
    write_tag(w, tag.as_ref());
    Ok(())
}

pub fn item_up(r: &mut Reader, w: &mut Writer) -> Result<()> {
    let id = r.i16()?;
    if id < 0 {
        w.i16(-1);
        return Ok(());
    }
    let count = r.i8()?;
    let damage = r.i16()?;
    let tag = nbt::read_named_optional(r)?;
    let (id, damage, tag) = up(id, damage, tag);
    w.i16(id).i8(count).i16(damage);
    write_tag(w, tag.as_ref());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn potion(name: &str) -> Option<Tag> {
        Some(Tag::Compound(vec![("Potion".into(), Tag::String(format!("minecraft:{name}")))]))
    }

    #[test]
    fn potions_are_told_apart_by_their_damage() {
        assert_eq!(down(POTION, 0, potion("strong_healing")).1, 8229);
        assert_eq!(down(SPLASH_POTION, 0, potion("poison")).1, 16388);
        let (id, damage, tag) = up(POTION, 16388, None);
        assert_eq!((id, damage), (SPLASH_POTION, 0));
        assert_eq!(tag.unwrap().get("Potion").and_then(Tag::as_str), Some("minecraft:poison"));
        assert_eq!(up(POTION, 8229, None).2.unwrap().get("Potion").and_then(Tag::as_str), Some("minecraft:strong_healing"));
    }

    #[test]
    fn eggs_and_new_items_come_back() {
        let egg = Some(Tag::Compound(vec![("EntityTag".into(), Tag::Compound(vec![("id".into(), Tag::String("Zombie".into()))]))]));
        assert_eq!(down(SPAWN_EGG, 0, egg).1, 54);
        let (id, damage, tag) = up(SPAWN_EGG, 54, None);
        assert_eq!((id, damage), (SPAWN_EGG, 0));
        assert_eq!(tag.unwrap().get("EntityTag").unwrap().get("id").and_then(Tag::as_str), Some("Zombie"));
        let (id, damage, tag) = down(442, 0, None);
        assert_eq!((id, damage), (268, 0));
        assert_eq!(up(id, damage, tag), (442, 0, None));
    }
}
