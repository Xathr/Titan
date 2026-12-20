//! 1.11 (protocol 315) ↔ 1.10 (210).
//!
//! 1.11 gave every kind of creature its own entity type. In 1.10 a wither skeleton and a stray
//! are skeletons of another kind, a husk and a zombie villager are zombies, an elder guardian
//! is a guardian with a flag, and donkeys, mules and the undead horses are horses of another
//! type; this step turns them back, adding the value that says which kind each is. The new
//! creatures (llamas, vexes, evokers and vindicators) are shown as a donkey, a bat and
//! villagers. Entity and block entity names lost their "minecraft:" and went back to the old
//! ones ("Zombie", "Chest"). The observer and shulker boxes are shown as a dispenser and wool;
//! the totem and the shulker shell as a golden apple and a popped chorus fruit.
//!
//! On the wire: a mob's type is one byte, the action bar is a chat message, picking an item up
//! does not say how many, and where a block was clicked is sent in sixteenths.

use super::data_1_9 as d;
use super::legacy::{self as l, Changes, Entry};
use super::v1_11::egg_up;
use super::v1_16_4::lookup;
use super::v1_17_1::varint_copy;
use super::{Packet, State, TResult, Translator};
use crate::proto::buf::{Reader, Result, Writer};
use crate::proto::nbt::{self, Tag};
use crate::proto::version::Version;
use std::collections::HashMap;

// 1.11's entity types this step changes.
const ELDER_GUARDIAN: i32 = 4;
const WITHER_SKELETON: i32 = 5;
const STRAY: i32 = 6;
const HUSK: i32 = 23;
const ZOMBIE_VILLAGER: i32 = 27;
const SKELETON_HORSE: i32 = 28;
const ZOMBIE_HORSE: i32 = 29;
const DONKEY: i32 = 31;
const MULE: i32 = 32;
const EVOKER: i32 = 34;
const VEX: i32 = 35;
const VINDICATOR: i32 = 36;
const SKELETON: i32 = 51;
const ZOMBIE: i32 = 54;
const PIG_ZOMBIE: i32 = 57;
const BAT: i32 = 65;
const GUARDIAN: i32 = 68;
const SHULKER: i32 = 69;
const PIG: i32 = 90;
const HORSE: i32 = 100;
const LLAMA: i32 = 103;
const VILLAGER: i32 = 120;
// Objects 1.10 lacks, and the firework (one value fewer).
const OBJECT_LLAMA_SPIT: u8 = 68;
const OBJECT_FIREWORK: u8 = 76;
const OBJECT_EVOKER_FANGS: u8 = 79;

const SHULKER_BOX_ACTION: u8 = 10;
const TOTEM_PARTICLE: i32 = 47;
const SPIT_PARTICLE: i32 = 48;

