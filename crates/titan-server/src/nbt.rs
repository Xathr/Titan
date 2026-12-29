//! Named Binary Tag, the format the game saves worlds in.
//!
//! Only what chunk files need: reading and writing every tag type, with
//! compounds kept in file order. Strings are used as UTF-8 (the game's
//! "modified UTF-8" is identical for everything but NUL and emoji).

use std::io::{Read, Write};

#[derive(Debug, Clone, PartialEq)]
pub enum Tag {
    Byte(i8),
    Short(i16),
    Int(i32),
    Long(i64),
    Float(f32),
    Double(f64),
    ByteArray(Vec<u8>),
    String(String),
    List(Vec<Tag>),
    Compound(Vec<(String, Tag)>),
    IntArray(Vec<i32>),
    LongArray(Vec<i64>),
}

#[derive(Debug)]
pub struct NbtError(pub String);

impl std::fmt::Display for NbtError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "bad NBT: {}", self.0)
    }
}

impl Tag {
    fn id(&self) -> u8 {
        match self {
            Tag::Byte(_) => 1,
            Tag::Short(_) => 2,
            Tag::Int(_) => 3,
            Tag::Long(_) => 4,
            Tag::Float(_) => 5,
            Tag::Double(_) => 6,
            Tag::ByteArray(_) => 7,
            Tag::String(_) => 8,
            Tag::List(_) => 9,
            Tag::Compound(_) => 10,
            Tag::IntArray(_) => 11,
            Tag::LongArray(_) => 12,
        }
    }

    pub fn get(&self, key: &str) -> Option<&Tag> {
        match self {
            Tag::Compound(items) => items.iter().find(|(k, _)| k == key).map(|(_, v)| v),
            _ => None,
        }
    }

    pub fn as_str(&self) -> Option<&str> {
        if let Tag::String(s) = self { Some(s) } else { None }
    }

    pub fn as_int(&self) -> Option<i32> {
        match self {
            Tag::Int(v) => Some(*v),
            Tag::Byte(v) => Some(i32::from(*v)),
            Tag::Short(v) => Some(i32::from(*v)),
            _ => None,
        }
    }

    pub fn as_list(&self) -> Option<&[Tag]> {
        if let Tag::List(v) = self { Some(v) } else { None }
    }

    pub fn as_longs(&self) -> Option<&[i64]> {
        if let Tag::LongArray(v) = self { Some(v) } else { None }
    }
}

/// Builds a compound from `(name, tag)` pairs.
/// Writes one of the game's saved-data files (`data/<namespace>/<name>.dat`): the data, with
/// the version of the game that wrote it, packed. The folders it needs are made.
pub fn save_data(file: &std::path::Path, data: Tag) -> std::io::Result<()> {
    let tag = compound([("DataVersion", Tag::Int(crate::anvil::DATA_VERSION)), ("data", data)]);
    if let Some(dir) = file.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let temp = file.with_extension("dat_new");
    std::fs::write(&temp, gzip(&write_root(&tag)))?;
    std::fs::rename(temp, file)
}

/// The data of one of the game's saved-data files, if it is there and can be read.
pub fn read_data(file: &std::path::Path) -> Option<Tag> {
    read_root(&ungzip(&std::fs::read(file).ok()?).ok()?).ok()?.get("data").cloned()
}

impl Tag {
    /// A number, whatever kind of number it is kept as.
    pub fn as_number(&self) -> Option<f64> {
        Some(match self {
            Tag::Byte(n) => f64::from(*n),
            Tag::Short(n) => f64::from(*n),
            Tag::Int(n) => f64::from(*n),
            Tag::Long(n) => *n as f64,
            Tag::Float(n) => f64::from(*n),
            Tag::Double(n) => *n,
            _ => return None,
        })
    }
}

pub fn compound<const N: usize>(items: [(&str, Tag); N]) -> Tag {
    Tag::Compound(items.into_iter().map(|(k, v)| (k.to_owned(), v)).collect())
}

fn put_str(out: &mut Vec<u8>, s: &str) {
    // The game writes strings the way Java does (which only differs for emoji and the like),
    // and none may be longer than a two-byte length can say.
    let plain = s.len() <= usize::from(u16::MAX) && s.bytes().all(|b| b != 0 && b < 0xF0);
    let bytes = if plain { std::borrow::Cow::Borrowed(s.as_bytes()) } else { titan_protocol::text::modified_utf8(s).into() };
    let mut n = bytes.len().min(usize::from(u16::MAX));
    while n < bytes.len() && bytes[n] & 0xC0 == 0x80 {
        n -= 1;
    }
    out.extend_from_slice(&(n as u16).to_be_bytes());
    out.extend_from_slice(&bytes[..n]);
}

