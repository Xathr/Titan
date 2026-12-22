//! Crevasses: long cracks in the floor of the ice caves, with water at the
//! bottom and brittle ice left along the rim.

use std::collections::{BTreeMap, HashSet};

use serde_json::Value;

use super::{Ctx, IntProvider, low_y, Pred, Region, Wg, state_spec};
use crate::density::Data;
use crate::surface::{AIR, Palette};

type Pos = (i32, i32, i32);
/// The four sides in the game's order: north, east, south, west.
const SIDES: [(i32, i32); 4] = [(0, -1), (1, 0), (0, 1), (-1, 0)];

pub(super) struct Crevasse {
    max_width: i32,
    max_length: i32,
    min_footprint: usize,
    cursor_search: i32,
    column_search: i32,
    twistiness: f32,
    tapering: f32,
    turn_factor: f32,
    carve_depth: IntProvider,
    fill_depth: IntProvider,
    surface: u16,
    fill: u16,
    carvable: Pred,
    barrier: Pred,
}

pub(super) fn parse(data: &Data, config: &Value, palette: &mut Palette) -> Option<Crevasse> {
    let int = |key: &str| config[key].as_i64().map(|v| v as i32);
    let float = |key: &str| config[key].as_f64().map(|v| v as f32);
    let mut fill = state_spec(&config["fill_block"])?;
    if let Some(base) = fill.strip_suffix("[level=0]") {
        fill = base.to_owned();
    }
    Some(Crevasse {
        max_width: int("max_width")?,
        max_length: int("max_length")?,
        min_footprint: int("min_footprint")? as usize,
        cursor_search: int("cursor_surface_search_range")?,
        column_search: int("column_surface_search_range")?,
        twistiness: float("twistiness")?,
        tapering: float("tapering")?,
        turn_factor: float("turn_factor")?,
        carve_depth: IntProvider::parse(&config["carve_depth"])?,
        fill_depth: IntProvider::parse(&config["fill_depth"])?,
        surface: palette.id(&state_spec(&config["surface_block"])?),
        fill: palette.id(&fill),
        carvable: Pred::parse(data, &config["carvable_blocks"])?,
        barrier: Pred::parse(data, &config["acceptable_barrier"])?,
    })
}

/// One column of the crack: where its top is, what was there, and how far down it goes.
#[derive(Clone, Copy)]
struct Column {
    surface: Pos,
    block: u16,
    depth: i32,
}

impl Column {
    fn bottom(&self) -> i32 {
        self.surface.1 - self.depth
    }
}

type Columns = BTreeMap<(i32, i32), Column>;

impl Crevasse {
    /// The topmost block that can be carved and has air over it, near a height.
    fn find_surface(&self, region: &Region, ctx: &Ctx, center: Pos, range: i32) -> Option<(Pos, u16)> {
        let (x, z) = (center.0, center.2);
        let mut y = center.1 + range / 2;
        let mut above_empty = region.get(x, y + 1, z) == AIR;
        let min_y = low_y().max(y - range);
        while y >= min_y {
            let block = region.get(x, y, z);
            if above_empty && self.carvable.test(ctx, region, x, y, z) {
                return Some(((x, y, z), block));
            }
            above_empty = block == AIR;
            y -= 1;
        }
        None
    }

    fn steep(columns: &Columns, column: &Column) -> bool {
        SIDES.iter().any(|(dx, dz)| columns.get(&(column.surface.0 + dx, column.surface.2 + dz)).is_some_and(|n| (column.surface.1 - n.surface.1).abs() > 1))
    }

    /// Keeps only the columns joined to the start by gentle steps.
    fn connected(columns: Columns, origin: Pos) -> Columns {
        let Some(start) = columns.get(&(origin.0, origin.2)).copied() else { return Columns::new() };
        if Self::steep(&columns, &start) {
            return Columns::new();
        }
        let mut kept = vec![start];
        let mut seen = HashSet::from([(origin.0, origin.2)]);
        let mut index = 0;
        while index < kept.len() {
            let column = kept[index];
            for (dx, dz) in SIDES {
                let key = (column.surface.0 + dx, column.surface.2 + dz);
                let Some(neighbor) = columns.get(&key) else { continue };
                if seen.contains(&key) || Self::steep(&columns, neighbor) {
                    continue;
                }
                kept.push(*neighbor);
                seen.insert(key);
            }
            index += 1;
        }
        kept.into_iter().map(|c| ((c.surface.0, c.surface.2), c)).collect()
    }

