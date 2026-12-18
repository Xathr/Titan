//! Maps (`MapItem`, `MapItemSavedData`). Using an empty map makes a filled
//! one of the 128 by 128 blocks round the player, lined up on the game's
//! grid. A map held in the hand draws the land near its holder a strip at a
//! time, as the game does, each block in its map colour, lighter or darker
//! by how the ground rises to the north, water darker the deeper it is; the
//! holder sees an arrow where they stand. Maps are kept in `maps/` in the
//! world folder, the same in every dimension.

use std::collections::HashMap;
use std::sync::Mutex;
use std::sync::atomic::{AtomicI32, Ordering};

use titan_protocol::WriteExt;
use titan_protocol::packets::play::MapItemData;

use crate::state::Shared;

/// The `map_id` data component.
const MAP_ID: i32 = 49;
const SIZE: usize = 128;
/// How far round its holder a map is drawn, and how many columns at a time.
const REACH: i32 = 64;
const STRIP: i32 = 16;

/// Each block state's map colour (from the game; see `data/map_colors.bin`).
fn color_of(state: u16) -> u8 {
    static COLORS: &[u8] = include_bytes!("../data/map_colors.bin");
    COLORS.get(usize::from(state)).copied().unwrap_or(0)
}

/// The game's colour number for water, whose shade goes by depth.
const WATER: u8 = 12;

struct MapData {
    /// The block at the map's middle, its scale (0: one block a pixel) and dimension.
    center: (i32, i32),
    scale: u8,
    dim: u8,
    colors: Vec<u8>,
    /// The next strip to draw.
    strip: i32,
    changed: bool,
}

#[derive(Default)]
pub struct Maps {
    folder: Mutex<Option<std::path::PathBuf>>,
    next: AtomicI32,
    maps: Mutex<HashMap<i32, MapData>>,
}

impl Maps {
    /// Reads the maps kept in the world folder.
    pub fn set_folder(&self, world: &std::path::Path) {
        let dir = world.join("maps");
        let mut maps = self.maps.lock().unwrap_or_else(|e| e.into_inner());
        let mut next = 0;
        for entry in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            let Some(id) = name.strip_prefix("map_").and_then(|n| n.strip_suffix(".bin")).and_then(|n| n.parse::<i32>().ok()) else { continue };
            let Ok(bytes) = std::fs::read(entry.path()) else { continue };
            if bytes.len() != 10 + SIZE * SIZE {
                continue;
            }
            let int = |i: usize| i32::from_le_bytes([bytes[i], bytes[i + 1], bytes[i + 2], bytes[i + 3]]);
            maps.insert(id, MapData { center: (int(0), int(4)), scale: bytes[8], dim: bytes[9], colors: bytes[10..].to_vec(), strip: 0, changed: false });
            next = next.max(id + 1);
        }
        self.next.store(next, Ordering::Relaxed);
        *self.folder.lock().unwrap_or_else(|e| e.into_inner()) = Some(dir);
    }

    /// Writes the maps that changed.
    pub fn save(&self) {
        let Some(dir) = self.folder.lock().unwrap_or_else(|e| e.into_inner()).clone() else { return };
        let mut maps = self.maps.lock().unwrap_or_else(|e| e.into_inner());
        if maps.values().any(|m| m.changed) {
            let _ = std::fs::create_dir_all(&dir);
        }
        for (id, m) in maps.iter_mut().filter(|(_, m)| m.changed) {
            let mut bytes = Vec::with_capacity(10 + SIZE * SIZE);
            bytes.extend_from_slice(&m.center.0.to_le_bytes());
            bytes.extend_from_slice(&m.center.1.to_le_bytes());
            bytes.push(m.scale);
            bytes.push(m.dim);
            bytes.extend_from_slice(&m.colors);
            if std::fs::write(dir.join(format!("map_{id}.bin")), bytes).is_ok() {
                m.changed = false;
            }
        }
    }

    /// A new map of the land round `(x, z)`, drawn as far as it can be at
    /// once. Returns its number.
    pub fn create(&self, shared: &Shared, x: f64, z: f64) -> i32 {
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        // Lined up on the game's grid of maps: 128 blocks wide, offset by 64.
        let span = 128;
        let center = ((((x + 64.0) / f64::from(span)).floor() as i32) * span + span / 2 - 64, (((z + 64.0) / f64::from(span)).floor() as i32) * span + span / 2 - 64);
        let mut map = MapData { center, scale: 0, dim: shared.dim, colors: vec![0; SIZE * SIZE], strip: 0, changed: true };
        for column in 0..SIZE as i32 {
            draw_column(shared, &mut map, column, 0, SIZE as i32);
        }
        self.maps.lock().unwrap_or_else(|e| e.into_inner()).insert(id, map);
        id
    }

    /// A player holds map `id` at `pos`, looking `yaw`: the next strip of the
    /// land near them is drawn. Returns what to send them (everything, the
    /// first time).
    pub fn update(&self, shared: &Shared, id: i32, pos: (f64, f64, f64), yaw: f32, first: bool) -> Option<MapItemData> {
        let mut maps = self.maps.lock().unwrap_or_else(|e| e.into_inner());
        let map = maps.get_mut(&id)?;
        // Where the holder is on it, in pixels from its corner.
        let (px, pz) = ((pos.0 - f64::from(map.center.0 - 64)).floor() as i32, (pos.2 - f64::from(map.center.1 - 64)).floor() as i32);
        let here = map.dim == shared.dim;
        let mut patch = None;
        if here {
            let (x0, x1) = ((px - REACH).max(0), (px + REACH).min(SIZE as i32 - 1));
            let (z0, z1) = ((pz - REACH).max(0), (pz + REACH).min(SIZE as i32));
            if x0 <= x1 && z0 < z1 {
                let start = x0 + map.strip * STRIP;
                let end = (start + STRIP).min(x1 + 1);
                if start <= x1 {
                    let before = map.colors.clone();
                    for column in start..end {
                        draw_column(shared, map, column, z0, z1);
                    }
                    if map.colors != before {
                        map.changed = true;
                        let (w, h) = ((end - start) as u8, (z1 - z0) as u8);
                        let mut colors = Vec::with_capacity(usize::from(w) * usize::from(h));
                        for z in z0..z1 {
                            for x in start..end {
                                colors.push(map.colors[z as usize * SIZE + x as usize]);
                            }
                        }
                        patch = Some((w, h, start as u8, z0 as u8, colors));
                    }
                }
                map.strip = if start + STRIP > x1 { 0 } else { map.strip + 1 };
            }
        }
        if first {
            patch = Some((SIZE as u8, SIZE as u8, 0, 0, map.colors.clone()));
        }
        // The holder's arrow, pointing the way they look (off the edge: none).
        let markers = (here && (0..SIZE as i32).contains(&px) && (0..SIZE as i32).contains(&pz)).then(|| {
            let rotation = ((f64::from(yaw).rem_euclid(360.0) * 16.0 / 360.0 + 0.5) as u8) & 15;
            vec![(0, (px * 2 - 128).clamp(-128, 127) as i8, (pz * 2 - 128).clamp(-128, 127) as i8, rotation)]
        });
        Some(MapItemData { map_id: id, scale: map.scale, locked: false, markers: Some(markers.unwrap_or_default()), patch })
    }
}

