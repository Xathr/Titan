//! The blocks of one 16x16x16 piece of a chunk, stored compactly.
//!
//! Most sections hold very few different block states, so storing a full
//! 16-bit state per block (8 KiB) wastes most of the memory. A section is
//! therefore kept as the smallest of:
//!
//! * a single state, when every block is the same (two bytes);
//! * a palette of up to 256 states plus a bit-packed index per block, using
//!   only as many bits as the palette needs (512 bytes to 4 KiB);
//! * the raw array, only when more than 256 states are used.
//!
//! The packed form uses the same bit layout as the on-disk format (see
//! `storage`), so saving and loading do not need to convert anything.

pub const SECTION_VOLUME: usize = 16 * 16 * 16;

/// The most distinct states a palette can hold.
const MAX_PALETTE: usize = 256;

/// Smallest number of bits that can index `entries` palette entries (at least 1).
fn bits_for(entries: usize) -> u8 {
    (usize::BITS - (entries - 1).leading_zeros()).max(1) as u8
}

fn read_bits(data: &[u64], index: usize, bits: usize) -> usize {
    let position = index * bits;
    let (word, offset) = (position / 64, position % 64);
    let mut value = data[word] >> offset;
    if offset + bits > 64 {
        value |= data[word + 1] << (64 - offset);
    }
    (value & ((1 << bits) - 1)) as usize
}

fn write_bits(data: &mut [u64], index: usize, bits: usize, value: usize) {
    let position = index * bits;
    let (word, offset) = (position / 64, position % 64);
    let mask = (1u64 << bits) - 1;
    let value = value as u64;
    data[word] = data[word] & !(mask << offset) | (value << offset);
    if offset + bits > 64 {
        let spill = offset + bits - 64;
        let spill_mask = (1u64 << spill) - 1;
        data[word + 1] = data[word + 1] & !spill_mask | (value >> (64 - offset));
    }
}

/// A palette of states and, for each block, the palette entry it uses.
#[derive(Clone, PartialEq, Eq)]
pub struct Packed {
    bits: u8,
    palette: Vec<u16>,
    /// `SECTION_VOLUME * bits` bits, least significant bit first.
    data: Vec<u64>,
}

impl Packed {
    fn words(bits: u8) -> usize {
        SECTION_VOLUME * usize::from(bits) / 64
    }

    /// Every block set to `first`, with `second` available as palette entry 1.
    fn pair(first: u16, second: u16) -> Self {
        Self { bits: 1, palette: vec![first, second], data: vec![0; Self::words(1)] }
    }

    fn get(&self, index: usize) -> u16 {
        self.palette[read_bits(&self.data, index, usize::from(self.bits))]
    }

    fn set_entry(&mut self, index: usize, entry: usize) {
        write_bits(&mut self.data, index, usize::from(self.bits), entry);
    }

    /// Switches to `bits` per block, keeping every block's entry.
    fn repack(&mut self, bits: u8) {
        let mut data = vec![0u64; Self::words(bits)];
        for index in 0..SECTION_VOLUME {
            let entry = read_bits(&self.data, index, usize::from(self.bits));
            write_bits(&mut data, index, usize::from(bits), entry);
        }
        (self.bits, self.data) = (bits, data);
    }

    /// Sets a block, growing the palette if needed. Returns false, changing
    /// nothing, if that would need more than 256 states.
    fn try_set(&mut self, index: usize, state: u16) -> bool {
        let entry = match self.palette.iter().position(|s| *s == state) {
            Some(entry) => entry,
            None => {
                if self.palette.len() == 1 << self.bits {
                    // The palette is full; entries that no block uses any more
                    // may be holding places. Rebuild it before growing.
                    if let Section::Packed(rebuilt) = Section::from_states(&self.to_dense()) {
                        *self = rebuilt;
                    }
                }
                if self.palette.len() >= MAX_PALETTE {
                    return false;
                }
                self.palette.push(state);
                let needed = bits_for(self.palette.len());
                if needed > self.bits {
                    self.repack(needed);
                }
                self.palette.len() - 1
            }
        };
        self.set_entry(index, entry);
        true
    }

