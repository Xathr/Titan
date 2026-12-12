//! World generation.
//!
//! Terrain is a pure function of the seed and the position, so nothing needs
//! to be stored for chunks nobody has changed: they are generated again when
//! needed, and only edits are saved to disk. Heights come from layered value
//! noise (continents, hills and a few mountains), with sand and water below
//! sea level, tunnels carved from two more noise fields, and trees placed on a
//! jittered grid.

use crate::section::{SECTION_VOLUME, Section};
use crate::world::{HEIGHT, MIN_Y, SECTIONS, WorldBlocks};

/// Top block of the sea: water fills every column up to this height.
pub const SEA_LEVEL: i32 = 62;

/// Which world to make.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// Bedrock, two layers of dirt, grass: the same everywhere.
    Flat,
    /// Hills, seas, caves and trees.
    Terrain,
}

impl Kind {
    pub fn name(self) -> &'static str {
        match self {
            Self::Flat => "flat",
            Self::Terrain => "terrain",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "flat" => Some(Self::Flat),
            "terrain" => Some(Self::Terrain),
            _ => None,
        }
    }
}

/// Block states the generator places.
#[derive(Debug, Clone, Copy)]
struct Palette {
    air: u16,
    bedrock: u16,
    stone: u16,
    dirt: u16,
    grass: u16,
    sand: u16,
    water: u16,
    log: u16,
    leaves: u16,
}

pub struct Generator {
    kind: Kind,
    seed: u64,
    p: Palette,
}

// --- noise ---------------------------------------------------------------

fn mix(mut h: u64) -> u64 {
    h ^= h >> 33;
    h = h.wrapping_mul(0xff51_afd7_ed55_8ccd);
    h ^= h >> 33;
    h = h.wrapping_mul(0xc4ce_b9fe_1a85_ec53);
    h ^ (h >> 33)
}

/// A repeatable pseudo-random number for a lattice point, in -1 to 1.
fn lattice(seed: u64, x: i32, y: i32, z: i32) -> f64 {
    let h = mix(
        seed ^ (x as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15)
            ^ (y as u64).wrapping_mul(0xC2B2_AE3D_27D4_EB4F).rotate_left(21)
            ^ (z as u64).wrapping_mul(0x1656_67B1_9E37_79F9).rotate_left(42),
    );
    (h >> 11) as f64 / (1u64 << 53) as f64 * 2.0 - 1.0
}

fn fade(t: f64) -> f64 {
    t * t * t * (t * (t * 6.0 - 15.0) + 10.0)
}

fn lerp(a: f64, b: f64, t: f64) -> f64 {
    a + (b - a) * t
}

fn noise2(seed: u64, x: f64, z: f64) -> f64 {
    let (x0, z0) = (x.floor(), z.floor());
    let (fx, fz) = (fade(x - x0), fade(z - z0));
    let (x0, z0) = (x0 as i32, z0 as i32);
    let v = |dx, dz| lattice(seed, x0 + dx, 0, z0 + dz);
    lerp(lerp(v(0, 0), v(1, 0), fx), lerp(v(0, 1), v(1, 1), fx), fz)
}

fn noise3(seed: u64, x: f64, y: f64, z: f64) -> f64 {
    let (x0, y0, z0) = (x.floor(), y.floor(), z.floor());
    let (fx, fy, fz) = (fade(x - x0), fade(y - y0), fade(z - z0));
    let (x0, y0, z0) = (x0 as i32, y0 as i32, z0 as i32);
    let v = |dx, dy, dz| lattice(seed, x0 + dx, y0 + dy, z0 + dz);
    let plane = |dy| {
        lerp(
            lerp(v(0, dy, 0), v(1, dy, 0), fx),
            lerp(v(0, dy, 1), v(1, dy, 1), fx),
            fz,
        )
    };
    lerp(plane(0), plane(1), fy)
}

/// Layers of 2D noise, each twice as fine and half as strong; about -1 to 1.
fn fbm2(seed: u64, x: f64, z: f64, octaves: u32) -> f64 {
    let (mut sum, mut amp, mut norm, mut freq) = (0.0, 1.0, 0.0, 1.0);
    for octave in 0..octaves {
        sum += amp * noise2(seed.wrapping_add(u64::from(octave) * 0x51), x * freq, z * freq);
        norm += amp;
        amp *= 0.5;
        freq *= 2.0;
    }
    sum / norm
}