/// 1.11's entity names and 1.10's.
const ENTITY_NAMES: [(&str, &str); 72] = [
    ("minecraft:item", "Item"), ("minecraft:xp_orb", "XPOrb"), ("minecraft:area_effect_cloud", "AreaEffectCloud"), ("minecraft:elder_guardian", "Guardian"),
    ("minecraft:wither_skeleton", "Skeleton"), ("minecraft:stray", "Skeleton"), ("minecraft:egg", "ThrownEgg"), ("minecraft:leash_knot", "LeashKnot"),
    ("minecraft:painting", "Painting"), ("minecraft:arrow", "Arrow"), ("minecraft:snowball", "Snowball"), ("minecraft:fireball", "Fireball"),
    ("minecraft:small_fireball", "SmallFireball"), ("minecraft:ender_pearl", "ThrownEnderpearl"), ("minecraft:eye_of_ender_signal", "EyeOfEnderSignal"),
    ("minecraft:potion", "ThrownPotion"), ("minecraft:xp_bottle", "ThrownExpBottle"), ("minecraft:item_frame", "ItemFrame"), ("minecraft:wither_skull", "WitherSkull"),
    ("minecraft:tnt", "PrimedTnt"), ("minecraft:falling_block", "FallingSand"), ("minecraft:fireworks_rocket", "FireworksRocketEntity"), ("minecraft:husk", "Zombie"),
    ("minecraft:spectral_arrow", "SpectralArrow"), ("minecraft:shulker_bullet", "ShulkerBullet"), ("minecraft:dragon_fireball", "DragonFireball"),
    ("minecraft:zombie_villager", "Zombie"), ("minecraft:skeleton_horse", "EntityHorse"), ("minecraft:zombie_horse", "EntityHorse"), ("minecraft:armor_stand", "ArmorStand"),
    ("minecraft:donkey", "EntityHorse"), ("minecraft:mule", "EntityHorse"), ("minecraft:evocation_illager", "Villager"), ("minecraft:vex", "Bat"),
    ("minecraft:vindication_illager", "Villager"), ("minecraft:boat", "Boat"), ("minecraft:creeper", "Creeper"), ("minecraft:skeleton", "Skeleton"),
    ("minecraft:spider", "Spider"), ("minecraft:giant", "Giant"), ("minecraft:zombie", "Zombie"), ("minecraft:slime", "Slime"), ("minecraft:ghast", "Ghast"),
    ("minecraft:zombie_pigman", "PigZombie"), ("minecraft:enderman", "Enderman"), ("minecraft:cave_spider", "CaveSpider"), ("minecraft:silverfish", "Silverfish"),
    ("minecraft:blaze", "Blaze"), ("minecraft:magma_cube", "LavaSlime"), ("minecraft:ender_dragon", "EnderDragon"), ("minecraft:wither", "WitherBoss"),
    ("minecraft:bat", "Bat"), ("minecraft:witch", "Witch"), ("minecraft:endermite", "Endermite"), ("minecraft:guardian", "Guardian"), ("minecraft:shulker", "Shulker"),
    ("minecraft:pig", "Pig"), ("minecraft:sheep", "Sheep"), ("minecraft:cow", "Cow"), ("minecraft:chicken", "Chicken"), ("minecraft:squid", "Squid"),
    ("minecraft:wolf", "Wolf"), ("minecraft:mooshroom", "MushroomCow"), ("minecraft:snowman", "SnowMan"), ("minecraft:ocelot", "Ozelot"),
    ("minecraft:villager_golem", "VillagerGolem"), ("minecraft:horse", "EntityHorse"), ("minecraft:rabbit", "Rabbit"), ("minecraft:polar_bear", "PolarBear"),
    ("minecraft:llama", "EntityHorse"), ("minecraft:villager", "Villager"), ("minecraft:ender_crystal", "EnderCrystal"),
];

/// Where several 1.11 names share one in 1.10, the one a 1.10 name comes back as.
const CANONICAL: [(&str, &str); 6] =
    [("Guardian", "minecraft:guardian"), ("Skeleton", "minecraft:skeleton"), ("Zombie", "minecraft:zombie"), ("EntityHorse", "minecraft:horse"), ("Villager", "minecraft:villager"), ("Bat", "minecraft:bat")];

/// 1.11's block entity names and 1.10's.
const BLOCK_ENTITY_NAMES: [(&str, &str); 22] = [
    ("minecraft:furnace", "Furnace"), ("minecraft:chest", "Chest"), ("minecraft:ender_chest", "EnderChest"), ("minecraft:dispenser", "Trap"), ("minecraft:dropper", "Dropper"),
    ("minecraft:sign", "Sign"), ("minecraft:mob_spawner", "MobSpawner"), ("minecraft:noteblock", "Music"), ("minecraft:piston", "Piston"),
    ("minecraft:brewing_stand", "Cauldron"), ("minecraft:enchanting_table", "EnchantTable"), ("minecraft:end_portal", "Airportal"), ("minecraft:beacon", "Beacon"),
    ("minecraft:skull", "Skull"), ("minecraft:daylight_detector", "DLDetector"), ("minecraft:hopper", "Hopper"), ("minecraft:comparator", "Comparator"),
    ("minecraft:flower_pot", "FlowerPot"), ("minecraft:banner", "Banner"), ("minecraft:structure_block", "Structure"), ("minecraft:end_gateway", "EndGateway"),
    ("minecraft:command_block", "Control"),
];

fn old_entity_name(name: &str) -> Option<&'static str> {
    ENTITY_NAMES.iter().find(|(n, _)| *n == name).map(|(_, o)| *o)
}

