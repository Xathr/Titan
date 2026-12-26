//! The game's own world format (Anvil): `region/r.X.Z.mca` files holding chunks
//! as NBT, as Paper, Spigot and vanilla servers write them.
//!
//! Block states are saved by name and properties, so they are translated
//! to and from Titan's state numbers with `data/block_states.txt`.

use std::collections::HashMap;
use std::sync::OnceLock;

use crate::nbt::{self, Tag, compound};
use crate::section::{SECTION_VOLUME, Section};
use crate::storage::{FormatError, LoadedChunk};
use crate::world::section_count;

/// The world version the data was written for (Minecraft 26.4.1).
pub const DATA_VERSION: i32 = 5141;
/// The height of the lowest section.
fn lowest_section() -> i32 {
    crate::world::low_y() >> 4
}
const SECTOR: usize = 4096;

struct Block {
    name: String,
    first: u32,
    default: u32,
    props: Vec<(String, Vec<String>)>,
}

/// Block names and properties for every state number.
pub struct States {
    blocks: Vec<Block>,
    by_name: HashMap<String, usize>,
    /// Which of the blocks each state belongs to.
    of_state: Vec<u16>,
}

impl States {
    fn parse(text: &str) -> Self {
        let mut blocks = Vec::new();
        for line in text.lines() {
            let mut parts = line.split(' ');
            if parts.next() != Some("b") {
                continue;
            }
            let (Some(name), Some(first), Some(default)) = (parts.next(), parts.next(), parts.next()) else { continue };
            let props = parts
                .filter_map(|p| p.split_once('='))
                .map(|(k, v)| (k.to_owned(), v.split(',').map(str::to_owned).collect()))
                .collect();
            blocks.push(Block { name: name.to_owned(), first: first.parse().unwrap_or(0), default: default.parse().unwrap_or(0), props });
        }
        blocks.sort_by_key(|b| b.first);
        let by_name = blocks.iter().enumerate().map(|(i, b)| (b.name.clone(), i)).collect();
        let mut of_state = Vec::new();
        for (i, b) in blocks.iter().enumerate() {
            let states: usize = b.props.iter().map(|p: &(String, Vec<String>)| p.1.len()).product();
            of_state.resize(b.first as usize, (i as u16).saturating_sub(1));
            of_state.resize(b.first as usize + states, i as u16);
        }
        Self { blocks, by_name, of_state }
    }

