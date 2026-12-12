//! Saving edited chunks to disk.
//!
//! Only chunks that players have changed are stored; every other chunk is
//! generated again on demand. Chunks are grouped into regions of 32 by 32, one
//! file per region, so saving after a few edits rewrites only a small file.
//!
//! # File format (version 1)
//!
//! All integers are little-endian.
//!
//! ```text
//! "TITANRG1"                      8 bytes, magic and version
//! chunk count                     u32
//! per chunk:
//!   x, z                          i32, i32 (chunk coordinates)
//!   24 sections, each:
//!     0, state                    u16: every block is this state
//!     1, bits, n, palette, data   bits u8 (1-8), n u16, n x u16 states,
//!                                 then 4096 x `bits` bits, packed least
//!                                 significant bit first
//!     2, states                   4096 x u16: one state per block
//! checksum                        u64, FNV-1a of everything before it
//! ```
//!
//! Block order inside a section is `y << 8 | z << 4 | x`.

use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use tracing::warn;

use crate::world::{SECTION_VOLUME, SECTIONS, Section};

const MAGIC: &[u8; 8] = b"TITANRG1";
/// The region a chunk belongs to: regions are 32 by 32 chunks.
pub fn region_of(chunk_x: i32, chunk_z: i32) -> (i32, i32) {
    (chunk_x >> 5, chunk_z >> 5)
}

fn fnv1a(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |hash, b| (hash ^ u64::from(*b)).wrapping_mul(0x100_0000_01b3))
}

#[derive(Debug, PartialEq, Eq)]
pub struct FormatError(pub String);

impl std::fmt::Display for FormatError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

/// A chunk read from disk: its coordinates and its 24 sections.
pub type LoadedChunk = ((i32, i32), Vec<Section>);

/// Serialises chunks, given as `(x, z, sections)`.
pub fn encode_region(chunks: &[(i32, i32, &[Section])]) -> Vec<u8> {
    let mut out = Vec::with_capacity(64 + chunks.len() * 256);
    out.extend_from_slice(MAGIC);
    out.extend_from_slice(&(chunks.len() as u32).to_le_bytes());
    for (x, z, sections) in chunks {
        out.extend_from_slice(&x.to_le_bytes());
        out.extend_from_slice(&z.to_le_bytes());
        for section in *sections {
            encode_section(&mut out, section);
        }
    }
    let checksum = fnv1a(&out);
    out.extend_from_slice(&checksum.to_le_bytes());
    out
}

fn encode_section(out: &mut Vec<u8>, section: &Section) {
    let blocks = match section {
        Section::Uniform(state) => {
            out.push(0);
            out.extend_from_slice(&state.to_le_bytes());
            return;
        }
        Section::Blocks(blocks) => blocks,
    };
    let mut palette: Vec<u16> = Vec::new();
    for state in blocks.iter() {
        if !palette.contains(state) {
            palette.push(*state);
            if palette.len() > 256 {
                break;
            }
        }
    }
    match palette.len() {
        1 => {
            out.push(0);
            out.extend_from_slice(&palette[0].to_le_bytes());
        }
        2..=256 => {
            let bits = (usize::BITS - (palette.len() - 1).leading_zeros()).max(1) as usize;
            out.push(1);
            out.push(bits as u8);
            out.extend_from_slice(&(palette.len() as u16).to_le_bytes());
            for state in &palette {
                out.extend_from_slice(&state.to_le_bytes());
            }
            let mut packed = vec![0u8; SECTION_VOLUME * bits / 8];
            for (i, state) in blocks.iter().enumerate() {
                let index = palette.iter().position(|s| s == state).expect("in palette") as u32;
                for bit in 0..bits {
                    if index >> bit & 1 == 1 {
                        let position = i * bits + bit;
                        packed[position / 8] |= 1 << (position % 8);
                    }
                }
            }
            out.extend_from_slice(&packed);
        }
        _ => {
            out.push(2);
            for state in blocks.iter() {
                out.extend_from_slice(&state.to_le_bytes());
            }
        }
    }
}

struct Cursor<'a>(&'a [u8]);

impl<'a> Cursor<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8], FormatError> {
        if self.0.len() < n {
            return Err(FormatError("file ends early".into()));
        }
        let (head, tail) = self.0.split_at(n);
        self.0 = tail;
        Ok(head)
    }

    fn u8(&mut self) -> Result<u8, FormatError> {
        Ok(self.take(1)?[0])
    }

    fn u16(&mut self) -> Result<u16, FormatError> {
        Ok(u16::from_le_bytes(self.take(2)?.try_into().expect("two bytes")))
    }

    fn i32(&mut self) -> Result<i32, FormatError> {
        Ok(i32::from_le_bytes(self.take(4)?.try_into().expect("four bytes")))
    }
}

