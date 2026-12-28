//! Monster rooms: small cobblestone rooms with a spawner and chests.
//! Each chest is given the game's loot table for them and the spawner what it
//! makes; the game's random numbers are drawn as it draws them.

use std::collections::HashSet;

use super::{Ctx, Region, Wg, tag_members};
use crate::density::Data;
use crate::surface::{AIR, Palette};

pub(super) struct MonsterRoom {
    cobblestone: u16,
    mossy: u16,
    spawner: u16,
    /// Chests by the way they face (north, east, south, west).
    chests: [u16; 4],
    cannot_replace: HashSet<String>,
}

pub(super) fn parse_room(data: &Data, palette: &mut Palette) -> MonsterRoom {
    let mut cannot_replace = HashSet::new();
    tag_members(data, "features_cannot_replace", &mut cannot_replace);
    MonsterRoom {
        cobblestone: palette.id("cobblestone"),
        mossy: palette.id("mossy_cobblestone"),
        spawner: palette.id("spawner"),
        chests: ["north", "east", "south", "west"].map(|f| palette.id(&format!("chest[facing={f}]"))),
        cannot_replace,
    }
}

const SIDES: [(i32, i32); 4] = [(0, -1), (1, 0), (0, 1), (-1, 0)];

pub(super) fn place_room(m: &MonsterRoom, region: &mut Region, random: &mut Wg, origin: (i32, i32, i32), ctx: &Ctx) -> bool {
    let xr = random.next_int_bounded(2) + 2;
    let (min_x, max_x) = (-xr - 1, xr + 1);
    let zr = random.next_int_bounded(2) + 2;
    let (min_z, max_z) = (-zr - 1, zr + 1);
    let get = |region: &Region, x: i32, y: i32, z: i32| region.get(x, y, z);
    let mut holes = 0;
    for dx in min_x..=max_x {
        for dy in -1..=4 {
            for dz in min_z..=max_z {
                let (x, y, z) = (origin.0 + dx, origin.1 + dy, origin.2 + dz);
                let solid = ctx.is_solid(get(region, x, y, z));
                if dy == -1 && !solid || dy == 4 && !solid {
                    return false;
                }
                if (dx == min_x || dx == max_x || dz == min_z || dz == max_z) && dy == 0 && get(region, x, y, z) == AIR && get(region, x, y + 1, z) == AIR {
                    holes += 1;
                }
            }
        }
    }
    if !(1..=5).contains(&holes) {
        return false;
    }
    let replaceable = |region: &Region, x: i32, y: i32, z: i32| !m.cannot_replace.contains(ctx.name(get(region, x, y, z)));
    for dx in min_x..=max_x {
        for dy in (-1..=3).rev() {
            for dz in min_z..=max_z {
                let (x, y, z) = (origin.0 + dx, origin.1 + dy, origin.2 + dz);
                let wall = get(region, x, y, z);
                if dx == min_x || dy == -1 || dz == min_z || dx == max_x || dy == 4 || dz == max_z {
                    if y >= super::low_y() && !ctx.is_solid(get(region, x, y - 1, z)) {
                        region.set(x, y, z, AIR);
                        continue;
                    }
                    if !ctx.is_solid(wall) || ctx.name(wall) == "chest" {
                        continue;
                    }
                    if dy == -1 && random.next_int_bounded(4) != 0 {
                        if replaceable(region, x, y, z) {
                            region.set(x, y, z, m.mossy);
                        }
                        continue;
                    }
                    if replaceable(region, x, y, z) {
                        region.set(x, y, z, m.cobblestone);
                    }
                    continue;
                }
                if matches!(ctx.name(wall), "chest" | "spawner") {
                    continue;
                }
                if replaceable(region, x, y, z) {
                    region.set(x, y, z, AIR);
                }
            }
        }
    }
    'chests: for _ in 0..2 {
        for _ in 0..3 {
            let x = origin.0 + random.next_int_bounded(xr * 2 + 1) - xr;
            let z = origin.2 + random.next_int_bounded(zr * 2 + 1) - zr;
            let y = origin.1;
            if get(region, x, y, z) != AIR {
                continue;
            }
            let walls = SIDES.iter().filter(|(dx, dz)| ctx.is_solid(get(region, x + dx, y, z + dz))).count();
            if walls != 1 {
                continue;
            }
            // `StructurePiece.reorient`: face away from the one solid-rendering neighbour.
            let mut solid_neighbor: Option<usize> = None;
            let mut has_chest = false;
            for (i, (dx, dz)) in SIDES.iter().enumerate() {
                let id = get(region, x + dx, y, z + dz);
                if ctx.name(id) == "chest" {
                    has_chest = true;
                    break;
                }
                if !super::tree::solid_render(ctx, id) {
                    continue;
                }
                if solid_neighbor.is_none() {
                    solid_neighbor = Some(i);
                } else {
                    solid_neighbor = None;
                    break;
                }
            }
            let facing = if has_chest {
                0
            } else if let Some(i) = solid_neighbor {
                (i + 2) % 4
            } else {
                // Facing north: turn away from solid blocks, as the game does.
                let solid = |region: &Region, d: usize| super::tree::solid_render(ctx, get(region, x + SIDES[d].0, y, z + SIDES[d].1));
                let mut d = 0;
                if solid(region, d) {
                    d = (d + 2) % 4;
                }
                if solid(region, d) {
                    d = (d + 1) % 4;
                }
                if solid(region, d) {
                    d = (d + 2) % 4;
                }
                d
            };
            if replaceable(region, x, y, z) {
                region.set(x, y, z, m.chests[facing]);
                region.note_loot((x, y, z), "chests/simple_dungeon");
            }
            // The loot table's seed.
            random.next_long();
            continue 'chests;
        }
    }
    if replaceable(region, origin.0, origin.1, origin.2) {
        region.set(origin.0, origin.1, origin.2, m.spawner);
        // `randomEntityId`: what the spawner makes.
        let kind = ["skeleton", "zombie", "zombie", "spider"][random.next_int_bounded(4) as usize];
        region.note_creature(origin, &format!("{kind}_spawner"));
    }
    true
}
