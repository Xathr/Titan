//! Sky light and block light for one chunk, worked out as the game's light engine
//! (`SkyLightEngine`, `BlockLightEngine`) would leave them.
//!
//! * **Sky light** is 15 in every cell of a column from the top of the world down to
//!   the last one before a block that dims light or whose shape closes the way down
//!   (`ChunkSkyLightSources`). From there it spreads to the six neighbouring cells,
//!   each step losing the dampening of the cell it enters, and at least one.
//! * **Block light** starts at the emission of glowing blocks and spreads the same way.
//! * Light cannot pass between two cells where the faces they share close it off
//!   together: a slab's flat side, the back of stairs (`Shapes.faceShapeOccludes`).
//!
//! Light reaches 14 blocks, so a chunk is lit together with 14 blocks of each chunk
//! round it (a [`Region`]); only its own cells are kept.
//!
//! Cells are addressed as `((y * 16) + z) * 16 + x` where `y` counts up from
//! one section below the world, so every 4096 consecutive cells are one
//! light section, laid out as the protocol wants them.

use std::collections::VecDeque;
use std::sync::OnceLock;

/// World sections plus one below and one above, which also carry light data.
pub fn light_sections() -> usize {
    crate::world::section_count() + 2
}
pub const CELLS_PER_SECTION: usize = 16 * 16 * 16;
/// Layers of the world itself, below the section that sits underneath it.
pub const BELOW_WORLD: usize = 16;
/// How far light reaches into a chunk from the ones round it.
pub const MARGIN: usize = 14;

pub struct Light {
    pub sky: Vec<u8>,
    pub block: Vec<u8>,
}

/// The cell index for chunk-relative `x`, `z` and `layer` counted from the
/// section below the world.
pub fn cell(x: usize, layer: usize, z: usize) -> usize {
    (layer * 16 + z) * 16 + x
}

/// The shapes that close light off (from the game; see `data/light_shapes.bin`): for each
/// block state the six faces of its shape, as 16 rows of 16 pixels, or none where light
/// goes by the block's dampening alone.
struct Shapes {
    faces: Vec<[u16; 16]>,
    /// Down, up, north, south, west, east: an index into `faces` each.
    sets: Vec<[u8; 6]>,
    of_state: &'static [u8],
}

fn shapes() -> &'static Shapes {
    static SHAPES: OnceLock<Shapes> = OnceLock::new();
    SHAPES.get_or_init(|| {
        let bytes: &'static [u8] = include_bytes!("../data/light_shapes.bin");
        let (faces, sets) = (usize::from(bytes[0]), usize::from(bytes[1]));
        let mut at = 2;
        let faces = (0..faces)
            .map(|_| {
                let face = std::array::from_fn(|r| u16::from_le_bytes([bytes[at + r * 2], bytes[at + r * 2 + 1]]));
                at += 32;
                face
            })
            .collect();
        let sets = (0..sets)
            .map(|_| {
                let set = std::array::from_fn(|f| bytes[at + f]);
                at += 6;
                set
            })
            .collect();
        Shapes { faces, sets, of_state: &bytes[at..] }
    })
}

/// The shape a block state closes light off with (0: none), for a [`Region`].
pub fn shape_of(state: u16) -> u8 {
    shapes().of_state.get(usize::from(state)).copied().unwrap_or(0)
}

/// The six directions, in the order shapes keep their faces, as steps in x, layer and z.
const DIRECTIONS: [(i32, i32, i32); 6] = [(0, -1, 0), (0, 1, 0), (0, 0, -1), (0, 0, 1), (-1, 0, 0), (1, 0, 0)];
const DOWN: usize = 0;

