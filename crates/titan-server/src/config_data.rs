//! The registry and tag data every client needs before it can enter the world.
//!
//! The source files in `data/` are produced by `titan-datagen` (see
//! `docs/DATAGEN.md`). They are parsed once at startup into ready-to-send
//! frames, so serving a player costs one `write` and no allocation.

use titan_protocol::packets::configuration::{REGISTRY_DATA_ID, UPDATE_TAGS_ID};
use titan_protocol::{WriteExt, encode_frame};

const REGISTRY_DATA: &str = include_str!("../data/registry_data.txt");
const REGISTRIES_FULL: &[u8] = include_bytes!("../data/registries_full.bin");
const TAGS: &str = include_str!("../data/tags.txt");

#[derive(Debug, thiserror::Error)]
pub enum DataError {
    #[error("{file}:{line}: {message}")]
    Parse { file: &'static str, line: usize, message: String },
    #[error(transparent)]
    Protocol(#[from] titan_protocol::ProtocolError),
}

/// Looks up the numeric ID of `entry` in a synchronized registry.
pub fn registry_entry_id(registry: &str, entry: &str) -> Option<i32> {
    let (_, lines) = sections("registry_data.txt", REGISTRY_DATA)
        .ok()?
        .into_iter()
        .find(|(name, _)| *name == registry)?;
    lines.iter().position(|(_, line)| *line == entry).map(|i| i as i32)
}

/// The name of an entry of a synchronized registry, from its id.
pub fn registry_entry_name(registry: &str, id: i32) -> Option<String> {
    let (_, lines) = sections("registry_data.txt", REGISTRY_DATA).ok()?.into_iter().find(|(name, _)| *name == registry)?;
    lines.get(usize::try_from(id).ok()?).map(|(_, line)| (*line).to_owned())
}

/// Pre-encoded configuration packets.
pub struct ConfigData {
    /// All Registry Data packets followed by Update Tags, back to back.
    pub frames: Vec<u8>,
    pub registry_count: usize,
    /// Where the Update Tags packet starts in `frames`.
    tags_start: usize,
    /// The same registries with every entry written out, built on first use.
    full: std::sync::OnceLock<Vec<u8>>,
}

impl ConfigData {
    pub fn load() -> Result<Self, DataError> {
        Self::build(REGISTRY_DATA, TAGS)
    }

    fn build(registry_data: &str, tags: &str) -> Result<Self, DataError> {
        let registries = sections("registry_data.txt", registry_data)?;
        let mut frames = Vec::new();

        for (name, entries) in &registries {
            // The nether is sent in full, as tall as the overworld (see `nether_as_tall`).
            if *name == "dimension_type" {
                if let Some(full) = full_registry_body("dimension_type") {
                    encode_frame(&mut frames, REGISTRY_DATA_ID, &full)?;
                    continue;
                }
            }
            let mut body = Vec::new();
            body.write_string(&format!("minecraft:{name}"));
            body.write_varint(entries.len() as i32);
            for (_, entry) in entries {
                body.write_string(&format!("minecraft:{entry}"));
                body.write_bool(false); // no inline data: the client uses minecraft:core
            }
            encode_frame(&mut frames, REGISTRY_DATA_ID, &body)?;
        }

        let tags_start = frames.len();
        let tag_sections = sections("tags.txt", tags)?;
        let mut body = Vec::new();
        body.write_varint(tag_sections.len() as i32);
        for (name, lines) in &tag_sections {
            body.write_string(&format!("minecraft:{name}"));
            body.write_varint(lines.len() as i32);
            for (line_no, line) in lines {
                let mut parts = line.split(' ');
                let tag = parts.next().unwrap_or_default();
                let ids = parts
                    .map(|p| {
                        p.parse::<i32>().map_err(|_| DataError::Parse {
                            file: "tags.txt",
                            line: *line_no,
                            message: format!("bad entry id {p:?}"),
                        })
                    })
                    .collect::<Result<Vec<_>, _>>()?;
                body.write_string(&format!("minecraft:{tag}"));
                body.write_varint(ids.len() as i32);
                for id in ids {
                    body.write_varint(id);
                }
            }
        }
        encode_frame(&mut frames, UPDATE_TAGS_ID, &body)?;

        Ok(Self { frames, registry_count: registries.len(), tags_start, full: std::sync::OnceLock::new() })
    }

    /// The Update Tags packet on its own.
    pub fn tags(&self) -> &[u8] {
        &self.frames[self.tags_start..]
    }

    /// Registry Data packets that carry every entry in full, for clients that
    /// do not have this version's built-in data: clients on other versions.
    pub fn full_registries(&self) -> &[u8] {
        self.full.get_or_init(|| {
            let mut frames = Vec::with_capacity(REGISTRIES_FULL.len() + 256);
            let mut rest = REGISTRIES_FULL;
            while let Some((len, tail)) = rest.split_first_chunk::<4>() {
                let len = u32::from_be_bytes(*len) as usize;
                let Some((body, tail)) = tail.split_at_checked(len) else { break };
                let mut body = body.to_vec();
                nether_as_tall(&mut body);
                if encode_frame(&mut frames, REGISTRY_DATA_ID, &body).is_err() {
                    break;
                }
                rest = tail;
            }
            frames
        })
    }
}

/// The body of one registry from the full registry data, with the nether made tall.
fn full_registry_body(registry: &str) -> Option<Vec<u8>> {
    let mut rest = REGISTRIES_FULL;
    let wanted = format!("minecraft:{registry}");
    while let Some((len, tail)) = rest.split_first_chunk::<4>() {
        let len = u32::from_be_bytes(*len) as usize;
        let (body, tail) = tail.split_at_checked(len)?;
        if body.get(1..).is_some_and(|b| b.starts_with(wanted.as_bytes())) && usize::from(body[0]) == wanted.len() {
            let mut body = body.to_vec();
            nether_as_tall(&mut body);
            return Some(body);
        }
        rest = tail;
    }
    None
}

/// The nether is made 128 blocks tall from y 0, but this server keeps every
/// dimension in the overworld's shape (y -64 to 319, air outside the nether's
/// layers) so chunks are handled alike. The client is told so: in the
/// `dimension_type` registry the nether's `min_y` and `height` are changed.
fn nether_as_tall(body: &mut [u8]) {
    for name in [&b"\x14minecraft:the_nether\x01"[..], &b"\x11minecraft:the_end\x01"[..]] {
        let Some(start) = find(body, name) else { continue };
        for (key, value) in [(&b"min_y"[..], -64i32), (&b"height"[..], 384)] {
            let mut tag = vec![3u8, 0, key.len() as u8];
            tag.extend_from_slice(key);
            if let Some(at) = find(&body[start..], &tag) {
                let at = start + at + tag.len();
                body[at..at + 4].copy_from_slice(&value.to_be_bytes());
            }
        }
    }
}

fn find(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack.windows(needle.len()).position(|w| w == needle)
}

type Section<'a> = (&'a str, Vec<(usize, &'a str)>);

/// Splits `[header]`-delimited text into sections of `(line number, line)`.
fn sections<'a>(file: &'static str, text: &'a str) -> Result<Vec<Section<'a>>, DataError> {
    let mut out: Vec<Section<'a>> = Vec::new();
    for (i, line) in text.lines().enumerate() {
        let line_no = i + 1;
        if line.is_empty() {
            continue;
        }
        if let Some(name) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            out.push((name, Vec::new()));
        } else if let Some((_, lines)) = out.last_mut() {
            lines.push((line_no, line));
        } else {
            return Err(DataError::Parse {
                file,
                line: line_no,
                message: "content before first [section]".into(),
            });
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn embedded_data_loads() {
        let data = ConfigData::load().unwrap();
        assert_eq!(data.registry_count, 34);
        assert!(data.frames.len() > 50_000, "tags should make this large");
    }

    #[test]
    fn the_nether_is_sent_as_tall_as_the_overworld_in_the_same_order() {
        let body = full_registry_body("dimension_type").expect("dimension types");
        let (_, lines) = sections("registry_data.txt", REGISTRY_DATA).unwrap().into_iter().find(|(n, _)| *n == "dimension_type").unwrap();
        let mut at = 0;
        for (_, entry) in lines {
            let name = format!("minecraft:{entry}");
            let mut marker = vec![name.len() as u8];
            marker.extend_from_slice(name.as_bytes());
            marker.push(1);
            at += find(&body[at..], &marker).unwrap_or_else(|| panic!("{entry} out of order")) + marker.len();
        }
        for (name, logical) in [(&b"\x14minecraft:the_nether\x01"[..], 128), (&b"\x11minecraft:the_end\x01"[..], 256)] {
            let start = find(&body, name).unwrap();
            for (key, value) in [(&b"min_y"[..], -64i32), (&b"height"[..], 384), (&b"logical_height"[..], logical)] {
                let mut tag = vec![3u8, 0, key.len() as u8];
                tag.extend_from_slice(key);
                let p = start + find(&body[start..], &tag).unwrap() + tag.len();
                assert_eq!(i32::from_be_bytes(body[p..p + 4].try_into().unwrap()), value, "{key:?}");
            }
        }
    }

    #[test]
    fn finds_entry_ids() {
        assert!(registry_entry_id("dimension_type", "overworld").is_some());
        assert!(registry_entry_id("worldgen/biome", "plains").is_some());
        assert_eq!(registry_entry_id("worldgen/biome", "no_such_biome"), None);
        assert_eq!(registry_entry_id("no_such_registry", "x"), None);
    }

    #[test]
    fn small_input_encodes_exactly() {
        let data = ConfigData::build("[r]\na\nb\n", "[r]\nt 0 1\n").unwrap();
        // Registry Data frame: id 7, "minecraft:r", 2 entries without data.
        let mut expect = Vec::new();
        let mut body = Vec::new();
        body.write_string("minecraft:r");
        body.write_varint(2);
        body.write_string("minecraft:a");
        body.write_bool(false);
        body.write_string("minecraft:b");
        body.write_bool(false);
        encode_frame(&mut expect, REGISTRY_DATA_ID, &body).unwrap();
        // Update Tags frame.
        let mut body = Vec::new();
        body.write_varint(1);
        body.write_string("minecraft:r");
        body.write_varint(1);
        body.write_string("minecraft:t");
        body.write_varint(2);
        body.write_varint(0);
        body.write_varint(1);
        encode_frame(&mut expect, UPDATE_TAGS_ID, &body).unwrap();
        assert_eq!(data.frames, expect);
    }

    #[test]
    fn malformed_tag_ids_are_reported_with_a_line() {
        let err = ConfigData::build("", "[r]\nt x\n").err().unwrap();
        assert!(err.to_string().contains("tags.txt:2"), "{err}");
    }
}
