//! Blocks that carry extra data: signs (their text) and chests (their contents).
//!
//! The data lives beside the world (a small `blockentities.json`), is sent
//! with each chunk, and is sent again to everyone when a sign is edited.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Mutex;

use serde_json::{Value, json};

/// The id of `minecraft:sign` in the `minecraft:block_entity_type` registry.
pub const SIGN_TYPE: i32 = 7;
/// The id of `minecraft:hanging_sign`.
pub const HANGING_SIGN_TYPE: i32 = 8;
/// Slots in a single chest.
pub const CHEST_SLOTS: usize = 27;
/// An empty slot, as the client writes it.
pub const EMPTY: [u8; 1] = [0];
/// The longest line a sign takes.
pub const MAX_LINE: usize = 384;

type Pos = (i32, i32, i32);

/// A block entity as a chunk packet needs it: where, which kind, its tag.
pub type Entry = (Pos, i32, Vec<u8>);

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Sign {
    pub front: [String; 4],
    pub back: [String; 4],
    pub waxed: bool,
    /// A hanging sign rather than a standing or wall one.
    pub hanging: bool,
}

impl Sign {
    /// The block entity type the client knows this sign by.
    pub fn kind(&self) -> i32 {
        if self.hanging { HANGING_SIGN_TYPE } else { SIGN_TYPE }
    }

    /// The sign as the network tag the client reads (an unnamed compound).
    pub fn nbt(&self) -> Vec<u8> {
        fn name(out: &mut Vec<u8>, tag: u8, key: &str) {
            out.push(tag);
            out.extend_from_slice(&(key.len() as u16).to_be_bytes());
            out.extend_from_slice(key.as_bytes());
        }
        fn side(out: &mut Vec<u8>, key: &str, lines: &[String; 4]) {
            name(out, 10, key);
            name(out, 9, "messages");
            out.push(8);
            out.extend_from_slice(&4i32.to_be_bytes());
            for line in lines {
                out.extend_from_slice(&(line.len() as u16).to_be_bytes());
                out.extend_from_slice(line.as_bytes());
            }
            name(out, 8, "color");
            out.extend_from_slice(&5u16.to_be_bytes());
            out.extend_from_slice(b"black");
            name(out, 1, "has_glowing_text");
            out.push(0);
            out.push(0); // end of this side
        }
        let mut out = vec![10];
        side(&mut out, "front_text", &self.front);
        side(&mut out, "back_text", &self.back);
        name(&mut out, 1, "is_waxed");
        out.push(u8::from(self.waxed));
        out.push(0);
        out
    }
}

fn to_hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn from_hex(text: &str) -> Vec<u8> {
    let bytes: Vec<u8> = (0..text.len() / 2).filter_map(|i| u8::from_str_radix(text.get(i * 2..i * 2 + 2)?, 16).ok()).collect();
    if bytes.is_empty() { EMPTY.to_vec() } else { bytes }
}

/// Every block entity of the world.
#[derive(Default)]
pub struct BlockEntities {
    signs: Mutex<BTreeMap<Pos, Sign>>,
    chests: Mutex<BTreeMap<Pos, Vec<Vec<u8>>>>,
    dirty: std::sync::atomic::AtomicBool,
}

impl BlockEntities {
    fn signs(&self) -> std::sync::MutexGuard<'_, BTreeMap<Pos, Sign>> {
        self.signs.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn chests(&self) -> std::sync::MutexGuard<'_, BTreeMap<Pos, Vec<Vec<u8>>>> {
        self.chests.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// An empty chest where one was just placed.
    pub fn create_chest(&self, pos: Pos) {
        self.chests().entry(pos).or_insert_with(|| vec![EMPTY.to_vec(); CHEST_SLOTS]);
        self.dirty.store(true, std::sync::atomic::Ordering::Relaxed);
    }

    /// The 27 stacks of a chest, each as the client writes it.
    pub fn chest(&self, pos: Pos) -> Option<Vec<Vec<u8>>> {
        self.chests().get(&pos).cloned()
    }

    pub fn set_chest(&self, pos: Pos, items: Vec<Vec<u8>>) {
        if items.len() == CHEST_SLOTS {
            if let Some(slot) = self.chests().get_mut(&pos) {
                *slot = items;
                self.dirty.store(true, std::sync::atomic::Ordering::Relaxed);
            }
        }
    }

    pub fn get(&self, pos: Pos) -> Option<Sign> {
        self.signs().get(&pos).cloned()
    }

    /// A blank sign where one was just placed.
    pub fn create(&self, pos: Pos, hanging: bool) {
        self.signs().entry(pos).or_insert_with(|| Sign { hanging, ..Sign::default() });
        self.dirty.store(true, std::sync::atomic::Ordering::Relaxed);
    }

    pub fn remove(&self, pos: Pos) -> bool {
        let gone = self.signs().remove(&pos).is_some() | self.chests().remove(&pos).is_some();
        if gone {
            self.dirty.store(true, std::sync::atomic::Ordering::Relaxed);
        }
        gone
    }

    /// Writes one side of a sign; false if there is no sign or it is waxed.
    pub fn edit(&self, pos: Pos, front: bool, lines: [String; 4]) -> bool {
        let mut signs = self.signs();
        let Some(sign) = signs.get_mut(&pos).filter(|s| !s.waxed) else { return false };
        if front {
            sign.front = lines;
        } else {
            sign.back = lines;
        }
        self.dirty.store(true, std::sync::atomic::Ordering::Relaxed);
        true
    }