/// Parses a region file, rejecting anything that is not exactly what
/// [`encode_region`] writes. `state_count` is the number of block states.
pub fn decode_region(
    bytes: &[u8],
    state_count: u32,
) -> Result<Vec<LoadedChunk>, FormatError> {
    if bytes.len() < MAGIC.len() + 4 + 8 {
        return Err(FormatError("file is too short".into()));
    }
    let (body, tail) = bytes.split_at(bytes.len() - 8);
    if fnv1a(body) != u64::from_le_bytes(tail.try_into().expect("eight bytes")) {
        return Err(FormatError("checksum does not match".into()));
    }
    let mut r = Cursor(body);
    if r.take(8)? != MAGIC {
        return Err(FormatError("not a Titan region file, or an unknown version".into()));
    }
    let count = u32::from_le_bytes(r.take(4)?.try_into().expect("four bytes"));
    let known = |state: u16| u32::from(state) < state_count;

    let mut chunks = Vec::new();
    for _ in 0..count {
        let (x, z) = (r.i32()?, r.i32()?);
        let mut sections = Vec::with_capacity(SECTIONS);
        for _ in 0..SECTIONS {
            sections.push(match r.u8()? {
                0 => {
                    let state = r.u16()?;
                    if !known(state) {
                        return Err(FormatError(format!("unknown block state {state}")));
                    }
                    Section::Uniform(state)
                }
                1 => {
                    let bits = usize::from(r.u8()?);
                    let len = usize::from(r.u16()?);
                    if !(1..=8).contains(&bits) || len < 2 || len > 1 << bits {
                        return Err(FormatError(format!("bad palette: {len} entries at {bits} bits")));
                    }
                    let palette: Vec<u16> = (0..len).map(|_| r.u16()).collect::<Result<_, _>>()?;
                    if let Some(bad) = palette.iter().find(|s| !known(**s)) {
                        return Err(FormatError(format!("unknown block state {bad}")));
                    }
                    let packed = r.take(SECTION_VOLUME * bits / 8)?;
                    let mut blocks = Box::new([0u16; SECTION_VOLUME]);
                    for (i, block) in blocks.iter_mut().enumerate() {
                        let mut index = 0usize;
                        for bit in 0..bits {
                            let position = i * bits + bit;
                            index |= usize::from(packed[position / 8] >> (position % 8) & 1) << bit;
                        }
                        *block = *palette
                            .get(index)
                            .ok_or_else(|| FormatError("palette index out of range".into()))?;
                    }
                    Section::Blocks(blocks)
                }
                2 => {
                    let mut blocks = Box::new([0u16; SECTION_VOLUME]);
                    for block in blocks.iter_mut() {
                        *block = r.u16()?;
                        if !known(*block) {
                            return Err(FormatError(format!("unknown block state {block}")));
                        }
                    }
                    Section::Blocks(blocks)
                }
                other => return Err(FormatError(format!("unknown section kind {other}"))),
            });
        }
        chunks.push(((x, z), sections));
    }
    if !r.0.is_empty() {
        return Err(FormatError(format!("{} unexpected bytes after the last chunk", r.0.len())));
    }
    Ok(chunks)
}

/// A directory of region files.
pub struct Storage {
    dir: PathBuf,
}

fn file_name((rx, rz): (i32, i32)) -> String {
    format!("r.{rx}.{rz}.titan")
}

fn parse_file_name(name: &str) -> Option<(i32, i32)> {
    let rest = name.strip_prefix("r.")?.strip_suffix(".titan")?;
    let (rx, rz) = rest.split_once('.')?;
    Some((rx.parse().ok()?, rz.parse().ok()?))
}

impl Storage {
    /// Opens (creating if needed) a world directory.
    pub fn open(dir: &Path) -> io::Result<Self> {
        fs::create_dir_all(dir)?;
        Ok(Self { dir: dir.to_owned() })
    }