    /// The shared table, built from the embedded data on first use.
    pub fn get() -> &'static Self {
        static STATES: OnceLock<States> = OnceLock::new();
        STATES.get_or_init(|| Self::parse(include_str!("../data/block_states.txt")))
    }

    /// The name of the block a state belongs to (without `minecraft:`).
    pub fn name(&self, state: u16) -> &str {
        self.block_of(state).map_or("air", |b| b.name.as_str())
    }

    fn block_of(&self, state: u16) -> Option<&Block> {
        self.blocks.get(self.of_state.get(usize::from(state)).map_or(self.blocks.len().saturating_sub(1), |i| usize::from(*i)))
    }

    /// The state a block is in when nothing has been set on it.
    /// Every block's name.
    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.blocks.iter().map(|b| b.name.as_str())
    }

    pub fn default_of(&self, name: &str) -> Option<u16> {
        self.by_name.get(name).map(|&i| self.blocks[i].default as u16)
    }

    /// What one property of a state is set to (`age` of wheat, say).
    pub fn property(&self, state: u16, key: &str) -> Option<&str> {
        let block = self.block_of(state)?;
        let mut rest = u32::from(state) - block.first;
        for (name, values) in block.props.iter().rev() {
            let n = values.len() as u32;
            if name == key {
                return values.get((rest % n) as usize).map(String::as_str);
            }
            rest /= n;
        }
        None
    }

    /// How many states there are.
    pub fn count(&self) -> u16 {
        self.blocks.last().map_or(0, |b| (b.first + b.props.iter().map(|p| p.1.len() as u32).product::<u32>()) as u16)
    }

    /// The name of a block by its place in the game's list of blocks.
    pub fn block_name(&self, index: usize) -> Option<&str> {
        self.blocks.get(index).map(|b| b.name.as_str())
    }

    /// What a property of a state's block can be, if it has it.
    pub fn values(&self, state: u16, key: &str) -> Option<&[String]> {
        self.block_of(state)?.props.iter().find(|(k, _)| k == key).map(|(_, v)| v.as_slice())
    }

    /// `state` with the given properties changed; ones the block does not have are skipped.
    pub fn with(&self, state: u16, changes: &[(&str, &str)]) -> u16 {
        let Some(block) = self.block_of(state) else { return state };
        let mut id = u32::from(state);
        let mut stride = 1u32;
        for (name, values) in block.props.iter().rev() {
            let n = values.len() as u32;
            if let Some(v) = changes.iter().find(|(k, _)| k == name).and_then(|(_, v)| values.iter().position(|x| x == v)) {
                let current = ((id - block.first) / stride) % n;
                id = id - current * stride + v as u32 * stride;
            }
            stride *= n;
        }
        id as u16
    }

    /// The state of the block called `name` with the properties of `state` it has too.
    pub fn same_with_name(&self, state: u16, name: &str) -> Option<u16> {
        let into = self.default_of(name)?;
        let keep: Vec<(&str, &str)> = self.block_of(state)?.props.iter().filter_map(|(k, _)| Some((k.as_str(), self.property(state, k)?))).collect();
        Some(self.with(into, &keep))
    }

    /// A state as a palette entry: `{id, properties} (older worlds say Name and Properties)`.
    pub fn entry(&self, state: u16) -> Tag {
        let id = u32::from(state);
        let index = self.blocks.partition_point(|b| b.first <= id).saturating_sub(1);
        let block = &self.blocks[index];
        let mut rest = id - block.first;
        let mut props = Vec::new();
        for (key, values) in block.props.iter().rev() {
            let n = values.len() as u32;
            props.push((key.clone(), Tag::String(values[(rest % n) as usize].clone())));
            rest /= n;
        }
        props.reverse();
        let mut items = vec![("id".to_owned(), Tag::String(format!("minecraft:{}", block.name)))];
        if !props.is_empty() {
            items.push(("properties".to_owned(), Tag::Compound(props)));
        }
        Tag::Compound(items)
    }

    /// The state for a palette entry; blocks Titan does not know become air.
    pub fn lookup(&self, entry: &Tag) -> u16 {
        let Some(name) = entry.get("id").or_else(|| entry.get("Name")).and_then(Tag::as_str) else { return 0 };
        let Some(&index) = self.by_name.get(name.strip_prefix("minecraft:").unwrap_or(name)) else { return 0 };
        let block = &self.blocks[index];
        // Start from the default state and apply the properties that are listed.
        let mut id = block.default;
        let mut stride = 1u32;
        let mut strides = vec![0u32; block.props.len()];
        for (i, (_, values)) in block.props.iter().enumerate().rev() {
            strides[i] = stride;
            stride *= values.len() as u32;
        }
        let offset = id - block.first;
        for (i, (key, values)) in block.props.iter().enumerate() {
            let Some(chosen) = entry.get("properties").or_else(|| entry.get("Properties")).and_then(|p| p.get(key)).and_then(Tag::as_str) else { continue };
            if let Some(v) = values.iter().position(|x| x == chosen) {
                let current = (offset / strides[i]) % values.len() as u32;
                id = id - current * strides[i] + v as u32 * strides[i];
            }
        }
        id as u16
    }

}

fn bits_for(n: usize) -> u32 {
    (usize::BITS - n.saturating_sub(1).leading_zeros()).max(1)
}

fn pack(indices: &[u32], bits: u32) -> Vec<i64> {
    let per = (64 / bits) as usize;
    let mut longs = vec![0i64; indices.len().div_ceil(per)];
    for (i, v) in indices.iter().enumerate() {
        longs[i / per] |= (i64::from(*v)) << ((i % per) as u32 * bits);
    }
    longs
}

