//! Larger one-off shapes: lakes of lava, rocks in forests, ice spikes, blue ice
//! and icebergs.

use std::collections::HashSet;

use serde_json::Value;

use super::{Ctx, FLAG_GROUND, low_y, Pred, Region, Wg, bare, base_name, state_spec, tag_members};
use crate::density::Data;
use crate::surface::{AIR, Palette};

/// `Mth.ceil` of a float.
fn ceil(x: f32) -> i32 {
    x.ceil() as i32
}

// --- lakes ----------------------------------------------------------------------------

pub(super) struct Lake {
    fluid: u16,
    barrier: u16,
    can_place: Pred,
    can_replace_with_air_or_fluid: Pred,
    can_replace_with_barrier: Pred,
}

pub(super) fn parse_lake(data: &Data, config: &Value, palette: &mut Palette) -> Option<Lake> {
    let mut fluid = state_spec(&config["fluid"])?;
    // The plain fluid block is a source, as the terrain places it.
    if let Some(base) = fluid.strip_suffix("[level=0]") {
        fluid = base.to_owned();
    }
    if base_name(&fluid) == "water" && bare(config["barrier"]["id"].as_str().unwrap_or("")) != "sulfur" {
        // Water lakes also freeze over in the cold; only the sulfur pools,
        // which lie in warm caves, are made here.
        return None;
    }
    Some(Lake {
        fluid: palette.id(&fluid),
        barrier: palette.id(&state_spec(&config["barrier"])?),
        can_place: Pred::parse(data, &config["can_place_feature"])?,
        can_replace_with_air_or_fluid: Pred::parse(data, &config["can_replace_with_air_or_fluid"])?,
        can_replace_with_barrier: Pred::parse(data, &config["can_replace_with_barrier"])?,
    })
}

pub(super) fn place_lake(l: &Lake, region: &mut Region, random: &mut Wg, origin: (i32, i32, i32), ctx: &Ctx) -> bool {
    if origin.1 <= low_y() + 4 {
        return false;
    }
    let origin = (origin.0 - 8, origin.1 - 4, origin.2 - 8);
    let mut grid = vec![false; 2048];
    let spots = random.next_int_bounded(4) + 4;
    for _ in 0..spots {
        let xr = random.next_double() * 6.0 + 3.0;
        let yr = random.next_double() * 4.0 + 2.0;
        let zr = random.next_double() * 6.0 + 3.0;
        let xp = random.next_double() * (16.0 - xr - 2.0) + 1.0 + xr / 2.0;
        let yp = random.next_double() * (8.0 - yr - 4.0) + 2.0 + yr / 2.0;
        let zp = random.next_double() * (16.0 - zr - 2.0) + 1.0 + zr / 2.0;
        for xx in 1..15 {
            for zz in 1..15 {
                for yy in 1..7 {
                    let xd = (f64::from(xx) - xp) / (xr / 2.0);
                    let yd = (f64::from(yy) - yp) / (yr / 2.0);
                    let zd = (f64::from(zz) - zp) / (zr / 2.0);
                    if xd * xd + yd * yd + zd * zd < 1.0 {
                        grid[((xx * 16 + zz) * 8 + yy) as usize] = true;
                    }
                }
            }
        }
    }
    let at = |x: i32, z: i32, y: i32| grid[((x * 16 + z) * 8 + y) as usize];
    // A spot next to the lake that is not in it.
    let edge = |xx: i32, zz: i32, yy: i32| -> bool {
        !at(xx, zz, yy)
            && (xx < 15 && at(xx + 1, zz, yy) || xx > 0 && at(xx - 1, zz, yy) || zz < 15 && at(xx, zz + 1, yy) || zz > 0 && at(xx, zz - 1, yy) || yy < 7 && at(xx, zz, yy + 1) || yy > 0 && at(xx, zz, yy - 1))
    };
    for xx in 0..16 {
        for zz in 0..16 {
            for yy in 0..8 {
                if !edge(xx, zz, yy) {
                    continue;
                }
                let (x, y, z) = (origin.0 + xx, origin.1 + yy, origin.2 + zz);
                let id = region.get(x, y, z);
                if yy >= 4 && ctx.is_fluid(id) {
                    return false;
                }
                if yy < 4 && !ctx.is_solid(id) && id != l.fluid {
                    return false;
                }
                if !l.can_place.test(ctx, region, x, y, z) {
                    return false;
                }
            }
        }
    }
    for xx in 0..16 {
        for zz in 0..16 {
            for yy in 0..8 {
                if !at(xx, zz, yy) {
                    continue;
                }
                let (x, y, z) = (origin.0 + xx, origin.1 + yy, origin.2 + zz);
                if !l.can_replace_with_air_or_fluid.test(ctx, region, x, y, z) {
                    continue;
                }
                region.set(x, y, z, if yy >= 4 { AIR } else { l.fluid });
            }
        }
    }
    if l.barrier != AIR {
        for xx in 0..16 {
            for zz in 0..16 {
                for yy in 0..8 {
                    if !edge(xx, zz, yy) || (yy >= 4 && random.next_int_bounded(2) == 0) {
                        continue;
                    }
                    let (x, y, z) = (origin.0 + xx, origin.1 + yy, origin.2 + zz);
                    if !ctx.is_solid(region.get(x, y, z)) || !l.can_replace_with_barrier.test(ctx, region, x, y, z) {
                        continue;
                    }
                    region.set(x, y, z, l.barrier);
                }
            }
        }
    }
    true
}