// --- the generator ---------------------------------------------------------

const TREE_CELL: i32 = 8;

impl Generator {
    pub fn new(kind: Kind, seed: u64, blocks: &WorldBlocks) -> Self {
        let state = |spec: &str| blocks.parse_state(spec).unwrap_or_else(|e| panic!("generator block {spec}: {e}"));
        let p = Palette {
            air: 0,
            bedrock: state("bedrock"),
            stone: state("stone"),
            dirt: state("dirt"),
            grass: state("grass_block"),
            sand: state("sand"),
            water: state("water"),
            log: state("oak_log[axis=y]"),
            leaves: state("oak_leaves[persistent=true]"),
        };
        Self { kind, seed, p }
    }

    pub fn kind(&self) -> Kind {
        self.kind
    }

    pub fn seed(&self) -> u64 {
        self.seed
    }

    /// Height of the ground (top solid block) at a column.
    pub fn surface(&self, x: i32, z: i32) -> i32 {
        let (fx, fz) = (f64::from(x), f64::from(z));
        let continent = fbm2(self.seed, fx / 400.0, fz / 400.0, 3);
        let hills = fbm2(self.seed ^ 0xA5A5, fx / 80.0, fz / 80.0, 4);
        let ridge = fbm2(self.seed ^ 0x5A5A, fx / 220.0, fz / 220.0, 3);
        let mountain = (ridge - 0.12).max(0.0);
        let height = 68.0 + continent * 30.0 + hills * 12.0 + mountain * mountain * 120.0;
        (height.round() as i32).clamp(MIN_Y + 8, MIN_Y + HEIGHT - 40)
    }

    /// The first layer above the highest block in a column, counted from the
    /// bottom of the world, ignoring trees. For lighting the next chunk over.
    pub fn column_top(&self, x: i32, z: i32) -> u16 {
        match self.kind {
            Kind::Flat => 4,
            Kind::Terrain => (self.surface(x, z).max(SEA_LEVEL) - MIN_Y + 1) as u16,
        }
    }