/// A string the way Java writes it: emoji in two halves of three bytes each, and no zero byte.
fn from_java(bytes: &[u8]) -> Option<String> {
    let mut units = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        let next = |i: usize| bytes.get(at + i).filter(|b| **b & 0xC0 == 0x80).map(|b| u16::from(b & 0x3F));
        let first = u16::from(bytes[at]);
        let (unit, long) = match first {
            0..=0x7F => (first, 1),
            0xC0..=0xDF => ((first & 0x1F) << 6 | next(1)?, 2),
            0xE0..=0xEF => ((first & 0x0F) << 12 | next(1)? << 6 | next(2)?, 3),
            _ => return None,
        };
        units.push(unit);
        at += long;
    }
    Some(String::from_utf16_lossy(&units))
}

/// Whether a compound is only a wrapping for something in a list of several kinds.
fn wrapped(tag: &Tag) -> bool {
    matches!(tag, Tag::Compound(f) if f.len() == 1 && f[0].0.is_empty())
}

fn put_payload(out: &mut Vec<u8>, tag: &Tag) {
    match tag {
        Tag::Byte(v) => out.push(*v as u8),
        Tag::Short(v) => out.extend_from_slice(&v.to_be_bytes()),
        Tag::Int(v) => out.extend_from_slice(&v.to_be_bytes()),
        Tag::Long(v) => out.extend_from_slice(&v.to_be_bytes()),
        Tag::Float(v) => out.extend_from_slice(&v.to_be_bytes()),
        Tag::Double(v) => out.extend_from_slice(&v.to_be_bytes()),
        Tag::ByteArray(v) => {
            out.extend_from_slice(&(v.len() as i32).to_be_bytes());
            out.extend_from_slice(v);
        }
        Tag::String(s) => put_str(out, s),
        Tag::List(items) => {
            // A list holds one kind of tag: where there are several, each is wrapped in a
            // compound of its own (as the game does it), under no name.
            let kind = items.first().map_or(0, Tag::id);
            let mixed = items.iter().any(|i| i.id() != kind);
            out.push(if mixed { 10 } else { kind });
            out.extend_from_slice(&(items.len() as i32).to_be_bytes());
            for item in items {
                if mixed && (!matches!(item, Tag::Compound(_)) || wrapped(item)) {
                    out.push(item.id());
                    put_str(out, "");
                    put_payload(out, item);
                    out.push(0);
                } else {
                    put_payload(out, item);
                }
            }
        }
        Tag::Compound(items) => {
            for (key, value) in items {
                out.push(value.id());
                put_str(out, key);
                put_payload(out, value);
            }
            out.push(0);
        }
        Tag::IntArray(v) => {
            out.extend_from_slice(&(v.len() as i32).to_be_bytes());
            for x in v {
                out.extend_from_slice(&x.to_be_bytes());
            }
        }
        Tag::LongArray(v) => {
            out.extend_from_slice(&(v.len() as i32).to_be_bytes());
            for x in v {
                out.extend_from_slice(&x.to_be_bytes());
            }
        }
    }
}

/// Serialises a root compound the way chunk files store it (an empty root name).
/// A tag as packets carry it: without a name.
pub fn write_network(tag: &Tag) -> Vec<u8> {
    let mut out = vec![tag.id()];
    put_payload(&mut out, tag);
    out
}

pub fn write_root(tag: &Tag) -> Vec<u8> {
    let mut out = vec![tag.id()];
    put_str(&mut out, "");
    put_payload(&mut out, tag);
    out
}

struct Cur<'a>(&'a [u8]);

impl<'a> Cur<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8], NbtError> {
        if self.0.len() < n {
            return Err(NbtError("unexpected end".into()));
        }
        let (a, b) = self.0.split_at(n);
        self.0 = b;
        Ok(a)
    }
    fn arr<const N: usize>(&mut self) -> Result<[u8; N], NbtError> {
        Ok(self.take(N)?.try_into().expect("length checked"))
    }
    fn len(&mut self) -> Result<usize, NbtError> {
        let n = i32::from_be_bytes(self.arr()?);
        usize::try_from(n).map_err(|_| NbtError("negative length".into()))
    }
    fn string(&mut self) -> Result<String, NbtError> {
        let n = u16::from_be_bytes(self.arr()?) as usize;
        let bytes = self.take(n)?;
        // (Titan's own older files have plain UTF-8.)
        String::from_utf8(bytes.to_vec()).ok().or_else(|| from_java(bytes)).ok_or_else(|| NbtError("string is not UTF-8".into()))
    }
}