fn new_entity_name(old: &str) -> Option<&'static str> {
    CANONICAL.iter().find(|(o, _)| *o == old).map(|(_, n)| *n).or_else(|| ENTITY_NAMES.iter().find(|(_, o)| *o == old).map(|(n, _)| *n))
}

fn block_1_11(v: u32) -> u32 {
    match v >> 4 {
        218 => 23 << 4 | (v & 15),
        id @ 219..=234 => 35 << 4 | (id - 219),
        _ => v,
    }
}

fn item_1_11(id: i16, _damage: i16) -> Option<(i16, i16)> {
    match id {
        218 => Some((23, 0)),
        219..=234 => Some((35, id - 219)),
        449 => Some((322, 0)),
        450 => Some((433, 0)),
        452 => Some((371, 0)),
        _ => None,
    }
}

/// A spawn egg's creature by its 1.10 name; where 1.10 shares the name, a note keeps the 1.11 one.
fn eggs_down(tag: &mut Tag) {
    let Some(entity) = tag.get_mut("EntityTag") else { return };
    let Some(id) = entity.get("id").and_then(Tag::as_str).map(str::to_string) else { return };
    let Some(old) = old_entity_name(&id) else { return };
    entity.insert("id", Tag::String(old.to_string()));
    if new_entity_name(old) != Some(id.as_str()) {
        tag.insert("Titan|Egg", Tag::String(id));
    }
}

fn eggs_up(tag: &mut Tag) {
    if let Some(entity) = tag.get_mut("EntityTag") {
        if let Some(new) = entity.get("id").and_then(Tag::as_str).and_then(new_entity_name) {
            entity.insert("id", Tag::String(new.to_string()));
        }
    }
    egg_up(tag);
}

const CHANGES: Changes = Changes { block: block_1_11, item: item_1_11, tag_down: eggs_down, tag_up: eggs_up };

/// A block entity by its 1.10 name (and a spawner's creature); None for a shulker box.
fn block_entity(mut tag: Tag) -> Option<Tag> {
    let id = tag.get("id").and_then(Tag::as_str).map(str::to_string);
    if let Some(id) = id {
        if id == "minecraft:shulker_box" {
            return None;
        }
        if let Some((_, old)) = BLOCK_ENTITY_NAMES.iter().find(|(n, _)| *n == id) {
            tag.insert("id", Tag::String((*old).to_string()));
        }
    }
    if let Some(data) = tag.get_mut("SpawnData") {
        if let Some(old) = data.get("id").and_then(Tag::as_str).and_then(old_entity_name) {
            data.insert("id", Tag::String(old.to_string()));
        }
    }
    Some(tag)
}

fn old_type(ty: i32) -> i32 {
    match ty {
        ELDER_GUARDIAN => GUARDIAN,
        WITHER_SKELETON | STRAY => SKELETON,
        HUSK | ZOMBIE_VILLAGER => ZOMBIE,
        SKELETON_HORSE | ZOMBIE_HORSE | DONKEY | MULE | LLAMA => HORSE,
        EVOKER | VINDICATOR => VILLAGER,
        VEX => BAT,
        other => other,
    }
}