// --- rocks ----------------------------------------------------------------------------

pub(super) struct Blob {
    state: u16,
    can_place_on: Pred,
}

pub(super) fn parse_blob(data: &Data, config: &Value, palette: &mut Palette) -> Option<Blob> {
    Some(Blob { state: palette.id(&state_spec(&config["state"])?), can_place_on: Pred::parse(data, &config["can_place_on"])? })
}

pub(super) fn place_blob(b: &Blob, region: &mut Region, random: &mut Wg, mut origin: (i32, i32, i32), ctx: &Ctx) -> bool {
    while origin.1 > low_y() + 3 && !b.can_place_on.test(ctx, region, origin.0, origin.1 - 1, origin.2) {
        origin.1 -= 1;
    }
    if origin.1 <= low_y() + 3 {
        return false;
    }
    for _ in 0..3 {
        let xr = random.next_int_bounded(2);
        let yr = random.next_int_bounded(2);
        let zr = random.next_int_bounded(2);
        let tr = (xr + yr + zr) as f32 * 0.333 + 0.5;
        let limit = f64::from(tr * tr);
        for z in origin.2 - zr..=origin.2 + zr {
            for y in origin.1 - yr..=origin.1 + yr {
                for x in origin.0 - xr..=origin.0 + xr {
                    let (dx, dy, dz) = (x - origin.0, y - origin.1, z - origin.2);
                    if f64::from(dx * dx + dy * dy + dz * dz) <= limit {
                        region.set(x, y, z, b.state);
                    }
                }
            }
        }
        origin = (origin.0 - 1 + random.next_int_bounded(2), origin.1 - random.next_int_bounded(2), origin.2 - 1 + random.next_int_bounded(2));
    }
    true
}

// --- ice spikes -----------------------------------------------------------------------

pub(super) struct Spike {
    state: u16,
    can_place_on: Pred,
    can_replace: Pred,
}

pub(super) fn parse_spike(data: &Data, config: &Value, palette: &mut Palette) -> Option<Spike> {
    Some(Spike {
        state: palette.id(&state_spec(&config["state"])?),
        can_place_on: Pred::parse(data, &config["can_place_on"])?,
        can_replace: Pred::parse(data, &config["can_replace"])?,
    })
}

