//! Generated chunks kept on disk, so a chunk is made only once.
//!
//! Making a chunk with the game's generator takes tens of milliseconds of
//! work; reading it back takes a fraction of one. Without this, every chunk a
//! player sees is made again whenever it has dropped out of memory: when the
//! server was empty, or after the player wandered off and came back.
//!
//! Each dimension has one file, `generated.bin`, in its folder: a header
//! naming the generator (a fingerprint of its code and data), the world's
//! seed and kind, then one record per chunk, appended as chunks are made:
//!
//! ```text
//! x, z      i32, i32
//! kind      u8: 0 the blocks, 1 the biomes
//! length    u32 (of what follows)
//! blocks    zlib-compressed: 24 x (0 state u16 | 1 bits u8, n u16, n x u16, packed | 2 4096 x u16)
//! biomes    zlib-compressed: 24 x (n u16, n x i32, then 4096 x u8 indexes if n > 1)
//! ```
//!
//! Where the chunks start is read once when the world opens. Chunks players
//! edit are kept in the world's own files as before; this only spares making
//! the ones nobody changed. It stops growing at `generated_cache_mb`.

use std::collections::HashMap;
use std::fs::{File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::Path;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

use crate::section::{SECTION_VOLUME, Section};
use crate::world::section_count;

const MAGIC: &[u8; 8] = b"TITANGC2";
/// What a record holds.
const BLOCKS: u8 = 0;
const BIOMES: u8 = 1;

/// How large the files may grow, in bytes, for every dimension together (0 turns it off).
static LIMIT: AtomicU64 = AtomicU64::new(256 << 20);
static USED: AtomicU64 = AtomicU64::new(0);

/// Sets the limit from the settings (`generated_cache_mb`).
pub fn set_limit_mb(mb: u64) {
    LIMIT.store(mb << 20, Ordering::Relaxed);
}

/// Where each record's data starts and how long it is, by chunk and kind.
type Index = HashMap<((i32, i32), u8), (u64, u32)>;

pub struct GenStore {
    file: Mutex<File>,
    index: Mutex<Index>,
}

/// The fingerprint of everything that decides what a chunk looks like.
fn header(kind: &str, seed: u64) -> Vec<u8> {
    let mut out = MAGIC.to_vec();
    let mut id = format!("{} {kind} {seed}", env!("TITAN_GENERATOR_ID"));
    // Worlds that reach further than the game's own have more sections to a chunk.
    if (crate::world::low_y(), section_count()) != (-64, 24) {
        id.push_str(&format!(" {} {}", crate::world::low_y(), section_count()));
    }
    out.extend_from_slice(&(id.len() as u32).to_le_bytes());
    out.extend_from_slice(id.as_bytes());
    out
}

impl GenStore {
    /// Opens (or starts) the store in `dir` for a world of this kind and seed.
    /// A store from another generator or world is started afresh.
    pub fn open(dir: &Path, kind: &str, seed: u64) -> Option<Self> {
        if LIMIT.load(Ordering::Relaxed) == 0 {
            return None;
        }
        let path = dir.join("generated.bin");
        let head = header(kind, seed);
        let mut file = OpenOptions::new().read(true).write(true).create(true).truncate(false).open(&path).ok()?;
        let mut bytes = Vec::new();
        file.read_to_end(&mut bytes).ok()?;
        let mut index = HashMap::new();
        if bytes.len() >= head.len() && bytes[..head.len()] == head[..] {
            let mut at = head.len();
            while at + 13 <= bytes.len() {
                let x = i32::from_le_bytes(bytes[at..at + 4].try_into().ok()?);
                let z = i32::from_le_bytes(bytes[at + 4..at + 8].try_into().ok()?);
                let kind = bytes[at + 8];
                let len = u32::from_le_bytes(bytes[at + 9..at + 13].try_into().ok()?);
                if at + 13 + len as usize > bytes.len() {
                    break; // cut short (the server stopped while writing): the rest is ignored
                }
                index.insert(((x, z), kind), ((at + 13) as u64, len));
                at += 13 + len as usize;
            }
            file.set_len(at as u64).ok()?;
            USED.fetch_add(at as u64, Ordering::Relaxed);
        } else {
            file.set_len(0).ok()?;
            file.write_all(&head).ok()?;
        }
        file.seek(SeekFrom::End(0)).ok()?;
        Some(Self { file: Mutex::new(file), index: Mutex::new(index) })
    }

    /// The chunk's blocks, if they were kept. `state_count` guards against damage.
    pub fn get(&self, key: (i32, i32), state_count: u32) -> Option<Vec<Section>> {
        decode(&self.read(key, BLOCKS)?, state_count)
    }

    /// The chunk's biomes (each block's, by section), if they were kept.
    pub fn biomes(&self, key: (i32, i32)) -> Option<Vec<Vec<i32>>> {
        decode_biomes(&self.read(key, BIOMES)?)
    }

    fn read(&self, key: (i32, i32), kind: u8) -> Option<Vec<u8>> {
        let (offset, len) = *self.index.lock().unwrap_or_else(|e| e.into_inner()).get(&(key, kind))?;
        let mut compressed = vec![0u8; len as usize];
        {
            let mut file = self.file.lock().unwrap_or_else(|e| e.into_inner());
            file.seek(SeekFrom::Start(offset)).ok()?;
            file.read_exact(&mut compressed).ok()?;
            file.seek(SeekFrom::End(0)).ok()?;
        }
        // A chunk's record decompresses to at most a few hundred kilobytes
        // (24 sections of raw blocks). Refuse anything past that, so a damaged
        // or planted generated.bin cannot blow up memory on load.
        const MAX_RAW: usize = 1024 * 1024;
        let mut raw = Vec::new();
        flate2::read::ZlibDecoder::new(&compressed[..])
            .take(MAX_RAW as u64 + 1)
            .read_to_end(&mut raw)
            .ok()?;
        if raw.len() > MAX_RAW { return None; }
        Some(raw)
    }

    /// Keeps a chunk just made (unless the files have reached their limit).
    pub fn put(&self, key: (i32, i32), sections: &[Section]) {
        self.write(key, BLOCKS, &encode(sections));
    }

    /// Keeps a chunk's biomes.
    pub fn put_biomes(&self, key: (i32, i32), biomes: &[Vec<i32>]) {
        self.write(key, BIOMES, &encode_biomes(biomes));
    }

    fn write(&self, key: (i32, i32), kind: u8, raw: &[u8]) {
        if self.index.lock().unwrap_or_else(|e| e.into_inner()).contains_key(&(key, kind)) {
            return;
        }
        let mut e = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::new(6));
        if e.write_all(raw).is_err() {
            return;
        }
        let Ok(compressed) = e.finish() else { return };
        let size = 13 + compressed.len() as u64;
        if USED.load(Ordering::Relaxed) + size > LIMIT.load(Ordering::Relaxed) {
            return;
        }
        let mut file = self.file.lock().unwrap_or_else(|e| e.into_inner());
        let Ok(at) = file.seek(SeekFrom::End(0)) else { return };
        let mut record = Vec::with_capacity(size as usize);
        record.extend_from_slice(&key.0.to_le_bytes());
        record.extend_from_slice(&key.1.to_le_bytes());
        record.push(kind);
        record.extend_from_slice(&(compressed.len() as u32).to_le_bytes());
        record.extend_from_slice(&compressed);
        if file.write_all(&record).is_ok() {
            USED.fetch_add(size, Ordering::Relaxed);
            self.index.lock().unwrap_or_else(|e| e.into_inner()).insert((key, kind), (at + 13, compressed.len() as u32));
        }
    }
}