/// Whether light going `direction` from a cell of shape `from` into one of shape `to` is
/// stopped by the faces between them.
fn occludes(from: u8, to: u8, direction: usize) -> bool {
    if from == 0 && to == 0 {
        return false;
    }
    let s = shapes();
    let face = |shape: u8, dir: usize| if shape == 0 { 0 } else { s.sets[usize::from(shape) - 1][dir] };
    let (a, b) = (face(from, direction), face(to, direction ^ 1));
    if a == 1 || b == 1 {
        return true;
    }
    if a == 0 && b == 0 {
        return false;
    }
    let (fa, fb) = (&s.faces[usize::from(a)], &s.faces[usize::from(b)]);
    (0..16).all(|r| fa[r] | fb[r] == 0xFFFF)
}

/// Whether the block over another keeps all light from its top (`getLightDampeningInto`).
pub fn closed_above(state: u16, above: u16, dampening: u8) -> bool {
    dampening >= 15 || occludes(shape_of(state), shape_of(above), 1)
}

/// What a chunk and the blocks round it are made of, for lighting: each cell's dampening,
/// emission and shape, over a square of `width` columns with the chunk in its middle.
pub struct Region {
    pub width: usize,
    /// How many layers from the bottom are looked at: above them is open air, lit by the
    /// sky and too far above any block for block light (15 layers past the highest).
    pub layers: usize,
    pub dampening: Vec<u8>,
    pub emission: Vec<u8>,
    pub shape: Vec<u8>,
}

impl Region {
    /// All air, the chunk with `margin` columns round it, up to `layers`.
    pub fn new(margin: usize, layers: usize) -> Self {
        let width = 16 + 2 * margin;
        let layers = layers.clamp(BELOW_WORLD + 1, light_sections() * 16);
        let cells = width * width * layers;
        Region { width, layers, dampening: vec![0; cells], emission: vec![0; cells], shape: vec![0; cells] }
    }

    /// The index of a cell, by its column in the region and its layer.
    pub fn index(&self, x: usize, layer: usize, z: usize) -> usize {
        (layer * self.width + z) * self.width + x
    }

    fn margin(&self) -> usize {
        (self.width - 16) / 2
    }
}

/// Spreads light outwards from the cells queued, as the game's engine does
/// (`propagateIncrease`): into each neighbour, losing its dampening and at least one,
/// unless the faces between them close the way.
fn spread(region: &Region, levels: &mut [u8], mut queue: [VecDeque<u32>; 16]) {
    let w = region.width as i32;
    let size = (w, region.layers as i32);
    for level in (2..16usize).rev() {
        while let Some(index) = queue[level].pop_front() {
            let index = index as usize;
            if usize::from(levels[index]) != level {
                continue; // raised since it was queued; handled at its new level
            }
            let (x, z, layer) = ((index % size.0 as usize) as i32, ((index / size.0 as usize) % size.0 as usize) as i32, (index / (size.0 * size.0) as usize) as i32);
            for (dir, &(dx, dy, dz)) in DIRECTIONS.iter().enumerate() {
                let (nx, ny, nz) = (x + dx, layer + dy, z + dz);
                if nx < 0 || nz < 0 || ny < 0 || nx >= size.0 || nz >= size.0 || ny >= size.1 {
                    continue;
                }
                let next = ((ny * w + nz) * w + nx) as usize;
                let new = level.saturating_sub(usize::from(region.dampening[next]).max(1));
                if new <= usize::from(levels[next]) {
                    continue;
                }
                if occludes(region.shape[index], region.shape[next], dir) {
                    continue;
                }
                levels[next] = new as u8;
                if new > 1 {
                    queue[new].push_back(next as u32);
                }
            }
        }
    }
}

