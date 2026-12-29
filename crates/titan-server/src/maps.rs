//! Maps (`MapItem`, `MapItemSavedData`). Using an empty map makes a filled
//! one of the 128 by 128 blocks round the player, lined up on the game's
//! grid. A map held in the hand draws the land near its holder a strip at a
//! time, as the game does: each pixel the commonest map colour of the blocks
//! it covers (one, or more on a zoomed-out map), lighter or darker by how the
//! ground rises to the north, water darker the deeper it is; the holder sees an
//! arrow where they stand. A cartographer's explorer map leads to a structure
//! no other map does: zoomed out four times, its land and water sketched from
//! the biomes, the structure marked. Maps are kept in `maps/` in the world
//! folder, the same in every dimension.

use std::collections::{HashMap, HashSet};
use std::sync::Mutex;
use std::sync::atomic::{AtomicI32, Ordering};

use titan_protocol::WriteExt;
use titan_protocol::packets::play::MapItemData;

use crate::state::Shared;

/// The `map_id` data component.
const MAP_ID: i32 = 49;
const SIZE: usize = 128;
/// How many columns are drawn at a time (on a map of one block a pixel; fewer when zoomed out).
const STRIP: i32 = 16;

/// Each block state's map colour (from the game; see `data/map_colors.bin`).
fn color_of(state: u16) -> u8 {
    static COLORS: &[u8] = include_bytes!("../data/map_colors.bin");
    COLORS.get(usize::from(state)).copied().unwrap_or(0)
}

/// The game's colour numbers for water, whose shade goes by depth, and the colours of an
/// explorer map's sketch (`MapColor.COLOR_ORANGE` for water, `COLOR_BROWN` for its shores),
/// and of the nether's roof.
const WATER: u8 = 12;
const ORANGE: u8 = 15;
const BROWN: u8 = 26;
const DIRT: u8 = 10;
const STONE: u8 = 11;

/// The game's shades: `MapColor.Brightness`.
const LOW: u8 = 0;
const NORMAL: u8 = 1;
const HIGH: u8 = 2;
const LOWEST: u8 = 3;

/// The kinds of marker (`map_decoration_type`), as the game numbers them.
const DECORATIONS: [&str; 40] = [
    "player", "frame", "red_marker", "blue_marker", "target_x", "target_point", "player_off_map", "player_off_limits", "mansion", "monument",
    "banner_white", "banner_orange", "banner_magenta", "banner_light_blue", "banner_yellow", "banner_lime", "banner_pink", "banner_gray", "banner_light_gray", "banner_cyan",
    "banner_purple", "banner_blue", "banner_brown", "banner_green", "banner_red", "banner_black", "red_x", "village_desert", "village_plains", "village_savanna",
    "village_snowy", "village_taiga", "jungle_temple", "swamp_hut", "trial_chambers", "abandoned_camp", "ancient_city", "desert_pyramid", "mineshaft", "ocean_ruin_warm",
];

struct MapData {
    /// The block at the map's middle, its scale (0: one block a pixel, each more twice as
    /// many each way) and dimension.
    center: (i32, i32),
    scale: u8,
    dim: u8,
    colors: Vec<u8>,
    /// Places marked on it for good (an explorer map's structure): the kind of marker, x and z.
    targets: Vec<(i32, i32, i32)>,
    /// Never drawn on again (locked at a cartography table).
    locked: bool,
    /// The next strip to draw.
    strip: i32,
    /// Goes up whenever a pixel changes, for those who see it in a frame.
    version: u64,
    changed: bool,
}

impl MapData {
    /// A blank map of the land round `(x, z)`, lined up on the game's grid of maps of its
    /// scale (`MapItemSavedData.createFresh`).
    fn fresh(x: f64, z: f64, scale: u8, dim: u8) -> Self {
        let span = 128 << scale;
        let on_grid = |v: f64| ((v + 64.0) / f64::from(span)).floor() as i32 * span + span / 2 - 64;
        MapData { center: (on_grid(x), on_grid(z)), scale, dim, colors: vec![0; SIZE * SIZE], targets: Vec::new(), locked: false, strip: 0, version: 0, changed: true }
    }

    /// Where a block is on it, in half pixels from its middle (as markers are placed), if it is on it.
    fn marker_at(&self, x: i32, z: i32) -> Option<(i8, i8)> {
        let scale = (1 << self.scale) as f32;
        let (dx, dz) = ((x - self.center.0) as f32 / scale, (z - self.center.1) as f32 / scale);
        if !(-63.0..=63.0).contains(&dx) || !(-63.0..=63.0).contains(&dz) {
            return None;
        }
        Some(((f64::from(dx * 2.0) + 0.5) as i8, (f64::from(dz * 2.0) + 0.5) as i8))
    }
}

#[derive(Default)]
pub struct Maps {
    folder: Mutex<Option<std::path::PathBuf>>,
    next: AtomicI32,
    maps: Mutex<HashMap<i32, MapData>>,
    /// The structures an explorer map leads to already (the chunk each starts in): the
    /// next map of the same kind leads to another, as the game's do.
    taken: Mutex<(HashSet<(i32, i32)>, bool)>,
}