fn read_payload(c: &mut Cur, id: u8, depth: u32) -> Result<Tag, NbtError> {
    if depth > 512 {
        return Err(NbtError("nested too deeply".into()));
    }
    Ok(match id {
        1 => Tag::Byte(c.arr::<1>()?[0] as i8),
        2 => Tag::Short(i16::from_be_bytes(c.arr()?)),
        3 => Tag::Int(i32::from_be_bytes(c.arr()?)),
        4 => Tag::Long(i64::from_be_bytes(c.arr()?)),
        5 => Tag::Float(f32::from_be_bytes(c.arr()?)),
        6 => Tag::Double(f64::from_be_bytes(c.arr()?)),
        7 => {
            let n = c.len()?;
            Tag::ByteArray(c.take(n)?.to_vec())
        }
        8 => Tag::String(c.string()?),
        9 => {
            let kind = c.arr::<1>()?[0];
            let n = c.len()?;
            if kind == 0 && n > 0 {
                return Err(NbtError("list of nothing".into()));
            }
            let mut items = Vec::with_capacity(n.min(4096));
            for _ in 0..n {
                items.push(match read_payload(c, kind, depth + 1)? {
                    Tag::Compound(mut f) if f.len() == 1 && f[0].0.is_empty() => f.remove(0).1,
                    item => item,
                });
            }
            Tag::List(items)
        }
        10 => {
            let mut items = Vec::new();
            loop {
                let kind = c.arr::<1>()?[0];
                if kind == 0 {
                    break;
                }
                let key = c.string()?;
                items.push((key, read_payload(c, kind, depth + 1)?));
            }
            Tag::Compound(items)
        }
        11 => {
            let n = c.len()?;
            let raw = c.take(n.checked_mul(4).ok_or_else(|| NbtError("too long".into()))?)?;
            Tag::IntArray(raw.chunks_exact(4).map(|b| i32::from_be_bytes(b.try_into().expect("four"))).collect())
        }
        12 => {
            let n = c.len()?;
            let raw = c.take(n.checked_mul(8).ok_or_else(|| NbtError("too long".into()))?)?;
            Tag::LongArray(raw.chunks_exact(8).map(|b| i64::from_be_bytes(b.try_into().expect("eight"))).collect())
        }
        other => return Err(NbtError(format!("unknown tag type {other}"))),
    })
}

/// Reads a tag as packets carry it (without a name) from the start of the bytes, and how many it took.
pub fn read_network(bytes: &[u8]) -> Option<(Tag, usize)> {
    let mut c = Cur(bytes);
    let id = c.arr::<1>().ok()?[0];
    let tag = read_payload(&mut c, id, 0).ok()?;
    Some((tag, bytes.len() - c.0.len()))
}

/// Parses a root compound (any root name).
pub fn read_root(bytes: &[u8]) -> Result<Tag, NbtError> {
    let mut c = Cur(bytes);
    let id = c.arr::<1>()?[0];
    if id != 10 {
        return Err(NbtError("root is not a compound".into()));
    }
    c.string()?;
    read_payload(&mut c, id, 0)
}

/// How chunks are packed in the region files written from now on, by the game's number for it.
static PACKING: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(2);

/// The game's number for a way of packing chunks (`RegionFileVersion`).
pub fn packing_of(name: &str) -> Option<u8> {
    match name {
        "deflate" => Some(2),
        "none" => Some(3),
        "lz4" => Some(4),
        _ => None,
    }
}

pub fn set_packing(kind: u8) {
    PACKING.store(kind, std::sync::atomic::Ordering::Relaxed);
}

/// A chunk as a region file has it: how it is packed, and then the chunk so packed.
pub fn pack_chunk(data: &[u8]) -> Vec<u8> {
    pack_chunk_as(PACKING.load(std::sync::atomic::Ordering::Relaxed), data)
}

pub fn pack_chunk_as(kind: u8, data: &[u8]) -> Vec<u8> {
    let mut out = match kind {
        3 => data.to_vec(),
        4 => crate::lz4::pack(data),
        _ => zlib(data),
    };
    out.insert(0, if matches!(kind, 3 | 4) { kind } else { 2 });
    out
}

