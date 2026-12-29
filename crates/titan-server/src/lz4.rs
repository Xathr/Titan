//! LZ4 as region files have it (`region-file-compression=lz4`): the block format, in the frames
//! the game's library writes round it (`LZ4BlockOutputStream`), each with a checksum.

const MAGIC: &[u8; 8] = b"LZ4Block";
const RAW: u8 = 0x10;
const PACKED: u8 = 0x20;
/// Bytes in one block, and the number that says so.
const BLOCK: usize = 1 << 16;
const LEVEL: u8 = 6;
const SEED: u32 = 0x9747_B28C;

/// xxHash32 of a block, as the frames keep it (its top four bits left out).
fn checksum(data: &[u8]) -> u32 {
    const P: [u32; 5] = [0x9E37_79B1, 0x85EB_CA77, 0xC2B2_AE3D, 0x27D4_EB2F, 0x1656_67B1];
    let word = |b: &[u8]| u32::from_le_bytes([b[0], b[1], b[2], b[3]]);
    let round = |acc: u32, b: &[u8]| acc.wrapping_add(word(b).wrapping_mul(P[1])).rotate_left(13).wrapping_mul(P[0]);
    let stripes = data.chunks_exact(16);
    let rest = stripes.remainder();
    let mut h = if data.len() >= 16 {
        let mut v = [SEED.wrapping_add(P[0]).wrapping_add(P[1]), SEED.wrapping_add(P[1]), SEED, SEED.wrapping_sub(P[0])];
        for s in stripes {
            for (acc, lane) in v.iter_mut().zip(s.chunks_exact(4)) {
                *acc = round(*acc, lane);
            }
        }
        v[0].rotate_left(1).wrapping_add(v[1].rotate_left(7)).wrapping_add(v[2].rotate_left(12)).wrapping_add(v[3].rotate_left(18))
    } else {
        SEED.wrapping_add(P[4])
    };
    h = h.wrapping_add(data.len() as u32);
    let words = rest.chunks_exact(4);
    let last = words.remainder();
    for w in words {
        h = h.wrapping_add(word(w).wrapping_mul(P[2])).rotate_left(17).wrapping_mul(P[3]);
    }
    for b in last {
        h = h.wrapping_add(u32::from(*b).wrapping_mul(P[4])).rotate_left(11).wrapping_mul(P[0]);
    }
    h = (h ^ (h >> 15)).wrapping_mul(P[1]);
    h = (h ^ (h >> 13)).wrapping_mul(P[2]);
    (h ^ (h >> 16)) & 0x0FFF_FFFF
}

/// A length past the fifteen its half of the token holds.
fn more(out: &mut Vec<u8>, mut n: usize) {
    while n >= 255 {
        out.push(255);
        n -= 255;
    }
    out.push(n as u8);
}

fn sequence(out: &mut Vec<u8>, plain: &[u8], again: Option<(usize, usize)>) {
    let long = again.map_or(0, |(_, n)| n - 4);
    out.push(((plain.len().min(15) as u8) << 4) | long.min(15) as u8);
    if plain.len() >= 15 {
        more(out, plain.len() - 15);
    }
    out.extend_from_slice(plain);
    if let Some((back, _)) = again {
        out.extend_from_slice(&(back as u16).to_le_bytes());
        if long >= 15 {
            more(out, long - 15);
        }
    }
}

/// One block (of at most 64 KiB), packed.
fn pack_block(data: &[u8], seen: &mut [u32; 4096]) -> Vec<u8> {
    seen.fill(u32::MAX);
    let mut out = Vec::with_capacity(data.len() / 2 + 16);
    let (mut at, mut from) = (0, 0);
    // (The last five bytes are always plain, and nothing repeated starts in the last twelve.)
    let (starts, ends) = (data.len().saturating_sub(12), data.len().saturating_sub(5));
    while at < starts {
        let four = u32::from_le_bytes([data[at], data[at + 1], data[at + 2], data[at + 3]]);
        let slot = &mut seen[(four.wrapping_mul(2_654_435_761) >> 20) as usize];
        let before = std::mem::replace(slot, at as u32) as usize;
        if before >= at || at - before > 0xFFFF || data[before..before + 4] != data[at..at + 4] {
            // (Where nothing repeats, further and further ahead is looked.)
            at += 1 + ((at - from) >> 6);
            continue;
        }
        let same = 4 + data[at + 4..ends].iter().zip(&data[before + 4..]).take_while(|(a, b)| a == b).count();
        sequence(&mut out, &data[from..at], Some((at - before, same)));
        at += same;
        from = at;
    }
    sequence(&mut out, &data[from..], None);
    out
}