/// Draws one column of pixels (blocks, at scale 0) from `z0` to `z1`, where the chunks are in memory.
fn draw_column(shared: &Shared, map: &mut MapData, column: i32, z0: i32, z1: i32) {
    let x = map.center.0 - 64 + column;
    let top = |z: i32| shared.world.top_block(x, z);
    let mut north = top(map.center.1 - 64 + z0 - 1).map(|t| t.0);
    for row in z0..z1 {
        let z = map.center.1 - 64 + row;
        let Some((y, state)) = top(z) else {
            north = None;
            continue;
        };
        let mut color = color_of(state);
        let mut shade = 1;
        if color == WATER {
            // Deeper water is darker, in a light checker.
            let depth = (1..=16).take_while(|d| shared.world.block_at_resident(x, y - d, z).is_some_and(|s| color_of(s) == WATER)).count() + 1;
            let f = depth as f64 * 0.1 + f64::from((column + row) & 1) * 0.2;
            shade = if f < 0.5 { 2 } else if f > 0.9 { 0 } else { 1 };
        } else if color != 0 {
            // Ground rising to the north is lit, falling away is shaded.
            let e = f64::from(y - north.unwrap_or(y)) + (f64::from((column + row) & 1) - 0.5) * 0.4;
            shade = if e > 0.6 { 2 } else if e < -0.6 { 0 } else { 1 };
        } else {
            color = 0;
        }
        map.colors[row as usize * SIZE + column as usize] = if color == 0 { 0 } else { color * 4 + shade };
        north = Some(y);
    }
}

/// A filled map with this number, as the client writes the stack.
pub fn filled_map(id: i32) -> Option<Vec<u8>> {
    let item = crate::drops::item_named("filled_map")?;
    let mut out = Vec::new();
    out.write_varint(1);
    out.write_varint(item);
    out.write_varint(1); // one component added
    out.write_varint(0); // none taken away
    out.write_varint(MAP_ID);
    out.write_varint(id);
    Some(out)
}

/// The number of the map a stack is, if it is a filled map that has one.
pub fn id_of(stack: &[u8]) -> Option<i32> {
    let mut at = 0;
    let mut varint = || {
        let mut value = 0u32;
        for shift in 0..5 {
            let b = *stack.get(at)?;
            at += 1;
            value |= u32::from(b & 0x7F) << (shift * 7);
            if b & 0x80 == 0 {
                return Some(value as i32);
            }
        }
        None
    };
    let count = varint()?;
    let item = varint()?;
    if count == 0 || crate::drops::item_name(item) != Some("filled_map") {
        return None;
    }
    let (added, _removed) = (varint()?, varint()?);
    // Ours carry the map number first.
    (added > 0 && varint()? == MAP_ID).then(&mut varint).flatten()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_map_draws_the_land_and_shows_its_holder() {
        let config = crate::config::Config { world_dir: std::path::PathBuf::new(), world_type: "flat".to_owned(), online_mode: false, ..Default::default() };
        let shared = std::sync::Arc::new(Shared::new(config, Default::default()).unwrap());
        let id = shared.maps.create(&shared, 10.0, 10.0);
        let stack = filled_map(id).unwrap();
        assert_eq!(id_of(&stack), Some(id));
        let first = shared.maps.update(&shared, id, (10.0, -60.0, 10.0), 0.0, true).unwrap();
        let (w, h, _, _, colors) = first.patch.unwrap();
        assert_eq!((w, h), (128, 128));
        // The flat world's grass, drawn in its colour (1, grass), at its normal shade.
        let grass_normal = 4 + 1;
        assert!(colors.iter().filter(|c| **c == grass_normal).count() > 10_000, "{:?}", &colors[..8]);
        assert_eq!(first.markers.unwrap().len(), 1);
        // Centred on the grid: 128 wide, offset by 64.
        assert_eq!(shared.maps.maps.lock().unwrap()[&id].center, (0, 0));
        assert_eq!(shared.maps.create(&shared, 70.0, -70.0), id + 1);
        assert_eq!(shared.maps.maps.lock().unwrap()[&(id + 1)].center, (128, -128));
    }
}
