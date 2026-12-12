//! Sky light and block light for one chunk.
//!
//! The rules follow vanilla:
//!
//! * **Sky light** is 15 at the top of the world and falls straight down at
//!   full strength through blocks that do not dim light. Each block it
//!   passes through takes off that block's *dampening* (leaves and water 1),
//!   and opaque blocks stop it. From there it spreads to neighbouring cells
//!   (sideways, up and down), losing one level per step plus the dampening of
//!   the cell it enters.
//! * **Block light** starts at the emission level of glowing blocks and
//!   spreads the same way.
//!
//! Cells are addressed as `((y * 16) + z) * 16 + x` where `y` counts up from
//! one section below the world, so every 4096 consecutive cells are one
//! light section, laid out as the protocol wants them.

use std::collections::VecDeque;

/// World sections plus one below and one above, which also carry light data.
pub const LIGHT_SECTIONS: usize = 26;
pub const CELLS_PER_SECTION: usize = 16 * 16 * 16;
pub const CELLS: usize = LIGHT_SECTIONS * CELLS_PER_SECTION;
const LAYERS: usize = LIGHT_SECTIONS * 16;
/// Layers of the world itself, below the section that sits underneath it.
const BELOW_WORLD: i32 = 16;

/// The first free layer in each column just beyond a chunk's four sides.
///
/// Light cannot be computed from the chunk alone: a cell on its edge may be lit
/// by open sky in the next chunk. A column is open from this layer upwards.
pub struct Edges {
    pub west: [u16; 16],
    pub east: [u16; 16],
    pub north: [u16; 16],
    pub south: [u16; 16],
}

impl Edges {
    /// The same height all round.
    pub fn uniform(height: u16) -> Self {
        Self { west: [height; 16], east: [height; 16], north: [height; 16], south: [height; 16] }
    }
}

pub struct Light {
    pub sky: Vec<u8>,
    pub block: Vec<u8>,
}

/// The cell index for chunk-relative `x`, `z` and `layer` counted from the
/// section below the world.
pub fn cell(x: usize, layer: usize, z: usize) -> usize {
    (layer * 16 + z) * 16 + x
}

fn neighbours(index: usize) -> impl Iterator<Item = usize> {
    let (x, z, layer) = (index & 15, (index >> 4) & 15, index >> 8);
    [
        (x > 0).then(|| index - 1),
        (x < 15).then(|| index + 1),
        (z > 0).then(|| index - 16),
        (z < 15).then(|| index + 16),
        (layer > 0).then(|| index - 256),
        (layer + 1 < LAYERS).then(|| index + 256),
    ]
    .into_iter()
    .flatten()
}

/// Spreads light outwards from the cells already holding it.
///
/// `levels` is both the starting point and the result. A cell passes on its
/// level minus one minus the dampening of the neighbour it enters.
fn spread(levels: &mut [u8], dampening: &[u8]) {
    let mut queue: [VecDeque<u32>; 16] = Default::default();
    for (i, &level) in levels.iter().enumerate() {
        if level > 1 {
            queue[usize::from(level)].push_back(i as u32);
        }
    }
    for level in (2..16).rev() {
        while let Some(index) = queue[level].pop_front() {
            let index = index as usize;
            if usize::from(levels[index]) != level {
                continue; // raised since it was queued; handled at its new level
            }
            for next in neighbours(index) {
                let d = usize::from(dampening[next]);
                if d >= 15 {
                    continue;
                }
                let new = level.saturating_sub(1 + d);
                if new > usize::from(levels[next]) {
                    levels[next] = new as u8;
                    if new > 1 {
                        queue[new].push_back(next as u32);
                    }
                }
            }
        }
    }
}

