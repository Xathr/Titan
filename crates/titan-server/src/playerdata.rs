//! What is kept about a player between visits: where they stood, which way they
//! looked, their game mode and what is in their inventory.
//!
//! One file per player in `<world>/playerdata/<uuid>.dat`, in the game's NBT
//! format, so Paper and the game read it too. Items are saved by name and
//! count, with the data Titan understands (enchantments, damage, a name, the
//! anvil's repair cost) in the game's `components`; the bytes the client wrote
//! for a stack are kept alongside in a `titan_stack` field, so the rest comes
//! back as it was too. A file without that field (saved by Paper or the game)
//! has its items made from the components.
//!
//! Files from older Titan versions (`<uuid>` without an extension) are still read.

use std::path::Path;

use uuid::Uuid;

use crate::anvil::DATA_VERSION;
use crate::nbt::{self, Tag, compound};

const MAGIC: &[u8; 4] = b"TPD1";

#[derive(Debug, Clone, PartialEq)]
pub struct PlayerData {
    pub position: (f64, f64, f64),
    pub yaw: f32,
    pub pitch: f32,
    pub game_mode: i32,
    /// Experience points earned in all.
    pub xp: u32,
    /// Inventory slot and the stack in it (only slots that hold something).
    pub slots: Vec<(u8, Vec<u8>)>,
    /// The bed the player comes back to after dying, if they have slept in one.
    pub bed: Option<(i32, i32, i32)>,
    /// Whether that spot was set by `/spawnpoint` (so no bed need be there).
    pub respawn_forced: bool,
    /// The seed of the world the player was in, so a place from another world is not used.
    pub world_seed: Option<i64>,
    /// The dimension: 0 the overworld, 1 the nether.
    pub dim: u8,
}

impl PlayerData {
    #[cfg(test)]
    pub fn encode(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(64);
        out.extend_from_slice(MAGIC);
        for v in [self.position.0, self.position.1, self.position.2] {
            out.extend_from_slice(&v.to_le_bytes());
        }
        out.extend_from_slice(&self.yaw.to_le_bytes());
        out.extend_from_slice(&self.pitch.to_le_bytes());
        out.push(self.game_mode as u8);
        out.extend_from_slice(&self.xp.to_le_bytes());
        out.push(self.slots.len() as u8);
        for (slot, stack) in &self.slots {
            out.push(*slot);
            out.extend_from_slice(&(stack.len() as u16).to_le_bytes());
            out.extend_from_slice(stack);
        }
        out
    }

    pub fn decode(bytes: &[u8]) -> Option<Self> {
        let mut at = 0usize;
        let mut take = |n: usize| -> Option<&[u8]> {
            let part = bytes.get(at..at + n)?;
            at += n;
            Some(part)
        };
        if take(4)? != MAGIC {
            return None;
        }
        let mut f64s = [0.0f64; 3];
        for v in &mut f64s {
            *v = f64::from_le_bytes(take(8)?.try_into().ok()?);
        }
        let yaw = f32::from_le_bytes(take(4)?.try_into().ok()?);
        let pitch = f32::from_le_bytes(take(4)?.try_into().ok()?);
        let game_mode = i32::from(take(1)?[0]);
        let xp = u32::from_le_bytes(take(4)?.try_into().ok()?);
        let count = take(1)?[0];
        let mut slots = Vec::new();
        for _ in 0..count {
            let slot = take(1)?[0];
            let len = u16::from_le_bytes(take(2)?.try_into().ok()?) as usize;
            slots.push((slot, take(len)?.to_vec()));
        }
        if !f64s.iter().all(|v| v.is_finite()) || !(0..=3).contains(&game_mode) {
            return None;
        }
        Some(Self { position: (f64s[0], f64s[1], f64s[2]), yaw, pitch, game_mode, xp, slots, bed: None, respawn_forced: false, world_seed: Some(42), dim: 0 })
    }