pub(super) fn place_spike(s: &Spike, region: &mut Region, random: &mut Wg, mut origin: (i32, i32, i32), ctx: &Ctx) -> bool {
    while region.get(origin.0, origin.1, origin.2) == AIR && origin.1 > low_y() + 2 {
        origin.1 -= 1;
    }
    if !s.can_place_on.test(ctx, region, origin.0, origin.1, origin.2) {
        return false;
    }
    origin.1 += random.next_int_bounded(4);
    let height = random.next_int_bounded(4) + 7;
    let width = height / 4 + random.next_int_bounded(2);
    if width > 1 && random.next_int_bounded(60) == 0 {
        origin.1 += 10 + random.next_int_bounded(30);
    }
    let can_set = |region: &Region, x: i32, y: i32, z: i32| region.get(x, y, z) == AIR || s.can_replace.test(ctx, region, x, y, z);
    for y_off in 0..height {
        let scale = (1.0 - y_off as f32 / height as f32) * width as f32;
        let new_width = ceil(scale);
        for xo in -new_width..=new_width {
            let dx = xo.abs() as f32 - 0.25;
            for zo in -new_width..=new_width {
                let dz = zo.abs() as f32 - 0.25;
                if (xo != 0 || zo != 0) && dx * dx + dz * dz > scale * scale {
                    continue;
                }
                if (xo == -new_width || xo == new_width || zo == -new_width || zo == new_width) && random.next_float() > 0.75 {
                    continue;
                }
                let (x, y, z) = (origin.0 + xo, origin.1 + y_off, origin.2 + zo);
                if can_set(region, x, y, z) {
                    region.set(x, y, z, s.state);
                }
                if y_off == 0 || new_width <= 1 {
                    continue;
                }
                let below = origin.1 - y_off;
                if can_set(region, x, below, z) {
                    region.set(x, below, z, s.state);
                }
            }
        }
    }
    let pillar_width = (width - 1).clamp(0, 1);
    for xo in -pillar_width..=pillar_width {
        for zo in -pillar_width..=pillar_width {
            let mut cursor = (origin.0 + xo, origin.1 - 1, origin.2 + zo);
            let mut run_length = 50;
            if xo.abs() == 1 && zo.abs() == 1 {
                run_length = random.next_int_bounded(5);
            }
            while cursor.1 > 50 {
                let here = region.get(cursor.0, cursor.1, cursor.2);
                if !(here == AIR || s.can_replace.test(ctx, region, cursor.0, cursor.1, cursor.2) || here == s.state) {
                    break;
                }
                region.set(cursor.0, cursor.1, cursor.2, s.state);
                cursor.1 -= 1;
                run_length -= 1;
                if run_length > 0 {
                    continue;
                }
                cursor.1 -= random.next_int_bounded(5) + 1;
                run_length = random.next_int_bounded(5);
            }
        }
    }
    true
}

// --- blue ice -------------------------------------------------------------------------

pub(super) struct BlueIce {
    blue_ice: u16,
}

pub(super) fn parse_blue_ice(palette: &mut Palette) -> BlueIce {
    BlueIce { blue_ice: palette.id("blue_ice") }
}

pub(super) fn place_blue_ice(b: &BlueIce, region: &mut Region, random: &mut Wg, origin: (i32, i32, i32), ctx: &Ctx) -> bool {
    const SEA_LEVEL: i32 = 63;
    if origin.1 > SEA_LEVEL - 1 {
        return false;
    }
    let name = |region: &Region, x: i32, y: i32, z: i32| ctx.name(region.get(x, y, z)).to_owned();
    if name(region, origin.0, origin.1, origin.2) != "water" && name(region, origin.0, origin.1 - 1, origin.2) != "water" {
        return false;
    }
    let directions = [(0, 1, 0), (0, 0, -1), (0, 0, 1), (-1, 0, 0), (1, 0, 0)];
    if !directions.iter().any(|d| name(region, origin.0 + d.0, origin.1 + d.1, origin.2 + d.2) == "packed_ice") {
        return false;
    }
    region.set(origin.0, origin.1, origin.2, b.blue_ice);
    let all = [(0, -1, 0), (0, 1, 0), (0, 0, -1), (0, 0, 1), (-1, 0, 0), (1, 0, 0)];
    for _ in 0..200 {
        let y_off = random.next_int_bounded(5) - random.next_int_bounded(6);
        let mut xz_diff = 3;
        if y_off < 2 {
            xz_diff += y_off / 2;
        }
        if xz_diff < 1 {
            continue;
        }
        let dx = random.next_int_bounded(xz_diff) - random.next_int_bounded(xz_diff);
        let dz = random.next_int_bounded(xz_diff) - random.next_int_bounded(xz_diff);
        let pos = (origin.0 + dx, origin.1 + y_off, origin.2 + dz);
        let here = region.get(pos.0, pos.1, pos.2);
        if !(here == AIR || matches!(ctx.name(here), "water" | "packed_ice" | "ice")) {
            continue;
        }
        if all.iter().any(|d| region.get(pos.0 + d.0, pos.1 + d.1, pos.2 + d.2) == b.blue_ice) {
            region.set(pos.0, pos.1, pos.2, b.blue_ice);
        }
    }
    true
}