/// Lights the chunk in the middle of a region.
pub fn compute(region: &Region) -> Light {
    let w = region.width;
    let mut sky = vec![0u8; region.dampening.len()];
    // The lowest cell of each column still under open sky.
    let mut lowest = vec![0usize; w * w];
    for z in 0..w {
        for x in 0..w {
            let mut source = BELOW_WORLD;
            for layer in (BELOW_WORLD..region.layers - 1).rev() {
                let (top, below) = (region.index(x, layer + 1, z), region.index(x, layer, z));
                if region.dampening[below] != 0 || occludes(region.shape[top], region.shape[below], DOWN) {
                    source = layer + 1;
                    break;
                }
            }
            lowest[z * w + x] = source;
            for layer in source..region.layers {
                sky[region.index(x, layer, z)] = 15;
            }
        }
    }
    // Spreading starts only where it can reach something: at a column's lowest source,
    // and beside columns whose sky ends higher up.
    let mut queue: [VecDeque<u32>; 16] = Default::default();
    for z in 0..w {
        for x in 0..w {
            let own = lowest[z * w + x];
            let mut highest_beside = own;
            for (dx, dz) in [(-1i32, 0i32), (1, 0), (0, -1), (0, 1)] {
                let (nx, nz) = (x as i32 + dx, z as i32 + dz);
                if nx >= 0 && nz >= 0 && (nx as usize) < w && (nz as usize) < w {
                    highest_beside = highest_beside.max(lowest[nz as usize * w + nx as usize]);
                }
            }
            for layer in own..highest_beside.max(own + 1).min(region.layers) {
                queue[15].push_back(region.index(x, layer, z) as u32);
            }
        }
    }
    spread(region, &mut sky, queue);

    // Block light starts at the glowing blocks themselves.
    let mut block = region.emission.clone();
    let mut queue: [VecDeque<u32>; 16] = Default::default();
    for (i, &level) in block.iter().enumerate() {
        if level > 1 {
            queue[usize::from(level)].push_back(i as u32);
        }
    }
    spread(region, &mut block, queue);

    // The middle chunk's own cells.
    let m = region.margin();
    let take = |levels: &[u8]| {
        let mut out = vec![0u8; light_sections() * CELLS_PER_SECTION];
        for layer in 0..region.layers {
            for z in 0..16 {
                let from = region.index(m, layer, m + z);
                out[cell(0, layer, z)..cell(0, layer, z) + 16].copy_from_slice(&levels[from..from + 16]);
            }
        }
        out
    };
    let mut sky = take(&sky);
    // Above the layers looked at: open sky.
    sky[cell(0, region.layers, 0)..].fill(15);
    Light { sky, block: take(&block) }
}