    /// The player as the game saves one.
    pub fn to_nbt(&self, uuid: Uuid) -> Tag {
        let inventory = self
            .slots
            .iter()
            .filter_map(|(slot, stack)| item_tag(inventory_slot(*slot)? as i8, stack))
            .collect();
        let (a, b) = (uuid.as_u128() >> 64, uuid.as_u128());
        let mut tag = compound([
            ("DataVersion", Tag::Int(DATA_VERSION)),
            ("Pos", Tag::List(vec![Tag::Double(self.position.0), Tag::Double(self.position.1), Tag::Double(self.position.2)])),
            ("Rotation", Tag::List(vec![Tag::Float(self.yaw), Tag::Float(self.pitch)])),
            ("playerGameType", Tag::Int(self.game_mode)),
            ("XpTotal", Tag::Int(self.xp as i32)),
            ("XpLevel", Tag::Int(crate::xp::level_of(self.xp) as i32)),
            ("XpP", Tag::Float(crate::xp::progress_of(self.xp))),
            ("Dimension", Tag::String(dimension_name(self.dim).into())),
            ("UUID", Tag::IntArray(vec![(a >> 32) as i32, a as i32, (b >> 32) as i32, b as i32])),
            ("Inventory", Tag::List(inventory)),
        ]);
        if let (Some(seed), Tag::Compound(items)) = (self.world_seed, &mut tag) {
            items.push(("TitanWorldSeed".to_owned(), Tag::Long(seed)));
        }
        if let Tag::Compound(items) = &mut tag {
            // The stacks are all in the form the server sends.
            items.push(("TitanStacks".to_owned(), Tag::Int(2)));
        }
        if let (Some((x, y, z)), Tag::Compound(items)) = (self.bed, &mut tag) {
            items.push(("respawn".to_owned(), compound([("pos", Tag::IntArray(vec![x, y, z])), ("dimension", Tag::String("minecraft:overworld".into())), ("forced", Tag::Byte(i8::from(self.respawn_forced)))])));
        }
        tag
    }

    pub fn from_nbt(tag: &Tag) -> Option<Self> {
        let doubles: Vec<f64> = tag.get("Pos")?.as_list()?.iter().filter_map(|t| if let Tag::Double(v) = t { Some(*v) } else { None }).collect();
        let floats: Vec<f32> = tag.get("Rotation")?.as_list()?.iter().filter_map(|t| if let Tag::Float(v) = t { Some(*v) } else { None }).collect();
        let (&[x, y, z], &[yaw, pitch]) = (doubles.as_slice(), floats.as_slice()) else { return None };
        let game_mode = tag.get("playerGameType").and_then(Tag::as_int).unwrap_or(1);
        let mut slots = Vec::new();
        let fixed = tag.get("TitanStacks").and_then(Tag::as_int).is_some_and(|v| v >= 2);
        for item in tag.get("Inventory").and_then(Tag::as_list).unwrap_or(&[]) {
            let Some(slot) = item.get("Slot").and_then(Tag::as_int).and_then(network_slot) else { continue };
            let stack = match item.get("titan_stack") {
                // Files from before stacks were kept in one form may hold one from the
                // creative inventory still in the form the game sent it in: put right.
                Some(Tag::ByteArray(raw)) if !fixed => titan_protocol::packets::play::trusted_stack(raw).filter(|t| t != raw && t.len() >= 4).unwrap_or_else(|| raw.clone()),
                _ => item_from_tag(item)?,
            };
            slots.push((slot, stack));
        }
        if ![x, y, z].iter().all(|v| v.is_finite()) || !(0..=3).contains(&game_mode) {
            return None;
        }
        Some(Self { position: (x, y, z), yaw, pitch, game_mode, xp: tag.get("XpTotal").and_then(Tag::as_int).unwrap_or(0).max(0) as u32, slots, respawn_forced: matches!(tag.get("respawn").and_then(|r| r.get("forced")), Some(Tag::Byte(1))), bed: match tag.get("respawn").and_then(|r| r.get("pos")) {
            Some(Tag::IntArray(p)) if p.len() == 3 => Some((p[0], p[1], p[2])),
            _ => None,
        }, world_seed: match tag.get("TitanWorldSeed") {
            Some(Tag::Long(seed)) => Some(*seed),
            _ => None,
        }, dim: match tag.get("Dimension").and_then(Tag::as_str) {
            Some("minecraft:the_nether") => 1,
            Some("minecraft:the_end") => 2,
            _ => 0,
        } })
    }

    pub fn load(dir: &Path, uuid: Uuid) -> Option<Self> {
        if let Ok(bytes) = std::fs::read(dir.join(format!("{uuid}.dat"))) {
            return nbt::ungzip(&bytes).ok().and_then(|raw| nbt::read_root(&raw).ok()).and_then(|t| Self::from_nbt(&t));
        }
        Self::decode(&std::fs::read(dir.join(uuid.to_string())).ok()?)
    }