fn encode(sections: &[Section]) -> Vec<u8> {
    let mut out = Vec::with_capacity(16 * 1024);
    for section in sections {
        let section = match section {
            Section::Uniform(_) => section.clone(),
            other => other.compacted(),
        };
        if let Some((bits, palette, packed)) = section.palette_parts() {
            out.push(1);
            out.push(bits);
            out.extend_from_slice(&(palette.len() as u16).to_le_bytes());
            for state in palette {
                out.extend_from_slice(&state.to_le_bytes());
            }
            out.extend_from_slice(&packed);
            continue;
        }
        match &section {
            Section::Uniform(state) => {
                out.push(0);
                out.extend_from_slice(&state.to_le_bytes());
            }
            _ => {
                out.push(2);
                for state in section.to_dense().iter() {
                    out.extend_from_slice(&state.to_le_bytes());
                }
            }
        }
    }
    out
}

pub fn encode_biomes(biomes: &[Vec<i32>]) -> Vec<u8> {
    let mut out = Vec::new();
    for section in biomes {
        let mut palette: Vec<i32> = Vec::new();
        for b in section {
            if !palette.contains(b) {
                palette.push(*b);
            }
        }
        // More than 256 kinds in a section cannot happen (there are fewer biomes); keep the first.
        palette.truncate(256);
        out.extend_from_slice(&(palette.len() as u16).to_le_bytes());
        for b in &palette {
            out.extend_from_slice(&b.to_le_bytes());
        }
        if palette.len() > 1 {
            out.extend(section.iter().map(|b| palette.iter().position(|p| p == b).unwrap_or(0) as u8));
        }
    }
    out
}