    fn to_dense(&self) -> Box<[u16; SECTION_VOLUME]> {
        let mut dense = Box::new([0u16; SECTION_VOLUME]);
        self.read_into(&mut dense);
        dense
    }

    fn read_into(&self, out: &mut [u16; SECTION_VOLUME]) {
        let bits = usize::from(self.bits);
        for (index, state) in out.iter_mut().enumerate() {
            *state = self.palette[read_bits(&self.data, index, bits)];
        }
    }
}

/// A 16x16x16 piece of a chunk. Blocks are indexed `y << 8 | z << 4 | x`.
#[derive(Clone)]
pub enum Section {
    /// Every block is the same state.
    Uniform(u16),
    Packed(Packed),
    /// One state per block; only for sections using more than 256 states.
    Raw(Box<[u16; SECTION_VOLUME]>),
}

impl std::fmt::Debug for Section {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Uniform(state) => write!(f, "Uniform({state})"),
            Self::Packed(p) => write!(f, "Packed({} states, {} bits)", p.palette.len(), p.bits),
            Self::Raw(_) => f.write_str("Raw(..)"),
        }
    }
}

impl Section {
    /// Whether any block of it may be in one of these states (a bit for each).
    pub fn may_hold(&self, states: &[u64]) -> bool {
        let holds = |s: &u16| states[usize::from(*s) / 64] & (1 << (s % 64)) != 0;
        match self {
            Self::Uniform(state) => holds(state),
            Self::Packed(p) => p.palette.iter().any(holds),
            Self::Raw(_) => true,
        }
    }

    pub fn get(&self, index: usize) -> u16 {
        match self {
            Self::Uniform(state) => *state,
            Self::Packed(p) => p.get(index),
            Self::Raw(blocks) => blocks[index],
        }
    }

    pub fn set(&mut self, index: usize, state: u16) {
        if self.get(index) == state {
            return;
        }
        match self {
            Self::Uniform(current) => {
                let mut packed = Packed::pair(*current, state);
                packed.set_entry(index, 1);
                *self = Self::Packed(packed);
            }
            Self::Raw(blocks) => blocks[index] = state,
            Self::Packed(p) => {
                if !p.try_set(index, state) {
                    let mut dense = p.to_dense();
                    dense[index] = state;
                    *self = Self::Raw(dense);
                }
            }
        }
    }

    /// Builds the most compact section holding exactly these blocks.
    pub fn from_states(states: &[u16; SECTION_VOLUME]) -> Self {
        let mut palette: Vec<u16> = Vec::new();
        for state in states {
            if !palette.contains(state) {
                if palette.len() == MAX_PALETTE {
                    return Self::Raw(Box::new(*states));
                }
                palette.push(*state);
            }
        }
        if palette.len() == 1 {
            return Self::Uniform(palette[0]);
        }
        let bits = bits_for(palette.len());
        let mut data = vec![0u64; Packed::words(bits)];
        for (index, state) in states.iter().enumerate() {
            let entry = palette.iter().position(|s| s == state).expect("in the palette");
            write_bits(&mut data, index, usize::from(bits), entry);
        }
        Self::Packed(Packed { bits, palette, data })
    }

    /// Whether any block of the section might satisfy `test` (by its palette).
    pub fn may_hold_any(&self, test: impl Fn(u16) -> bool) -> bool {
        match self {
            Self::Uniform(state) => test(*state),
            Self::Packed(p) => p.palette.iter().any(|s| test(*s)),
            Self::Raw(blocks) => blocks.iter().any(|s| test(*s)),
        }
    }

    /// Every block's state, in order.
    pub fn to_dense(&self) -> Box<[u16; SECTION_VOLUME]> {
        match self {
            Self::Uniform(state) => Box::new([*state; SECTION_VOLUME]),
            Self::Packed(p) => p.to_dense(),
            Self::Raw(blocks) => blocks.clone(),
        }
    }

