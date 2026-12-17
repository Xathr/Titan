//! The end's features: the obsidian spikes round the main island with their
//! crystals, the small floating islands, chorus plants, the gateways back
//! towards the middle, and the obsidian platform players arrive on.
//!
//! Each follows the game's code step for step, since every random call matters.

use super::{Ctx, Region, Wg};
use crate::random::LegacyRandom;
use crate::surface::{AIR, Palette};

type Pos = (i32, i32, i32);

/// Makes known every block state the end's features place.
pub(super) fn register(palette: &mut Palette) {
    for name in ["end_stone", "obsidian", "bedrock", "end_gateway", "fire", "chorus_flower[age=5]"] {
        palette.id(name);
    }
    for bits in 0..64u8 {
        palette.id(&chorus_spec(bits));
    }
    for bits in 0..16u8 {
        palette.id(&bars_spec(bits));
    }
}

/// A chorus plant joined on the sides given (bits: down, up, north, east, south, west).
fn chorus_spec(bits: u8) -> String {
    let on = |b: u8| bits & (1 << b) != 0;
    format!("chorus_plant[down={},east={},north={},south={},up={},west={}]", on(0), on(3), on(2), on(4), on(1), on(5))
}

/// Iron bars joined on the sides given (bits: north, south, west, east).
fn bars_spec(bits: u8) -> String {
    let on = |b: u8| bits & (1 << b) != 0;
    format!("iron_bars[east={},north={},south={},waterlogged=false,west={}]", on(3), on(0), on(1), on(2))
}

fn id(ctx: &Ctx, spec: &str) -> u16 {
    ctx.ids.get(spec).copied().unwrap_or(AIR)
}

/// The game's `Mth.floor` for a float, and `Mth.ceil`.
fn floor(v: f32) -> i32 {
    v.floor() as i32
}

fn ceil(v: f32) -> i32 {
    v.ceil() as i32
}

/// `EndIslandFeature`: a small island of end stone, shrinking as it goes down.
pub(super) fn place_island(region: &mut Region, random: &mut Wg, origin: Pos, ctx: &Ctx) -> bool {
    let stone = id(ctx, "end_stone");
    let mut size = random.next_int_bounded(3) as f32 + 4.0;
    let mut y = 0;
    while size > 0.5 {
        for x in floor(-size)..=ceil(size) {
            for z in floor(-size)..=ceil(size) {
                if (x * x + z * z) as f32 <= (size + 1.0) * (size + 1.0) {
                    region.set(origin.0 + x, origin.1 + y, origin.2 + z, stone);
                }
            }
        }
        size -= random.next_int_bounded(2) as f32 + 0.5;
        y -= 1;
    }
    true
}

/// `EndPlatformFeature`: the five by five of obsidian players arrive on, cleared above.
pub(super) fn place_platform(region: &mut Region, origin: Pos, ctx: &Ctx) -> bool {
    let obsidian = id(ctx, "obsidian");
    for dz in -2..=2 {
        for dx in -2..=2 {
            for dy in -1..3 {
                let block = if dy == -1 { obsidian } else { AIR };
                let at = (origin.0 + dx, origin.1 + dy, origin.2 + dz);
                if region.get(at.0, at.1, at.2) != block {
                    region.set(at.0, at.1, at.2, block);
                }
            }
        }
    }
    true
}

/// `EndGatewayFeature`: a gateway in a frame of bedrock.
pub(super) fn place_gateway(region: &mut Region, origin: Pos, ctx: &Ctx) -> bool {
    let (gateway, bedrock) = (id(ctx, "end_gateway"), id(ctx, "bedrock"));
    for z in origin.2 - 1..=origin.2 + 1 {
        for y in origin.1 - 2..=origin.1 + 2 {
            for x in origin.0 - 1..=origin.0 + 1 {
                let (same_x, same_y, same_z) = (x == origin.0, y == origin.1, z == origin.2);
                let end = (y - origin.1).abs() == 2;
                let block = if same_x && same_y && same_z {
                    region.note_creature((x, y, z), "end_gateway");
                    gateway
                } else if same_y {
                    AIR
                } else if end && same_x && same_z {
                    bedrock
                } else if !same_x && !same_z || end {
                    AIR
                } else {
                    bedrock
                };
                region.set(x, y, z, block);
            }
        }
    }
    true
}

/// One of the ten obsidian spikes round the main island.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Spike {
    pub x: i32,
    pub z: i32,
    pub radius: i32,
    pub height: i32,
    /// Caged in iron bars.
    pub guarded: bool,
}

/// The spikes of a world, as `EndSpikeFeature.getSpikesForLevel` makes them from its seed.
pub fn spikes(seed: i64) -> Vec<Spike> {
    let key = LegacyRandom::new(seed).next_long() & 0xFFFF;
    let mut random = LegacyRandom::new(key);
    let mut sizes: Vec<i32> = (0..10).collect();
    for i in (2..=sizes.len()).rev() {
        let swap_to = random.next_int_bounded(i as i32) as usize;
        sizes.swap(i - 1, swap_to);
    }
    (0..10)
        .map(|i| {
            let angle = 2.0 * (-std::f64::consts::PI + 0.314_159_265_358_979_3 * f64::from(i));
            let x = (42.0 * angle.cos()).floor() as i32;
            let z = (42.0 * angle.sin()).floor() as i32;
            let size = sizes[i as usize];
            Spike { x, z, radius: 2 + size / 3, height: 76 + size * 3, guarded: size == 1 || size == 2 }
        })
        .collect()
}

