//! Reading zip files: data packs, plugins and Java's libraries. (The proxy has this file too.)

use std::io::Read;

/// The most one file in a zip may unpack to.
const LARGEST: u64 = 16 << 20;

/// The files of a zip, stored or deflated, from its list at the end.
pub fn unzip(raw: &[u8], wanted: &dyn Fn(&str) -> bool) -> Option<Vec<(String, Vec<u8>)>> {
    let u16_at = |at: usize| Some(usize::from(u16::from_le_bytes(raw.get(at..at + 2)?.try_into().ok()?)));
    let u32_at = |at: usize| Some(u32::from_le_bytes(raw.get(at..at + 4)?.try_into().ok()?) as usize);
    let end = (0..=raw.len().checked_sub(22)?).rev().take(70_000).find(|&i| raw[i..].starts_with(b"PK\x05\x06"))?;
    let (count, mut at) = (u16_at(end + 10)?, u32_at(end + 16)?);
    let mut out = Vec::new();
    for _ in 0..count {
        if !raw.get(at..)?.starts_with(b"PK\x01\x02") {
            return None;
        }
        let (how, packed) = (u16_at(at + 10)?, u32_at(at + 20)?);
        let (name, extra, note, local) = (u16_at(at + 28)?, u16_at(at + 30)?, u16_at(at + 32)?, u32_at(at + 42)?);
        let path = String::from_utf8_lossy(raw.get(at + 46..at + 46 + name)?).into_owned();
        at += 46 + name + extra + note;
        if path.ends_with('/') || !wanted(&path) {
            continue;
        }
        let from = local + 30 + u16_at(local + 26)? + u16_at(local + 28)?;
        let body = raw.get(from..from + packed)?;
        let body = match how {
            0 => body.to_vec(),
            8 => {
                let mut plain = Vec::new();
                flate2::read::DeflateDecoder::new(body).take(LARGEST).read_to_end(&mut plain).ok()?;
                plain
            }
            _ => continue,
        };
        out.push((path, body));
    }
    Some(out)
}