    /// Copies every block's state into `out`, without allocating.
    pub fn read_into(&self, out: &mut [u16; SECTION_VOLUME]) {
        match self {
            Self::Uniform(state) => out.fill(*state),
            Self::Packed(p) => p.read_into(out),
            Self::Raw(blocks) => out.copy_from_slice(&blocks[..]),
        }
    }

    /// The same blocks in their most compact form: unused palette entries
    /// dropped, the narrowest bit width, a single value where possible.
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn compacted(&self) -> Self {
        match self {
            Self::Uniform(_) => self.clone(),
            _ => Self::from_states(&self.to_dense()),
        }
    }

    /// For saving: `(bits, palette, packed data)` of a section that
    /// [`compacted`](Self::compacted) to a palette, `None` otherwise.
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn palette_parts(&self) -> Option<(u8, &[u16], Vec<u8>)> {
        match self {
            Self::Packed(p) => {
                let bytes = p.data.iter().flat_map(|word| word.to_le_bytes()).collect();
                Some((p.bits, &p.palette, bytes))
            }
            _ => None,
        }
    }

    /// For loading: a section from a saved palette and its packed data.
    /// Returns `None` if the data is the wrong size or names a missing entry.
    pub fn from_palette_parts(bits: u8, palette: Vec<u16>, bytes: &[u8]) -> Option<Self> {
        let expected = SECTION_VOLUME * usize::from(bits) / 8;
        if !(1..=8).contains(&bits) || palette.len() < 2 || palette.len() > 1 << bits || bytes.len() != expected {
            return None;
        }
        let data: Vec<u64> = bytes
            .chunks_exact(8)
            .map(|word| u64::from_le_bytes(word.try_into().expect("eight bytes")))
            .collect();
        let packed = Packed { bits, palette, data };
        let in_range = (0..SECTION_VOLUME)
            .all(|i| read_bits(&packed.data, i, usize::from(bits)) < packed.palette.len());
        in_range.then_some(Self::Packed(packed))
    }