    #[allow(clippy::too_many_arguments)]
    fn branch(&self, columns: &mut Columns, region: &Region, ctx: &Ctx, origin: Pos, length: i32, carve_depth: i32, mut yaw: f32, random: &mut Wg) {
        let (mut cursor_x, mut cursor_z) = (f64::from(origin.0), f64::from(origin.2));
        let mut previous_y = origin.1;
        let mut acceleration = 0.0f32;
        for step in 0..length {
            let turn = random.next_gaussian() as f32;
            let magnitude = random.next_float();
            acceleration *= 0.5;
            cursor_x += f64::from(yaw).cos();
            let block_x = cursor_x.floor() as i32;
            acceleration += turn * magnitude * self.twistiness;
            yaw += acceleration * self.turn_factor;
            cursor_z += f64::from(yaw).sin();
            let block_z = cursor_z.floor() as i32;
            let Some((surface, _)) = self.find_surface(region, ctx, (block_x, previous_y, block_z), self.cursor_search) else { continue };
            let progress = step as f32 / length as f32;
            let taper = 1.0 - progress * self.tapering;
            let radius = (self.max_width as f32 * 0.5 * taper).max(0.5);
            let radius_squared = radius * radius;
            let max_depth = ((carve_depth as f32 * taper) as i32).max(1);
            let expanded = radius.ceil() as i32;
            for x in block_x - expanded..=block_x + expanded {
                for z in block_z - expanded..=block_z + expanded {
                    let (dx, dz) = ((x - block_x) as f32, (z - block_z) as f32);
                    if dx * dx + dz * dz > radius_squared || columns.contains_key(&(x, z)) {
                        continue;
                    }
                    let Some((top, block)) = self.find_surface(region, ctx, (x, surface.1, z), self.column_search) else { continue };
                    let mut depth = 1;
                    let mut y = top.1 - 1;
                    while depth < max_depth && self.carvable.test(ctx, region, x, y, z) {
                        y -= 1;
                        depth += 1;
                    }
                    columns.insert((x, z), Column { surface: top, block, depth: depth - 1 });
                }
            }
            previous_y = surface.1;
        }
    }

    fn carve(&self, region: &mut Region, ctx: &Ctx, columns: &Columns, column: &Column, fill_level: i32) {
        let (x, z) = (column.surface.0, column.surface.2);
        let bottom = column.bottom();
        let mut carved = false;
        let mut y = column.surface.1;
        while y >= bottom {
            let fill = y <= fill_level;
            if !fill && SIDES.iter().any(|(dx, dz)| ctx.fluid_of(region.get(x + dx, y, z + dz)) != 0) {
                break;
            }
            let placed = if fill { self.fill } else { AIR };
            // Wall the crack in where it would open onto something that lets water through.
            for (dx, dz) in SIDES {
                let (nx, nz) = (x + dx, z + dz);
                if self.barrier.test(ctx, region, nx, y, nz) || columns.get(&(nx, nz)).is_some_and(|n| y >= n.bottom() && y <= n.surface.1) || ctx.name(region.get(nx, y, nz)) == ctx.name(placed) && (placed != AIR || region.get(nx, y, nz) == AIR) {
                    continue;
                }
                region.set(nx, y, nz, column.block);
            }
            region.set(x, y, z, placed);
            if fill && y == bottom && !self.barrier.test(ctx, region, x, y - 1, z) && ctx.name(region.get(x, y - 1, z)) != ctx.name(placed) {
                region.set(x, y - 1, z, column.block);
            }
            carved = true;
            y -= 1;
        }
        if carved {
            region.set(x, column.surface.1, z, self.surface);
        }
    }
}

pub(super) fn place(c: &Crevasse, region: &mut Region, random: &mut Wg, origin: Pos, ctx: &Ctx) -> bool {
    let carve_depth = c.carve_depth.sample(random);
    if origin.1 <= low_y() + carve_depth {
        return false;
    }
    let length = c.max_length / 2;
    let yaw = random.next_float() * (std::f32::consts::PI * 2.0);
    let fill_depth = c.fill_depth.sample(random);
    let mut columns = Columns::new();
    for direction in 0..2 {
        c.branch(&mut columns, region, ctx, origin, length, carve_depth, yaw + direction as f32 * std::f32::consts::PI, random);
    }
    let columns = Crevasse::connected(columns, origin);
    if columns.len() < c.min_footprint {
        return false;
    }
    let lowest = columns.values().map(|c| c.surface.1).min().unwrap_or(origin.1);
    let fill_level = (origin.1 - fill_depth).min(lowest - 1);
    for column in columns.values() {
        c.carve(region, ctx, &columns, column, fill_level);
    }
    true
}