/// A chunk of a region file unpacked, by the number before it.
pub fn unpack_chunk(kind: u8, data: &[u8]) -> Result<Vec<u8>, NbtError> {
    match kind {
        1 => ungzip(data),
        2 => unzlib(data),
        3 => Ok(data.to_vec()),
        4 => crate::lz4::unpack(data, MAX_UNCOMPRESSED).ok_or_else(|| NbtError("the chunk's LZ4 is broken".into())),
        _ => Err(NbtError(format!("chunks packed as {kind} are not known"))),
    }
}

/// Compresses with zlib, which is what region files use.
pub fn zlib(data: &[u8]) -> Vec<u8> {
    let mut enc = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::fast());
    enc.write_all(data).expect("writing to memory");
    enc.finish().expect("writing to memory")
}

pub fn gzip(data: &[u8]) -> Vec<u8> {
    let mut enc = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
    enc.write_all(data).expect("writing to memory");
    enc.finish().expect("writing to memory")
}

/// The most a compressed NBT blob may expand to. A chunk's NBT is a few
/// hundred kilobytes at most; a file claiming more is a bomb, not a chunk.
const MAX_UNCOMPRESSED: usize = 16 * 1024 * 1024;

/// Decompresses, refusing anything past [`MAX_UNCOMPRESSED`]. Reading one
/// byte past the cap catches a lying stream without allocating more.
pub fn unzlib(data: &[u8]) -> Result<Vec<u8>, NbtError> {
    let mut out = Vec::new();
    flate2::read::ZlibDecoder::new(data)
        .take(MAX_UNCOMPRESSED as u64 + 1)
        .read_to_end(&mut out)
        .map_err(|e| NbtError(e.to_string()))?;
    if out.len() > MAX_UNCOMPRESSED {
        return Err(NbtError(format!("uncompressed NBT over {MAX_UNCOMPRESSED} bytes")));
    }
    Ok(out)
}

pub fn ungzip(data: &[u8]) -> Result<Vec<u8>, NbtError> {
    let mut out = Vec::new();
    flate2::read::GzDecoder::new(data)
        .take(MAX_UNCOMPRESSED as u64 + 1)
        .read_to_end(&mut out)
        .map_err(|e| NbtError(e.to_string()))?;
    if out.len() > MAX_UNCOMPRESSED {
        return Err(NbtError(format!("uncompressed NBT over {MAX_UNCOMPRESSED} bytes")));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_tag_type_round_trips() {
        let tag = compound([
            ("b", Tag::Byte(-3)),
            ("s", Tag::Short(300)),
            ("i", Tag::Int(-70000)),
            ("l", Tag::Long(1 << 40)),
            ("f", Tag::Float(1.5)),
            ("d", Tag::Double(-2.25)),
            ("ba", Tag::ByteArray(vec![1, 2, 3])),
            ("str", Tag::String("héllo".into())),
            ("emoji", Tag::String("a😀\0b".into())),
            ("list", Tag::List(vec![Tag::Int(1), Tag::Int(2)])),
            ("empty", Tag::List(vec![])),
            ("mixed", Tag::List(vec![Tag::Int(1), Tag::String("a".into()), Tag::Compound(vec![("k".into(), Tag::Byte(1))])])),
            ("nest", compound([("x", Tag::Byte(1))])),
            ("ia", Tag::IntArray(vec![-1, 5])),
            ("la", Tag::LongArray(vec![i64::MIN, 7])),
        ]);
        assert_eq!(read_root(&write_root(&tag)).unwrap(), tag);
        assert_eq!(unzlib(&zlib(&write_root(&tag))).unwrap(), write_root(&tag));
    }

    #[test]
    fn a_decompression_bomb_is_refused() {
        // Sixteen megabytes of zeros compress to a few kilobytes; one more byte
        // than the cap must be refused, not allocated.
        let bomb = vec![0u8; MAX_UNCOMPRESSED + 1];
        assert!(unzlib(&zlib(&bomb)).is_err());
        assert!(ungzip(&gzip(&bomb)).is_err());
        // Just under the cap still reads back.
        let fine = vec![7u8; MAX_UNCOMPRESSED];
        assert_eq!(unzlib(&zlib(&fine)).unwrap(), fine);
    }

    #[test]
    fn garbage_is_rejected_not_trusted() {
        assert!(read_root(&[10, 0, 0, 3, 0, 1, b'x']).is_err());
        assert!(read_root(&[9, 0, 0]).is_err());
        
    }
}
