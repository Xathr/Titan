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

use std::collections::HashSet;
use std::fs;
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

use tracing::warn;

use crate::section::{SECTION_VOLUME, Section};

const MAGIC: &[u8; 8] = b"TITANRG1";
/// How many sections a chunk has in them, from 64 below zero up.
const OLD_SECTIONS: usize = 24;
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

/// Titan's older region format, kept to test reading it.
#[cfg(test)]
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

#[cfg(test)]
fn encode_section(out: &mut Vec<u8>, section: &Section) {
    // Unused palette entries are dropped and the narrowest width chosen first.
    let section = section.compacted();
    if let Some((bits, palette, packed)) = section.palette_parts() {
        out.push(1);
        out.push(bits);
        out.extend_from_slice(&(palette.len() as u16).to_le_bytes());
        for state in palette {
            out.extend_from_slice(&state.to_le_bytes());
        }
        out.extend_from_slice(&packed);
        return;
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
        // (These files are from before worlds could reach further than the game's own.)
        let mut sections = Vec::with_capacity(OLD_SECTIONS);
        for _ in 0..OLD_SECTIONS {
            sections.push(match r.u8()? {
                0 => {
                    let state = r.u16()?;
                    if !known(state) {
                        return Err(FormatError(format!("unknown block state {state}")));
                    }
                    Section::Uniform(state)
                }
                1 => {
                    let bits = r.u8()?;
                    let len = usize::from(r.u16()?);
                    if !(1..=8).contains(&bits) || len < 2 || len > 1 << bits {
                        return Err(FormatError(format!("bad palette: {len} entries at {bits} bits")));
                    }
                    let palette: Vec<u16> = (0..len).map(|_| r.u16()).collect::<Result<_, _>>()?;
                    if let Some(bad) = palette.iter().find(|s| !known(**s)) {
                        return Err(FormatError(format!("unknown block state {bad}")));
                    }
                    let packed = r.take(SECTION_VOLUME * usize::from(bits) / 8)?;
                    Section::from_palette_parts(bits, palette, packed)
                        .ok_or_else(|| FormatError("palette index out of range".into()))?
                }
                2 => {
                    let mut blocks = Box::new([0u16; SECTION_VOLUME]);
                    for block in blocks.iter_mut() {
                        *block = r.u16()?;
                        if !known(*block) {
                            return Err(FormatError(format!("unknown block state {block}")));
                        }
                    }
                    Section::from_states(&blocks)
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

/// Whether a save waits until the disk has it (`sync-chunk-writes`).
static WAITS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);

pub fn set_waits(on: bool) {
    WAITS.store(on, std::sync::atomic::Ordering::Relaxed);
}

fn waits() -> bool {
    WAITS.load(std::sync::atomic::Ordering::Relaxed)
}

/// A directory of region files.
pub struct Storage {
    dir: PathBuf,
    /// Where the game's folders of the land are (see [`crate::layout`]).
    land: PathBuf,
}

/// A chunk to write into a region file: where it is, and its data (`None` to take it out).
pub type ChunkWrite = ((i32, i32), Option<Vec<u8>>);

fn file_name((rx, rz): (i32, i32)) -> String {
    format!("r.{rx}.{rz}.mca")
}

fn parse_name(name: &str, extension: &str) -> Option<(i32, i32)> {
    let rest = name.strip_prefix("r.")?.strip_suffix(extension)?;
    let (rx, rz) = rest.split_once('.')?;
    Some((rx.parse().ok()?, rz.parse().ok()?))
}

impl Storage {
    /// Has the game look again at the points of interest (beds, workstations, portals, bee
    /// nests) of chunks whose blocks changed here. Titan keeps none: it finds them by the
    /// blocks. But a world that has been run by the game has them in `poi/` in the same folder,
    /// and they would go stale. A chunk taken out of that file's list is one the game reads
    /// again from its blocks the next time it loads it (`PoiManager.checkConsistencyWithBlocks`).
    pub fn forget_poi(&self, region: (i32, i32), chunks: &[(i32, i32)]) -> io::Result<()> {
        use std::io::{Read, Seek, SeekFrom, Write};
        let path = self.land.join("poi").join(file_name(region));
        let mut file = match std::fs::OpenOptions::new().read(true).write(true).open(&path) {
            Ok(file) => file,
            Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(()),
            Err(err) => return Err(err),
        };
        // The file begins with where each of its 32 by 32 chunks is: four bytes each.
        let mut places = [0u8; 4096];
        if file.read_exact(&mut places).is_err() {
            return Ok(());
        }
        let mut changed = false;
        for &(cx, cz) in chunks {
            let at = 4 * ((cx & 31) as usize + (cz & 31) as usize * 32);
            if places[at..at + 4] != [0; 4] {
                places[at..at + 4].fill(0);
                changed = true;
            }
        }
        if changed {
            file.seek(SeekFrom::Start(0))?;
            file.write_all(&places)?;
        }
        Ok(())
    }

    /// Opens (creating if needed) a world directory. Chunks live in
    /// `region/r.X.Z.mca` in the dimension's folder, the game's own layout, so the world can be
    /// shared with other servers.
    pub fn open(dir: &Path) -> io::Result<Self> {
        let land = crate::layout::land(dir);
        fs::create_dir_all(land.join("region"))?;
        Ok(Self { dir: dir.to_owned(), land })
    }

    /// The regions that have a saved file: the game's `.mca` files and Titan's older
    /// `r.X.Z.titan` ones (left-over temporary files are cleared away on the way).
    pub fn regions_on_disk(&self) -> io::Result<HashSet<(i32, i32)>> {
        let mut regions = HashSet::new();
        for (dir, extension) in [(self.dir.clone(), ".titan"), (self.land.join("region"), ".mca")] {
            for entry in fs::read_dir(&dir)? {
                let path = entry?.path();
                let Some(name) = path.file_name().and_then(|n| n.to_str()) else { continue };
                if name.ends_with(".tmp") {
                    let _ = fs::remove_file(&path);
                    continue;
                }
                regions.extend(parse_name(name, extension));
            }
        }
        Ok(regions)
    }

    /// The chunks saved in one region: from its `.mca` file, or from Titan's older file if
    /// there is no `.mca` yet.
    ///
    /// A region file that cannot be read is renamed with a `.corrupt` suffix and treated as
    /// empty, so that one bad file never stops the server or gets overwritten by the next save.
    /// What else is saved with the chunks is put in `besides`.
    pub fn load_region(&self, (rx, rz): (i32, i32), state_count: u32, besides: &mut crate::anvil::Besides) -> io::Result<Vec<LoadedChunk>> {
        let mca = self.land.join("region").join(file_name((rx, rz)));
        if mca.exists() {
            return match fs::read(&mca).map_err(|e| FormatError(e.to_string())).and_then(|bytes| crate::anvil::decode_region_with(&bytes, besides)) {
                Ok(found) => Ok(found.into_iter().filter(|((x, z), ..)| region_of(*x, *z) == (rx, rz)).collect()),
                Err(err) => {
                    let aside = mca.with_extension("mca.corrupt");
                    warn!(file = %mca.display(), %err, aside = %aside.display(), "cannot read region file; setting it aside");
                    fs::rename(&mca, &aside)?;
                    Ok(Vec::new())
                }
            };
        }
        let legacy = self.dir.join(format!("r.{rx}.{rz}.titan"));
        if !legacy.exists() {
            return Ok(Vec::new());
        }
        let loaded = fs::read(&legacy).map_err(|e| FormatError(e.to_string())).and_then(|bytes| {
            let chunks = decode_region(&bytes, state_count)?;
            match chunks.iter().find(|((x, z), ..)| region_of(*x, *z) != (rx, rz)) {
                Some(((x, z), ..)) => Err(FormatError(format!("chunk {x},{z} is in the wrong region"))),
                None => Ok(chunks),
            }
        });
        match loaded {
            Ok(found) => Ok(found),
            Err(err) => {
                let aside = legacy.with_extension("titan.corrupt");
                warn!(file = %legacy.display(), %err, aside = %aside.display(), "cannot read region file; setting it aside");
                fs::rename(&legacy, &aside)?;
                Ok(Vec::new())
            }
        }
    }

    /// Loads every saved chunk (see [`load_region`](Self::load_region)).
    #[cfg(test)]
    pub fn load_all(&self, state_count: u32) -> io::Result<Vec<LoadedChunk>> {
        let mut chunks = Vec::new();
        for region in self.regions_on_disk()? {
            chunks.extend(self.load_region(region, state_count, &mut Default::default())?);
        }
        Ok(chunks)
    }

    /// Writes a region file atomically: to a temporary file, flushed to disk,
    /// then renamed over the old one, so a crash leaves either the old or the
    /// new file, never half of one.
    pub fn write(&self, region: (i32, i32), bytes: &[u8]) -> io::Result<()> {
        fs::create_dir_all(self.land.join("region"))?;
        let path = self.land.join("region").join(file_name(region));
        let tmp = path.with_extension("mca.tmp");
        let mut file = fs::File::create(&tmp)?;
        file.write_all(bytes)?;
        if waits() {
            file.sync_all()?;
        }
        drop(file);
        fs::rename(&tmp, &path)?;
        self.remove_legacy(region)
    }

    /// Writes only some chunks into a region file that is already there (`data` from
    /// [`crate::anvil::chunk_data`], or `None` to take a chunk out). Each new chunk goes
    /// after the end of the file and is flushed to disk before the file's table is pointed
    /// at it, so a crash leaves every chunk either as it was or as it is now. Returns
    /// `false`, writing nothing, where there is no such file, where no chunk would be left
    /// in it, or where so much of it would be space no chunk uses that it is better written
    /// whole again (which tidies it).
    pub fn update(&self, region: (i32, i32), chunks: &[ChunkWrite]) -> io::Result<bool> {
        const SECTOR: usize = 4096;
        let path = self.land.join("region").join(file_name(region));
        let Ok(mut file) = fs::OpenOptions::new().read(true).write(true).open(&path) else { return Ok(false) };
        let length = file.metadata()?.len() as usize;
        if length < 2 * SECTOR {
            return Ok(false);
        }
        let mut header = vec![0u8; 2 * SECTOR];
        file.read_exact(&mut header)?;
        let end = length.div_ceil(SECTOR);
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as u32);
        let mut body = Vec::new();
        for ((x, z), data) in chunks {
            let slot = ((x & 31) + (z & 31) * 32) as usize * 4;
            match data {
                Some(data) => {
                    let sectors = (4 + data.len()).div_ceil(SECTOR);
                    if sectors > 255 {
                        return Ok(false);
                    }
                    let sector = end + body.len() / SECTOR;
                    body.extend_from_slice(&(data.len() as u32).to_be_bytes());
                    body.extend_from_slice(data);
                    body.resize(body.len().div_ceil(SECTOR) * SECTOR, 0);
                    header[slot..slot + 3].copy_from_slice(&(sector as u32).to_be_bytes()[1..]);
                    header[slot + 3] = sectors as u8;
                }
                None => header[slot..slot + 4].fill(0),
            }
            header[SECTOR + slot..SECTOR + slot + 4].copy_from_slice(&now.to_be_bytes());
        }
        // Half or more of the file would be left over from chunks written before: write it whole.
        // No chunk left: the file goes (as the whole region is written).
        let used = 2 + (0..1024).map(|s| usize::from(header[s * 4 + 3])).sum::<usize>();
        if used == 2 || end + body.len() / SECTOR > 2 * used + 8 {
            return Ok(false);
        }
        file.seek(SeekFrom::Start((end * SECTOR) as u64))?;
        file.write_all(&body)?;
        if waits() {
            file.sync_data()?;
        }
        file.seek(SeekFrom::Start(0))?;
        file.write_all(&header)?;
        if waits() {
            file.sync_data()?;
        }
        Ok(true)
    }

    /// Deletes a region file, if it exists.
    pub fn remove(&self, region: (i32, i32)) -> io::Result<()> {
        match fs::remove_file(self.land.join("region").join(file_name(region))) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
            _ => {}
        }
        self.remove_legacy(region)
    }

    fn remove_legacy(&self, (rx, rz): (i32, i32)) -> io::Result<()> {
        match fs::remove_file(self.dir.join(format!("r.{rx}.{rz}.titan"))) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn changed_chunks_are_taken_out_of_the_games_list_of_points_of_interest() {
        let world = std::env::temp_dir().join(format!("titan-poi-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&world);
        std::fs::create_dir_all(world.join("poi")).unwrap();
        std::fs::create_dir_all(world.join("region")).unwrap();
        // A file as the game leaves it: every chunk with a place in it.
        let mut bytes = vec![0u8; 8192 + 4096];
        for i in 0..1024 {
            bytes[i * 4..i * 4 + 4].copy_from_slice(&[0, 0, 2, 1]);
        }
        std::fs::write(world.join("poi/r.0.-1.mca"), &bytes).unwrap();
        let storage = Storage { dir: world.clone(), land: world.clone() };
        storage.forget_poi((0, -1), &[(3, -1), (31, -32)]).unwrap();
        let after = std::fs::read(world.join("poi/r.0.-1.mca")).unwrap();
        let place = |cx: i32, cz: i32| after[4 * ((cx & 31) as usize + (cz & 31) as usize * 32)..][..4].to_vec();
        assert_eq!((place(3, -1), place(31, -32)), (vec![0; 4], vec![0; 4]), "these two are read again from their blocks");
        assert_eq!((place(4, -1), place(0, -32)), (vec![0, 0, 2, 1], vec![0, 0, 2, 1]), "the rest are left as they were");
        assert_eq!(after.len(), bytes.len());
        // Where the game has kept none, there is nothing to do.
        storage.forget_poi((5, 5), &[(160, 160)]).unwrap();
        assert!(!world.join("poi/r.5.5.mca").exists());
        let _ = std::fs::remove_dir_all(&world);
    }
    use crate::world::section_count;

    fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("titan-test-{}-{tag}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        dir
    }

    fn sample_sections() -> Vec<Section> {
        let mut sections = vec![Section::Uniform(0); section_count()];
        // Two states: a one-bit palette.
        sections[0].set(5, 1);
        sections[0].set(4095, 1);
        // Seventeen states: five bits.
        sections[1] = Section::Uniform(1);
        for i in 0..16 {
            sections[1].set(i * 100, 100 + i as u16);
        }
        // More than 256 states: stored raw.
        let mut raw = [0u16; SECTION_VOLUME];
        for (i, b) in raw.iter_mut().enumerate() {
            *b = (i % 400) as u16 + 1;
        }
        sections[2] = Section::from_states(&raw);
        sections[3] = Section::Uniform(9);
        // Edited and edited back: one state left in a palette, saved as a single value.
        sections[4] = Section::Uniform(7);
        sections[4].set(1, 8);
        sections[4].set(1, 7);
        sections
    }

    fn same(a: &Section, b: &Section) -> bool {
        (0..SECTION_VOLUME).all(|i| a.get(i) == b.get(i))
    }

    #[test]
    fn regions_round_trip_every_section_kind() {
        let a = sample_sections();
        let b = vec![Section::Uniform(3); section_count()];
        let bytes = encode_region(&[(-3, 40, &a), (7, 0, &b)]);
        let chunks = decode_region(&bytes, 37_840).unwrap();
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
        let mut sections = vec![Section::Uniform(0); section_count()];
        let mut ground = [0u16; SECTION_VOLUME];
        for (i, b) in ground.iter_mut().enumerate() {
            *b = if i < 256 { 88 } else if i < 768 { 10 } else if i < 1024 { 9 } else { 0 };
        }
        sections[0] = Section::from_states(&ground);
        let bytes = encode_region(&[(0, 0, &sections)]);
        // Four states need two bits per block: 1 KiB, not the 8 KiB it takes in memory.
        assert!(bytes.len() < 1200, "{} bytes", bytes.len());
    }

    #[test]
    fn damaged_files_are_rejected_not_trusted() {
        let sections = sample_sections();
        let good = encode_region(&[(0, 0, &sections)]);
        assert!(decode_region(&good, 37_840).is_ok());

        // Any flipped bit fails the checksum.
        for position in [0, 9, 100, good.len() / 2, good.len() - 1] {
            let mut bad = good.clone();
            bad[position] ^= 1;
            assert!(decode_region(&bad, 37_840).is_err(), "bit flip at {position}");
        }
        // Truncation, and nonsense, too.
        assert!(decode_region(&good[..good.len() - 20], 37_840).is_err());
        assert!(decode_region(&[], 37_840).is_err());
        assert!(decode_region(b"not a region file at all, just text", 37_840).is_err());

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
        let err = decode_region(&bytes, 37_840).unwrap_err();
        assert!(err.0.contains("version"), "{err}");
    }

    #[test]
    fn region_coordinates_floor_correctly() {
        assert_eq!(region_of(0, 0), (0, 0));
        assert_eq!(region_of(31, 31), (0, 0));
        assert_eq!(region_of(32, -1), (1, -1));
        assert_eq!(region_of(-1, -32), (-1, -1));
        assert_eq!(region_of(-33, 64), (-2, 2));
        assert_eq!(parse_name(&file_name((-2, 5)), ".mca"), Some((-2, 5)));
        assert_eq!(parse_name("level.dat", ".mca"), None);
        assert_eq!(parse_name("r.1.mca", ".mca"), None);
    }

    #[test]
    fn writes_are_atomic_and_leftovers_are_cleaned() {
        use crate::anvil::encode_region as mca;
        let dir = temp_dir("atomic");
        let storage = Storage::open(&dir).unwrap();
        let sections = sample_sections();
        storage.write((0, 0), &mca(&[(1, 2, &sections, &[], &[], 0)])).unwrap();
        // Rewriting replaces the file and leaves no temporary behind.
        storage.write((0, 0), &mca(&[(1, 2, &sections, &[], &[], 0), (3, 4, &sections, &[], &[], 0)])).unwrap();
        let names: Vec<_> = fs::read_dir(crate::layout::land(&dir).join("region")).unwrap().map(|e| e.unwrap().file_name()).collect();
        assert_eq!(names, ["r.0.0.mca"]);
        // A temporary file from a crashed save is removed on the next load.
        fs::write(crate::layout::land(&dir).join("region").join("r.0.0.mca.tmp"), b"half a file").unwrap();
        let chunks = storage.load_all(37_840).unwrap();
        assert_eq!(chunks.len(), 2);
        assert!(!crate::layout::land(&dir).join("region").join("r.0.0.mca.tmp").exists());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_corrupt_file_is_set_aside_and_the_rest_still_load() {
        use crate::anvil::encode_region as mca;
        let dir = temp_dir("corrupt");
        let storage = Storage::open(&dir).unwrap();
        let sections = sample_sections();
        storage.write((0, 0), &mca(&[(1, 2, &sections, &[], &[], 0)])).unwrap();
        fs::write(crate::layout::land(&dir).join("region").join("r.1.0.mca"), b"not a region file").unwrap();
        let chunks = storage.load_all(37_840).unwrap();
        assert_eq!(chunks.len(), 1, "only the intact region loads");
        assert_eq!(chunks[0].0, (1, 2));
        assert!(crate::layout::land(&dir).join("region").join("r.1.0.mca.corrupt").exists(), "the damaged file is kept for inspection");
        assert!(!crate::layout::land(&dir).join("region").join("r.1.0.mca").exists());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn titans_older_files_load_and_are_replaced_on_save() {
        let dir = temp_dir("legacy");
        let storage = Storage::open(&dir).unwrap();
        let sections = sample_sections();
        fs::write(dir.join("r.0.0.titan"), encode_region(&[(1, 2, &sections)])).unwrap();
        assert_eq!(storage.load_all(37_840).unwrap().len(), 1);
        storage.write((0, 0), &crate::anvil::encode_region(&[(1, 2, &sections, &[], &[], 0)])).unwrap();
        assert!(!dir.join("r.0.0.titan").exists());
        assert_eq!(storage.load_all(37_840).unwrap().len(), 1);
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