    /// Loads every saved chunk.
    ///
    /// A region file that cannot be read is renamed with a `.corrupt` suffix
    /// and skipped, so that one bad file never stops the server or gets
    /// overwritten by the next save.
    pub fn load_all(&self, state_count: u32) -> io::Result<Vec<LoadedChunk>> {
        let mut chunks = Vec::new();
        for entry in fs::read_dir(&self.dir)? {
            let path = entry?.path();
            let Some(name) = path.file_name().and_then(|n| n.to_str()) else { continue };
            if name.ends_with(".tmp") {
                // Left behind by a crash in the middle of a save; the real file is intact.
                let _ = fs::remove_file(&path);
                continue;
            }
            let Some((rx, rz)) = parse_file_name(name) else { continue };
            let loaded = fs::read(&path).map_err(|e| FormatError(e.to_string())).and_then(|bytes| {
                let chunks = decode_region(&bytes, state_count)?;
                match chunks.iter().find(|((x, z), _)| region_of(*x, *z) != (rx, rz)) {
                    Some(((x, z), _)) => Err(FormatError(format!("chunk {x},{z} is in the wrong region"))),
                    None => Ok(chunks),
                }
            });
            match loaded {
                Ok(found) => chunks.extend(found),
                Err(err) => {
                    let aside = path.with_extension("titan.corrupt");
                    warn!(file = %path.display(), %err, aside = %aside.display(), "cannot read region file; setting it aside");
                    fs::rename(&path, &aside)?;
                }
            }
        }
        Ok(chunks)
    }

    /// Writes a region file atomically: to a temporary file, flushed to disk,
    /// then renamed over the old one, so a crash leaves either the old or the
    /// new file, never half of one.
    pub fn write(&self, region: (i32, i32), bytes: &[u8]) -> io::Result<()> {
        let path = self.dir.join(file_name(region));
        let tmp = path.with_extension("titan.tmp");
        let mut file = fs::File::create(&tmp)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        drop(file);
        fs::rename(&tmp, &path)
    }