impl Maps {
    /// Reads the maps kept in the world folder, where the game keeps them
    /// (`data/minecraft/maps/<number>.dat`, and the last number given out in `last_id.dat`).
    /// Maps kept Titan's older way (`maps/map_<number>.bin`) are read once and written the new way.
    pub fn set_folder(&self, world: &std::path::Path) {
        let (dir, old) = (world.join("data/minecraft/maps"), world.join("maps"));
        let mut maps = self.maps.lock().unwrap_or_else(|e| e.into_inner());
        let mut next = 0;
        let numbered = |name: &str, before: &str, after: &str| name.strip_prefix(before).and_then(|n| n.strip_suffix(after)).and_then(|n| n.parse::<i32>().ok());
        for entry in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
            let Some(id) = numbered(&entry.file_name().to_string_lossy(), "", ".dat") else { continue };
            let Some(data) = crate::nbt::read_data(&entry.path()) else { continue };
            let number = |key: &str| data.get(key).and_then(crate::nbt::Tag::as_number).unwrap_or(0.0);
            let colors = match data.get("colors") {
                Some(crate::nbt::Tag::ByteArray(colors)) if colors.len() == SIZE * SIZE => colors.clone(),
                _ => continue,
            };
            let dim = data.get("dimension").and_then(crate::nbt::Tag::as_str).map_or(0, |name| (0..3u8).find(|d| crate::playerdata::dimension_name(*d) == name).unwrap_or(0));
            // (The places an explorer map leads to are Titan's to keep; the game keeps those on the item.)
            let targets = match data.get("titan_targets") {
                Some(crate::nbt::Tag::IntArray(all)) => all.chunks_exact(3).map(|t| (t[0], t[1], t[2])).collect(),
                _ => Vec::new(),
            };
            maps.insert(id, MapData { center: (number("xCenter") as i32, number("zCenter") as i32), scale: number("scale") as u8, dim, colors, targets, locked: number("locked") != 0.0, strip: 0, version: 0, changed: false });
            next = next.max(id + 1);
        }
        if let Some(last) = crate::nbt::read_data(&dir.join("last_id.dat")).and_then(|d| d.get("map").and_then(crate::nbt::Tag::as_int)) {
            next = next.max(last + 1);
        }
        let mut moved = Vec::new();
        for entry in std::fs::read_dir(&old).into_iter().flatten().flatten() {
            let Some(id) = numbered(&entry.file_name().to_string_lossy(), "map_", ".bin") else { continue };
            if maps.contains_key(&id) {
                continue;
            }
            let Ok(bytes) = std::fs::read(entry.path()) else { continue };
            if bytes.len() < 10 + SIZE * SIZE {
                continue;
            }
            let int = |i: usize| bytes.get(i..i + 4).map_or(0, |b| i32::from_le_bytes([b[0], b[1], b[2], b[3]]));
            // After the colours, the places marked on it: how many, then each kind, x and z.
            let after = 10 + SIZE * SIZE;
            let count = bytes.get(after).copied().unwrap_or(0) as usize;
            let targets = (0..count).map(|i| after + 1 + i * 12).filter(|&at| at + 12 <= bytes.len()).map(|at| (int(at), int(at + 4), int(at + 8))).collect();
            maps.insert(id, MapData { center: (int(0), int(4)), scale: bytes[8], dim: bytes[9], colors: bytes[10..after].to_vec(), targets, locked: bytes.get(after + 1 + count * 12).is_some_and(|l| *l != 0), strip: 0, version: 0, changed: true });
            next = next.max(id + 1);
            moved.push(entry.path());
        }
        // (Never below a number already given out.)
        self.next.fetch_max(next, Ordering::Relaxed);
        let taken = std::fs::read_to_string(dir.join("explored.txt")).or_else(|_| std::fs::read_to_string(old.join("explored.txt"))).unwrap_or_default();
        {
            let mut kept = self.taken.lock().unwrap_or_else(|e| e.into_inner());
            kept.0 = taken.lines().filter_map(|l| {
                let (x, z) = l.split_once(' ')?;
                Some((x.parse().ok()?, z.parse().ok()?))
            }).collect();
            kept.1 = old.join("explored.txt").exists() && !kept.0.is_empty();
        }
        *self.folder.lock().unwrap_or_else(|e| e.into_inner()) = Some(dir.clone());
        drop(maps);
        // Those kept the old way are written the new way at once, and the old files taken away.
        if !moved.is_empty() || old.join("explored.txt").exists() {
            self.save();
            for path in moved.iter().filter(|path| numbered(&path.file_name().unwrap_or_default().to_string_lossy(), "map_", ".bin").is_some_and(|id| dir.join(format!("{id}.dat")).exists())) {
                let _ = std::fs::remove_file(path);
            }
            if dir.join("explored.txt").exists() || self.taken.lock().unwrap_or_else(|e| e.into_inner()).0.is_empty() {
                let _ = std::fs::remove_file(old.join("explored.txt"));
            }
            let _ = std::fs::remove_dir(&old);
        }
    }

    /// Writes the maps that changed.
    pub fn save(&self) {
        use crate::nbt::{Tag, compound};
        let Some(dir) = self.folder.lock().unwrap_or_else(|e| e.into_inner()).clone() else { return };
        let mut maps = self.maps.lock().unwrap_or_else(|e| e.into_inner());
        let any = maps.values().any(|m| m.changed);
        for (id, m) in maps.iter_mut().filter(|(_, m)| m.changed) {
            let mut data = vec![
                ("dimension", Tag::String(crate::playerdata::dimension_name(m.dim).to_owned())),
                ("xCenter", Tag::Int(m.center.0)),
                ("zCenter", Tag::Int(m.center.1)),
                ("scale", Tag::Byte(m.scale as i8)),
                ("colors", Tag::ByteArray(m.colors.clone())),
                ("trackingPosition", Tag::Byte(1)),
                ("unlimitedTracking", Tag::Byte(0)),
                ("locked", Tag::Byte(i8::from(m.locked))),
                ("banners", Tag::List(Vec::new())),
                ("frames", Tag::List(Vec::new())),
            ];
            if !m.targets.is_empty() {
                data.push(("titan_targets", Tag::IntArray(m.targets.iter().flat_map(|(kind, x, z)| [*kind, *x, *z]).collect())));
            }
            let data = Tag::Compound(data.into_iter().map(|(k, v)| (k.to_owned(), v)).collect());
            if crate::nbt::save_data(&dir.join(format!("{id}.dat")), data).is_ok() {
                m.changed = false;
            }
        }
        drop(maps);
        if any {
            // The last number given out, as the game keeps it for the next map made.
            let _ = crate::nbt::save_data(&dir.join("last_id.dat"), compound([("map", Tag::Int(self.next.load(Ordering::Relaxed) - 1))]));
        }
        let mut taken = self.taken.lock().unwrap_or_else(|e| e.into_inner());
        if taken.1 {
            let _ = std::fs::create_dir_all(&dir);
            let text: String = taken.0.iter().map(|(x, z)| format!("{x} {z}\n")).collect();
            if std::fs::write(dir.join("explored.txt"), text).is_ok() {
                taken.1 = false;
            }
        }
    }

    /// A new map of the land round `(x, z)`, drawn as far as it can be at
    /// once. Returns its number.
    pub fn create(&self, shared: &Shared, x: f64, z: f64) -> i32 {
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        let mut map = MapData::fresh(x, z, 0, shared.dim);
        let mut scratch = Vec::new();
        for column in 0..SIZE as i32 {
            // As if held at its middle by someone who sees all of it.
            draw_near(shared, &mut map, column, (64, 64), 200, &mut scratch);
        }
        self.maps.lock().unwrap_or_else(|e| e.into_inner()).insert(id, map);
        id
    }

    /// Which of these maps show as much land as a map can.
    pub fn full(&self, ids: impl Iterator<Item = i32>) -> Vec<i32> {
        let mut ids = ids.peekable();
        if ids.peek().is_none() {
            return Vec::new();
        }
        let maps = self.maps.lock().unwrap_or_else(|e| e.into_inner());
        ids.filter(|id| maps.get(id).is_none_or(|m| m.scale >= 4)).collect()
    }

    /// What there is to know of these maps: the number of each, its scale and whether it is locked.
    pub fn about(&self, ids: impl Iterator<Item = i32>) -> Vec<(i32, u8, bool)> {
        let maps = self.maps.lock().unwrap_or_else(|e| e.into_inner());
        ids.filter_map(|id| maps.get(&id).map(|m| (id, m.scale, m.locked))).collect()
    }

    /// Finishes a map that was just made (`MapItem.onCraftedPostProcess`): one of more land,
    /// or one that stays as it is.
    pub fn finished(&self, stack: &crate::menu::Stack) -> crate::menu::Stack {
        if crate::crafting::how_unfinished(stack) != Some(0) {
            return self.zoomed_out(stack);
        }
        let mut maps = self.maps.lock().unwrap_or_else(|e| e.into_inner());
        let old = id_of(&stack.to_raw()).unwrap_or(-1);
        let Some(m) = maps.get(&old) else { return crate::crafting::finished_map(stack, old) };
        let new = MapData { center: m.center, scale: m.scale, dim: m.dim, colors: m.colors.clone(), targets: m.targets.clone(), locked: true, strip: 0, version: 0, changed: true };
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        maps.insert(id, new);
        crate::crafting::finished_map(stack, id)
    }

    /// A map made with paper round it (`MapItem.scaleMap`): a new one of twice as
    /// much land each way, to be filled in by walking it.
    fn zoomed_out(&self, stack: &crate::menu::Stack) -> crate::menu::Stack {
        let mut maps = self.maps.lock().unwrap_or_else(|e| e.into_inner());
        let old = id_of(&stack.to_raw()).unwrap_or(-1);
        let Some(m) = maps.get(&old) else { return crate::crafting::finished_map(stack, old) };
        let new = MapData::fresh(f64::from(m.center.0), f64::from(m.center.1), (m.scale + 1).min(4), m.dim);
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        maps.insert(id, new);
        crate::crafting::finished_map(stack, id)
    }

    /// An explorer map (`ExplorationMapFunction`): of the nearest structure it names, from
    /// block `from`, that no map leads to yet, within so many cells of its grid. Zoomed out,
    /// sketched from the biomes and marked. `None` where there is none (or no generator to
    /// look with).
    pub fn explorer(&self, shared: &Shared, from: (i32, i32, i32), spec: &crate::trades::MapSpec<'_>) -> Option<crate::menu::Stack> {
        let finder = shared.world.structure_finder()?;
        let kind = DECORATIONS.iter().position(|d| *d == spec.decoration)? as i32;
        // A map that leads past the structures other maps lead to marks its own as taken.
        let found = if spec.skip {
            let mut taken = self.taken.lock().unwrap_or_else(|e| e.into_inner());
            // The structure it is drawn in (a cartographer's own village, a camp holding the
            // map) is marked taken first, so the map leads to another (`claimStructureAt`).
            if let Some(here) = finder.start_around(spec.structures, from) {
                taken.1 |= taken.0.insert(here);
            }
            let found = finder.for_map(spec.structures, from.0, from.2, spec.rings, &|c| taken.0.contains(&c))?;
            taken.0.insert(found.0);
            taken.1 = true;
            found
        } else {
            finder.for_map(spec.structures, from.0, from.2, spec.rings, &|_| false)?
        };
        // Where the game locates a structure: the corner of the chunk it starts in, moved by its set's offset.
        let (x, z) = found.1;
        let mut map = MapData::fresh(f64::from(x), f64::from(z), spec.zoom.min(4), shared.dim);
        sketch(&finder, &mut map);
        map.targets.push((kind, x, z));
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        self.maps.lock().unwrap_or_else(|e| e.into_inner()).insert(id, map);
        let mut stack = crate::menu::Stack::from_raw(&map_stack(spec.item, id));
        if let Some(key) = spec.name {
            stack = named(stack, key);
        }
        Some(stack)
    }

    /// A player holds map `id` at `pos`, looking `yaw`: the next strip of the
    /// land near them is drawn (`MapItem.update`). Returns what to send them
    /// (everything, the first time).
    pub fn update(&self, shared: &Shared, id: i32, pos: (f64, f64, f64), yaw: f32, first: bool) -> Option<MapItemData> {
        let mut maps = self.maps.lock().unwrap_or_else(|e| e.into_inner());
        let map = maps.get_mut(&id)?;
        let scale = 1 << map.scale;
        // Where the holder is on it, in pixels from its corner.
        let (px, pz) = ((pos.0 - f64::from(map.center.0)).floor() as i32 / scale + 64, (pos.2 - f64::from(map.center.1)).floor() as i32 / scale + 64);
        let here = map.dim == shared.dim;
        let mut patch = None;
        if here && !map.locked {
            let mut radius = 128 / scale;
            if shared.like() == 1 {
                radius /= 2;
            }
            let (x0, x1) = ((px - radius + 1).max(0), (px + radius - 1).min(SIZE as i32 - 1));
            if x0 <= x1 {
                let per = (STRIP >> (2 * i32::from(map.scale))).max(1);
                let start = x0 + map.strip * per;
                let end = (start + per).min(x1 + 1);
                if start <= x1 {
                    let before = map.colors.clone();
                    let mut scratch = Vec::new();
                    for column in start..end {
                        draw_near(shared, map, column, (px, pz), radius, &mut scratch);
                    }
                    // What changed, as one box of pixels.
                    let changed: Vec<usize> = (0..SIZE * SIZE).filter(|&i| map.colors[i] != before[i]).collect();
                    if let (Some(lo), Some(hi)) = (changed.iter().map(|i| i / SIZE).min(), changed.iter().map(|i| i / SIZE).max()) {
                        map.changed = true;
                        map.version += 1;
                        let (cx0, cx1) = (changed.iter().map(|i| i % SIZE).min().unwrap_or(0), changed.iter().map(|i| i % SIZE).max().unwrap_or(0));
                        let mut colors = Vec::with_capacity((cx1 - cx0 + 1) * (hi - lo + 1));
                        for z in lo..=hi {
                            colors.extend_from_slice(&map.colors[z * SIZE + cx0..=z * SIZE + cx1]);
                        }
                        patch = Some(((cx1 - cx0 + 1) as u8, (hi - lo + 1) as u8, cx0 as u8, lo as u8, colors));
                    }
                }
                map.strip = if start + per > x1 { 0 } else { map.strip + 1 };
            }
        }
        if first {
            patch = Some((SIZE as u8, SIZE as u8, 0, 0, map.colors.clone()));
        }
        // The places marked on it, then the holder's arrow, pointing the way they look (off the edge: none).
        let mut markers: Vec<(i32, i8, i8, u8)> = map.targets.iter().filter_map(|&(kind, x, z)| map.marker_at(x, z).map(|(mx, mz)| (kind, mx, mz, 8))).collect();
        if here && (0..SIZE as i32).contains(&px) && (0..SIZE as i32).contains(&pz) {
            let rotation = ((f64::from(yaw).rem_euclid(360.0) * 16.0 / 360.0 + 0.5) as u8) & 15;
            markers.push((0, (px * 2 - 128).clamp(-128, 127) as i8, (pz * 2 - 128).clamp(-128, 127) as i8, rotation));
        }
        Some(MapItemData { map_id: id, scale: map.scale, locked: map.locked, markers: Some(markers), patch })
    }
}