/// Computes both kinds of light for a chunk.
///
/// `dampening` and `emission` hold one entry per cell (see [`cell`]).
pub fn compute(dampening: &[u8], emission: &[u8], edges: &Edges) -> Light {
    assert_eq!(dampening.len(), CELLS);
    assert_eq!(emission.len(), CELLS);

    // Sky light falls straight down each column first.
    let mut sky = vec![0u8; CELLS];
    for z in 0..16 {
        for x in 0..16 {
            let mut level = 15u8;
            for layer in (0..LAYERS).rev() {
                let i = cell(x, layer, z);
                let d = dampening[i];
                level = if d >= 15 { 0 } else { level.saturating_sub(d) };
                sky[i] = level;
            }
        }
    }

    // Light entering from the neighbouring chunks, assuming each of their
    // columns is open sky above its first free layer.
    let outside = |first_free: u16, layer: usize| -> u8 {
        let in_world = layer as i32 - BELOW_WORLD;
        if in_world < 0 { 0 } else if in_world >= i32::from(first_free) { 15 } else { 0 }
    };
    for layer in 0..LAYERS {
        for k in 0..16 {
            for (i, entering) in [
                (cell(0, layer, k), outside(edges.west[k], layer)),
                (cell(15, layer, k), outside(edges.east[k], layer)),
                (cell(k, layer, 0), outside(edges.north[k], layer)),
                (cell(k, layer, 15), outside(edges.south[k], layer)),
            ] {
                let d = dampening[i];
                if d < 15 {
                    let level = entering.saturating_sub(1 + d);
                    sky[i] = sky[i].max(level);
                }
            }
        }
    }
    spread(&mut sky, dampening);

    // Block light starts at the glowing blocks themselves.
    let mut block = emission.to_vec();
    spread(&mut block, dampening);

    Light { sky, block }
}