/// Packs `data` as the game's library does.
pub fn pack(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len() / 2 + 64);
    let mut seen = Box::new([0u32; 4096]);
    let mut frame = |kind: u8, body: &[u8], whole: &[u8]| {
        out.extend_from_slice(MAGIC);
        out.push(kind | LEVEL);
        for n in [body.len() as u32, whole.len() as u32, if whole.is_empty() { 0 } else { checksum(whole) }] {
            out.extend_from_slice(&n.to_le_bytes());
        }
        out.extend_from_slice(body);
    };
    for block in data.chunks(BLOCK) {
        let packed = pack_block(block, &mut seen);
        if packed.len() < block.len() { frame(PACKED, &packed, block) } else { frame(RAW, block, block) }
    }
    frame(RAW, &[], &[]);
    out
}

fn unpack_block(packed: &[u8], whole: usize, out: &mut Vec<u8>) -> Option<()> {
    let (start, mut left) = (out.len(), packed.iter().copied());
    let long = |left: &mut std::iter::Copied<std::slice::Iter<'_, u8>>, n: u8| {
        let mut n = usize::from(n);
        if n == 15 {
            loop {
                let b = left.next()?;
                n += usize::from(b);
                if b < 255 {
                    break;
                }
            }
        }
        Some(n)
    };
    while let Some(token) = left.next() {
        let plain = long(&mut left, token >> 4)?;
        if left.len() < plain || out.len() - start + plain > whole {
            return None;
        }
        out.extend(left.by_ref().take(plain));
        let Some(low) = left.next() else { break };
        let back = usize::from(u16::from_le_bytes([low, left.next()?]));
        let same = long(&mut left, token & 15)? + 4;
        if back == 0 || back > out.len() - start || out.len() - start + same > whole {
            return None;
        }
        for _ in 0..same {
            out.push(out[out.len() - back]);
        }
    }
    (out.len() - start == whole).then_some(())
}

/// Unpacks frames, to at most `most` bytes. Nothing where they are broken.
pub fn unpack(mut data: &[u8], most: usize) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    while !data.is_empty() {
        let head = data.get(..21).filter(|h| h.starts_with(MAGIC))?;
        let number = |at: usize| u32::from_le_bytes([head[at], head[at + 1], head[at + 2], head[at + 3]]);
        let (kind, packed, whole, sum) = (head[8] & 0xF0, number(9) as usize, number(13) as usize, number(17));
        if whole == 0 {
            break;
        }
        let body = data.get(21..21usize.checked_add(packed)?)?;
        if whole > most.saturating_sub(out.len()) {
            return None;
        }
        let start = out.len();
        match kind {
            RAW if packed == whole => out.extend_from_slice(body),
            PACKED => unpack_block(body, whole, &mut out)?,
            _ => return None,
        }
        if checksum(&out[start..]) != sum {
            return None;
        }
        data = &data[21 + packed..];
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_packed_unpacks_the_same() {
        let mut n = 7u32;
        let mut noise = |len: usize| (0..len).map(|_| { n = n.wrapping_mul(1_103_515_245).wrapping_add(12345); (n >> 16) as u8 }).collect::<Vec<u8>>();
        let words: Vec<u8> = (0..40_000).flat_map(|i| format!("minecraft:stone{} ", i % 97).into_bytes()).collect();
        for data in [Vec::new(), vec![1], vec![5; 13], vec![0; 200_000], noise(100), noise(70_000), words.clone(), [noise(300), words[..5000].to_vec(), noise(20)].concat()] {
            let packed = pack(&data);
            assert_eq!(unpack(&packed, 1 << 24).as_ref(), Some(&data), "{} bytes", data.len());
            if data.len() > 21 {
                assert_eq!(unpack(&packed, data.len() - 1), None, "too much of it");
                let mut broken = packed.clone();
                broken[17] ^= 1;
                assert_eq!(unpack(&broken, 1 << 24), None);
            }
        }
        assert!(pack(&words).len() < words.len() / 5);
    }

    /// Writes one packed file for the game's own library to read, and reads the one it wrote.
    #[test]
    #[ignore = "needs TITAN_LZ4 set to a folder with `java.lz4` in it, for an external check"]
    fn the_games_library_agrees() {
        let dir = std::path::PathBuf::from(std::env::var_os("TITAN_LZ4").unwrap());
        let plain = std::fs::read(dir.join("plain")).unwrap();
        std::fs::write(dir.join("titan.lz4"), pack(&plain)).unwrap();
        assert!(unpack(&std::fs::read(dir.join("java.lz4")).unwrap(), 1 << 26).unwrap() == plain);
    }
}