fn unpack(longs: &[i64], bits: u32, count: usize) -> Option<Vec<u32>> {
    let per = (64 / bits) as usize;
    if longs.len() < count.div_ceil(per) {
        return None;
    }
    let mask = (1u64 << bits) - 1;
    Some((0..count).map(|i| ((longs[i / per] as u64 >> ((i % per) as u32 * bits)) & mask) as u32).collect())
}

fn container(palette: Vec<Tag>, indices: &[u32], min_bits: u32) -> Tag {
    let mut items = vec![];
    if palette.len() > 1 {
        let bits = bits_for(palette.len()).max(min_bits);
        items.push(("data", Tag::LongArray(pack(indices, bits))));
    }
    let mut out = vec![("palette".to_owned(), Tag::List(palette))];
    out.extend(items.into_iter().map(|(k, v)| (k.to_owned(), v)));
    Tag::Compound(out)
}

fn biome_names() -> &'static [String] {
    static NAMES: OnceLock<Vec<String>> = OnceLock::new();
    NAMES.get_or_init(|| crate::config_data::registry_names("worldgen/biome").iter().map(|n| crate::script::full(n)).collect())
}

/// The different values there are, in the order they come, and for each value which it is.
fn sorted_out<T: Copy + Eq + std::hash::Hash>(values: &[T]) -> (Vec<T>, Vec<u32>) {
    let Some(&first) = values.first() else { return (Vec::new(), Vec::new()) };
    let mut palette = vec![first];
    // Mostly a value is the same as the one before it.
    let mut last = (first, 0u32);
    let mut lookup: HashMap<T, u32, crate::world::ChunkHash> = HashMap::default();
    lookup.insert(first, 0);
    let indices = values
        .iter()
        .map(|v| {
            if *v != last.0 {
                let next = palette.len() as u32;
                let index = *lookup.entry(*v).or_insert(next);
                if index == next {
                    palette.push(*v);
                }
                last = (*v, index);
            }
            last.1
        })
        .collect();
    (palette, indices)
}

fn biome_container(ids: &[i32]) -> Tag {
    let names = biome_names();
    let (palette, indices) = sorted_out(ids);
    container(palette.into_iter().map(|id| Tag::String(names.get(id as usize).map_or("minecraft:plains", |n| n.as_str()).to_owned())).collect(), &indices, 1)
}

fn block_container(states: &States, section: &Section) -> Tag {
    let (palette, indices) = sorted_out(&section.to_dense()[..]);
    container(palette.into_iter().map(|s| states.entry(s)).collect(), &indices, 4)
}

/// One chunk as the game saves it. Chunks are marked fully generated; the
/// game works out light and height maps again when it loads them.
pub fn chunk_to_nbt(x: i32, z: i32, sections: &[Section], biomes: &[Vec<i32>], block_entities: &[Tag], inhabited: i64, pois: &[(String, (i32, i32, i32))]) -> Tag {
    let states = States::get();
    let list = sections
        .iter()
        .enumerate()
        .map(|(i, s)| {
            compound([
                ("Y", Tag::Byte((i as i32 + lowest_section()) as i8)),
                ("block_states", block_container(states, s)),
                ("biomes", biome_container(biomes.get(i).map_or(&[0; 4096][..], |b| b.as_slice()))),
            ])
        })
        .collect();
    let mut fields: Vec<(String, Tag)> = vec![
        ("DataVersion".to_owned(), Tag::Int(DATA_VERSION)),
        ("xPos".to_owned(), Tag::Int(x)),
        ("yPos".to_owned(), Tag::Int(lowest_section())),
        ("zPos".to_owned(), Tag::Int(z)),
        ("status".to_owned(), Tag::String("minecraft:full".into())),
        ("LastUpdate".to_owned(), Tag::Long(0)),
        ("InhabitedTime".to_owned(), Tag::Long(inhabited)),
        ("sections".to_owned(), Tag::List(list)),
        ("block_entities".to_owned(), Tag::List(block_entities.to_vec())),
    ];
    if let Some(poi) = poi_tag(pois) {
        fields.push(("poi".to_owned(), poi));
    }
    Tag::Compound(fields)
}