impl Maps {
    /// The markers for the frames a map hangs in: which map, where, and which way each faces.
    pub fn frames(&self, id: i32, hung: &[(i32, (i32, i32, i32), i32)]) -> Vec<(i32, i8, i8, u8)> {
        let maps = self.maps.lock().unwrap_or_else(|e| e.into_inner());
        let Some(map) = maps.get(&id) else { return Vec::new() };
        hung.iter().filter(|h| h.0 == id).filter_map(|h| map.marker_at(h.1.0, h.1.2).map(|(x, z)| (1, x, z, (((h.2 + 8) * 16 / 360) & 15) as u8))).collect()
    }

    /// A map as it is seen in a frame, whole, if it has changed since it was last sent (its
    /// frames being part of that).
    pub fn hung(&self, id: i32, hung: &[(i32, (i32, i32, i32), i32)], sent: Option<u64>) -> Option<(u64, MapItemData)> {
        let frames = self.frames(id, hung);
        let maps = self.maps.lock().unwrap_or_else(|e| e.into_inner());
        let map = maps.get(&id)?;
        let version = frames.iter().fold(map.version, |v, f| v.wrapping_mul(31).wrapping_add((f.1 as u8 as u64) << 16 | (f.2 as u8 as u64) << 8 | u64::from(f.3)).wrapping_add(1));
        if sent == Some(version) {
            return None;
        }
        let mut markers: Vec<(i32, i8, i8, u8)> = map.targets.iter().filter_map(|&(kind, x, z)| map.marker_at(x, z).map(|(mx, mz)| (kind, mx, mz, 8))).collect();
        markers.extend(frames);
        Some((version, MapItemData { map_id: id, scale: map.scale, locked: map.locked, markers: Some(markers), patch: Some((SIZE as u8, SIZE as u8, 0, 0, map.colors.clone())) }))
    }
}

