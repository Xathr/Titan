//! A flat overworld.
//!
//! Every chunk of a flat world is identical, so the encoded chunk (everything
//! except its X/Z coordinates) is built once and shared. Sending a chunk is
//! then one copy of a few kilobytes: no per-chunk allocation, lighting or
//! generation work.

use titan_protocol::packets::play::LEVEL_CHUNK_WITH_LIGHT_ID;
use titan_protocol::{WriteExt, varint};

/// Block state IDs, taken from `reports/blocks.json` of the 26.3 server jar
/// (the default state of each block). Refresh them when upgrading versions.
mod block {
    pub const AIR: u64 = 0;
    pub const BEDROCK: u64 = 88;
    pub const DIRT: u64 = 10;
    pub const GRASS_BLOCK: u64 = 9;
}

/// Overworld dimension: `min_y` -64, `height` 384 (see `dimension_type/overworld.json`).
const MIN_Y: i32 = -64;
const SECTIONS: usize = 24;
/// Lowest layer of the world that is air. Layers: bedrock, dirt, dirt, grass.
const SURFACE_LAYERS: usize = 4;

/// Y coordinate a player stands at on top of the grass.
pub const SURFACE_Y: i32 = MIN_Y + SURFACE_LAYERS as i32;

const HEIGHTMAP_BITS: usize = 9;
const HEIGHTMAP_ENTRIES: usize = 256;
// Heightmap type IDs from `Heightmap.Types`.
const HEIGHTMAP_WORLD_SURFACE: i32 = 1;
const HEIGHTMAP_MOTION_BLOCKING: i32 = 4;

pub struct FlatWorld {
    /// Chunk packet body after the X and Z coordinates.
    template: Vec<u8>,
}

impl FlatWorld {
    pub fn new(biome_id: i32) -> Self {
        let mut template = Vec::with_capacity(8 * 1024);
        write_chunk_data(&mut template, biome_id);
        write_light_data(&mut template);
        Self { template }
    }

    /// Appends a complete Chunk Data and Update Light frame for `(x, z)`.
    pub fn encode_chunk(&self, out: &mut Vec<u8>, x: i32, z: i32) {
        let body_len = 8 + self.template.len();
        let len = varint::encoded_len(LEVEL_CHUNK_WITH_LIGHT_ID) + body_len;
        out.reserve(len + varint::MAX_LEN);
        varint::write(out, len as i32);
        varint::write(out, LEVEL_CHUNK_WITH_LIGHT_ID);
        out.write_i32(x);
        out.write_i32(z);
        out.extend_from_slice(&self.template);
    }
}

fn write_chunk_data(out: &mut Vec<u8>, biome_id: i32) {
    // Heightmaps: first free layer above the surface, relative to MIN_Y.
    let height = SURFACE_LAYERS as u64;
    let per_long = 64 / HEIGHTMAP_BITS;
    let longs: Vec<u64> = (0..HEIGHTMAP_ENTRIES.div_ceil(per_long))
        .map(|i| {
            let entries = (HEIGHTMAP_ENTRIES - i * per_long).min(per_long);
            (0..entries).fold(0u64, |acc, e| acc | height << (e * HEIGHTMAP_BITS))
        })
        .collect();
    out.write_varint(2);
    for id in [HEIGHTMAP_WORLD_SURFACE, HEIGHTMAP_MOTION_BLOCKING] {
        out.write_varint(id);
        out.write_varint(longs.len() as i32);
        for l in &longs {
            out.write_i64(*l as i64);
        }
    }

    // Section data, which the packet carries as a length-prefixed byte array.
    let mut sections = Vec::with_capacity(4096);
    write_surface_section(&mut sections, biome_id);
    for _ in 1..SECTIONS {
        sections.write_u16(0); // no non-air blocks
        sections.write_u16(0); // no fluids
        write_single_value(&mut sections, block::AIR as i32);
        write_single_value(&mut sections, biome_id);
    }
    out.write_varint(sections.len() as i32);
    out.write_bytes(&sections);

    out.write_varint(0); // block entities
}

/// The bottom section: bedrock, two dirt layers, grass, then air.
fn write_surface_section(out: &mut Vec<u8>, biome_id: i32) {
    out.write_u16((SURFACE_LAYERS * 256) as u16); // non-air block count
    out.write_u16(0); // fluid count: no water or lava

    // Indirect palette at 4 bits per block.
    let palette = [block::AIR, block::BEDROCK, block::DIRT, block::GRASS_BLOCK];
    out.write_u8(4);
    out.write_varint(palette.len() as i32);
    for state in palette {
        out.write_varint(state as i32);
    }
    // 4096 blocks, 16 per long, ordered by layer: one layer is 16 longs.
    let layers = [1u64, 2, 2, 3, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]; // palette indices
    for index in layers {
        let long = index * 0x1111_1111_1111_1111;
        for _ in 0..16 {
            out.write_i64(long as i64);
        }
    }

    write_single_value(out, biome_id);
}

/// A paletted container holding one value: 0 bits, the value, no data.
fn write_single_value(out: &mut Vec<u8>, value: i32) {
    out.write_u8(0);
    out.write_varint(value);
}