/// The point-of-interest type of a block, by its name, as the game saves it
/// in a chunk's `poi` tag. Workstations are each job site's own block.
pub fn poi_type(name: &str) -> Option<&'static str> {
    Some(match name {
        "bell" => "minecraft:bell",
        "lodestone" => "minecraft:lodestone",
        "beehive" | "bee_nest" => "minecraft:bee_nest",
        "nether_portal" => "minecraft:nether_portal",
        "composter" => "minecraft:composter",
        "carved_pumpkin" | "jack_o_lantern" => "minecraft:carved_pumpkin",
        "lectern" => "minecraft:lectern",
        "anvil" | "chipped_anvil" | "damaged_anvil" => "minecraft:anvil",
        "smithing_table" => "minecraft:smithing_table",
        "loom" => "minecraft:loom",
        "cartography_table" => "minecraft:cartography_table",
        "fletching_table" => "minecraft:fletching_table",
        "grindstone" => "minecraft:grindstone",
        "stonecutter" => "minecraft:stonecutter",
        "enchanting_table" => "minecraft:enchanting_table",
        "barrel" => "minecraft:barrel",
        "brewing_stand" => "minecraft:brewing_stand",
        "blast_furnace" => "minecraft:blast_furnace",
        "smoker" => "minecraft:smoker",
        "crafting_table" => "minecraft:crafting_table",
        "furnace" => "minecraft:furnace",
        "shelf" => "minecraft:shelf",
        "chiseled_bookshelf" => "minecraft:chiseled_bookshelf",
        "mushroom_block" => "minecraft:mushroom_block",
        "sculk_catalyst" => "minecraft:sculk_catalyst",
        "sculk_sensor" | "calibrated_sculk_sensor" => "minecraft:sculk_sensor",
        "sculk_shrieker" => "minecraft:sculk_shrieker",
        "decorated_pot" => "minecraft:decorated_pot",
        "crafter" => "minecraft:crafter",
        _ => return None,
    })
}

/// The `poi` tag of a chunk: each type's positions, absolute, in the game's
/// form (`Types` maps a type to lists of three ints). The game keeps them
/// absolute; the chunk's own `xPos`/`zPos` make the chunk-relative ones
/// recoverable.
pub fn poi_tag(pois: &[(String, (i32, i32, i32))]) -> Option<Tag> {
    if pois.is_empty() {
        return None;
    }
    let mut by_type: std::collections::BTreeMap<String, Vec<Tag>> = std::collections::BTreeMap::new();
    for (kind, (x, y, z)) in pois {
        by_type.entry(kind.clone()).or_default().push(Tag::List(vec![Tag::Int(*x), Tag::Int(*y), Tag::Int(*z)]));
    }
    let types: Vec<(String, Tag)> = by_type.into_iter().map(|(k, v)| (k, Tag::List(v))).collect();
    Some(Tag::Compound(vec![("Types".to_owned(), Tag::Compound(types))]))
}

/// The points of interest a saved chunk holds, by type and absolute
/// position, from its `poi` tag's `Types` (each type a list of three ints).
/// The shape is the one `poi_tag` writes; anything not that shape is skipped.
fn pois_of(root: &Tag) -> Vec<(String, (i32, i32, i32))> {
    let mut out = Vec::new();
    let Some(types) = root.get("poi").and_then(|p| p.get("Types")) else { return out };
    let Some(Tag::Compound(entries)) = types else { return out };
    for (kind, list) in entries {
        for position in list.as_list().unwrap_or(&[]) {
            let parts: Vec<i32> = position.as_list().unwrap_or(&[]).iter().filter_map(Tag::as_int).collect();
            if parts.len() == 3 {
                out.push((kind.clone(), (parts[0], parts[1], parts[2])));
            }
        }
    }
    out
}