/// Packs one level per cell into the protocol's nibble arrays, low nibble first.
pub fn pack(levels: &[u8]) -> Vec<u8> {
    levels.chunks(2).map(|pair| pair[0] | (pair[1] << 4)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A test world: all air, with cells made opaque or glowing as needed.
    /// Layers are counted from the bottom of the light volume, so layer 20 is
    /// a handful of blocks into the world.
    struct Grid {
        dampening: Vec<u8>,
        emission: Vec<u8>,
    }

    impl Grid {
        fn new() -> Self {
            Self { dampening: vec![0; CELLS], emission: vec![0; CELLS] }
        }

        fn block(&mut self, x: usize, layer: usize, z: usize, dampening: u8) {
            self.dampening[cell(x, layer, z)] = dampening;
        }

        fn emitter(&mut self, x: usize, layer: usize, z: usize, level: u8, dampening: u8) {
            self.dampening[cell(x, layer, z)] = dampening;
            self.emission[cell(x, layer, z)] = level;
        }

        /// Light with the neighbouring chunks fully dark.
        fn light(&self) -> Light {
            compute(&self.dampening, &self.emission, &Edges::uniform(u16::MAX))
        }
    }

    fn at(levels: &[u8], x: usize, layer: usize, z: usize) -> u8 {
        levels[cell(x, layer, z)]
    }

    #[test]
    fn open_sky_is_fully_lit_and_empty_world_has_no_block_light() {
        let light = Grid::new().light();
        assert!(light.sky.iter().all(|l| *l == 15));
        assert!(light.block.iter().all(|l| *l == 0));
    }

    #[test]
    fn an_opaque_block_blocks_light_below_it_until_it_spreads_in() {
        let mut g = Grid::new();
        g.block(8, 30, 8, 15);
        let sky = g.light().sky;
        assert_eq!(at(&sky, 8, 30, 8), 0, "the block itself");
        assert_eq!(at(&sky, 8, 31, 8), 15, "above it");
        // Directly below, the open column beside it feeds light in sideways.
        assert_eq!(at(&sky, 8, 29, 8), 14);
        assert_eq!(at(&sky, 8, 0, 8), 14, "the whole column below is fed from the open sides");
    }

    #[test]
    fn light_fades_one_level_per_step_under_a_wide_roof() {
        let mut g = Grid::new();
        for x in 3..=12 {
            for z in 3..=12 {
                g.block(x, 30, z, 15); // a 10x10 roof
            }
        }
        let sky = g.light().sky;
        // Cells just under the roof, walking in from the open edge at x=2.
        assert_eq!(at(&sky, 3, 29, 7), 14, "one step in from the edge");
        assert_eq!(at(&sky, 4, 29, 7), 13);
        assert_eq!(at(&sky, 5, 29, 7), 12);
        assert_eq!(at(&sky, 7, 29, 7), 10, "the middle is the farthest from daylight");
        // Higher cells do not matter; the roof is the only cover.
        assert_eq!(at(&sky, 7, 31, 7), 15);
        // Light also drops down below the roof's shadow, one step per cell.
        assert_eq!(at(&sky, 3, 28, 7), 14, "light spreads down and in from the open side at x=2");
    }

    #[test]
    fn transparent_blocks_let_sky_light_straight_through() {
        let mut g = Grid::new();
        g.block(8, 30, 8, 0); // glass: dampening 0
        let sky = g.light().sky;
        assert_eq!(at(&sky, 8, 29, 8), 15, "nothing is lost passing through glass");
    }

    #[test]
    fn leaves_and_water_dim_light_by_one_per_block() {
        let mut g = Grid::new();
        for layer in 25..=30 {
            g.block(4, layer, 4, 1); // a column of water six deep, with open air all round
        }
        g.block(10, 30, 10, 1); // one leaf block
        for x in 9..=11 {
            for z in 9..=11 {
                g.block(x, 30, z, 15); // fence it off from the sides
            }
        }
        g.block(10, 30, 10, 1);
        let sky = g.light().sky;
        assert_eq!(at(&sky, 4, 31, 4), 15);
        assert_eq!(at(&sky, 4, 30, 4), 14, "inside the first water block");
        assert_eq!(at(&sky, 4, 25, 4), 13, "six deep, but fed from the open sky beside it: 15 - 1 - 1");
        assert_eq!(at(&sky, 4, 24, 4), 14, "below the water, fed sideways from open air");
        assert_eq!(at(&sky, 10, 29, 10), 14, "under a single leaf block");
    }

    #[test]
    fn block_light_spreads_in_all_directions_and_fades_to_nothing() {
        let mut g = Grid::new();
        g.emitter(8, 40, 8, 14, 0); // a torch
        let block = g.light().block;
        assert_eq!(at(&block, 8, 40, 8), 14);
        for distance in 1..=14usize {
            assert_eq!(usize::from(at(&block, 8, 40 + distance, 8)), 14 - distance, "up, {distance}");
        }
        assert_eq!(at(&block, 8, 40, 8 + 5), 9);
        assert_eq!(at(&block, 8 + 3, 40, 8 + 4), 7, "light travels by steps, not as the crow flies");
        assert_eq!(at(&block, 8, 40 - 14, 8), 0, "it dies out after 14 steps");
    }

    #[test]
    fn walls_stop_block_light_and_glowing_blocks_keep_their_own_level() {
        let mut g = Grid::new();
        g.emitter(8, 40, 8, 15, 15); // glowstone: opaque but glowing
        for layer in 38..=42 {
            for z in 6..=10 {
                g.block(10, layer, z, 15); // a wall two cells east
            }
        }
        let block = g.light().block;
        assert_eq!(at(&block, 8, 40, 8), 15, "the glowing block itself");
        assert_eq!(at(&block, 9, 40, 8), 14);
        assert_eq!(at(&block, 10, 40, 8), 0, "the wall");
        // Around the wall is 3 up, 3 across and 3 down: 9 steps from the source.
        assert_eq!(at(&block, 11, 40, 8), 6, "light goes around the wall, not through it");
    }

    #[test]
    fn light_enters_from_open_neighbouring_chunks() {
        let mut g = Grid::new();
        for x in 0..16 {
            for z in 0..16 {
                g.block(x, 30, z, 15); // a roof across the whole chunk
            }
        }
        let dark = g.light();
        assert_eq!(at(&dark.sky, 0, 29, 5), 0, "walled in with dark neighbours");
        // With open sky next door (first free layer far below), light comes in from the west.
        let mut edges = Edges::uniform(u16::MAX);
        edges.west = [0; 16];
        let lit = compute(&g.dampening, &g.emission, &edges).sky;
        assert_eq!(at(&lit, 0, 29, 5), 14);
        assert_eq!(at(&lit, 5, 29, 5), 9, "and fades going in");
        assert_eq!(at(&lit, 15, 29, 5), 0, "nothing reaches the far side: 15 steps is too far");
    }

    #[test]
    fn pack_puts_the_low_nibble_first() {
        assert_eq!(pack(&[1, 2, 15, 0]), [0x21, 0x0F]);
        assert_eq!(pack(&vec![15; CELLS_PER_SECTION]).len(), 2048);
    }
}
