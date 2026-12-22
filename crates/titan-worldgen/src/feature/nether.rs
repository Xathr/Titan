//! The nether's features: basalt pillars and column clusters, deltas of lava
//! and magma, blobs of basalt and blackstone, glowstone and wart blocks that
//! spread over a ceiling, and the huge crimson and warped fungi.
//!
//! Each follows the game's code step for step, since every random call matters.

use std::collections::HashSet;

use serde_json::Value;

use super::{Ctx, IntProvider, Placed, Pred, Region, StateSource, Wg, bare, block_name, parse_reference, state_spec, tag_members};
use crate::density::Data;
use crate::surface::{AIR, Palette};

type Pos = (i32, i32, i32);

/// The six directions in the game's order: down, up, north, south, west, east.
const DIRS: [Pos; 6] = [(0, -1, 0), (0, 1, 0), (0, 0, -1), (0, 0, 1), (-1, 0, 0), (1, 0, 0)];

/// Block names from a name, a `#tag` or a list of either.
fn block_set(data: &Data, v: &Value) -> HashSet<String> {
    let mut out = HashSet::new();
    let items: Vec<&Value> = match v {
        Value::Array(list) => list.iter().collect(),
        one => vec![one],
    };
    for item in items {
        let Some(name) = item.as_str() else { continue };
        match name.strip_prefix('#') {
            Some(tag) => tag_members(data, tag, &mut out),
            None => {
                out.insert(bare(name).to_owned());
            }
        }
    }
    out
}

/// The game's `Mth.nextInt`: `min` to `max` inclusive.
fn between(random: &mut Wg, min: i32, max: i32) -> i32 {
    if min >= max { min } else { random.next_int_bounded(max - min + 1) + min }
}

fn manhattan(a: Pos, b: Pos) -> i32 {
    (a.0 - b.0).abs() + (a.1 - b.1).abs() + (a.2 - b.2).abs()
}

/// The game's `BlockPos.withinBoxByManhattanDistance`: the spots of a box, by
/// rings of growing distance, in the game's order.
fn manhattan_ordered(origin: Pos, reach: Pos) -> Vec<Pos> {
    let max_depth = reach.0 + reach.1 + reach.2;
    let mut out = Vec::new();
    for depth in 0..=max_depth {
        let max_x = reach.0.min(depth);
        for x in -max_x..=max_x {
            let max_y = reach.1.min(depth - x.abs());
            for y in -max_y..=max_y {
                let z = depth - x.abs() - y.abs();
                if z <= reach.2 {
                    out.push((origin.0 + x, origin.1 + y, origin.2 + z));
                    if z != 0 {
                        out.push((origin.0 + x, origin.1 + y, origin.2 - z));
                    }
                }
            }
        }
    }
    out
}

/// A pillar of one block from a spot, up or down, while it can replace (and
/// a chance holds), then a feature at its last block.
pub(super) struct Pillar {
    block: StateSource,
    can_replace: Pred,
    step: i32,
    chance: f32,
    pub(super) cap: Option<Box<Placed>>,
}

pub(super) fn parse_pillar(data: &Data, v: &Value, palette: &mut Palette) -> Option<Pillar> {
    let step = match v["direction"].as_str()? {
        "down" => -1,
        "up" => 1,
        _ => return None,
    };
    Some(Pillar {
        block: StateSource::parse(data, &v["block"], palette)?,
        can_replace: Pred::parse(data, &v["can_replace"])?,
        step,
        chance: v.get("chance_to_continue").and_then(Value::as_f64).unwrap_or(1.0) as f32,
        cap: match v.get("cap_feature") {
            Some(cap) => Some(Box::new(parse_reference(data, cap, palette)?)),
            None => None,
        },
    })
}