    /// Writes the file whole, through a temporary one so a crash cannot leave half of it.
    pub fn save(&self, dir: &Path, uuid: Uuid) -> std::io::Result<()> {
        std::fs::create_dir_all(dir)?;
        let target = dir.join(format!("{uuid}.dat"));
        let temp = dir.join(format!("{uuid}.dat.tmp"));
        std::fs::write(&temp, nbt::gzip(&nbt::write_root(&self.to_nbt(uuid))))?;
        std::fs::rename(temp, target)?;
        // The older file is now out of date.
        let _ = std::fs::remove_file(dir.join(uuid.to_string()));
        Ok(())
    }
}

/// The game's name for a dimension.
pub fn dimension_name(dim: u8) -> &'static str {
    match dim {
        1 => "minecraft:the_nether",
        2 => "minecraft:the_end",
        _ => "minecraft:overworld",
    }
}

/// A stack (as the client writes stacks) in a slot, as the game saves one in a list of
/// items: slot, name, count and the components Titan understands, with the stack itself
/// kept whole in `titan_stack` for whatever else it carries.
pub fn item_tag(slot: i8, stack: &[u8]) -> Option<Tag> {
    let (id, count) = parse_stack(stack)?;
    let name = item_names().get(id as usize)?;
    let mut tag = vec![("Slot".to_owned(), Tag::Byte(slot)), ("id".to_owned(), Tag::String(format!("minecraft:{name}"))), ("count".to_owned(), Tag::Int(count))];
    let components = components_for_game(&crate::menu::Stack::from_raw(stack), name);
    if !components.is_empty() {
        tag.push(("components".to_owned(), Tag::Compound(components)));
    }
    tag.push(("titan_stack".to_owned(), Tag::ByteArray(stack.to_vec())));
    Some(Tag::Compound(tag))
}

/// The components of a stack the way the game saves them, for those Titan understands.
fn components_for_game(stack: &crate::menu::Stack, name: &str) -> Vec<(String, Tag)> {
    let mut out = Vec::new();
    let damage = crate::enchant::damage(stack);
    if damage > 0 {
        out.push(("minecraft:damage".to_owned(), Tag::Int(damage as i32)));
    }
    let enchantments: Vec<(String, Tag)> = crate::enchant::of(stack)
        .into_iter()
        .filter_map(|(id, level)| Some((format!("minecraft:{}", crate::enchant::get(id)?.name.trim_start_matches("minecraft:")), Tag::Int(level))))
        .collect();
    if !enchantments.is_empty() {
        // A book keeps them stored, to be put on something else.
        let key = if name == "enchanted_book" { "minecraft:stored_enchantments" } else { "minecraft:enchantments" };
        out.push((key.to_owned(), Tag::Compound(enchantments)));
    }
    if let Some(called) = crate::enchant::name(stack) {
        out.push(("minecraft:custom_name".to_owned(), Tag::String(called)));
    }
    let cost = crate::enchant::repair_cost(stack);
    if cost > 0 {
        out.push(("minecraft:repair_cost".to_owned(), Tag::Int(cost)));
    }
    out
}

/// A stack (as the client writes stacks) from an item the game saved: Titan's own whole,
/// else from its name, count and the components Titan understands.
pub fn item_from_tag(item: &Tag) -> Option<Vec<u8>> {
    if let Some(Tag::ByteArray(raw)) = item.get("titan_stack") {
        return Some(raw.clone());
    }
    let name = item.get("id").and_then(Tag::as_str)?;
    let id = item_names().iter().position(|n| name.strip_prefix("minecraft:").unwrap_or(name) == *n)?;
    let plain = build_stack(id as u32, item.get("count").and_then(Tag::as_int).unwrap_or(1));
    let Some(components) = item.get("components") else { return Some(plain) };
    let mut stack = crate::menu::Stack::from_raw(&plain);
    let enchantments: Vec<(i32, i32)> = ["minecraft:enchantments", "minecraft:stored_enchantments"]
        .iter()
        .filter_map(|key| match components.get(key) {
            Some(Tag::Compound(list)) => Some(list),
            _ => None,
        })
        .flatten()
        .filter_map(|(name, level)| Some((crate::enchant::named(name)?.id, level.as_int()?)))
        .collect();
    stack = crate::enchant::apply(&stack, &enchantments);
    if let Some(damage) = components.get("minecraft:damage").and_then(Tag::as_int).filter(|d| *d > 0) {
        stack = crate::enchant::with_damage(&stack, damage as u32);
    }
    // A name may be plain text or a text component; only its text is kept.
    let called = match components.get("minecraft:custom_name") {
        Some(Tag::String(s)) => Some(s.clone()),
        Some(t) => t.get("text").and_then(Tag::as_str).map(str::to_owned),
        None => None,
    };
    if let Some(called) = called {
        stack = crate::enchant::with_name(&stack, Some(&called));
    }
    if let Some(cost) = components.get("minecraft:repair_cost").and_then(Tag::as_int).filter(|c| *c > 0) {
        stack = crate::enchant::with_repair_cost(&stack, cost);
    }
    Some(stack.to_raw())
}