fn horse_type(ty: i32) -> Option<i32> {
    match ty {
        HORSE => Some(0),
        DONKEY | LLAMA => Some(1),
        MULE => Some(2),
        ZOMBIE_HORSE => Some(3),
        SKELETON_HORSE => Some(4),
        _ => None,
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Ent {
    Mob(i32),
    Object(u8),
}

/// A mob's values as 1.10 numbers them. `spawn` adds the value that says which kind it is.
fn mob_data(ty: i32, entries: Vec<Entry>, spawn: bool) -> Vec<Entry> {
    let mut out = Vec::with_capacity(entries.len() + 1);
    let mut kind_given = false;
    for mut e in entries {
        let keep = match ty {
            ELDER_GUARDIAN | GUARDIAN if e.index == 12 => {
                let flags = if e.as_bool() { 2 } else { 0 } | if ty == ELDER_GUARDIAN { 4 } else { 0 };
                e = Entry::byte(12, flags);
                kind_given = true;
                true
            }
            WITHER_SKELETON | STRAY | SKELETON if e.index == 12 => {
                e.index = 13;
                true
            }
            HUSK | ZOMBIE | PIG_ZOMBIE | ZOMBIE_VILLAGER => match e.index {
                13 if ty == HUSK => {
                    e = Entry::varint(13, 6);
                    kind_given = true;
                    true
                }
                13 => ty != ZOMBIE_VILLAGER,
                14 => {
                    e.index = 15;
                    true
                }
                15 if ty == ZOMBIE_VILLAGER => {
                    e.index = 14;
                    true
                }
                16 if ty == ZOMBIE_VILLAGER => {
                    e = Entry::varint(13, e.as_varint() + 1);
                    kind_given = true;
                    true
                }
                _ => true,
            },
            HORSE | SKELETON_HORSE | ZOMBIE_HORSE | DONKEY | MULE | LLAMA => match e.index {
                14 => {
                    e.index = 16;
                    true
                }
                15 => ty == HORSE,
                16 if ty == HORSE => {
                    e.index = 17;
                    true
                }
                i => i < 15,
            },
            EVOKER | VINDICATOR | VEX => e.index < 12,
            SHULKER => e.index != 15,
            PIG => e.index != 14,
            _ => true,
        };
        if keep {
            out.push(e);
        }
    }
    if spawn && !kind_given {
        match ty {
            ELDER_GUARDIAN => out.push(Entry::byte(12, 4)),
            WITHER_SKELETON => out.push(Entry::varint(12, 1)),
            STRAY => out.push(Entry::varint(12, 2)),
            HUSK => out.push(Entry::varint(13, 6)),
            ZOMBIE_VILLAGER => out.push(Entry::varint(13, 1)),
            _ => {}
        }
    }
    if spawn {
        if let Some(t) = horse_type(ty) {
            out.push(Entry::varint(14, t));
        }
    }
    out
}

/// 1.11 → 1.10.
pub struct V1_11To1_10 {
    entities: HashMap<i32, Ent>,
    sky: bool,
}

impl Default for V1_11To1_10 {
    fn default() -> Self {
        Self { entities: HashMap::new(), sky: true }
    }
}

impl V1_11To1_10 {
    pub fn new() -> Self {
        Self::default()
    }

    fn play_clientbound(&mut self, pkt: &mut Packet, out: &mut Vec<Packet>) -> Result<()> {
        let p = &pkt.payload[..];
        let c = &CHANGES;
        let mut id = pkt.id;
        let payload = match pkt.id {
            l::JOIN_GAME | l::RESPAWN => {
                self.sky = l::sky_of(pkt.id, p);
                self.entities.clear();
                std::mem::take(&mut pkt.payload)
            }
            l::SPAWN_OBJECT => {
                let (eid, ty, payload) = l::spawn_object(p, c)?;
                self.entities.insert(eid, Ent::Object(ty));
                if ty == OBJECT_LLAMA_SPIT || ty == OBJECT_EVOKER_FANGS {
                    return Ok(());
                }
                payload
            }
            l::SPAWN_MOB => {
                let mut r = Reader::new(p);
                let mut w = Writer::with_capacity(p.len() + 4);
                let eid = varint_copy(&mut r, &mut w)?;
                w.raw(r.bytes(16)?);
                let ty = r.varint()?;
                self.entities.insert(eid, Ent::Mob(ty));
                w.u8(old_type(ty) as u8);
                w.raw(r.bytes(24 + 3 + 6)?);
                let entries = l::read_data(&mut r, c, false)?;
                l::write_data(&mut w, &mob_data(ty, entries, true));
                w.into_inner()
            }
            l::SPAWN_PLAYER => {
                let mut r = Reader::new(p);
                let mut w = Writer::with_capacity(p.len());
                varint_copy(&mut r, &mut w)?;
                w.raw(r.bytes(16 + 24 + 2)?);
                let entries = l::read_data(&mut r, c, false)?;
                l::write_data(&mut w, &entries);
                w.into_inner()
            }
            l::ENTITY_METADATA => {
                let mut r = Reader::new(p);
                let mut w = Writer::with_capacity(p.len());
                let eid = varint_copy(&mut r, &mut w)?;
                let kind = self.entities.get(&eid).copied();
                if matches!(kind, Some(Ent::Object(OBJECT_LLAMA_SPIT | OBJECT_EVOKER_FANGS))) {
                    return Ok(());
                }
                let entries = l::read_data(&mut r, c, kind == Some(Ent::Object(l::OBJECT_MINECART)))?;
                let entries = match kind {
                    Some(Ent::Mob(ty)) => mob_data(ty, entries, false),
                    Some(Ent::Object(OBJECT_FIREWORK)) => entries.into_iter().filter(|e| e.index != 7).collect(),
                    _ => entries,
                };
                l::write_data(&mut w, &entries);
                w.into_inner()
            }
            l::DESTROY_ENTITIES => {
                let mut r = Reader::new(p);
                for e in r.list(|r| r.varint())? {
                    self.entities.remove(&e);
                }
                std::mem::take(&mut pkt.payload)
            }
            l::CHUNK_DATA => {
                let (mut w, entities) = l::chunk(p, self.sky, c, true)?;
                let kept: Vec<Tag> = entities.into_iter().filter_map(block_entity).collect();
                l::write_entities(&mut w, &kept);
                w.into_inner()
            }
            l::BLOCK_ENTITY_DATA => {
                let mut r = Reader::new(p);
                let pos = r.i64()?;
                let action = r.u8()?;
                if action == SHULKER_BOX_ACTION {
                    return Ok(());
                }
                let Some(tag) = nbt::read_named_optional(&mut r)?.and_then(block_entity) else { return Ok(()) };
                let mut w = Writer::with_capacity(p.len());
                w.i64(pos).u8(action);
                nbt::write_named(&mut w, &tag);
                w.into_inner()
            }
            l::BLOCK_CHANGE => l::block_change(p, c)?,
            l::MULTI_BLOCK_CHANGE => l::multi_block_change(p, c)?,
            l::BLOCK_ACTION => l::block_action(p, c)?,
            l::EFFECT => l::effect(p, c)?,
            l::PARTICLES => l::particles(p, c, |p| match p {
                TOTEM_PARTICLE => 21,
                SPIT_PARTICLE => 29,
                other => other,
            })?,
            l::WINDOW_ITEMS => l::window_items(p, c)?,
            l::SET_SLOT => l::set_slot(p, c)?,
            l::ENTITY_EQUIPMENT => l::equipment(p, c)?,
            l::CUSTOM_PAYLOAD => l::custom_payload(p, c)?,
            l::OPEN_WINDOW => {
                let mut r = Reader::new(p);
                let window = r.u8()?;
                if r.string()? != "minecraft:shulker_box" {
                    std::mem::take(&mut pkt.payload)
                } else {
                    let mut w = Writer::with_capacity(p.len());
                    w.u8(window).string("minecraft:chest").raw(r.remaining());
                    w.into_inner()
                }
            }
            l::SOUND_EFFECT => {
                let mut r = Reader::new(p);
                let sound = lookup(&d::SOUNDS_1_11_TO_1_10, r.varint()?, 0xffff);
                if sound == 0xffff {
                    return Ok(());
                }
                let mut w = Writer::with_capacity(p.len());
                w.varint(sound).raw(r.remaining());
                w.into_inner()
            }
            l::TITLE => {
                let mut r = Reader::new(p);
                let action = r.varint()?;
                match action {
                    0 | 1 => std::mem::take(&mut pkt.payload),
                    2 => {
                        // the action bar: a chat message in 1.10, which shows plain text there
                        let text = super::v1_12::legacy_text(r.string()?);
                        let mut w = Writer::with_capacity(p.len());
                        w.string(&serde_json::json!({ "text": text }).to_string()).u8(2);
                        id = l::CHAT;
                        w.into_inner()
                    }
                    a => {
                        let mut w = Writer::with_capacity(p.len());
                        w.varint(a - 1).raw(r.remaining());
                        w.into_inner()
                    }
                }
            }
            l::COLLECT_ITEM => {
                let mut r = Reader::new(p);
                let mut w = Writer::with_capacity(p.len());
                varint_copy(&mut r, &mut w)?;
                varint_copy(&mut r, &mut w)?;
                w.into_inner()
            }
            _ => std::mem::take(&mut pkt.payload),
        };
        out.push(Packet::new(id, payload));
        Ok(())
    }
}

impl Translator for V1_11To1_10 {
    fn from(&self) -> Version {
        Version { protocol: 315 }
    }
    fn to(&self) -> Version {
        Version { protocol: 210 }
    }
    fn clientbound(&mut self, state: State, pkt: &mut Packet, out: &mut Vec<Packet>) -> TResult {
        if state != State::Play {
            out.push(Packet::new(pkt.id, std::mem::take(&mut pkt.payload)));
            return Ok(());
        }
        let id = pkt.id;
        self.play_clientbound(pkt, out).map_err(|e| format!("clientbound 0x{id:02x}: {e}"))
    }
    fn serverbound(&mut self, state: State, pkt: &mut Packet, out: &mut Vec<Packet>) -> TResult {
        if state != State::Play {
            out.push(Packet::new(pkt.id, std::mem::take(&mut pkt.payload)));
            return Ok(());
        }
        let payload = if pkt.id == l::SB_USE_ITEM_ON {
            // where the block was clicked, in sixteenths
            let mut r = Reader::new(&pkt.payload);
            let mut w = Writer::with_capacity(pkt.payload.len() + 9);
            let fail = |e| format!("serverbound use item: {e}");
            w.i64(r.i64().map_err(fail)?);
            varint_copy(&mut r, &mut w).map_err(fail)?;
            varint_copy(&mut r, &mut w).map_err(fail)?;
            for _ in 0..3 {
                w.f32(f32::from(r.u8().map_err(fail)?) / 16.0);
            }
            w.into_inner()
        } else {
            match l::serverbound_items(pkt.id, &pkt.payload, &CHANGES).map_err(|e| format!("serverbound 0x{:02x}: {e}", pkt.id))? {
                Some(p) => p,
                None => std::mem::take(&mut pkt.payload),
            }
        };
        out.push(Packet::new(pkt.id, payload));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stray_is_a_skeleton_of_the_stray_kind() {
        let mut step = V1_11To1_10::new();
        let mut w = Writer::new();
        w.varint(3).uuid(0).varint(STRAY).f64(0.0).f64(0.0).f64(0.0).raw(&[0; 9]);
        w.u8(12).varint(6).bool(true).u8(0xff);
        let mut out = Vec::new();
        step.clientbound(State::Play, &mut Packet::new(l::SPAWN_MOB, w.into_inner()), &mut out).unwrap();
        let mut r = Reader::new(&out[0].payload);
        r.varint().unwrap();
        r.uuid().unwrap();
        assert_eq!(r.u8().unwrap(), SKELETON as u8);
        r.bytes(33).unwrap();
        let entries = l::read_data(&mut r, &CHANGES, false).unwrap();
        assert_eq!(entries, vec![Entry { index: 13, ty: 6, value: vec![1] }, Entry::varint(12, 2)]);
    }

    #[test]
    fn a_zombie_villagers_job_is_its_kind() {
        let entries = vec![Entry { index: 15, ty: 6, value: vec![1] }, Entry::varint(16, 2), Entry { index: 14, ty: 6, value: vec![0] }];
        assert_eq!(mob_data(ZOMBIE_VILLAGER, entries, true), vec![Entry { index: 14, ty: 6, value: vec![1] }, Entry::varint(13, 3), Entry { index: 15, ty: 6, value: vec![0] }]);
    }

    #[test]
    fn names_go_back_and_the_action_bar_is_chat() {
        assert_eq!(block_entity(Tag::Compound(vec![("id".into(), Tag::String("minecraft:chest".into()))])).unwrap().get("id").and_then(Tag::as_str), Some("Chest"));
        let mut step = V1_11To1_10::new();
        let mut w = Writer::new();
        w.varint(2).string(r#"{"text":"hi","color":"red"}"#);
        let mut out = Vec::new();
        step.clientbound(State::Play, &mut Packet::new(l::TITLE, w.into_inner()), &mut out).unwrap();
        assert_eq!(out[0].id, l::CHAT);
        let mut egg = Tag::Compound(vec![("EntityTag".into(), Tag::Compound(vec![("id".into(), Tag::String("minecraft:stray".into()))]))]);
        eggs_down(&mut egg);
        assert_eq!(egg.get("EntityTag").unwrap().get("id").and_then(Tag::as_str), Some("Skeleton"));
        eggs_up(&mut egg);
        assert_eq!(egg.get("EntityTag").unwrap().get("id").and_then(Tag::as_str), Some("minecraft:stray"));
    }
}