/// Reads the blocks of a saved chunk. `None` when the chunk was not finished
/// (Titan generates those itself) or is not usable.
pub fn chunk_from_nbt(root: &Tag) -> Option<LoadedChunk> {
    let states = States::get();
    let status = root.get("status").or_else(|| root.get("Status")).and_then(Tag::as_str)?;
    if status != "minecraft:full" && status != "full" {
        return None;
    }
    let (x, z) = (root.get("xPos")?.as_int()?, root.get("zPos")?.as_int()?);
    let mut out = vec![Section::Uniform(0); section_count()];
    for section in root.get("sections")?.as_list()? {
        // One bad section must not lose the rest of the chunk: an imported world
        // can carry a section with no Y, no palette, or a packed index past its
        // palette, and the sections around it are still good. Skip only that one.
        let Some(y) = section.get("Y").and_then(Tag::as_int).map(|y| y - lowest_section()) else { continue };
        let Some(slot) = usize::try_from(y).ok().filter(|y| *y < section_count()) else { continue };
        let Some(blocks) = section.get("block_states") else { continue };
        let Some(palette) = blocks.get("palette").and_then(Tag::as_list) else { continue };
        let palette: Vec<u16> = palette.iter().map(|e| states.lookup(e)).collect();
        out[slot] = match palette.as_slice() {
            [] => continue,
            [only] => Section::Uniform(*only),
            _ => {
                let bits = bits_for(palette.len()).max(4);
                let Some(indices) = blocks.get("data").and_then(Tag::as_longs).and_then(|data| unpack(data, bits, SECTION_VOLUME)) else { continue };
                let mut dense = Box::new([0u16; SECTION_VOLUME]);
                let mut ok = true;
                for (d, i) in dense.iter_mut().zip(indices) {
                    match palette.get(i as usize) {
                        Some(state) => *d = *state,
                        None => { ok = false; break }
                    }
                }
                if !ok { continue }
                Section::from_states(&dense)
            }
        };
    }
    Some(((x, z), out, pois_of(root)))
}

/// A chunk to save: coordinates, blocks, the biome of every block, the block entities, and the
/// ticks players have spent there.
pub type ChunkOut<'a> = (i32, i32, &'a [Section], &'a [Vec<i32>], &'a [Tag], i64);

/// Builds a `.mca` file from chunks given as `(x, z, sections)`.
pub fn encode_region(chunks: &[ChunkOut]) -> Vec<u8> {
    let mut header = vec![0u8; SECTOR * 2];
    let mut body = Vec::new();
    for (x, z, sections, biomes, block_entities, inhabited) in chunks {
        let data = chunk_data(*x, *z, sections, biomes, block_entities, *inhabited, &[]);
        let sector = 2 + body.len() / SECTOR;
        let length = data.len() as u32 + 1;
        body.extend_from_slice(&length.to_be_bytes());
        body.push(2);
        body.extend_from_slice(&data);
        body.resize(body.len().div_ceil(SECTOR) * SECTOR, 0);
        let slot = ((x & 31) + (z & 31) * 32) as usize * 4;
        let count = (5 + data.len()).div_ceil(SECTOR);
        header[slot..slot + 3].copy_from_slice(&(sector as u32).to_be_bytes()[1..]);
        header[slot + 3] = count as u8;
        header[SECTOR + slot..SECTOR + slot + 4].copy_from_slice(&1u32.to_be_bytes());
    }
    header.extend_from_slice(&body);
    header
}