/// Places the pillar; returns where its cap goes.
pub(super) fn place_pillar(p: &Pillar, region: &mut Region, random: &mut Wg, origin: Pos, ctx: &Ctx) -> Pos {
    let mut pos = origin;
    while p.can_replace.test(ctx, region, pos.0, pos.1, pos.2) && random.next_float() < p.chance && (ctx.level.0..=ctx.level.1).contains(&pos.1) {
        let state = p.block.get(random, region, ctx, pos);
        region.set(pos.0, pos.1, pos.2, state);
        pos.1 += p.step;
    }
    (pos.0, pos.1 - p.step, pos.2)
}

/// Blocks dropped round a spot in a square, likelier towards its middle, each
/// falling through what it may pass a few blocks at most.
pub(super) struct PatchySquare {
    /// The block for a spot: the first rule that holds, else none.
    rules: Vec<(Pred, u16)>,
    fallback: Option<u16>,
    project_through: Pred,
    size: IntProvider,
    max_projection: i32,
}

pub(super) fn parse_patchy(data: &Data, v: &Value, palette: &mut Palette) -> Option<PatchySquare> {
    let block = &v["block"];
    let (rules, fallback) = if super::type_of(block) == "rule_based" {
        let mut rules = Vec::new();
        for rule in block["rules"].as_array()? {
            rules.push((Pred::parse(data, &rule["if_true"])?, palette.id(&state_spec(&rule["then"])?)));
        }
        (rules, match block.get("fallback") { Some(f) => Some(palette.id(&state_spec(f)?)), None => None })
    } else {
        (Vec::new(), Some(palette.id(&state_spec(block)?)))
    };
    Some(PatchySquare { rules, fallback, project_through: Pred::parse(data, &v["project_through"])?, size: IntProvider::parse(&v["size"])?, max_projection: v["max_projection_height"].as_i64()? as i32 })
}

pub(super) fn place_patchy(p: &PatchySquare, region: &mut Region, random: &mut Wg, origin: Pos, ctx: &Ctx) -> bool {
    let size = p.size.sample(random);
    let bound = size * size + 1;
    for dx in -size..=size {
        for dz in -size..=size {
            let probability = dx.abs() * dz.abs();
            if random.next_int_bounded(bound) >= bound - probability {
                continue;
            }
            let mut base = (origin.0 + dx, origin.1, origin.2 + dz);
            let mut drop = p.max_projection;
            while p.project_through.test(ctx, region, base.0, base.1 - 1, base.2) {
                base.1 -= 1;
                drop -= 1;
                if drop <= 0 {
                    break;
                }
            }
            let state = p.rules.iter().find(|(rule, _)| rule.test(ctx, region, base.0, base.1, base.2)).map(|(_, s)| *s).or(p.fallback);
            if let Some(state) = state {
                region.set(base.0, base.1, base.2, state);
            }
        }
    }
    true
}

/// A block at the spot, then more of it scattered round where exactly one
/// neighbour is of the accepted kinds (glowstone, wart blocks on the ceiling).
pub(super) struct Spread {
    block: StateSource,
    accepted: HashSet<String>,
    can_replace: Pred,
    attempts: IntProvider,
    xz: IntProvider,
    y: IntProvider,
}

pub(super) fn parse_spread(data: &Data, v: &Value, palette: &mut Palette) -> Option<Spread> {
    Some(Spread {
        block: StateSource::parse(data, &v["block"], palette)?,
        accepted: block_set(data, &v["accepted_neighbors"]),
        can_replace: Pred::parse(data, &v["can_replace"])?,
        attempts: IntProvider::parse(&v["attempts"])?,
        xz: IntProvider::parse(&v["xz_offset"])?,
        y: IntProvider::parse(&v["y_offset"])?,
    })
}