/// Draws one column of pixels of a map near its holder, who is at pixel `holder`
/// (`MapItem.update`): within `radius` pixels of them, a little ragged at the edge.
/// Where the chunks are not in memory nothing is drawn.
fn draw_near(shared: &Shared, map: &mut MapData, column: i32, holder: (i32, i32), radius: i32, scratch: &mut Vec<(u8, u32)>) {
    let scale = 1 << map.scale;
    let nether = shared.like() == 1;
    let mut previous = 0.0f64;
    for row in (holder.1 - radius - 1)..(holder.1 + radius) {
        if !(-1..SIZE as i32).contains(&row) {
            continue;
        }
        let distance = (column - holder.0).pow(2) + (row - holder.1).pow(2);
        let ragged = distance > (radius - 2) * (radius - 2);
        let (x0, z0) = ((map.center.0 / scale + column - 64) * scale, (map.center.1 / scale + row - 64) * scale);
        scratch.clear();
        let (mut depth, mut height) = (0i32, 0.0f64);
        let mut empty = false;
        if nether {
            // Under the nether's roof: dirt or stone in a speckle.
            let noise = x0.wrapping_add(z0.wrapping_mul(231_871));
            let noise = noise.wrapping_mul(noise).wrapping_mul(31_287_121).wrapping_add(noise.wrapping_mul(11));
            if (noise >> 20) & 1 == 0 {
                scratch.push((DIRT, 10));
            } else {
                scratch.push((STONE, 100));
            }
            height = 100.0;
        } else {
            'area: for dx in 0..scale {
                for dz in 0..scale {
                    let (x, z) = (x0 + dx, z0 + dz);
                    let Some((mut y, mut state)) = shared.world.top_block(x, z) else {
                        empty = true;
                        break 'area;
                    };
                    // Down past what draws as nothing (glass and the like).
                    while color_of(state) == 0 && y > crate::world::low_y() {
                        y -= 1;
                        match shared.world.block_at_resident(x, y, z) {
                            Some(s) => state = s,
                            None => break,
                        }
                    }
                    if color_of(state) == WATER {
                        depth += 1 + (1..).take_while(|d| y - d > crate::world::low_y() && shared.world.block_at_resident(x, y - d, z).is_some_and(|s| color_of(s) == WATER)).count() as i32;
                    }
                    height += f64::from(y) / f64::from(scale * scale);
                    let color = color_of(state);
                    match scratch.iter_mut().find(|(c, _)| *c == color) {
                        Some((_, n)) => *n += 1,
                        None => scratch.push((color, 1)),
                    }
                }
            }
        }
        if empty {
            continue;
        }
        // The commonest colour, the first seen of those as common.
        let color = scratch.iter().fold((0u8, 0u32), |best, &(c, n)| if n > best.1 { (c, n) } else { best }).0;
        let checker = f64::from((column + row) & 1);
        let shade = if color == WATER {
            let diff = f64::from(depth / (scale * scale)) * 0.1 + checker * 0.2;
            if diff < 0.5 { HIGH } else if diff > 0.9 { LOW } else { NORMAL }
        } else {
            let diff = (height - previous) * 4.0 / f64::from(scale + 4) + (checker - 0.5) * 0.4;
            if diff > 0.6 { HIGH } else if diff < -0.6 { LOW } else { NORMAL }
        };
        previous = height;
        if row < 0 || distance >= radius * radius || ragged && (column + row) & 1 == 0 {
            continue;
        }
        if (0..SIZE as i32).contains(&column) {
            map.colors[row as usize * SIZE + column as usize] = color * 4 + shade;
        }
    }
}