/// A region file of whole chunk tags (the game's `entities` files keep each chunk's
/// creatures so): `(x, z, tag)` for each chunk.
pub fn encode_tag_region(chunks: &[(i32, i32, Tag)]) -> Vec<u8> {
    let mut header = vec![0u8; SECTOR * 2];
    let mut body = Vec::new();
    for (x, z, tag) in chunks {
        let data = nbt::zlib(&nbt::write_root(tag));
        let sector = 2 + body.len() / SECTOR;
        body.extend_from_slice(&(data.len() as u32 + 1).to_be_bytes());
        body.push(2);
        body.extend_from_slice(&data);
        body.resize(body.len().div_ceil(SECTOR) * SECTOR, 0);
        let slot = ((x & 31) + (z & 31) * 32) as usize * 4;
        header[slot..slot + 3].copy_from_slice(&(sector as u32).to_be_bytes()[1..]);
        header[slot + 3] = (5 + data.len()).div_ceil(SECTOR).min(255) as u8;
        header[SECTOR + slot..SECTOR + slot + 4].copy_from_slice(&1u32.to_be_bytes());
    }
    header.extend_from_slice(&body);
    header
}

/// Every chunk tag of a region file, as it is.
pub fn decode_tag_region(bytes: &[u8]) -> Vec<Tag> {
    let mut out = Vec::new();
    if bytes.len() < SECTOR * 2 {
        return out;
    }
    for slot in 0..1024 {
        let e = &bytes[slot * 4..slot * 4 + 4];
        let sector = u32::from_be_bytes([0, e[0], e[1], e[2]]) as usize;
        if sector < 2 || e[3] == 0 {
            continue;
        }
        let Some(start) = sector.checked_mul(SECTOR).filter(|s| s + 5 <= bytes.len()) else { continue };
        let length = u32::from_be_bytes(bytes[start..start + 4].try_into().expect("four")) as usize;
        let Some(data) = (start + 5).checked_add(length.saturating_sub(1)).and_then(|end| bytes.get(start + 5..end)) else { continue };
        let raw = match bytes[start + 4] {
            1 => nbt::ungzip(data),
            2 => nbt::unzlib(data),
            3 => Ok(data.to_vec()),
            _ => continue,
        };
        if let Some(tag) = raw.ok().and_then(|r| nbt::read_root(&r).ok()) {
            out.push(tag);
        }
    }
    out
}

/// One chunk as a region file keeps it: its NBT, compressed with zlib.
pub fn chunk_data(x: i32, z: i32, sections: &[Section], biomes: &[Vec<i32>], block_entities: &[Tag], inhabited: i64, pois: &[(String, (i32, i32, i32))]) -> Vec<u8> {
    nbt::zlib(&nbt::write_root(&chunk_to_nbt(x, z, sections, biomes, block_entities, inhabited, pois)))
}

/// Reads every finished chunk of a `.mca` file. Chunks that cannot be read are skipped.
#[cfg(test)]
pub fn decode_region(bytes: &[u8]) -> Result<Vec<LoadedChunk>, FormatError> {
    decode_region_with(bytes, &mut Besides::default())
}

/// What a region file holds besides blocks: its block entities, and the ticks players have spent in its chunks.
#[derive(Default)]
pub struct Besides {
    pub entities: Vec<Tag>,
    pub inhabited: Vec<((i32, i32), i64)>,
}