pub(super) fn place_spread(s: &Spread, region: &mut Region, random: &mut Wg, origin: Pos, ctx: &Ctx) -> bool {
    let state = s.block.get(random, region, ctx, origin);
    region.set(origin.0, origin.1, origin.2, state);
    let attempts = s.attempts.sample(random);
    for _ in 0..attempts {
        let (dx, dy, dz) = (s.xz.sample(random), s.y.sample(random), s.xz.sample(random));
        let at = (origin.0 + dx, origin.1 + dy, origin.2 + dz);
        if !s.can_replace.test(ctx, region, at.0, at.1, at.2) {
            continue;
        }
        let mut neighbours = 0;
        for d in DIRS {
            if s.accepted.contains(ctx.name(region.get(at.0 + d.0, at.1 + d.1, at.2 + d.2))) {
                neighbours += 1;
            }
            if neighbours > 1 {
                break;
            }
        }
        if neighbours != 1 {
            continue;
        }
        let state = s.block.get(random, region, ctx, at);
        region.set(at.0, at.1, at.2, state);
    }
    true
}

/// A cluster of columns stepping down from the middle (the basalt columns).
pub(super) struct Columns {
    block: StateSource,
    continue_through: Pred,
    can_replace: Pred,
    cannot_place_on: HashSet<String>,
    cluster_reach: IntProvider,
    column_count: IntProvider,
    column_reach: IntProvider,
    height: IntProvider,
}

pub(super) fn parse_columns(data: &Data, v: &Value, palette: &mut Palette) -> Option<Columns> {
    Some(Columns {
        block: StateSource::parse(data, &v["block"], palette)?,
        continue_through: Pred::parse(data, &v["continue_through"])?,
        can_replace: Pred::parse(data, &v["can_replace"])?,
        cannot_place_on: block_set(data, &v["cannot_place_on"]),
        cluster_reach: IntProvider::parse(&v["cluster_reach"])?,
        column_count: IntProvider::parse(&v["column_count"])?,
        column_reach: IntProvider::parse(&v["column_reach"])?,
        height: IntProvider::parse(&v["height"])?,
    })
}

impl Columns {
    fn can_place_at(&self, region: &Region, ctx: &Ctx, at: Pos) -> bool {
        if !self.can_replace.test(ctx, region, at.0, at.1, at.2) {
            return false;
        }
        let below = region.get(at.0, at.1 - 1, at.2);
        below != AIR && !self.cannot_place_on.contains(ctx.name(below))
    }

    fn find_surface(&self, region: &Region, ctx: &Ctx, mut at: Pos, mut limit: i32) -> Option<Pos> {
        while at.1 > ctx.level.0 + 1 && limit > 0 {
            limit -= 1;
            if self.can_place_at(region, ctx, at) {
                return Some(at);
            }
            at.1 -= 1;
        }
        None
    }

    fn find_air(&self, region: &Region, ctx: &Ctx, mut at: Pos, mut limit: i32) -> Option<Pos> {
        while at.1 <= ctx.level.1 && limit > 0 {
            limit -= 1;
            let block = region.get(at.0, at.1, at.2);
            if self.cannot_place_on.contains(ctx.name(block)) {
                return None;
            }
            if block == AIR {
                return Some(at);
            }
            at.1 += 1;
        }
        None
    }

    fn place_column(&self, region: &mut Region, random: &mut Wg, ctx: &Ctx, origin: Pos, height: i32, reach: i32) -> bool {
        let mut placed = false;
        // The game's `betweenClosed`: x fastest, then z (one layer only).
        'spots: for z in origin.2 - reach..=origin.2 + reach {
            for x in origin.0 - reach..=origin.0 + reach {
                let pos = (x, origin.1, z);
                let step_limit = manhattan(pos, origin);
                let column = if self.can_replace.test(ctx, region, pos.0, pos.1, pos.2) { self.find_surface(region, ctx, pos, step_limit) } else { self.find_air(region, ctx, pos, step_limit) };
                let Some(mut cursor) = column else { continue };
                let mut blocks_y = height - step_limit / 2;
                while blocks_y >= 0 {
                    if self.can_replace.test(ctx, region, cursor.0, cursor.1, cursor.2) {
                        let state = self.block.get(random, region, ctx, cursor);
                        region.set(cursor.0, cursor.1, cursor.2, state);
                        cursor.1 += 1;
                        placed = true;
                    } else if self.continue_through.test(ctx, region, cursor.0, cursor.1, cursor.2) {
                        cursor.1 += 1;
                    } else {
                        continue 'spots;
                    }
                    blocks_y -= 1;
                }
            }
        }
        placed
    }
}