// --- icebergs -------------------------------------------------------------------------

pub(super) struct Iceberg {
    state: u16,
    snow_block: u16,
    water: u16,
}

pub(super) fn parse_iceberg(config: &Value, palette: &mut Palette) -> Option<Iceberg> {
    Some(Iceberg {
        state: palette.id(&state_spec(&config["state"])?),
        snow_block: palette.id("snow_block"),
        water: palette.id("water"),
    })
}

impl Iceberg {
    fn is_iceberg_state(&self, ctx: &Ctx, id: u16) -> bool {
        matches!(ctx.name(id), "packed_ice" | "snow_block" | "blue_ice")
    }

    fn height_dependent_radius_round(&self, random: &mut Wg, y_off: i32, height: i32, width: i32) -> i32 {
        let k = 3.5 - random.next_float();
        let mut scale = (1.0 - (y_off as f32).powi(2) / (height as f32 * k)) * width as f32;
        if height > 15 + random.next_int_bounded(5) {
            let temp_y_off = if y_off < 3 + random.next_int_bounded(6) { y_off / 2 } else { y_off };
            scale = (1.0 - temp_y_off as f32 / (height as f32 * k * 0.4)) * width as f32;
        }
        ceil(scale / 2.0)
    }

    fn height_dependent_radius_ellipse(y_off: i32, height: i32, width: i32) -> i32 {
        let scale = (1.0 - (y_off as f32).powi(2) / (height as f32 * 1.0)) * width as f32;
        ceil(scale / 2.0)
    }

    fn height_dependent_radius_steep(random: &mut Wg, y_off: i32, height: i32, width: i32) -> i32 {
        let k = 1.0 + random.next_float() / 2.0;
        let scale = (1.0 - y_off as f32 / (height as f32 * k)) * width as f32;
        ceil(scale / 2.0)
    }

    fn signed_distance_circle(xo: i32, zo: i32, origin: (i32, i32), radius: i32, random: &mut Wg) -> f64 {
        let off = 10.0 * random.next_float().clamp(0.2, 0.8) / radius as f32;
        f64::from(off) + f64::from(xo - origin.0).powi(2) + f64::from(zo - origin.1).powi(2) - f64::from(radius).powi(2)
    }

    fn signed_distance_ellipse(xo: i32, zo: i32, origin: (i32, i32), a: i32, c: i32, angle: f64) -> f64 {
        let (dx, dz) = (f64::from(xo - origin.0), f64::from(zo - origin.1));
        ((dx * angle.cos() - dz * angle.sin()) / f64::from(a)).powi(2) + ((dx * angle.sin() + dz * angle.cos()) / f64::from(c)).powi(2) - 1.0
    }