/// [`decode_region`], also gathering what else is saved with the chunks.
pub fn decode_region_with(bytes: &[u8], besides: &mut Besides) -> Result<Vec<LoadedChunk>, FormatError> {
    if bytes.len() < SECTOR * 2 {
        return Err(FormatError("region file is too short".into()));
    }
    let mut chunks = Vec::new();
    for slot in 0..1024 {
        let e = &bytes[slot * 4..slot * 4 + 4];
        let sector = u32::from_be_bytes([0, e[0], e[1], e[2]]) as usize;
        if sector < 2 || e[3] == 0 {
            continue;
        }
        let Some(start) = sector.checked_mul(SECTOR).filter(|s| s + 5 <= bytes.len()) else { continue };
        let length = u32::from_be_bytes(bytes[start..start + 4].try_into().expect("four")) as usize;
        let kind = bytes[start + 4];
        let Some(data) = (start + 5).checked_add(length.saturating_sub(1)).and_then(|end| bytes.get(start + 5..end)) else { continue };
        let raw = match kind {
            1 => nbt::ungzip(data),
            2 => nbt::unzlib(data),
            3 => Ok(data.to_vec()),
            _ => continue, // LZ4 and externally stored chunks are not supported
        };
        let Some(root) = raw.ok().and_then(|r| nbt::read_root(&r).ok()) else { continue };
        if let Some(chunk) = chunk_from_nbt(&root) {
            if let Some(ticks) = root.get("InhabitedTime").and_then(crate::script::snbt::number).filter(|n| *n > 0.0) {
                besides.inhabited.push((chunk.0, ticks as i64));
            }
            chunks.push(chunk);
            besides.entities.extend(root.get("block_entities").and_then(Tag::as_list).unwrap_or(&[]).iter().cloned());
        }
    }
    Ok(chunks)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn state_table_round_trips_every_state() {
        let s = States::get();
        for id in (0..37840u16).step_by(7).chain([37839]) {
            assert_eq!(s.lookup(&s.entry(id)), id, "state {id}");
        }
    }

    #[test]
    fn region_round_trip() {
        let mut a = vec![Section::Uniform(0); section_count()];
        a[3] = Section::Uniform(10);
        for i in 0..40 {
            a[5].set(i * 97 % 4096, (i + 1) as u16 * 13);
        }
        let b = vec![Section::Uniform(9); section_count()];
        let bytes = encode_region(&[(33, -1, &a, &[], &[], 0), (40, 5, &b, &[], &[], 0)]);
        assert_eq!(bytes.len() % 4096, 0);
        let mut back = decode_region(&bytes).unwrap();
        back.sort_by_key(|c| c.0);
        assert_eq!(back.len(), 2);
        assert_eq!(back[0].0, (33, -1));
        for (x, y) in back[0].1.iter().zip(&a) {
            assert_eq!(*x.to_dense(), *y.to_dense());
        }
        assert_eq!(*back[1].1[0].to_dense(), *b[0].to_dense());
    }

    #[test]
    fn one_bad_section_does_not_lose_the_chunk() {
        let mut a = vec![Section::Uniform(0); section_count()];
        a[1] = Section::Uniform(9);
        a[2] = Section::Uniform(10);
        let Tag::Compound(mut top) = chunk_to_nbt(3, -1, &a, &[], &[], 0, &[]) else { panic!("root is a compound") };
        // Damage the second section: drop its block_states entirely.
        let Some((_, Tag::List(sections))) = top.iter_mut().find(|(k, _)| k == "sections") else { panic!("no sections") };
        let Tag::Compound(items) = &mut sections[1] else { panic!("section is a compound") };
        items.retain(|(k, _)| k != "block_states");
        let loaded = chunk_from_nbt(&Tag::Compound(top)).expect("one bad section must not lose the chunk");
        assert_eq!(loaded.1[0].to_dense()[0], 0, "section before the bad one kept");
        assert_eq!(loaded.1[1].to_dense()[0], 0, "the bad section falls back to air");
        assert_eq!(loaded.1[2].to_dense()[0], 10, "section after the bad one kept");
    }

    /// Writes a region for the game's own reader to check (see docs/VERIFYING.md).
    #[test]
    #[ignore = "writes /tmp/mca/r.0.0.mca for an external check"]
    fn write_sample_for_the_game() {
        let mut a = vec![Section::Uniform(0); section_count()];
        let mut dense = Box::new([0u16; SECTION_VOLUME]);
        for (i, d) in dense.iter_mut().enumerate() {
            *d = ((i * 9) % 37840) as u16;
        }
        a[5] = Section::from_states(&dense);
        a[7] = Section::Uniform(10);
        std::fs::create_dir_all("/tmp/mca").unwrap();
        let mut biomes = vec![vec![0i32; 4096]; section_count()];
        for (i, b) in biomes[5].iter_mut().enumerate() {
            *b = [1, 5, 8][i % 3];
        }
        std::fs::write("/tmp/mca/r.0.0.mca", encode_region(&[(3, 4, &a, &biomes, &[], 0)])).unwrap();
    }
}