/// `EndSpikeFeature`: the spikes whose middles are in the chunk.
pub(super) fn place_spikes(region: &mut Region, random: &mut Wg, origin: Pos, ctx: &Ctx) -> bool {
    for spike in spikes(ctx.seed) {
        if spike.x >> 4 == origin.0 >> 4 && spike.z >> 4 == origin.2 >> 4 {
            place_spike(region, random, &spike, ctx);
        }
    }
    true
}

fn place_spike(region: &mut Region, random: &mut Wg, spike: &Spike, ctx: &Ctx) {
    let obsidian = id(ctx, "obsidian");
    let r = spike.radius;
    for z in spike.z - r..=spike.z + r {
        for y in ctx.level.0..=spike.height + 10 {
            for x in spike.x - r..=spike.x + r {
                let (dx, dz) = (f64::from(x - spike.x), f64::from(z - spike.z));
                if dx * dx + dz * dz <= f64::from(r * r + 1) && y < spike.height {
                    region.set(x, y, z, obsidian);
                } else if y > 65 {
                    region.set(x, y, z, AIR);
                }
            }
        }
    }
    if spike.guarded {
        for dx in -2..=2i32 {
            for dz in -2..=2i32 {
                for dy in 0..=3 {
                    let (x_side, z_side, top) = (dx.abs() == 2, dz.abs() == 2, dy == 3);
                    if !x_side && !z_side && !top {
                        continue;
                    }
                    let x_edge = dx == -2 || dx == 2 || top;
                    let z_edge = dz == -2 || dz == 2 || top;
                    let bits = u8::from(x_edge && dz != -2) | u8::from(x_edge && dz != 2) << 1 | u8::from(z_edge && dx != -2) << 2 | u8::from(z_edge && dx != 2) << 3;
                    region.set(spike.x + dx, spike.height + dy, spike.z + dz, id(ctx, &bars_spec(bits)));
                }
            }
        }
    }
    // The crystal, turned at random, on bedrock, with a fire under it.
    random.next_float();
    let crystal = (spike.x, spike.height + 1, spike.z);
    region.set(crystal.0, crystal.1 - 1, crystal.2, id(ctx, "bedrock"));
    region.set(crystal.0, crystal.1, crystal.2, id(ctx, "fire"));
    region.note_creature(crystal, "end_crystal");
}

/// `ChorusPlantFeature`: a chorus plant on end stone, grown as a flower grows one.
pub(super) fn place_chorus(region: &mut Region, random: &mut Wg, origin: Pos, ctx: &Ctx) -> bool {
    let below = region.get(origin.0, origin.1 - 1, origin.2);
    if region.get(origin.0, origin.1, origin.2) != AIR || !ctx.supports_chorus.contains(ctx.name(below)) {
        return false;
    }
    set_plant(region, origin, ctx);
    grow(region, random, origin, origin, 8, 0, ctx);
    true
}

const SIDES: [(i32, i32); 4] = [(0, -1), (1, 0), (0, 1), (-1, 0)];

/// `ChorusPlantBlock.getStateWithConnections`, put at a spot.
fn set_plant(region: &mut Region, at: Pos, ctx: &Ctx) {
    let joins = |p: Pos, down: bool| {
        let name = ctx.name(region.get(p.0, p.1, p.2));
        name == "chorus_plant" || name == "chorus_flower" || down && ctx.supports_chorus.contains(name)
    };
    let mut bits = u8::from(joins((at.0, at.1 - 1, at.2), true)) | u8::from(joins((at.0, at.1 + 1, at.2), false)) << 1;
    for (i, (dx, dz)) in SIDES.iter().enumerate() {
        bits |= u8::from(joins((at.0 + dx, at.1, at.2 + dz), false)) << (2 + i);
    }
    region.set(at.0, at.1, at.2, id(ctx, &chorus_spec(bits)));
}

/// `allNeighborsEmpty`: open on every side but the one left out.
fn open_round(region: &Region, at: Pos, except: Option<usize>) -> bool {
    SIDES.iter().enumerate().all(|(i, (dx, dz))| Some(i) == except || region.get(at.0 + dx, at.1, at.2 + dz) == AIR)
}

/// `ChorusFlowerBlock.growTreeRecursive`.
fn grow(region: &mut Region, random: &mut Wg, current: Pos, start: Pos, spread: i32, depth: i32, ctx: &Ctx) {
    let mut height = random.next_int_bounded(4) + 1;
    if depth == 0 {
        height += 1;
    }
    for i in 0..height {
        let target = (current.0, current.1 + i + 1, current.2);
        if !open_round(region, target, None) {
            return;
        }
        set_plant(region, target, ctx);
        set_plant(region, (target.0, target.1 - 1, target.2), ctx);
    }
    let mut stem = false;
    if depth < 4 {
        let mut stems = random.next_int_bounded(4);
        if depth == 0 {
            stems += 1;
        }
        for _ in 0..stems {
            let direction = random.next_int_bounded(4) as usize;
            let (dx, dz) = SIDES[direction];
            let target = (current.0 + dx, current.1 + height, current.2 + dz);
            if (target.0 - start.0).abs() >= spread
                || (target.2 - start.2).abs() >= spread
                || region.get(target.0, target.1, target.2) != AIR
                || region.get(target.0, target.1 - 1, target.2) != AIR
                || !open_round(region, target, Some((direction + 2) % 4))
            {
                continue;
            }
            stem = true;
            set_plant(region, target, ctx);
            set_plant(region, (target.0 - dx, target.1, target.2 - dz), ctx);
            grow(region, random, target, start, spread, depth + 1, ctx);
        }
    }
    if !stem {
        region.set(current.0, current.1 + height, current.2, id(ctx, "chorus_flower[age=5]"));
    }
}