/// Packs one level per cell into the protocol's nibble arrays, low nibble first.
#[cfg(test)]
pub fn pack(levels: &[u8]) -> Vec<u8> {
    levels.chunks(2).map(|pair| pair[0] | (pair[1] << 4)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A test world: all air, with cells made opaque or glowing as needed, and
    /// `margin` columns of the chunks round it. Layers are counted from the bottom of
    /// the light volume, so layer 20 is a handful of blocks into the world. Columns are
    /// given chunk-relative (the chunks round it run from `-margin` to `15 + margin`).
    struct Grid(Region);

    impl Grid {
        fn new() -> Self {
            Self::with_margin(0)
        }

        fn with_margin(margin: usize) -> Self {
            Self(Region::new(margin, light_sections() * 16))
        }

        fn at(&self, x: i32, layer: usize, z: i32) -> usize {
            let m = self.0.margin() as i32;
            self.0.index((x + m) as usize, layer, (z + m) as usize)
        }

        fn block(&mut self, x: i32, layer: usize, z: i32, dampening: u8) {
            let i = self.at(x, layer, z);
            self.0.dampening[i] = dampening;
        }

        fn shaped(&mut self, x: i32, layer: usize, z: i32, state: u16) {
            let i = self.at(x, layer, z);
            self.0.shape[i] = shape_of(state);
        }

        fn emitter(&mut self, x: i32, layer: usize, z: i32, level: u8, dampening: u8) {
            let i = self.at(x, layer, z);
            self.0.dampening[i] = dampening;
            self.0.emission[i] = level;
        }

        fn light(&self) -> Light {
            compute(&self.0)
        }
    }

    fn at(levels: &[u8], x: usize, layer: usize, z: usize) -> u8 {
        levels[cell(x, layer, z)]
    }

    #[test]
    fn open_sky_is_fully_lit_and_empty_world_has_no_block_light() {
        let light = Grid::new().light();
        assert!(light.sky[cell(0, BELOW_WORLD, 0)..].iter().all(|l| *l == 15));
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
        assert_eq!(at(&sky, 8, 20, 8), 14, "the whole column below is fed from the open sides");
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
        assert_eq!(at(&sky, 7, 31, 7), 15);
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
    fn water_and_leaves_dim_light_by_one_a_step_and_end_open_sky() {
        let mut g = Grid::new();
        for layer in 25..=30 {
            g.block(4, layer, 4, 1); // a column of water six deep, with open air all round
        }
        for x in 9..=11 {
            for z in 9..=11 {
                g.block(x, 30, z, 15); // a roof...
            }
        }
        g.block(10, 30, 10, 1); // ...with one leaf block in its middle
        let sky = g.light().sky;
        assert_eq!(at(&sky, 4, 31, 4), 15);
        assert_eq!(at(&sky, 4, 30, 4), 14, "inside the first water block");
        assert_eq!(at(&sky, 4, 25, 4), 14, "six deep, but fed from the open sky beside it: one lost");
        assert_eq!(at(&sky, 4, 24, 4), 14, "below the water, fed sideways from open air");
        // Under a leaf the sky is no longer open: one less for the leaf, one for the step down.
        assert_eq!(at(&sky, 10, 30, 10), 14);
        assert_eq!(at(&sky, 10, 29, 10), 13, "under a single leaf block");
        assert_eq!(at(&sky, 10, 20, 10), 13, "and on down, fed from the sides");
    }

    #[test]
    fn under_a_canopy_light_fades_with_each_block_down() {
        let mut g = Grid::new();
        for x in 0..16 {
            for z in 0..16 {
                g.block(x, 40, z, 1); // leaves over the whole chunk
            }
        }
        let sky = g.light().sky;
        assert_eq!(at(&sky, 8, 40, 8), 14);
        assert_eq!(at(&sky, 8, 39, 8), 13);
        assert_eq!(at(&sky, 8, 30, 8), 4);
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
        assert_eq!(at(&block, 11, 40, 8), 6, "light goes around the wall, not through it");
    }

    #[test]
    fn light_comes_in_from_the_chunks_round_it() {
        let mut g = Grid::with_margin(MARGIN);
        for x in 0..16 {
            for z in 0..16 {
                g.block(x, 30, z, 15); // a roof across the whole chunk
            }
        }
        // Open sky to the west, a torch to the east, under the same roof.
        for x in 16..30 {
            for z in 0..16 {
                g.block(x, 30, z, 15);
            }
        }
        g.emitter(18, 29, 5, 14, 0);
        let light = g.light();
        assert_eq!(at(&light.sky, 0, 29, 5), 14, "daylight from the open chunk to the west");
        assert_eq!(at(&light.sky, 5, 29, 5), 9, "and fades going in");
        assert_eq!(at(&light.block, 15, 29, 5), 11, "the torch three blocks into the next chunk");
        assert_eq!(at(&light.block, 5, 29, 5), 1);
    }

    #[test]
    fn slabs_and_stairs_close_light_off_with_their_flat_sides() {
        let states = crate::anvil::States::get();
        let slab = (0..=u16::MAX).find(|&s| states.name(s) == "oak_slab" && states.property(s, "type") == Some("bottom") && states.property(s, "waterlogged") == Some("false")).unwrap();
        let mut g = Grid::new();
        for x in 0..16 {
            for z in 0..16 {
                g.shaped(x, 30, z, slab); // a floor of bottom slabs over the whole chunk
            }
        }
        let sky = g.light().sky;
        assert_eq!(at(&sky, 8, 30, 8), 15, "the open top half of a slab is under open sky");
        assert_eq!(at(&sky, 8, 29, 8), 0, "but nothing comes through its bottom");
    }

    #[test]
    fn pack_puts_the_low_nibble_first() {
        assert_eq!(pack(&[1, 2, 15, 0]), [0x21, 0x0F]);
        assert_eq!(pack(&vec![15; CELLS_PER_SECTION]).len(), 2048);
    }
}