pub(super) fn place_columns(c: &Columns, region: &mut Region, random: &mut Wg, origin: Pos, ctx: &Ctx) -> bool {
    if !c.can_place_at(region, ctx, origin) {
        return false;
    }
    let height = c.height.sample(random);
    let reach = height.min(c.cluster_reach.sample(random));
    let count = c.column_count.sample(random);
    let mut placed = false;
    // The game's `randomBetweenClosed`, drawn one spot at a time as it is used.
    let width = 2 * reach + 1;
    for _ in 0..count {
        let x = origin.0 - reach + random.next_int_bounded(width);
        let y = origin.1 + random.next_int_bounded(1);
        let z = origin.2 - reach + random.next_int_bounded(width);
        let pos = (x, y, z);
        let blocks = height - manhattan(pos, origin);
        if blocks < 0 {
            continue;
        }
        let column_reach = c.column_reach.sample(random);
        placed |= c.place_column(region, random, ctx, pos, blocks, column_reach);
    }
    placed
}

/// A pool of lava with a rim of magma, on flat open ground.
pub(super) struct Delta {
    contents: u16,
    rim: u16,
    size: IntProvider,
    rim_size: IntProvider,
}

pub(super) fn parse_delta(v: &Value, palette: &mut Palette) -> Option<Delta> {
    Some(Delta { contents: palette.id(&state_spec(&v["contents"])?), rim: palette.id(&state_spec(&v["rim"])?), size: IntProvider::parse(&v["size"])?, rim_size: IntProvider::parse(&v["rim_size"])? })
}

const DELTA_CANNOT_REPLACE: [&str; 7] = ["bedrock", "nether_bricks", "nether_brick_fence", "nether_brick_stairs", "nether_wart", "chest", "spawner"];

impl Delta {
    fn is_clear(&self, region: &Region, ctx: &Ctx, at: Pos) -> bool {
        let block = region.get(at.0, at.1, at.2);
        if ctx.name(block) == ctx.name(self.contents) || DELTA_CANNOT_REPLACE.contains(&ctx.name(block)) {
            return false;
        }
        // Open above, and closed on every other side.
        DIRS.iter().enumerate().all(|(i, d)| {
            let air = region.get(at.0 + d.0, at.1 + d.1, at.2 + d.2) == AIR;
            if i == 1 { air } else { !air }
        })
    }
}

pub(super) fn place_delta(d: &Delta, region: &mut Region, random: &mut Wg, origin: Pos, ctx: &Ctx) -> bool {
    let mut any = false;
    let spawn_rim = random.next_double() < 0.9;
    let rim_x = if spawn_rim { d.rim_size.sample(random) } else { 0 };
    let rim_z = if spawn_rim { d.rim_size.sample(random) } else { 0 };
    let has_rim = spawn_rim && rim_x != 0 && rim_z != 0;
    let radius_x = d.size.sample(random);
    let radius_z = d.size.sample(random);
    let limit = radius_x.max(radius_z);
    for pos in manhattan_ordered(origin, (radius_x, 0, radius_z)) {
        if manhattan(pos, origin) > limit {
            break;
        }
        if !d.is_clear(region, ctx, pos) {
            continue;
        }
        if has_rim {
            any = true;
            region.set(pos.0, pos.1, pos.2, d.rim);
        }
        let offset = (pos.0 + rim_x, pos.1, pos.2 + rim_z);
        if !d.is_clear(region, ctx, offset) {
            continue;
        }
        any = true;
        region.set(offset.0, offset.1, offset.2, d.contents);
    }
    any
}

/// A blob of one block put in place of another (basalt and blackstone in netherrack).
pub(super) struct ReplaceBlobs {
    target: String,
    state: u16,
    radius: IntProvider,
}

pub(super) fn parse_replace_blobs(v: &Value, palette: &mut Palette) -> Option<ReplaceBlobs> {
    Some(ReplaceBlobs { target: block_name(&v["target"])?.to_owned(), state: palette.id(&state_spec(&v["state"])?), radius: IntProvider::parse(&v["radius"])? })
}