    /// What goes with the chunk's packet: each entity's position and tag.
    pub fn in_chunk(&self, chunk: (i32, i32)) -> Vec<Entry> {
        let signs = self.signs();
        let low = (chunk.0 * 16, i32::MIN, chunk.1 * 16);
        let high = (chunk.0 * 16 + 15, i32::MAX, chunk.1 * 16 + 15);
        signs.range(low..=high).filter(|((x, _, z), _)| (low.0..=high.0).contains(x) && (low.2..=high.2).contains(z)).map(|(pos, s)| (*pos, s.kind(), s.nbt())).collect()
    }

    pub fn load(path: &Path) -> Self {
        let this = Self::default();
        let Ok(text) = std::fs::read_to_string(path) else { return this };
        let Ok(root) = serde_json::from_str::<Value>(&text) else { return this };
        // The first version of the file was just the list of signs.
        let (list, chests) = match &root {
            Value::Array(list) => (list.clone(), Vec::new()),
            Value::Object(_) => (root["signs"].as_array().cloned().unwrap_or_default(), root["chests"].as_array().cloned().unwrap_or_default()),
            _ => return this,
        };
        let lines = |v: &Value| -> [String; 4] { std::array::from_fn(|i| v.get(i).and_then(Value::as_str).unwrap_or_default().to_owned()) };
        for entry in list {
            let n = |k: &str| entry[k].as_i64().map(|v| v as i32);
            if let (Some(x), Some(y), Some(z)) = (n("x"), n("y"), n("z")) {
                this.signs().insert((x, y, z), Sign { front: lines(&entry["front"]), back: lines(&entry["back"]), waxed: entry["waxed"].as_bool().unwrap_or(false), hanging: entry["hanging"].as_bool().unwrap_or(false) });
            }
        }
        for entry in chests {
            let n = |k: &str| entry[k].as_i64().map(|v| v as i32);
            if let (Some(x), Some(y), Some(z)) = (n("x"), n("y"), n("z")) {
                let mut items: Vec<Vec<u8>> = entry["items"].as_array().map(|a| a.iter().map(|h| from_hex(h.as_str().unwrap_or(""))).collect()).unwrap_or_default();
                items.resize(CHEST_SLOTS, EMPTY.to_vec());
                this.chests().insert((x, y, z), items);
            }
        }
        this
    }

    /// Writes the file if anything changed since the last time.
    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        if !self.dirty.swap(false, std::sync::atomic::Ordering::Relaxed) {
            return Ok(());
        }
        let signs: Vec<Value> = self.signs().iter().map(|((x, y, z), s)| json!({ "x": x, "y": y, "z": z, "front": s.front, "back": s.back, "waxed": s.waxed, "hanging": s.hanging })).collect();
        let chests: Vec<Value> = self.chests().iter().map(|((x, y, z), items)| json!({ "x": x, "y": y, "z": z, "items": items.iter().map(|i| to_hex(i)).collect::<Vec<_>>() })).collect();
        let text = serde_json::to_string(&json!({ "signs": signs, "chests": chests })).map_err(std::io::Error::other)?;
        let temp = path.with_extension("tmp");
        std::fs::write(&temp, text)?;
        std::fs::rename(temp, path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(lines: [&str; 4]) -> [String; 4] {
        lines.map(str::to_owned)
    }

    #[test]
    fn signs_are_made_edited_and_found_by_chunk() {
        let be = BlockEntities::default();
        be.create((5, 70, -3), false);
        be.create((40, 70, 3), true);
        assert!(be.edit((5, 70, -3), true, text(["Hello", "", "", "x"])));
        assert!(!be.edit((9, 9, 9), true, text(["", "", "", ""])), "no sign there");
        let here = be.in_chunk((0, -1));
        assert_eq!(here.len(), 1);
        assert_eq!(here[0].0, (5, 70, -3));
        assert!(be.in_chunk((1, 0)).is_empty());
        assert_eq!(be.in_chunk((2, 0)).len(), 1);
        assert!(be.remove((5, 70, -3)));
        assert!(!be.remove((5, 70, -3)));
    }

    #[test]
    fn signs_are_kept_in_a_file() {
        let dir = std::env::temp_dir().join(format!("titan-be-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("blockentities.json");
        let be = BlockEntities::default();
        be.create((1, 2, 3), false);
        be.edit((1, 2, 3), false, text(["a", "b", "c", "d"]));
        be.save(&path).unwrap();
        let again = BlockEntities::load(&path);
        assert_eq!(again.get((1, 2, 3)).unwrap().back, text(["a", "b", "c", "d"]));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn the_tag_has_both_sides_and_wax() {
        let tag = Sign { front: text(["Hi", "", "", ""]), ..Sign::default() }.nbt();
        assert_eq!(tag[0], 10);
        assert_eq!(*tag.last().unwrap(), 0);
        let hay = String::from_utf8_lossy(&tag).into_owned();
        for key in ["front_text", "back_text", "is_waxed", "messages", "has_glowing_text"] {
            assert!(hay.contains(key), "{key}");
        }
    }

    #[test]
    fn chests_keep_their_contents_across_saving_and_loading() {
        let dir = std::env::temp_dir().join(format!("titan-chests-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("blockentities.json");
        let entities = BlockEntities::default();
        entities.create_chest((1, 2, 3));
        let mut items = entities.chest((1, 2, 3)).unwrap();
        assert_eq!(items.len(), CHEST_SLOTS);
        items[4] = vec![5, 0x82, 0x01, 0, 0];
        entities.set_chest((1, 2, 3), items.clone());
        entities.save(&path).unwrap();
        let back = BlockEntities::load(&path);
        assert_eq!(back.chest((1, 2, 3)), Some(items));
        assert!(back.remove((1, 2, 3)) && back.chest((1, 2, 3)).is_none());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