/// Sketches an explorer map from the biomes (`MapItem.renderBiomePreviewMap`): water (seas,
/// rivers and swamps) in orange stripes, edged where it meets land, the land blank but
/// its shores in brown.
fn sketch(finder: &crate::terrain::Finder, map: &mut MapData) {
    let scale = 1 << map.scale;
    let (start_x, start_z) = (map.center.0 / scale - 64, map.center.1 / scale - 64);
    let mut watery = vec![false; SIZE * SIZE];
    for row in 0..SIZE as i32 {
        for column in 0..SIZE as i32 {
            let name = finder.biome_name_at((start_x + column) * scale, 63, (start_z + row) * scale);
            watery[row as usize * SIZE + column as usize] = name.contains("ocean") || name.contains("river") || name == "swamp" || name == "mangrove_swamp";
        }
    }
    let wet = |x: i32, z: i32| watery[z as usize * SIZE + x as usize];
    for mx in 1..127 {
        for mz in 1..127 {
            let near = (-1..2).flat_map(|dx| (-1..2).map(move |dz| (dx, dz))).filter(|&(dx, dz)| (dx, dz) != (0, 0) && wet(mx + dx, mz + dz)).count();
            let (mut color, mut shade) = (0u8, LOWEST);
            if wet(mx, mz) {
                color = ORANGE;
                if near > 7 && mz % 2 == 0 {
                    shade = match (mx + (game_sin(mz as f32) * 7.0) as i32) / 8 % 5 {
                        0 | 4 => LOW,
                        1 | 3 => NORMAL,
                        2 => HIGH,
                        _ => LOWEST,
                    };
                } else if near > 7 {
                    color = 0;
                } else if near > 5 {
                    shade = NORMAL;
                } else if near > 1 {
                    shade = LOW;
                }
            } else if near > 0 {
                color = BROWN;
                shade = if near > 3 { NORMAL } else { LOWEST };
            }
            if color != 0 {
                map.colors[mz as usize * SIZE + mx as usize] = color * 4 + shade;
            }
        }
    }
}