    fn ellipse_c(y_off: i32, height: i32, shape_c: i32) -> i32 {
        let mut c = shape_c;
        if y_off > 0 && height - y_off <= 3 {
            c -= 4 - (height - y_off);
        }
        c
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn place_iceberg(b: &Iceberg, region: &mut Region, random: &mut Wg, origin: (i32, i32, i32), ctx: &Ctx) -> bool {
    const SEA_LEVEL: i32 = 63;
    let origin = (origin.0, SEA_LEVEL, origin.2);
    let snow_on_top = random.next_double() > 0.7;
    let shape_angle = random.next_double() * 2.0 * std::f64::consts::PI;
    let shape_ellipse_a = 11 - random.next_int_bounded(5);
    let shape_ellipse_c = 3 + random.next_int_bounded(3);
    let is_ellipse = random.next_double() > 0.7;
    let mut over_water_height = if is_ellipse { random.next_int_bounded(6) + 6 } else { random.next_int_bounded(15) + 3 };
    if !is_ellipse && random.next_double() > 0.9 {
        over_water_height += random.next_int_bounded(19) + 7;
    }
    let under_water_height = (over_water_height + random.next_int_bounded(11)).min(18);
    let width = (over_water_height + random.next_int_bounded(7) - random.next_int_bounded(5)).min(11);
    let a = if is_ellipse { shape_ellipse_a } else { 11 };
    for xo in -a..a {
        for zo in -a..a {
            for y_off in 0..over_water_height {
                let radius = if is_ellipse { Iceberg::height_dependent_radius_ellipse(y_off, over_water_height, width) } else { b.height_dependent_radius_round(random, y_off, over_water_height, width) };
                if !is_ellipse && xo >= radius {
                    continue;
                }
                generate_block(b, region, random, ctx, origin, over_water_height, xo, y_off, zo, radius, a, is_ellipse, shape_ellipse_c, shape_angle, snow_on_top);
            }
        }
    }
    smooth(b, region, ctx, origin, width, over_water_height, is_ellipse, shape_ellipse_a);
    for xo in -a..a {
        for zo in -a..a {
            let mut y_off = -1;
            while y_off > -under_water_height {
                let new_a = if is_ellipse { ceil(a as f32 * (1.0 - (y_off as f32).powi(2) / (under_water_height as f32 * 8.0))) } else { a };
                let radius = Iceberg::height_dependent_radius_steep(random, -y_off, under_water_height, width);
                if xo < radius {
                    generate_block(b, region, random, ctx, origin, under_water_height, xo, y_off, zo, radius, new_a, is_ellipse, shape_ellipse_c, shape_angle, snow_on_top);
                }
                y_off -= 1;
            }
        }
    }
    let do_cut_out = if is_ellipse { random.next_double() > 0.1 } else { random.next_double() > 0.7 };
    if do_cut_out {
        generate_cut_out(b, random, region, ctx, width, over_water_height, origin, is_ellipse, shape_ellipse_a, shape_angle, shape_ellipse_c);
    }
    true
}

#[allow(clippy::too_many_arguments)]
fn generate_block(b: &Iceberg, region: &mut Region, random: &mut Wg, ctx: &Ctx, origin: (i32, i32, i32), height: i32, xo: i32, y_off: i32, zo: i32, radius: i32, a: i32, is_ellipse: bool, shape_c: i32, shape_angle: f64, snow_on_top: bool) {
    let signed = if is_ellipse { Iceberg::signed_distance_ellipse(xo, zo, (0, 0), a, Iceberg::ellipse_c(y_off, height, shape_c), shape_angle) } else { Iceberg::signed_distance_circle(xo, zo, (0, 0), radius, random) };
    if signed < 0.0 {
        let pos = (origin.0 + xo, origin.1 + y_off, origin.2 + zo);
        let compare = if is_ellipse { -0.5 } else { f64::from(-6 - random.next_int_bounded(3)) };
        if signed > compare && random.next_double() > 0.9 {
            return;
        }
        set_iceberg_block(b, region, random, ctx, pos, height - y_off, height, is_ellipse, snow_on_top);
    }
}

#[allow(clippy::too_many_arguments)]
fn set_iceberg_block(b: &Iceberg, region: &mut Region, random: &mut Wg, ctx: &Ctx, pos: (i32, i32, i32), h_diff: i32, height: i32, is_ellipse: bool, snow_on_top: bool) {
    let state = region.get(pos.0, pos.1, pos.2);
    if state == AIR || matches!(ctx.name(state), "snow_block" | "ice" | "water") {
        let randomness = !is_ellipse || random.next_double() > 0.05;
        let divisor = if is_ellipse { 3 } else { 2 };
        if snow_on_top && ctx.name(state) != "water" && f64::from(h_diff) <= f64::from(random.next_int_bounded((height / divisor).max(1))) + f64::from(height) * 0.6 && randomness {
            region.set(pos.0, pos.1, pos.2, b.snow_block);
        } else {
            region.set(pos.0, pos.1, pos.2, b.state);
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn smooth(b: &Iceberg, region: &mut Region, ctx: &Ctx, origin: (i32, i32, i32), width: i32, height: i32, is_ellipse: bool, shape_ellipse_a: i32) {
    let a = if is_ellipse { shape_ellipse_a } else { width / 2 };
    for x in -a..=a {
        for z in -a..=a {
            for y_off in 0..=height {
                let pos = (origin.0 + x, origin.1 + y_off, origin.2 + z);
                let state = region.get(pos.0, pos.1, pos.2);
                if !b.is_iceberg_state(ctx, state) && ctx.name(state) != "snow" {
                    continue;
                }
                if region.get(pos.0, pos.1 - 1, pos.2) == AIR {
                    region.set(pos.0, pos.1, pos.2, AIR);
                    region.set(pos.0, pos.1 + 1, pos.2, AIR);
                    continue;
                }
                if !b.is_iceberg_state(ctx, state) {
                    continue;
                }
                let sides = [(-1, 0), (1, 0), (0, -1), (0, 1)];
                let counter = sides.iter().filter(|(dx, dz)| !b.is_iceberg_state(ctx, region.get(pos.0 + dx, pos.1, pos.2 + dz))).count();
                if counter < 3 {
                    continue;
                }
                region.set(pos.0, pos.1, pos.2, AIR);
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn generate_cut_out(b: &Iceberg, random: &mut Wg, region: &mut Region, ctx: &Ctx, width: i32, height: i32, origin: (i32, i32, i32), is_ellipse: bool, shape_ellipse_a: i32, shape_angle: f64, shape_ellipse_c: i32) {
    let random_sign_x = if random.next_boolean() { -1 } else { 1 };
    let random_sign_z = if random.next_boolean() { -1 } else { 1 };
    let mut x_off = random.next_int_bounded((width / 2 - 2).max(1));
    if random.next_boolean() {
        x_off = width / 2 + 1 - random.next_int_bounded((width - width / 2 - 1).max(1));
    }
    let mut z_off = random.next_int_bounded((width / 2 - 2).max(1));
    if random.next_boolean() {
        z_off = width / 2 + 1 - random.next_int_bounded((width - width / 2 - 1).max(1));
    }
    if is_ellipse {
        x_off = random.next_int_bounded((shape_ellipse_a - 5).max(1));
        z_off = x_off;
    }
    let local_origin = (random_sign_x * x_off, random_sign_z * z_off);
    let angle = if is_ellipse { shape_angle + std::f64::consts::FRAC_PI_2 } else { random.next_double() * 2.0 * std::f64::consts::PI };
    for y_off in 0..height - 3 {
        let radius = b.height_dependent_radius_round(random, y_off, height, width);
        carve(b, radius, y_off, origin, region, ctx, false, angle, local_origin, shape_ellipse_a, shape_ellipse_c);
    }
    let mut y_off = -1;
    while y_off > -height + random.next_int_bounded(5) {
        let radius = Iceberg::height_dependent_radius_steep(random, -y_off, height, width);
        carve(b, radius, y_off, origin, region, ctx, true, angle, local_origin, shape_ellipse_a, shape_ellipse_c);
        y_off -= 1;
    }
}

#[allow(clippy::too_many_arguments)]
fn carve(b: &Iceberg, radius: i32, y_off: i32, global_origin: (i32, i32, i32), region: &mut Region, ctx: &Ctx, under_water: bool, angle: f64, local_origin: (i32, i32), shape_ellipse_a: i32, shape_ellipse_c: i32) {
    let a = radius + 1 + shape_ellipse_a / 3;
    let c = (radius - 3).min(3) + shape_ellipse_c / 2 - 1;
    for xo in -a..a {
        for zo in -a..a {
            let signed = Iceberg::signed_distance_ellipse(xo, zo, local_origin, a, c, angle);
            let pos = (global_origin.0 + xo, global_origin.1 + y_off, global_origin.2 + zo);
            let state = region.get(pos.0, pos.1, pos.2);
            if !(signed < 0.0) || !(b.is_iceberg_state(ctx, state) || ctx.name(state) == "snow_block") {
                continue;
            }
            if under_water {
                region.set(pos.0, pos.1, pos.2, b.water);
                continue;
            }
            region.set(pos.0, pos.1, pos.2, AIR);
            if ctx.name(region.get(pos.0, pos.1 + 1, pos.2)) == "snow" {
                region.set(pos.0, pos.1 + 1, pos.2, AIR);
            }
        }
    }
}

#[allow(dead_code)]
fn _unused(_: &HashSet<String>, _: &Data, _: u8) {
    let _ = (FLAG_GROUND, tag_members as fn(&Data, &str, &mut HashSet<String>));
}