    /// Deletes a region file, if it exists.
    pub fn remove(&self, region: (i32, i32)) -> io::Result<()> {
        match fs::remove_file(self.dir.join(file_name(region))) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
            other => other,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("titan-test-{}-{tag}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        dir
    }

    fn sample_sections() -> Vec<Section> {
        let mut sections = vec![Section::Uniform(0); SECTIONS];
        // Two states: a one-bit palette.
        let mut two = Box::new([0u16; SECTION_VOLUME]);
        two[5] = 1;
        two[4095] = 1;
        sections[0] = Section::Blocks(two);
        // Seventeen states: five bits.
        let mut many = Box::new([1u16; SECTION_VOLUME]);
        for i in 0..16 {
            many[i * 100] = 100 + i as u16;
        }
        sections[1] = Section::Blocks(many);
        // More than 256 states: stored raw.
        let mut raw = Box::new([0u16; SECTION_VOLUME]);
        for (i, b) in raw.iter_mut().enumerate() {
            *b = (i % 400) as u16 + 1;
        }
        sections[2] = Section::Blocks(raw);
        sections[3] = Section::Uniform(9);
        // A "blocks" section whose blocks are all the same collapses to uniform.
        sections[4] = Section::Blocks(Box::new([7u16; SECTION_VOLUME]));
        sections
    }

    fn same(a: &Section, b: &Section) -> bool {
        (0..SECTION_VOLUME).all(|i| a.get(i) == b.get(i))
    }

    #[test]
    fn regions_round_trip_every_section_kind() {
        let a = sample_sections();
        let b = vec![Section::Uniform(3); SECTIONS];
        let bytes = encode_region(&[(-3, 40, &a), (7, 0, &b)]);
        let chunks = decode_region(&bytes, 35_723).unwrap();
        assert_eq!(chunks.len(), 2);
        assert_eq!(chunks[0].0, (-3, 40));
        assert_eq!(chunks[1].0, (7, 0));
        for (original, loaded) in a.iter().zip(&chunks[0].1) {
            assert!(same(original, loaded));
        }
        assert!(matches!(chunks[1].1[0], Section::Uniform(3)));
        assert!(matches!(chunks[0].1[4], Section::Uniform(7)), "an all-equal section is stored as one value");
    }

    #[test]
    fn storage_is_compact() {
        let mut sections = vec![Section::Uniform(0); SECTIONS];
        let mut ground = Box::new([0u16; SECTION_VOLUME]);
        for (i, b) in ground.iter_mut().enumerate() {
            *b = if i < 256 { 88 } else if i < 768 { 10 } else if i < 1024 { 9 } else { 0 };
        }
        sections[0] = Section::Blocks(ground);
        let bytes = encode_region(&[(0, 0, &sections)]);
        // Four states need two bits per block: 1 KiB, not the 8 KiB it takes in memory.
        assert!(bytes.len() < 1200, "{} bytes", bytes.len());
    }

    #[test]
    fn damaged_files_are_rejected_not_trusted() {
        let sections = sample_sections();
        let good = encode_region(&[(0, 0, &sections)]);
        assert!(decode_region(&good, 35_723).is_ok());

        // Any flipped bit fails the checksum.
        for position in [0, 9, 100, good.len() / 2, good.len() - 1] {
            let mut bad = good.clone();
            bad[position] ^= 1;
            assert!(decode_region(&bad, 35_723).is_err(), "bit flip at {position}");
        }
        // Truncation, and nonsense, too.
        assert!(decode_region(&good[..good.len() - 20], 35_723).is_err());
        assert!(decode_region(&[], 35_723).is_err());
        assert!(decode_region(b"not a region file at all, just text", 35_723).is_err());

        // A well-formed file that names a block state that does not exist.
        let unknown = encode_region(&[(0, 0, &sample_sections())]);
        assert!(decode_region(&unknown, 50).is_err(), "states above the count are refused");
    }

    #[test]
    fn a_wrong_version_is_refused() {
        let mut bytes = encode_region(&[(0, 0, &sample_sections())]);
        bytes[7] = b'2'; // "TITANRG2"
        let len = bytes.len();
        let checksum = fnv1a(&bytes[..len - 8]);
        bytes[len - 8..].copy_from_slice(&checksum.to_le_bytes());
        let err = decode_region(&bytes, 35_723).unwrap_err();
        assert!(err.0.contains("version"), "{err}");
    }

    #[test]
    fn region_coordinates_floor_correctly() {
        assert_eq!(region_of(0, 0), (0, 0));
        assert_eq!(region_of(31, 31), (0, 0));
        assert_eq!(region_of(32, -1), (1, -1));
        assert_eq!(region_of(-1, -32), (-1, -1));
        assert_eq!(region_of(-33, 64), (-2, 2));
        assert_eq!(parse_file_name(&file_name((-2, 5))), Some((-2, 5)));
        assert_eq!(parse_file_name("level.dat"), None);
        assert_eq!(parse_file_name("r.1.titan"), None);
    }

    #[test]
    fn writes_are_atomic_and_leftovers_are_cleaned() {
        let dir = temp_dir("atomic");
        let storage = Storage::open(&dir).unwrap();
        let sections = sample_sections();
        storage.write((0, 0), &encode_region(&[(1, 2, &sections)])).unwrap();
        // Rewriting replaces the file and leaves no temporary behind.
        storage.write((0, 0), &encode_region(&[(1, 2, &sections), (3, 4, &sections)])).unwrap();
        let names: Vec<_> = fs::read_dir(&dir).unwrap().map(|e| e.unwrap().file_name()).collect();
        assert_eq!(names, ["r.0.0.titan"]);
        // A temporary file from a crashed save is removed on the next load.
        fs::write(dir.join("r.0.0.titan.tmp"), b"half a file").unwrap();
        let chunks = storage.load_all(35_723).unwrap();
        assert_eq!(chunks.len(), 2);
        assert!(!dir.join("r.0.0.titan.tmp").exists());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_corrupt_file_is_set_aside_and_the_rest_still_load() {
        let dir = temp_dir("corrupt");
        let storage = Storage::open(&dir).unwrap();
        let sections = sample_sections();
        storage.write((0, 0), &encode_region(&[(1, 2, &sections)])).unwrap();
        storage.write((1, 0), &encode_region(&[(33, 2, &sections)])).unwrap();
        let mut bytes = fs::read(dir.join("r.1.0.titan")).unwrap();
        bytes[20] ^= 0xFF;
        fs::write(dir.join("r.1.0.titan"), bytes).unwrap();
        // A file whose chunks do not belong to its region is just as bad.
        storage.write((5, 5), &encode_region(&[(1, 2, &sections)])).unwrap();

        let chunks = storage.load_all(35_723).unwrap();
        assert_eq!(chunks.len(), 1, "only the intact region loads");
        assert_eq!(chunks[0].0, (1, 2));
        assert!(dir.join("r.1.0.titan.corrupt").exists(), "the damaged file is kept for inspection");
        assert!(dir.join("r.5.5.titan.corrupt").exists());
        assert!(!dir.join("r.1.0.titan").exists());
        // Saving the region again does not clobber the evidence.
        storage.write((1, 0), &encode_region(&[(33, 2, &sections)])).unwrap();
        assert!(dir.join("r.1.0.titan.corrupt").exists());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn removing_a_region_that_is_not_there_is_fine() {
        let dir = temp_dir("remove");
        let storage = Storage::open(&dir).unwrap();
        storage.remove((9, 9)).unwrap();
        storage.write((9, 9), &encode_region(&[])).unwrap();
        storage.remove((9, 9)).unwrap();
        assert!(storage.load_all(100).unwrap().is_empty());
        fs::remove_dir_all(&dir).unwrap();
    }
}