    /// Bytes of memory the blocks occupy.
    pub fn memory(&self) -> usize {
        match self {
            Self::Uniform(_) => 2,
            Self::Packed(p) => p.palette.len() * 2 + p.data.len() * 8,
            Self::Raw(_) => SECTION_VOLUME * 2,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A tiny deterministic random number generator, so tests need no crate.
    struct Rng(u64);

    impl Rng {
        fn next(&mut self) -> u64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            self.0
        }
    }

    fn check_against_model(distinct: usize, edits: usize, seed: u64) {
        let mut rng = Rng(seed);
        let mut section = Section::Uniform(7);
        let mut model = [7u16; SECTION_VOLUME];
        for step in 0..edits {
            let index = (rng.next() % SECTION_VOLUME as u64) as usize;
            let state = (rng.next() % distinct as u64) as u16 + 100;
            section.set(index, state);
            model[index] = state;
            if step % 331 == 0 {
                assert_eq!(section.get(index), state);
            }
        }
        for (index, expected) in model.iter().enumerate() {
            assert_eq!(section.get(index), *expected, "{distinct} states, block {index}");
        }
        assert_eq!(*section.to_dense(), model);
    }

    #[test]
    fn behaves_like_a_plain_array_at_every_width() {
        // Palette sizes either side of each bit-width boundary, including the
        // widths (3, 5, 6, 7) whose entries straddle the 64-bit words.
        for distinct in [1, 2, 3, 4, 5, 8, 9, 16, 17, 31, 32, 33, 63, 64, 65, 100, 128, 129, 200, 255, 256, 257, 300] {
            check_against_model(distinct, 6_000, 0x9e37_79b9_7f4a_7c15 ^ distinct as u64);
        }
    }

    #[test]
    fn picks_the_smallest_representation() {
        let mut s = Section::Uniform(0);
        assert_eq!(s.memory(), 2);
        s.set(5, 1);
        assert!(matches!(&s, Section::Packed(p) if p.bits == 1));
        assert_eq!(s.memory(), 4 + 512, "two states: one bit per block");
        s.set(6, 2);
        s.set(7, 3);
        assert!(matches!(&s, Section::Packed(p) if p.bits == 2));
        for i in 0..9 {
            s.set(10 + i, 50 + i as u16);
        }
        assert!(matches!(&s, Section::Packed(p) if p.bits == 4), "13 states need four bits");
        assert!(s.memory() < 2200);
        // Beyond 256 states it falls back to the plain array.
        for i in 0..300 {
            s.set(i, 1000 + i as u16);
        }
        assert!(matches!(s, Section::Raw(_)));
        assert_eq!(s.memory(), 8192);
    }

    #[test]
    fn a_typical_build_costs_a_fraction_of_the_plain_array() {
        // Ground plus a few materials, the kind of section players actually make.
        let mut dense = [0u16; SECTION_VOLUME];
        for (i, state) in dense.iter_mut().enumerate() {
            *state = match i >> 8 {
                0 => 88,
                1 | 2 => 10,
                3 => 9,
                _ if i % 97 == 0 => 1,
                _ if i % 101 == 0 => 5,
                _ => 0,
            };
        }
        let section = Section::from_states(&dense);
        // Six states need three bits per block: 1.5 KiB instead of 8 KiB.
        assert_eq!(section.memory(), 4096 * 3 / 8 + 6 * 2);
        assert!(section.memory() * 5 < SECTION_VOLUME * 2);
    }

    #[test]
    fn unused_palette_entries_are_reclaimed_before_the_palette_grows() {
        let mut s = Section::Uniform(0);
        // Cycle through many states in one block: the palette would fill with dead entries.
        for state in 1..=1000u16 {
            s.set(0, state);
        }
        let Section::Packed(p) = &s else { panic!("still a palette: {s:?}") };
        assert!(p.palette.len() <= 16, "palette stayed small: {}", p.palette.len());
        assert_eq!(s.get(0), 1000);
        assert_eq!(s.get(1), 0);
    }

    #[test]
    fn compaction_collapses_and_trims() {
        let mut s = Section::Uniform(3);
        s.set(10, 4);
        s.set(10, 3); // back to a single state, but still holding a palette
        assert!(matches!(s.compacted(), Section::Uniform(3)));
        s.set(11, 9);
        s.set(12, 8);
        s.set(11, 3);
        s.set(12, 3);
        s.set(20, 5);
        let Section::Packed(c) = s.compacted() else { panic!() };
        assert_eq!((c.palette.as_slice(), c.bits), ([3u16, 5].as_slice(), 1), "only the two states in use remain");
    }

    #[test]
    fn saved_parts_round_trip_and_bad_ones_are_refused() {
        let mut s = Section::Uniform(0);
        for i in 0..40 {
            s.set(i * 7, (i % 13) as u16 + 1);
        }
        let compact = s.compacted();
        let (bits, palette, bytes) = compact.palette_parts().unwrap();
        let again = Section::from_palette_parts(bits, palette.to_vec(), &bytes).unwrap();
        for i in 0..SECTION_VOLUME {
            assert_eq!(again.get(i), s.get(i));
        }
        // Wrong lengths, bad widths and out-of-range indexes are refused.
        assert!(Section::from_palette_parts(bits, palette.to_vec(), &bytes[1..]).is_none());
        assert!(Section::from_palette_parts(9, palette.to_vec(), &bytes).is_none());
        assert!(Section::from_palette_parts(bits, vec![1], &bytes).is_none(), "one entry is not a palette");
        let mut bad = bytes.clone();
        bad.fill(0xFF);
        assert!(Section::from_palette_parts(bits, palette.to_vec(), &bad).is_none(), "entry 15 does not exist");
    }

    #[test]
    fn read_into_matches_get() {
        let mut s = Section::Uniform(2);
        s.set(77, 9);
        let mut out = [0u16; SECTION_VOLUME];
        s.read_into(&mut out);
        assert_eq!(out[77], 9);
        assert_eq!(out[78], 2);
        Section::Uniform(5).read_into(&mut out);
        assert!(out.iter().all(|b| *b == 5));
    }
}
