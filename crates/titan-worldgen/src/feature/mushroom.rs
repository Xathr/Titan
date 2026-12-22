//! The huge mushrooms of the game (`HugeBrownMushroomFeature` and `HugeRedMushroomFeature`).

use std::collections::{BTreeMap, HashSet};

use serde_json::Value;

use super::{Ctx, MAX_GEN_Y, MIN_Y, Region, Wg, base_name, block_name, tag_members, type_of};
use crate::density::Data;
use crate::surface::{AIR, Palette};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Brown,
    Red,
}

#[derive(Debug)]
pub(super) struct Mushroom {
    kind: Kind,
    radius: i32,
    stem: u16,
    /// The cap block by its sides: bit 0 west, 1 east, 2 north, 3 south, 4 up.
    caps: Vec<u16>,
    can_place_on: HashSet<String>,
}

/// A block of the palette with the given properties set over those a provider names.
fn variant(base: &str, props: &BTreeMap<String, String>, palette: &mut Palette) -> u16 {
    let list: Vec<String> = props.iter().map(|(k, v)| format!("{k}={v}")).collect();
    palette.id(&format!("{base}[{}]", list.join(",")))
}

fn properties(state: &Value) -> BTreeMap<String, String> {
    super::plainly(state).get("properties").and_then(Value::as_object).map(|o| o.iter().map(|(k, v)| (k.clone(), v.as_str().unwrap_or_default().to_owned())).collect()).unwrap_or_default()
}

pub(super) fn parse(data: &Data, config: &Value, palette: &mut Palette) -> Option<Mushroom> {
    let kind = match type_of(config) {
        "huge_brown_mushroom" => Kind::Brown,
        "huge_red_mushroom" => Kind::Red,
        _ => return None,
    };
    let stem_state = &config["stem_provider"];
    let stem = variant(block_name(stem_state)?, &properties(stem_state), palette);
    let cap_state = &config["cap_provider"];
    let cap_base = block_name(cap_state)?.to_owned();
    let mut caps = Vec::new();
    for bits in 0..32u32 {
        let mut props = properties(cap_state);
        for (i, side) in ["west", "east", "north", "south", "up"].iter().enumerate() {
            props.insert((*side).to_owned(), (bits >> i & 1 == 1).to_string());
        }
        caps.push(variant(&cap_base, &props, palette));
    }
    let predicate = &config["can_place_on"];
    if type_of(predicate) != "matching_block_tag" {
        return None;
    }
    let mut can_place_on = HashSet::new();
    tag_members(data, predicate["tag"].as_str()?, &mut can_place_on);
    Some(Mushroom { kind, radius: config.get("foliage_radius").and_then(Value::as_i64).unwrap_or(2) as i32, stem, caps, can_place_on })
}

impl Mushroom {
    /// The game's `getTreeRadiusForHeight` as the check before placing calls it, with
    /// no tree height known (-1): so a red mushroom is only checked in a column.
    fn check_radius(&self, y: i32) -> i32 {
        match self.kind {
            Kind::Brown if y > 3 => self.radius,
            _ => 0,
        }
    }
}

fn place_block(region: &mut Region, ctx: &Ctx, pos: (i32, i32, i32), block: u16) {
    let current = region.get(pos.0, pos.1, pos.2);
    if current == AIR || ctx.replaceable_by_mushrooms.contains(base_name(ctx.name(current))) {
        region.set(pos.0, pos.1, pos.2, block);
    }
}

pub(super) fn place(m: &Mushroom, region: &mut Region, random: &mut Wg, origin: (i32, i32, i32), ctx: &Ctx) -> bool {
    let mut height = random.next_int_bounded(3) + 4;
    if random.next_int_bounded(12) == 0 {
        height *= 2;
    }
    let (ox, oy, oz) = origin;
    if oy < MIN_Y + 1 || oy + height + 1 > MAX_GEN_Y {
        return false;
    }
    if !m.can_place_on.contains(base_name(ctx.name(region.get(ox, oy - 1, oz)))) {
        return false;
    }
    for dy in 0..=height {
        let radius = m.check_radius(dy);
        for dx in -radius..=radius {
            for dz in -radius..=radius {
                let id = region.get(ox + dx, oy + dy, oz + dz);
                if !(id == AIR || ctx.leaves.contains(base_name(ctx.name(id)))) {
                    return false;
                }
            }
        }
    }
    let r = m.radius;
    match m.kind {
        Kind::Brown => {
            for dx in -r..=r {
                for dz in -r..=r {
                    let (min_x, max_x, min_z, max_z) = (dx == -r, dx == r, dz == -r, dz == r);
                    let (x_edge, z_edge) = (min_x || max_x, min_z || max_z);
                    if x_edge && z_edge {
                        continue;
                    }
                    let west = min_x || z_edge && dx == 1 - r;
                    let east = max_x || z_edge && dx == r - 1;
                    let north = min_z || x_edge && dz == 1 - r;
                    let south = max_z || x_edge && dz == r - 1;
                    let bits = usize::from(west) | usize::from(east) << 1 | usize::from(north) << 2 | usize::from(south) << 3 | 16;
                    place_block(region, ctx, (ox + dx, oy + height, oz + dz), m.caps[bits]);
                }
            }
        }
        Kind::Red => {
            for dy in height - 3..=height {
                let radius = if dy < height { r } else { r - 1 };
                let center = r - 2;
                for dx in -radius..=radius {
                    for dz in -radius..=radius {
                        let (min_x, max_x, min_z, max_z) = (dx == -radius, dx == radius, dz == -radius, dz == radius);
                        let (x_edge, z_edge) = (min_x || max_x, min_z || max_z);
                        if dy < height && x_edge == z_edge {
                            continue;
                        }
                        let bits = usize::from(dx < -center) | usize::from(dx > center) << 1 | usize::from(dz < -center) << 2 | usize::from(dz > center) << 3 | usize::from(dy >= height - 1) << 4;
                        place_block(region, ctx, (ox + dx, oy + dy, oz + dz), m.caps[bits]);
                    }
                }
            }
        }
    }
    for dy in 0..height {
        place_block(region, ctx, (ox, oy + dy, oz), m.stem);
    }
    true
}