    /// Where new players appear: a standing place on land near the origin.
    pub fn spawn_point(&self) -> (f64, f64, f64) {
        match self.kind {
            Kind::Flat => (0.5, f64::from(MIN_Y + 4), 0.5),
            Kind::Terrain => {
                let mut best = (0, 0);
                'search: for ring in 0..40 {
                    let r = ring * 8;
                    for step in 0..=(ring * 2).max(1) {
                        let t = step * 8 - r;
                        for (x, z) in [(t, -r), (t, r), (-r, t), (r, t)] {
                            if self.surface(x, z) > SEA_LEVEL + 1 {
                                best = (x, z);
                                break 'search;
                            }
                        }
                    }
                }
                (f64::from(best.0) + 0.5, f64::from(self.surface(best.0, best.1) + 1), f64::from(best.1) + 0.5)
            }
        }
    }

    /// The blocks of the chunk at `(cx, cz)`, one section per 16 layers.
    pub fn chunk(&self, cx: i32, cz: i32) -> Vec<Section> {
        match self.kind {
            Kind::Flat => self.flat(),
            Kind::Terrain => self.terrain(cx, cz),
        }
    }

    fn flat(&self) -> Vec<Section> {
        let mut ground = [self.p.air; SECTION_VOLUME];
        for (i, state) in ground.iter_mut().enumerate() {
            *state = match i >> 8 {
                0 => self.p.bedrock,
                1 | 2 => self.p.dirt,
                3 => self.p.grass,
                _ => self.p.air,
            };
        }
        let mut sections = vec![Section::from_states(&ground)];
        sections.resize(SECTIONS, Section::Uniform(self.p.air));
        sections
    }

    fn terrain(&self, cx: i32, cz: i32) -> Vec<Section> {
        let p = self.p;
        let (bx, bz) = (cx * 16, cz * 16);
        let mut surface = [0i32; 256];
        for (i, s) in surface.iter_mut().enumerate() {
            *s = self.surface(bx + (i & 15) as i32, bz + (i >> 4) as i32);
        }
        let tallest = surface.iter().copied().max().unwrap_or(0).max(SEA_LEVEL);
        // Sections that can hold anything, plus room for tree tops.
        let used = (((tallest + 8 - MIN_Y) >> 4) as usize + 1).min(SECTIONS);
        let mut dense: Vec<[u16; SECTION_VOLUME]> = vec![[p.air; SECTION_VOLUME]; used];
        let set = |dense: &mut Vec<[u16; SECTION_VOLUME]>, x: i32, y: i32, z: i32, state: u16| {
            let layer = y - MIN_Y;
            dense[(layer >> 4) as usize][(((layer & 15) << 8) | ((z & 15) << 4) | (x & 15)) as usize] = state;
        };

        let caves = self.cave_field(bx, bz, tallest);
        for (i, &top) in surface.iter().enumerate() {
            let (x, z) = ((i & 15) as i32, (i >> 4) as i32);
            let beach = top <= SEA_LEVEL + 1;
            for y in MIN_Y..=top.max(SEA_LEVEL) {
                let state = if y > top {
                    p.water
                } else if y == MIN_Y {
                    p.bedrock
                } else if y == top {
                    if beach { p.sand } else { p.grass }
                } else if y >= top - 3 {
                    if beach { p.sand } else { p.dirt }
                } else {
                    p.stone
                };
                // Tunnels stay well below the surface so they never drain the sea.
                let carve = y > MIN_Y + 4 && y < top - 6 && caves.carved(x, y, z);
                set(&mut dense, x, y, z, if carve { p.air } else { state });
            }
        }

        self.plant_trees(cx, cz, &surface, &mut |x, y, z, state, only_air| {
            if !(0..16).contains(&x) || !(0..16).contains(&z) || y < MIN_Y {
                return;
            }
            let layer = y - MIN_Y;
            if (layer >> 4) as usize >= used {
                return;
            }
            let index = (((layer & 15) << 8) | (z << 4) | x) as usize;
            let cell = &mut dense[(layer >> 4) as usize][index];
            if !only_air || *cell == p.air || *cell == p.leaves {
                *cell = state;
            }
        });

        let mut sections: Vec<Section> = dense.iter().map(Section::from_states).collect();
        sections.resize(SECTIONS, Section::Uniform(p.air));
        sections
    }

    /// Tunnel noise sampled every 4 blocks and interpolated in between, which
    /// is about a fiftieth of the work of sampling every block.
    fn cave_field(&self, bx: i32, bz: i32, tallest: i32) -> Caves {
        let layers = (((tallest - MIN_Y) >> 2) + 2) as usize;
        let mut field = vec![0.0f32; 5 * 5 * layers];
        for gx in 0..5 {
            for gz in 0..5 {
                for gy in 0..layers {
                    let (x, y, z) = (f64::from(bx + gx as i32 * 4), f64::from(MIN_Y + gy as i32 * 4), f64::from(bz + gz as i32 * 4));
                    let a = noise3(self.seed ^ 0xCAFE, x / 48.0, y / 28.0, z / 48.0);
                    let b = noise3(self.seed ^ 0xBEEF, x / 48.0, y / 28.0, z / 48.0);
                    // Tunnels run where two independent fields are both near zero.
                    field[(gx * 5 + gz) * layers + gy] = (a * a + b * b) as f32;
                }
            }
        }
        Caves { field, layers }
    }

    /// Calls `put(x, y, z, state, only_air)` for every tree block that could
    /// land in chunk `(cx, cz)`, in chunk-relative x and z.
    fn plant_trees(&self, cx: i32, cz: i32, surface: &[i32; 256], put: &mut impl FnMut(i32, i32, i32, u16, bool)) {
        let p = self.p;
        let (bx, bz) = (cx * 16, cz * 16);
        let (gx0, gx1) = ((bx - 2).div_euclid(TREE_CELL), (bx + 17).div_euclid(TREE_CELL));
        let (gz0, gz1) = ((bz - 2).div_euclid(TREE_CELL), (bz + 17).div_euclid(TREE_CELL));
        for gx in gx0..=gx1 {
            for gz in gz0..=gz1 {
                let h = mix(self.seed ^ 0x7733 ^ ((gx as u64) << 32) ^ (gz as u32 as u64));
                let (rx, rz) = (gx * TREE_CELL + (h & 7) as i32, gz * TREE_CELL + ((h >> 3) & 7) as i32);
                let forest = fbm2(self.seed ^ 0xF0F0, f64::from(rx) / 150.0, f64::from(rz) / 150.0, 2);
                let chance = if forest > 0.0 { 0.7 } else { 0.06 };
                if ((h >> 8) & 0xFFFF) as f64 / 65536.0 >= chance {
                    continue;
                }
                let ground = if (bx..bx + 16).contains(&rx) && (bz..bz + 16).contains(&rz) {
                    surface[((rz - bz) as usize) << 4 | (rx - bx) as usize]
                } else {
                    self.surface(rx, rz)
                };
                if ground <= SEA_LEVEL + 1 || ground > 118 {
                    continue;
                }
                let tall = 4 + ((h >> 28) % 3) as i32;
                let (lx, lz) = (rx - bx, rz - bz);
                for dy in 1..=tall {
                    put(lx, ground + dy, lz, p.log, true);
                }
                for dy in (tall - 2)..=(tall + 1) {
                    let radius: i32 = if dy < tall { 2 } else { 1 };
                    for dx in -radius..=radius {
                        for dz in -radius..=radius {
                            let corner = dx.abs() == radius && dz.abs() == radius;
                            if corner && (radius == 2 || dy > tall) {
                                continue;
                            }
                            if dx == 0 && dz == 0 && dy <= tall {
                                continue; // the trunk
                            }
                            put(lx + dx, ground + dy, lz + dz, p.leaves, true);
                        }
                    }
                }
            }
        }
    }
}