/// The game's sine (`Mth.sin`), from its table of 65536 steps.
fn game_sin(v: f32) -> f32 {
    let step = ((v * 10_430.378) as i32) & 65_535;
    (f64::from(step) * std::f64::consts::PI * 2.0 / 65_536.0).sin() as f32
}

/// A filled map with this number, as the client writes the stack.
pub fn filled_map(id: i32) -> Option<Vec<u8>> {
    Some(map_stack(crate::drops::item_named("filled_map")?, id))
}

/// A map item (a filled map, or one of the explorer maps) with this number.
fn map_stack(item: i32, id: i32) -> Vec<u8> {
    let mut out = Vec::new();
    out.write_varint(1);
    out.write_varint(item);
    out.write_varint(1); // one component added
    out.write_varint(0); // none taken away
    out.write_varint(MAP_ID);
    out.write_varint(id);
    out
}

/// The `item_name` component.
const ITEM_NAME: i32 = 9;

/// A map stack (one with its number only) given a name to translate, as a camp's map is.
fn named(mut stack: crate::menu::Stack, key: &str) -> crate::menu::Stack {
    // Two components added now, none taken away: the number, then the name as a text compound.
    let mut data = vec![2, 0];
    data.extend_from_slice(&stack.data[2..]);
    data.write_varint(ITEM_NAME);
    data.push(10); // a compound
    data.push(8); // holding a string
    data.extend_from_slice(&("translate".len() as u16).to_be_bytes());
    data.extend_from_slice(b"translate");
    data.extend_from_slice(&(key.len() as u16).to_be_bytes());
    data.extend_from_slice(key.as_bytes());
    data.push(0);
    stack.data = data;
    stack
}