/// Light layout: one bit per section, starting with the section below the
/// world and ending with the one above it.
fn write_light_data(out: &mut Vec<u8>) {
    // Sky light is sent for the surface section and the air section above it.
    // The client treats sections above the highest one it has data for as
    // fully lit, exactly as for vanilla chunks.
    out.write_bitset(0b110); // sky light present: sections 0 and 1
    out.write_bitset(0); // block light present: none
    out.write_bitset(0b1); // sky light all zero: below the world
    out.write_bitset((1u64 << (SECTIONS + 2)) - 1); // block light all zero: everywhere

    out.write_varint(2);
    // Surface section: solid layers are dark, the air layers above are lit.
    out.write_varint(2048);
    let solid = SURFACE_LAYERS * 128; // 256 nibbles per layer = 128 bytes
    out.write_bytes(&vec![0x00; solid]);
    out.write_bytes(&vec![0xFF; 2048 - solid]);
    // Section above: all air, full sky light.
    out.write_varint(2048);
    out.write_bytes(&[0xFF; 2048]);

    out.write_varint(0); // block light arrays
}

#[cfg(test)]
mod tests {
    use super::*;
    use titan_protocol::{RawPacket, Reader};

    fn chunk_body(world: &FlatWorld, x: i32, z: i32) -> (RawPacket, usize) {
        let mut frame = Vec::new();
        world.encode_chunk(&mut frame, x, z);
        let mut slice = frame.as_slice();
        let len = varint::read(&mut slice).unwrap() as usize;
        assert_eq!(slice.len(), len, "length prefix matches the frame");
        let id = varint::read(&mut slice).unwrap();
        (RawPacket { id, body: slice.to_vec() }, frame.len())
    }

    #[test]
    fn frame_carries_coordinates_and_decodes_cleanly() {
        let world = FlatWorld::new(5);
        let (packet, _) = chunk_body(&world, -3, 7);
        assert_eq!(packet.id, LEVEL_CHUNK_WITH_LIGHT_ID);

        let mut r = Reader::new(&packet.body);
        assert_eq!(r.read_i32().unwrap(), -3);
        assert_eq!(r.read_i32().unwrap(), 7);

        // Heightmaps.
        assert_eq!(r.read_varint().unwrap(), 2);
        for expected in [HEIGHTMAP_WORLD_SURFACE, HEIGHTMAP_MOTION_BLOCKING] {
            assert_eq!(r.read_varint().unwrap(), expected);
            let longs = r.read_varint().unwrap();
            assert_eq!(longs, 37, "256 entries at 9 bits, 7 per long");
            for _ in 0..longs {
                r.read_i64().unwrap();
            }
        }

        // Section buffer, then block entities.
        let size = r.read_varint().unwrap() as usize;
        let data = r.read_bytes(size).unwrap();
        assert_eq!(r.read_varint().unwrap(), 0);

        // Walk all 24 sections to prove the buffer is exactly well-formed.
        let mut s = Reader::new(data);
        for i in 0..SECTIONS {
            let blocks = s.read_u16().unwrap();
            assert_eq!(blocks, if i == 0 { 1024 } else { 0 }, "section {i}");
            assert_eq!(s.read_u16().unwrap(), 0, "fluid count of section {i}");
            let bits = s.read_u8().unwrap();
            if bits == 0 {
                s.read_varint().unwrap();
            } else {
                assert_eq!((i, bits), (0, 4));
                assert_eq!(s.read_varint().unwrap(), 4);
                for _ in 0..4 {
                    s.read_varint().unwrap();
                }
                s.read_bytes(4096 / 16 * 8).unwrap();
            }
            assert_eq!(s.read_u8().unwrap(), 0, "biomes are single-valued");
            assert_eq!(s.read_varint().unwrap(), 5);
        }
        s.finish().unwrap();

        // Light data: four bit sets, each a length-prefixed byte array.
        let mut bitset = || {
            let len = r.read_varint().unwrap() as usize;
            r.read_bytes(len).unwrap().to_vec()
        };
        assert_eq!(bitset(), [0b110], "sky light present");
        assert_eq!(bitset(), [] as [u8; 0], "block light present");
        assert_eq!(bitset(), [0b1], "sky light empty");
        assert_eq!(bitset(), [0xFF, 0xFF, 0xFF, 0x03], "block light empty");
        assert_eq!(r.read_varint().unwrap(), 2);
        for _ in 0..2 {
            assert_eq!(r.read_varint().unwrap(), 2048);
            r.read_bytes(2048).unwrap();
        }
        assert_eq!(r.read_varint().unwrap(), 0);
        r.finish().unwrap();
    }

    #[test]
    fn heightmap_packs_nine_bit_entries() {
        let mut out = Vec::new();
        write_chunk_data(&mut out, 0);
        // After the count (1), type id (1) and long count (1): seven entries of 4, 9 bits each.
        let first = u64::from_be_bytes(out[3..11].try_into().unwrap());
        assert_eq!(first & 0x1FF, 4);
        assert_eq!((first >> 9) & 0x1FF, 4);
        assert_eq!(first >> 63, 0);
    }

    #[test]
    fn a_chunk_is_a_few_kilobytes() {
        let (_, len) = chunk_body(&FlatWorld::new(0), 0, 0);
        assert!((4_000..8_000).contains(&len), "{len}");
    }
}