fn item_names() -> &'static [&'static str] {
    static NAMES: std::sync::OnceLock<Vec<&'static str>> = std::sync::OnceLock::new();
    NAMES.get_or_init(|| include_str!("../data/items.txt").lines().collect())
}

/// Where the game keeps a slot of the player's inventory window.
fn inventory_slot(network: u8) -> Option<u8> {
    Some(match network {
        36..=44 => network - 36,
        9..=35 => network,
        5..=8 => 108 - network, // head 103 .. boots 100
        45 => 150,              // off hand, -106
        _ => return None,
    })
}

fn network_slot(inventory: i32) -> Option<u8> {
    Some(match inventory {
        0..=8 => inventory as u8 + 36,
        9..=35 => inventory as u8,
        100..=103 => (108 - inventory) as u8,
        -106 => 45,
        _ => return None,
    })
}

fn read_varint(bytes: &[u8], at: &mut usize) -> Option<i32> {
    let (mut value, mut shift) = (0u32, 0);
    loop {
        let b = *bytes.get(*at)?;
        *at += 1;
        value |= u32::from(b & 0x7F) << shift;
        if b & 0x80 == 0 {
            return Some(value as i32);
        }
        shift += 7;
        if shift > 28 {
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

/// The item id and count of a stack as the client writes it.
fn parse_stack(stack: &[u8]) -> Option<(u32, i32)> {
    let mut at = 0;
    let count = read_varint(stack, &mut at)?;
    if count <= 0 {
        return None;
    }
    Some((read_varint(stack, &mut at)? as u32, count))
}

fn build_stack(id: u32, count: i32) -> Vec<u8> {
    let mut out = Vec::new();
    write_varint(&mut out, count.max(1) as u32);
    write_varint(&mut out, id);
    out.extend_from_slice(&[0, 0]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> PlayerData {
        PlayerData { position: (12.5, 70.0, -3.25), yaw: 90.0, pitch: -10.0, game_mode: 0, respawn_forced: false, xp: 0, slots: vec![(36, vec![1, 1, 0, 0]), (44, vec![64, 0xB2, 0x01, 1, 0, 0x05, 0xFF, 0xFF])], bed: None, world_seed: Some(42), dim: 0 }
    }

    #[test]
    fn a_creative_stack_saved_as_the_game_sent_it_is_put_right_on_loading() {
        // An enchanted, worn diamond pickaxe picked in creative and saved by an earlier
        // version: each component's value still has its length in front (01, 03).
        let sent = vec![0x01, 0xB3, 0x08, 0x02, 0x00, 0x03, 0x01, 0x1E, 0x0D, 0x03, 0x01, 0x08, 0x05];
        let mut data = sample();
        data.slots = vec![(37, sent)];
        let Tag::Compound(mut items) = data.to_nbt(Uuid::nil()) else { panic!() };
        items.retain(|(k, _)| k != "TitanStacks");
        let loaded = PlayerData::from_nbt(&Tag::Compound(items)).unwrap();
        assert_eq!(loaded.slots, [(37, vec![0x01, 0xB3, 0x08, 0x02, 0x00, 0x03, 0x1E, 0x0D, 0x01, 0x08, 0x05])]);
        // Saved now, it is kept as it is.
        let again = PlayerData::from_nbt(&loaded.to_nbt(Uuid::nil())).unwrap();
        assert_eq!(again.slots, loaded.slots);
    }

    #[test]
    fn data_survives_a_round_trip() {
        let data = sample();
        assert_eq!(PlayerData::decode(&data.encode()), Some(data));
    }

    #[test]
    fn damaged_files_are_ignored() {
        let bytes = sample().encode();
        assert_eq!(PlayerData::decode(&bytes[..bytes.len() - 1]), None);
        assert_eq!(PlayerData::decode(b"nope"), None);
        let mut bad = bytes.clone();
        bad[4..12].copy_from_slice(&f64::NAN.to_le_bytes());
        assert_eq!(PlayerData::decode(&bad), None);
    }

    #[test]
    fn the_game_format_round_trips_with_names_and_counts() {
        // Stone (id 1) x 1 in hotbar slot 0, and a stack with components kept as written.
        let mut data = sample();
        data.slots = vec![(36, build_stack(1, 1)), (44, vec![64, 0xB2, 0x01, 1, 0, 0x05, 0xFF, 0xFF]), (5, build_stack(1, 1)), (45, build_stack(2, 7))];
        // And a bed slept in, which is where the player comes back to.
        data.bed = Some((10, 64, -3));
        let tag = data.to_nbt(Uuid::from_u128(7));
        let item = &tag.get("Inventory").unwrap().as_list().unwrap()[0];
        assert_eq!(item.get("id").and_then(Tag::as_str), Some("minecraft:stone"));
        assert_eq!(item.get("Slot"), Some(&Tag::Byte(0)));
        let back = PlayerData::from_nbt(&nbt::read_root(&nbt::write_root(&tag)).unwrap()).unwrap();
        assert_eq!(back, data);
        // A file written by another server has no raw bytes; the stack is rebuilt from name and count.
        let mut plain = tag.clone();
        if let Tag::Compound(items) = &mut plain {
            for (k, v) in items.iter_mut() {
                if k == "Inventory" {
                    if let Tag::List(list) = v {
                        for entry in list {
                            if let Tag::Compound(fields) = entry {
                                fields.retain(|(k, _)| k != "titan_stack");
                            }
                        }
                    }
                }
            }
        }
        let rebuilt = PlayerData::from_nbt(&plain).unwrap();
        assert_eq!(rebuilt.slots[0], (36, build_stack(1, 1)));
        assert_eq!(rebuilt.slots[3], (45, build_stack(2, 7)));
    }

    #[test]
    fn enchantments_damage_and_names_are_written_for_the_game_and_read_back_without_titans_copy() {
        use crate::menu::Stack;
        let item = |name: &str| crate::drops::item_named(name).unwrap();
        let ench = |name: &str| crate::enchant::named(name).unwrap().id;
        let sword = crate::enchant::apply(&Stack::new(item("diamond_sword"), 1), &[(ench("sharpness"), 5), (ench("unbreaking"), 3)]);
        let sword = crate::enchant::with_repair_cost(&crate::enchant::with_name(&crate::enchant::with_damage(&sword, 10), Some("Edge")), 3);
        let book = crate::enchant::apply(&Stack::new(item("book"), 1), &[(ench("mending"), 1)]);
        let mut written = Vec::new();
        for (slot, stack) in [(0, &sword), (1, &book)] {
            let Some(Tag::Compound(mut fields)) = item_tag(slot, &stack.to_raw()) else { panic!() };
            // As Paper or the game would save it: Titan's own copy gone.
            fields.retain(|(k, _)| k != "titan_stack");
            let tag = Tag::Compound(fields);
            let back = Stack::from_raw(&item_from_tag(&tag).unwrap());
            assert_eq!(back.item, stack.item);
            assert_eq!(crate::enchant::of(&back), crate::enchant::of(stack));
            assert_eq!((crate::enchant::damage(&back), crate::enchant::name(&back), crate::enchant::repair_cost(&back)), (crate::enchant::damage(stack), crate::enchant::name(stack), crate::enchant::repair_cost(stack)));
            written.push(tag);
        }
        assert!(written[1].get("components").and_then(|c| c.get("minecraft:stored_enchantments")).is_some(), "a book's are stored");
        // For checking with the game's own reader.
        if let Ok(path) = std::env::var("TITAN_ITEMS_OUT") {
            std::fs::write(path, nbt::write_root(&Tag::Compound(vec![("Items".to_owned(), Tag::List(written))]))).unwrap();
        }
    }

    #[test]
    fn saving_and_loading_use_the_players_file() {
        let dir = std::env::temp_dir().join(format!("titan-pd-{}", std::process::id()));
        let id = Uuid::from_u128(7);
        sample().save(&dir, id).unwrap();
        assert_eq!(PlayerData::load(&dir, id), Some(sample()));
        assert_eq!(PlayerData::load(&dir, Uuid::from_u128(8)), None);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// Writes a sample for the game's own reader to check.
    #[test]
    #[ignore = "writes /tmp/mca/player.dat for an external check"]
    fn write_sample_for_the_game() {
        let mut data = sample();
        data.slots = vec![(36, build_stack(1, 1)), (37, build_stack(2, 5)), (5, build_stack(3, 1)), (45, build_stack(4, 7)), (20, build_stack(100, 64))];
        std::fs::create_dir_all("/tmp/mca").unwrap();
        std::fs::write("/tmp/mca/player.dat", nbt::gzip(&nbt::write_root(&data.to_nbt(Uuid::from_u128(7))))).unwrap();
    }
}