pub(super) fn place_replace_blobs(b: &ReplaceBlobs, region: &mut Region, random: &mut Wg, origin: Pos, ctx: &Ctx) -> bool {
    // Down from the spot (kept inside the world) to the first block of the target.
    let mut cursor = (origin.0, origin.1.clamp(ctx.level.0 + 1, ctx.level.1), origin.2);
    let center = loop {
        if cursor.1 <= ctx.level.0 + 1 {
            return false;
        }
        if ctx.name(region.get(cursor.0, cursor.1, cursor.2)) == b.target {
            break cursor;
        }
        cursor.1 -= 1;
    };
    let rx = b.radius.sample(random);
    let ry = b.radius.sample(random);
    let rz = b.radius.sample(random);
    let max = rx.max(ry.max(rz));
    let mut any = false;
    for pos in manhattan_ordered(center, (rx, ry, rz)) {
        if manhattan(pos, center) > max {
            break;
        }
        if ctx.name(region.get(pos.0, pos.1, pos.2)) != b.target {
            continue;
        }
        region.set(pos.0, pos.1, pos.2, b.state);
        any = true;
    }
    any
}

/// A huge crimson or warped fungus: a stem and a hat, with shroomlights and
/// (crimson) weeping vines hanging from the hat.
pub(super) struct HugeFungus {
    base: String,
    stem: u16,
    hat: u16,
    decor: u16,
    replaceable: Pred,
    planted: bool,
    vines: bool,
    vine_plant: u16,
    /// Weeping vine tips of ages 0 to 25.
    vine_tips: Vec<u16>,
}

pub(super) fn parse_huge_fungus(data: &Data, v: &Value, palette: &mut Palette) -> Option<HugeFungus> {
    let hat_spec = state_spec(&v["hat_state"])?;
    Some(HugeFungus {
        base: block_name(&v["valid_base_block"]).or_else(|| block_name(&v["valid_base_state"]))?.to_owned(),
        stem: palette.id(&state_spec(&v["stem_state"])?),
        hat: palette.id(&hat_spec),
        decor: palette.id(&state_spec(&v["decor_state"])?),
        replaceable: Pred::parse(data, &v["replaceable_blocks"])?,
        planted: v.get("planted").and_then(Value::as_bool).unwrap_or(false),
        vines: block_name(&v["hat_state"]) == Some("nether_wart_block"),
        vine_plant: palette.id("weeping_vines_plant"),
        vine_tips: (0..=25).map(|age| palette.id(&format!("weeping_vines[age={age}]"))).collect(),
    })
}

impl HugeFungus {
    fn replaceable(&self, region: &Region, ctx: &Ctx, at: Pos, plants_too: bool) -> bool {
        let block = region.get(at.0, at.1, at.2);
        block == AIR || ctx.replaceable.contains(ctx.name(block)) || plants_too && self.replaceable.test(ctx, region, at.0, at.1, at.2)
    }

    fn hat_block(&self, region: &mut Region, random: &mut Wg, at: Pos, decor: f32, hat: f32, vines: f32) {
        if random.next_float() < decor {
            region.set(at.0, at.1, at.2, self.decor);
        } else if random.next_float() < hat {
            region.set(at.0, at.1, at.2, self.hat);
            if random.next_float() < vines {
                self.try_vines(region, random, at);
            }
        }
    }

    fn hat_drop(&self, region: &mut Region, random: &mut Wg, at: Pos, vines: bool, ctx: &Ctx) {
        if ctx.name(region.get(at.0, at.1 - 1, at.2)) == ctx.name(self.hat) {
            region.set(at.0, at.1, at.2, self.hat);
        } else if f64::from(random.next_float()) < 0.15 {
            region.set(at.0, at.1, at.2, self.hat);
            if vines && random.next_int_bounded(11) == 0 {
                self.try_vines(region, random, at);
            }
        }
    }