struct Caves {
    field: Vec<f32>,
    layers: usize,
}

impl Caves {
    /// Whether the block at chunk-relative `x`, world `y`, `z` is inside a tunnel.
    fn carved(&self, x: i32, y: i32, z: i32) -> bool {
        let (fx, fz) = ((x & 15) as f32 / 4.0, (z & 15) as f32 / 4.0);
        let fy = (y - MIN_Y) as f32 / 4.0;
        let (x0, z0, y0) = (fx as usize, fz as usize, fy as usize);
        let (tx, tz, ty) = (fx - x0 as f32, fz - z0 as f32, fy - y0 as f32);
        let at = |dx: usize, dz: usize, dy: usize| self.field[((x0 + dx) * 5 + z0 + dz) * self.layers + (y0 + dy).min(self.layers - 1)];
        let mix = |a: f32, b: f32, t: f32| a + (b - a) * t;
        let plane = |dy| mix(mix(at(0, 0, dy), at(1, 0, dy), tx), mix(at(0, 1, dy), at(1, 1, dy), tx), tz);
        mix(plane(0), plane(1), ty) < 0.03
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn generator(kind: Kind, seed: u64) -> Generator {
        Generator::new(kind, seed, &WorldBlocks::load())
    }

    #[test]
    fn the_same_seed_makes_the_same_world_and_another_seed_a_different_one() {
        let (a, b, c) = (generator(Kind::Terrain, 7), generator(Kind::Terrain, 7), generator(Kind::Terrain, 8));
        for (x, z) in [(0, 0), (123, -456), (-9000, 700)] {
            assert_eq!(a.surface(x, z), b.surface(x, z));
        }
        assert!((0..20).any(|i| a.surface(i * 50, -i * 30) != c.surface(i * 50, -i * 30)));
        let blocks = |g: &Generator| (0..SECTIONS).map(|i| g.chunk(3, -2)[i].get(77)).collect::<Vec<_>>();
        assert_eq!(blocks(&a), blocks(&b));
    }

    #[test]
    fn the_land_has_hills_seas_and_a_dry_spawn() {
        let g = generator(Kind::Terrain, 12345);
        let mut heights = Vec::new();
        for x in (-2000..2000).step_by(40) {
            for z in (-2000..2000).step_by(40) {
                heights.push(g.surface(x, z));
            }
        }
        let n = heights.len() as f64;
        let sea = heights.iter().filter(|h| **h <= SEA_LEVEL).count() as f64 / n;
        let high = heights.iter().filter(|h| **h > 100).count() as f64 / n;
        println!("min {} max {} sea {sea:.2} high {high:.3}", heights.iter().min().unwrap(), heights.iter().max().unwrap());
        assert!((0.05..0.6).contains(&sea), "sea fraction {sea}");
        assert!(heights.iter().max().unwrap() - heights.iter().min().unwrap() > 40, "some relief");
        let (x, y, z) = g.spawn_point();
        assert!(y as i32 > SEA_LEVEL + 1 && g.surface(x as i32, z as i32) + 1 == y as i32, "spawn is on dry land: {y}");
    }

    #[test]
    fn chunks_have_bedrock_a_surface_and_hold_trees_and_caves() {
        let blocks = WorldBlocks::load();
        let g = Generator::new(Kind::Terrain, 99, &blocks);
        let (mut logs, mut carved, mut underground, mut water) = (0, 0, 0, 0);
        for cx in -6..6 {
            for cz in -6..6 {
                let sections = g.chunk(cx, cz);
                assert_eq!(sections.len(), SECTIONS);
                for i in 0..256usize {
                    assert_eq!(sections[0].get(i), g.p.bedrock, "bedrock floor at {i}");
                }
                let mut dense = [0u16; SECTION_VOLUME];
                for (s, section) in sections.iter().enumerate() {
                    section.read_into(&mut dense);
                    for (i, state) in dense.iter().enumerate() {
                        let y = MIN_Y + (s * 16) as i32 + (i >> 8) as i32;
                        let (x, z) = (cx * 16 + (i & 15) as i32, cz * 16 + ((i >> 4) & 15) as i32);
                        logs += usize::from(*state == g.p.log);
                        water += usize::from(*state == g.p.water);
                        if y > MIN_Y + 4 && y < g.surface(x, z) - 6 {
                            underground += 1;
                            carved += usize::from(*state == g.p.air);
                        }
                    }
                }
            }
        }
        let cave_share = carved as f64 / underground as f64;
        println!("logs {logs} water {water} cave share {cave_share:.3}");
        assert!(logs > 50, "trees grow ({logs} log blocks)");
        assert!((0.005..0.25).contains(&cave_share), "cave share {cave_share}");
        assert!(water > 0, "there is a sea");
    }

    #[test]
    fn trees_cross_chunk_borders_without_seams() {
        // A tree whose leaves reach into the next chunk must appear on both sides:
        // generate a 2x2 block of chunks and check every leaf has a log within 3 blocks.
        let mut dense = [0u16; SECTION_VOLUME];
        let mut leaves = Vec::new();
        let mut logs = std::collections::HashSet::new();
        let mut chosen = None;
        // Find a seed that has a wood near the origin.
        for seed in 1..60 {
            let g = generator(Kind::Terrain, seed);
            leaves.clear();
            logs.clear();
            for cx in 0..3 {
                for cz in 0..3 {
                    for (s, section) in g.chunk(cx, cz).iter().enumerate() {
                        section.read_into(&mut dense);
                        for (i, state) in dense.iter().enumerate() {
                            let pos = (cx * 16 + (i & 15) as i32, MIN_Y + (s * 16) as i32 + (i >> 8) as i32, cz * 16 + ((i >> 4) & 15) as i32);
                            if *state == g.p.leaves {
                                leaves.push(pos);
                            } else if *state == g.p.log {
                                logs.insert(pos);
                            }
                        }
                    }
                }
            }
            chosen = Some(g);
            if leaves.len() > 40 {
                break;
            }
        }
        assert!(chosen.is_some());
        assert!(!leaves.is_empty());
        let interior = |p: &(i32, i32, i32)| p.0 >= 8 && p.0 < 40 && p.2 >= 8 && p.2 < 40;
        for leaf in leaves.iter().filter(|p| interior(p)) {
            let near = (-3..=3).any(|dx| (-3..=3).any(|dz| (-7..=1).any(|dy| logs.contains(&(leaf.0 + dx, leaf.1 + dy, leaf.2 + dz)))));
            assert!(near, "leaf at {leaf:?} has no tree");
        }
    }

    #[test]
    fn flat_matches_the_classic_superflat() {
        let g = generator(Kind::Flat, 0);
        let sections = g.chunk(5, 5);
        let layer = |y: i32| sections[((y - MIN_Y) >> 4) as usize].get((((y - MIN_Y) & 15) << 8) as usize);
        assert_eq!([layer(-64), layer(-63), layer(-62), layer(-61), layer(-60)], [88, 10, 10, 9, 0]);
        assert_eq!(g.spawn_point(), (0.5, -60.0, 0.5));
    }
}