pub fn decode_biomes(bytes: &[u8]) -> Option<Vec<Vec<i32>>> {
    let mut at = 0;
    let mut out = Vec::with_capacity(section_count());
    for _ in 0..section_count() {
        let n = usize::from(u16::from_le_bytes(bytes.get(at..at + 2)?.try_into().ok()?));
        at += 2;
        let palette: Vec<i32> = bytes.get(at..at + 4 * n)?.chunks_exact(4).map(|c| i32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect();
        at += 4 * n;
        if n == 1 {
            out.push(vec![palette[0]; SECTION_VOLUME]);
        } else {
            let indexes = bytes.get(at..at + SECTION_VOLUME)?;
            at += SECTION_VOLUME;
            out.push(indexes.iter().map(|&i| palette.get(usize::from(i)).copied().unwrap_or(0)).collect());
        }
    }
    Some(out)
}

fn decode(bytes: &[u8], state_count: u32) -> Option<Vec<Section>> {
    let mut at = 0;
    let mut take = |n: usize| -> Option<&[u8]> {
        let part = bytes.get(at..at + n)?;
        at += n;
        Some(part)
    };
    let known = |s: u16| u32::from(s) < state_count;
    let mut out = Vec::with_capacity(section_count());
    for _ in 0..section_count() {
        let u16_at = |b: &[u8]| u16::from_le_bytes([b[0], b[1]]);
        out.push(match take(1)?[0] {
            0 => {
                let state = u16_at(take(2)?);
                known(state).then_some(Section::Uniform(state))?
            }
            1 => {
                let bits = take(1)?[0];
                let n = usize::from(u16_at(take(2)?));
                let palette: Vec<u16> = take(n * 2)?.chunks_exact(2).map(u16_at).collect();
                if !palette.iter().all(|s| known(*s)) {
                    return None;
                }
                Section::from_palette_parts(bits, palette, take(SECTION_VOLUME * usize::from(bits) / 8)?)?
            }
            2 => {
                let states: Vec<u16> = take(SECTION_VOLUME * 2)?.chunks_exact(2).map(u16_at).collect();
                if !states.iter().all(|s| known(*s)) {
                    return None;
                }
                Section::from_states(&states.try_into().ok()?)
            }
            _ => return None,
        });
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chunks_are_kept_and_read_back_and_another_generator_starts_afresh() {
        let dir = std::env::temp_dir().join(format!("titan-genstore-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut states = [0u16; SECTION_VOLUME];
        for (i, s) in states.iter_mut().enumerate() {
            *s = (i % 7) as u16 + 1;
        }
        let mut sections = vec![Section::Uniform(0); section_count()];
        sections[3] = Section::from_states(&states);
        sections[5] = Section::Uniform(9);
        {
            let store = GenStore::open(&dir, "vanilla", 42).unwrap();
            assert!(store.get((1, 2), 100).is_none());
            store.put((1, 2), &sections);
            store.put((-3, 7), &sections);
            let back = store.get((1, 2), 100).unwrap();
            assert_eq!(back[3].to_dense(), sections[3].to_dense());
        }
        // Opened again: still there.
        let store = GenStore::open(&dir, "vanilla", 42).unwrap();
        let back = store.get((-3, 7), 100).unwrap();
        assert_eq!(back[5].to_dense(), sections[5].to_dense());
        assert_eq!(back[3].to_dense(), sections[3].to_dense());
        let mut biomes = vec![vec![7; SECTION_VOLUME]; section_count()];
        biomes[2][5] = 9;
        store.put_biomes((-3, 7), &biomes);
        assert_eq!(store.biomes((-3, 7)), Some(biomes));
        drop(store);
        // Another seed: gone.
        let store = GenStore::open(&dir, "vanilla", 43).unwrap();
        assert!(store.get((1, 2), 100).is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