/// The number of the map a stack is, if it is a filled map (or an explorer map) that has one.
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
    if count == 0 || !crate::drops::item_name(item).is_some_and(|n| n.ends_with("_map")) {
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

    #[test]
    fn explorer_maps_lead_to_a_new_structure_each() {
        let config = crate::config::Config { world_dir: std::path::PathBuf::new(), world_type: "vanilla".to_owned(), seed: 1234, online_mode: false, ..Default::default() };
        let shared = std::sync::Arc::new(Shared::new(config, Default::default()).unwrap());
        let spec = crate::trades::MapSpec { item: crate::drops::item_named("plains_village_map").unwrap(), decoration: "village_plains", structures: &["village_plains"], zoom: 2, rings: 100, skip: true, name: None };
        let first = shared.maps.explorer(&shared, (0, 64, 0), &spec).expect("a plains village near spawn");
        let second = shared.maps.explorer(&shared, (0, 64, 0), &spec).expect("and another");
        let (a, b) = (id_of(&first.to_raw()).unwrap(), id_of(&second.to_raw()).unwrap());
        let maps = shared.maps.maps.lock().unwrap();
        let (ma, mb) = (&maps[&a], &maps[&b]);
        assert_ne!(ma.targets, mb.targets, "the second leads elsewhere");
        assert_eq!((ma.scale, ma.targets.len(), ma.targets[0].0), (2, 1, 28));
        // The village is on its map, and the map on the game's grid of 512-block maps.
        assert!(ma.marker_at(ma.targets[0].1, ma.targets[0].2).is_some());
        assert_eq!((ma.center.0 + 64).rem_euclid(512), 256);
        let (x, z) = (ma.targets[0].1, ma.targets[0].2);
        drop(maps);
        // Held, it shows the village's marker and is drawn four blocks a pixel near its holder.
        let shown = shared.maps.update(&shared, a, (f64::from(x), 80.0, f64::from(z)), 0.0, true).unwrap();
        assert!(shown.markers.unwrap().iter().any(|m| m.0 == 28));
        assert_eq!(shown.scale, 2);
        // A treasure map: the nearest buried treasure, every time, zoomed in once, marked with an X.
        let treasure = crate::trades::MapSpec { item: crate::drops::item_named("buried_treasure_map").unwrap(), decoration: "red_x", structures: &["buried_treasure"], zoom: 1, rings: 50, skip: false, name: None };
        let one = id_of(&shared.maps.explorer(&shared, (0, 64, 0), &treasure).expect("buried treasure near spawn").to_raw()).unwrap();
        let two = id_of(&shared.maps.explorer(&shared, (0, 64, 0), &treasure).unwrap().to_raw()).unwrap();
        let maps = shared.maps.maps.lock().unwrap();
        assert_eq!(maps[&one].targets, maps[&two].targets, "the same treasure: these maps do not take it");
        assert_eq!((maps[&one].scale, maps[&one].targets[0].0), (1, 26));
        drop(maps);
        // A named map carries its number and its name.
        let camp = crate::trades::MapSpec { name: Some("filled_map.swamp_camp_map"), ..treasure };
        let named = shared.maps.explorer(&shared, (0, 64, 0), &camp).unwrap();
        assert!(id_of(&named.to_raw()).is_some());
        assert!(named.data.windows(24).any(|w| w == &b"filled_map.swamp_camp_map"[..24]));
    }

    /// The game's `(int) (Mth.sin(mz) * 7)` for each row, as the game itself works them out
    /// (the stripes of an explorer map's water).
    #[test]
    fn the_stripes_follow_the_games_sine() {
        let game: [i32; 128] = [0,5,6,0,-5,-6,-1,4,6,2,-3,-6,-3,2,6,4,-2,-6,-5,1,6,5,0,-5,-6,0,5,6,1,-4,-6,-2,3,6,3,-2,-6,-4,2,6,5,-1,-6,-5,0,5,6,0,-5,-6,-1,4,6,2,-3,-6,-3,3,6,4,-2,-6,-5,1,6,5,0,-5,-6,0,5,6,1,-4,-6,-2,3,6,3,-3,-6,-4,2,6,5,-1,-6,-5,0,6,6,0,-5,-6,-1,4,6,2,-4,-6,-3,3,6,4,-2,-6,-5,1,6,5,0,-6,-6,0,5,6,1,-4,-6,-2,4,6,3,-3,-6,-4,2,6];
        for (mz, want) in game.iter().enumerate() {
            assert_eq!((game_sin(mz as f32) * 7.0) as i32, *want, "row {mz}");
        }
    }

    /// The sketch looks biomes up one block at a time; that agrees with the biomes of whole
    /// chunks, which match the game's.
    #[test]
    fn the_sketch_sees_the_same_biomes_as_the_chunks() {
        let config = crate::config::Config { world_dir: std::path::PathBuf::new(), world_type: "vanilla".to_owned(), seed: 1234, online_mode: false, ..Default::default() };
        let shared = std::sync::Arc::new(Shared::new(config, Default::default()).unwrap());
        let finder = shared.world.structure_finder().unwrap();
        let mut wrong = Vec::new();
        for i in 0..400 {
            // On the grid of four the chunk's biomes are read at (as the map's pixels are).
            let (x, z) = (((i * 37) % 800 - 400) & !3, ((i * 91) % 800 - 400) & !3);
            let (a, b) = (finder.biome_name_at(x, 60, z), shared.world.biome_at(x, 60, z));
            if a != b {
                wrong.push((x, z, a, b));
            }
        }
        assert!(wrong.is_empty(), "{} differ: {:?}", wrong.len(), &wrong[..wrong.len().min(8)]);
    }

    /// With `TITAN_KEEP_SAVED` set to a folder, what a test saved is copied there, for the game's own code to read back.
    fn keep_for_the_game(dir: &std::path::Path) {
        if let Some(to) = std::env::var_os("TITAN_KEEP_SAVED") {
            let from = dir.join("data/minecraft/maps");
            for entry in std::fs::read_dir(&from).into_iter().flatten().flatten() {
                let _ = std::fs::copy(entry.path(), std::path::Path::new(&to).join(format!("map_{}", entry.file_name().to_string_lossy())));
            }
        }
    }

    #[test]
    fn a_locked_map_stays_as_it_is() {
        let config = crate::config::Config { world_dir: std::path::PathBuf::new(), world_type: "flat".to_owned(), online_mode: false, ..Default::default() };
        let shared = std::sync::Arc::new(Shared::new(config, Default::default()).unwrap());
        let id = shared.maps.create(&shared, 0.0, 0.0);
        shared.maps.maps.lock().unwrap().get_mut(&id).unwrap().colors.fill(0);
        let made = shared.maps.finished(&crate::crafting::map_to_finish(&crate::menu::Stack::from_raw(&filled_map(id).unwrap()), 0));
        let locked = id_of(&made.to_raw()).unwrap();
        assert_ne!(locked, id);
        assert_eq!(shared.maps.about([id, locked].into_iter()), vec![(id, 0, false), (locked, 0, true)]);
        for _ in 0..16 {
            assert!(shared.maps.update(&shared, locked, (0.0, -60.0, 0.0), 0.0, false).unwrap().locked);
        }
        assert!(shared.maps.maps.lock().unwrap()[&locked].colors.iter().all(|c| *c == 0));
        // And after a restart.
        let dir = std::env::temp_dir().join(format!("titan-maps-{}", std::process::id()));
        shared.maps.set_folder(&dir);
        shared.maps.save();
        let again = Maps::default();
        again.set_folder(&dir);
        // Kept where and as the game keeps them: one file a map, and the last number given out.
        let kept = dir.join("data/minecraft/maps");
        let data = crate::nbt::read_data(&kept.join(format!("{locked}.dat"))).unwrap();
        assert_eq!(data.get("dimension").and_then(crate::nbt::Tag::as_str), Some("minecraft:overworld"));
        assert_eq!(data.get("locked").and_then(crate::nbt::Tag::as_number), Some(1.0));
        assert!(matches!(data.get("colors"), Some(crate::nbt::Tag::ByteArray(c)) if c.len() == SIZE * SIZE));
        assert_eq!(crate::nbt::read_data(&kept.join("last_id.dat")).and_then(|d| d.get("map").and_then(crate::nbt::Tag::as_int)), Some(id.max(locked)));
        // One kept Titan's older way is read, written the new way, and the old file taken away;
        // the next map made takes a number after it.
        let old = dir.join("maps");
        std::fs::create_dir_all(&old).unwrap();
        let mut bytes = Vec::new();
        bytes.extend_from_slice(&64i32.to_le_bytes());
        bytes.extend_from_slice(&(-192i32).to_le_bytes());
        bytes.extend_from_slice(&[2, 0]);
        bytes.extend(std::iter::repeat_n(5u8, SIZE * SIZE));
        bytes.push(1);
        for v in [9i32, 100, -200] {
            bytes.extend_from_slice(&v.to_le_bytes());
        }
        bytes.push(1);
        std::fs::write(old.join("map_40.bin"), bytes).unwrap();
        std::fs::write(old.join("explored.txt"), "3 4\n").unwrap();
        let moved = Maps::default();
        moved.set_folder(&dir);
        assert!(kept.join("40.dat").exists() && kept.join("explored.txt").exists() && !old.exists());
        assert_eq!(moved.about([40].into_iter()), vec![(40, 2, true)]);
        assert_eq!(moved.next.load(Ordering::Relaxed), 41);
        let third = Maps::default();
        third.set_folder(&dir);
        {
            let maps = third.maps.lock().unwrap();
            assert_eq!((maps[&40].center, maps[&40].targets.clone(), maps[&40].colors[77]), ((64, -192), vec![(9, 100, -200)], 5));
        }
        assert!(third.taken.lock().unwrap().0.contains(&(3, 4)));
        keep_for_the_game(&dir);
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(again.about([id, locked].into_iter()), vec![(id, 0, false), (locked, 0, true)]);
    }

    #[test]
    fn a_map_drawn_in_a_village_leads_to_another() {
        let config = crate::config::Config { world_dir: std::path::PathBuf::new(), world_type: "vanilla".to_owned(), seed: 1234, online_mode: false, ..Default::default() };
        let shared = std::sync::Arc::new(Shared::new(config, Default::default()).unwrap());
        let finder = shared.world.structure_finder().unwrap();
        // The plains village nearest spawn starts in chunk (50, -30); a spot inside it.
        let inside = (60..140).map(|y| (808, y, -472)).find(|&p| finder.start_around(&["village_plains"], p) == Some((50, -30))).expect("a spot in the village");
        let spec = crate::trades::MapSpec { item: crate::drops::item_named("plains_village_map").unwrap(), decoration: "village_plains", structures: &["village_plains"], zoom: 2, rings: 100, skip: true, name: None };
        let map = id_of(&shared.maps.explorer(&shared, inside, &spec).unwrap().to_raw()).unwrap();
        let target = shared.maps.maps.lock().unwrap()[&map].targets[0];
        assert_ne!((target.1, target.2), (800, -480), "not the village it was drawn in");
    }

    /// Compares where explorer maps lead with the game's own search (`ChunkGenerator`'s
    /// ring search, run on starts made by the game's code): lines of
    /// `kind x z rings => MAPFOUND bx bz kind` (or `MAPFOUND none`), for seed 1234, from
    /// `tests/map_searches.txt` or the file `MAP_CHECK` names. Slow: some search thousands
    /// of blocks out. `cargo test --release -p titan-server explorer_maps_lead -- --ignored`
    #[test]
    #[ignore = "slow: searches far, making many structures"]
    fn explorer_maps_lead_where_the_games_do() {
        let file = std::env::var("MAP_CHECK").unwrap_or_else(|_| concat!(env!("CARGO_MANIFEST_DIR"), "/tests/map_searches.txt").to_owned());
        let config = crate::config::Config { world_dir: std::path::PathBuf::new(), world_type: "vanilla".to_owned(), seed: 1234, online_mode: false, ..Default::default() };
        let shared = std::sync::Arc::new(Shared::new(config, Default::default()).unwrap());
        let finder = shared.world.structure_finder().unwrap();
        let (mut checked, mut wrong) = (0, Vec::new());
        for line in std::fs::read_to_string(file).unwrap().lines() {
            let Some((case, game)) = line.split_once(" => ") else { continue };
            let p: Vec<&str> = case.split(' ').collect();
            let (kind, x, z, rings) = (p[0], p[1].parse().unwrap(), p[2].parse().unwrap(), p[3].parse().unwrap());
            let ours = finder.for_map(&[kind], x, z, rings, &|_| false).map(|(_, at)| format!("MAPFOUND {} {} {kind}", at.0, at.1)).unwrap_or_else(|| "MAPFOUND none".to_owned());
            if ours != game.trim() {
                wrong.push(format!("{case}: game {}, Titan {ours}", game.trim()));
            }
            checked += 1;
        }
        println!("{} of {checked} searches as the game's", checked - wrong.len());
        assert!(wrong.is_empty(), "{wrong:#?}");
    }
}