    fn try_vines(&self, region: &mut Region, random: &mut Wg, hat: Pos) {
        let start = (hat.0, hat.1 - 1, hat.2);
        if region.get(start.0, start.1, start.2) != AIR {
            return;
        }
        let mut goal = between(random, 1, 5);
        if random.next_int_bounded(7) == 0 {
            goal *= 2;
        }
        let mut at = start;
        for height in 0..=goal {
            if region.get(at.0, at.1, at.2) == AIR {
                if height == goal || region.get(at.0, at.1 - 1, at.2) != AIR {
                    let age = between(random, 23, 25);
                    region.set(at.0, at.1, at.2, self.vine_tips[age as usize]);
                    break;
                }
                region.set(at.0, at.1, at.2, self.vine_plant);
            }
            at.1 -= 1;
        }
    }
}

pub(super) fn place_huge_fungus(f: &HugeFungus, region: &mut Region, random: &mut Wg, origin: Pos, ctx: &Ctx) -> bool {
    if ctx.name(region.get(origin.0, origin.1 - 1, origin.2)) != f.base {
        return false;
    }
    let mut total = between(random, 4, 13);
    if random.next_int_bounded(12) == 0 {
        total *= 2;
    }
    if !f.planted && origin.1 + total + 1 >= ctx.gen_depth {
        return false;
    }
    let huge = !f.planted && random.next_float() < 0.06;
    region.set(origin.0, origin.1, origin.2, AIR);
    // The stem.
    let radius = i32::from(huge);
    for dx in -radius..=radius {
        for dz in -radius..=radius {
            let corner = huge && dx.abs() == radius && dz.abs() == radius;
            for dy in 0..total {
                let at = (origin.0 + dx, origin.1 + dy, origin.2 + dz);
                if !f.replaceable(region, ctx, at, true) {
                    continue;
                }
                if corner {
                    if random.next_float() < 0.1 {
                        region.set(at.0, at.1, at.2, f.stem);
                    }
                } else {
                    region.set(at.0, at.1, at.2, f.stem);
                }
            }
        }
    }
    // The hat.
    let vines = f.vines;
    let hat_height = (random.next_int_bounded(1 + total / 3) + 5).min(total);
    let hat_start = total - hat_height;
    for dy in hat_start..=total {
        let mut radius = if dy < total - random.next_int_bounded(3) { 2 } else { 1 };
        if hat_height > 8 && dy < hat_start + 4 {
            radius = 3;
        }
        if huge {
            radius += 1;
        }
        for dx in -radius..=radius {
            for dz in -radius..=radius {
                let edge_x = dx == -radius || dx == radius;
                let edge_z = dz == -radius || dz == radius;
                let inside = !edge_x && !edge_z && dy != total;
                let corner = edge_x && edge_z;
                let bottom = dy < hat_start + 3;
                let at = (origin.0 + dx, origin.1 + dy, origin.2 + dz);
                if !f.replaceable(region, ctx, at, false) {
                    continue;
                }
                if bottom {
                    if !inside {
                        f.hat_drop(region, random, at, vines, ctx);
                    }
                } else if inside {
                    f.hat_block(region, random, at, 0.1, 0.2, if vines { 0.1 } else { 0.0 });
                } else if corner {
                    f.hat_block(region, random, at, 0.01, 0.7, if vines { 0.083 } else { 0.0 });
                } else {
                    f.hat_block(region, random, at, 5.0E-4, 0.98, if vines { 0.07 } else { 0.0 });
                }
            }
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The game's ring order for a small box: the middle, then by distance,
    /// with each spot's mirror across z straight after it.
    #[test]
    fn manhattan_order_matches_the_game() {
        let order = manhattan_ordered((0, 0, 0), (1, 0, 1));
        assert_eq!(order, vec![(0, 0, 0), (-1, 0, 0), (0, 0, 1), (0, 0, -1), (1, 0, 0), (-1, 0, 1), (-1, 0, -1), (1, 0, 1), (1, 0, -1)]);
    }
}
