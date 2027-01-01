//! Nether portals: lighting a frame of obsidian, the portal breaking when its
//! frame does, and finding (or building) the portal on the other side.
//!
//! The frame rules follow the game's: the inside is 2 to 21 blocks wide and 3
//! to 21 tall, along x or z, ringed by obsidian (corners not needed). A trip
//! divides x and z by 8 going into the nether and multiplies them coming back.
//! The other side's portal is the nearest one this server knows of within 128
//! blocks in the overworld or 16 in the nether; failing that a new one is built.

use std::path::PathBuf;
use std::sync::Mutex;

use crate::nbt::Tag;
use crate::state::Shared;
use crate::things::{Core, Fields, Keeper, Names, Thing, has_core};

type Pos = (i32, i32, i32);

/// The longest and tallest a portal's inside may be.
const MAX_SIZE: i32 = 21;

/// The portals a dimension has, by the bottom corner of their inside, and the
/// axis they run along (`'x'` or `'z'`). Kept in `portals.txt` of the world.
/// A portal gone through: a place in it, and where one stands in the portal it leads to.
type Link = (Pos, (f64, f64, f64));

/// How long an end gateway cools down after a trip (`TheEndGatewayBlockEntity.COOLDOWN_TIME`).
const GATEWAY_COOLDOWN: i64 = 40;

#[derive(Default)]
pub struct Portals {
    known: Mutex<Vec<(Pos, char)>>,
    file: Option<PathBuf>,
    /// Where each portal used leads (a place in it, and where one stands in the
    /// other world's), so a pair stays a pair even when the other is far from
    /// where the search for it would look.
    links: Mutex<Vec<Link>>,
    /// When each end gateway started cooling down and until when (`TheEndGatewayBlockEntity.teleportCooldown`).
    cooling: Mutex<std::collections::HashMap<Pos, (i64, i64)>>,
}

impl Portals {
    pub fn load(dir: Option<PathBuf>) -> Self {
        let file = dir.map(|d| d.join("portals.txt"));
        let known = file
            .as_ref()
            .and_then(|f| std::fs::read_to_string(f).ok())
            .map(|text| {
                text.lines()
                    .filter_map(|line| {
                        let p: Vec<&str> = line.split(' ').collect();
                        let n = |i: usize| p.get(i).and_then(|v| v.parse::<i32>().ok());
                        Some(((n(0)?, n(1)?, n(2)?), p.get(3)?.chars().next()?))
                    })
                    .collect()
            })
            .unwrap_or_default();
        Self { known: Mutex::new(known), file, links: Mutex::new(Vec::new()), cooling: Mutex::new(std::collections::HashMap::new()) }
    }

    /// Whether an end gateway is ready to take a body at `now`, starting its
    /// cooldown if so (`EndGatewayBlock.entityInside`). Another look on the
    /// same tick still sees it ready, as the game's portal checks do.
    fn gateway_ready(&self, shared: &Shared, at: Pos, now: i64) -> bool {
        let mut cooling = self.cooling.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(&(since, until)) = cooling.get(&at)
            && since < now
            && now < until
        {
            return false;
        }
        cooling.insert(at, (now, now + GATEWAY_COOLDOWN));
        if let Some(state) = shared.world.block_at(at.0, at.1, at.2)
            && let Some(block) = crate::statistics::block_id(state)
        {
            shared.players.broadcast_near(crate::players::frame(&titan_protocol::packets::play::BlockEvent { pos: at, action: 1, param: 0, block }), at.0, at.2);
        }
        true
    }

    pub fn save(&self) -> std::io::Result<()> {
        let Some(file) = &self.file else { return Ok(()) };
        let text: String = self.list().iter().map(|((x, y, z), axis)| format!("{x} {y} {z} {axis}\n")).collect();
        if text.is_empty() && !file.exists() {
            return Ok(());
        }
        std::fs::write(file, text)
    }

    fn list(&self) -> Vec<(Pos, char)> {
        self.known.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    fn add(&self, corner: Pos, axis: char) {
        let mut known = self.known.lock().unwrap_or_else(|e| e.into_inner());
        if !known.iter().any(|(p, _)| *p == corner) {
            known.push((corner, axis));
        }
    }

    /// Remembers that the portal at `from` leads to `to`.
    fn link(&self, from: Pos, to: (f64, f64, f64)) {
        let mut links = self.links.lock().unwrap_or_else(|e| e.into_inner());
        links.retain(|(p, _)| (p.0 - from.0).abs() > 3 || (p.1 - from.1).abs() > 4 || (p.2 - from.2).abs() > 3);
        links.push((from, to));
    }

    /// Where the portal at (or within a few blocks of) `from` was last found to lead.
    fn linked(&self, from: Pos) -> Option<(f64, f64, f64)> {
        self.links.lock().unwrap_or_else(|e| e.into_inner()).iter().find(|(p, _)| (p.0 - from.0).abs() <= 3 && (p.1 - from.1).abs() <= 4 && (p.2 - from.2).abs() <= 3).map(|l| l.1)
    }

    fn forget(&self, corner: Pos) {
        self.known.lock().unwrap_or_else(|e| e.into_inner()).retain(|(p, _)| *p != corner);
    }
}

fn name_at(shared: &Shared, p: Pos) -> &'static str {
    shared.world.block_at(p.0, p.1, p.2).map_or("", |s| shared.world.blocks().name_of(s))
}

/// What a portal's inside may hold before it is lit.
fn empty(name: &str) -> bool {
    matches!(name, "air" | "cave_air" | "void_air" | "fire" | "soul_fire" | "nether_portal")
}

fn frame(name: &str) -> bool {
    name == "obsidian"
}

/// The direction the inside is measured in from its bottom-left corner.
fn right(axis: char) -> (i32, i32) {
    if axis == 'x' { (-1, 0) } else { (0, 1) }
}

/// A portal shape found around a block: its bottom-left inside corner, axis,
/// width and height.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Shape {
    pub corner: Pos,
    pub axis: char,
    pub width: i32,
    pub height: i32,
}

impl Shape {
    /// Every block of the inside.
    pub fn inside(&self) -> Vec<Pos> {
        let (rx, rz) = right(self.axis);
        (0..self.height).flat_map(|y| (0..self.width).map(move |i| (self.corner.0 + rx * i, self.corner.1 + y, self.corner.2 + rz * i))).collect()
    }

    /// Where a player stands in it: the middle of its bottom.
    pub fn standing_place(&self) -> (f64, f64, f64) {
        let (rx, rz) = right(self.axis);
        let half = f64::from(self.width) / 2.0;
        (f64::from(self.corner.0) + 0.5 + f64::from(rx) * (half - 0.5), f64::from(self.corner.1), f64::from(self.corner.2) + 0.5 + f64::from(rz) * (half - 0.5))
    }
}

/// How far from `pos` along `dir` the inside reaches before a frame block
/// with frame under every step, or 0 if it does not end that way.
fn distance_to_edge(shared: &Shared, pos: Pos, dir: (i32, i32)) -> i32 {
    for i in 0..=MAX_SIZE {
        let p = (pos.0 + dir.0 * i, pos.1, pos.2 + dir.1 * i);
        let here = name_at(shared, p);
        if !empty(here) {
            return if frame(here) { i } else { 0 };
        }
        if !frame(name_at(shared, (p.0, p.1 - 1, p.2))) {
            return 0;
        }
    }
    0
}

/// The portal shape around `pos` along `axis`, if the frame is whole.
fn shape_at(shared: &Shared, pos: Pos, axis: char) -> Option<Shape> {
    let (rx, rz) = right(axis);
    let left = (-rx, -rz);
    // Down to the bottom of the inside.
    let mut p = pos;
    let lowest = (pos.1 - MAX_SIZE).max(crate::world::low_y());
    while p.1 > lowest && empty(name_at(shared, (p.0, p.1 - 1, p.2))) {
        p.1 -= 1;
    }
    let edge = distance_to_edge(shared, p, left) - 1;
    if edge < 0 {
        return None;
    }
    let corner = (p.0 + left.0 * edge, p.1, p.2 + left.1 * edge);
    let width = distance_to_edge(shared, corner, (rx, rz));
    if !(2..=MAX_SIZE).contains(&width) {
        return None;
    }
    let mut height = 0;
    'up: while height < MAX_SIZE {
        let y = corner.1 + height;
        if !frame(name_at(shared, (corner.0 - rx, y, corner.2 - rz))) || !frame(name_at(shared, (corner.0 + rx * width, y, corner.2 + rz * width))) {
            break;
        }
        for i in 0..width {
            if !empty(name_at(shared, (corner.0 + rx * i, y, corner.2 + rz * i))) {
                break 'up;
            }
        }
        height += 1;
    }
    let top = corner.1 + height;
    if !(0..width).all(|i| frame(name_at(shared, (corner.0 + rx * i, top, corner.2 + rz * i)))) || !(3..=MAX_SIZE).contains(&height) {
        return None;
    }
    Some(Shape { corner, axis, width, height })
}

/// Fire put at `pos` inside an obsidian frame lights a portal instead (the
/// overworld's and the nether's only). Returns whether it did.
pub fn light(shared: &Shared, pos: Pos) -> bool {
    if shared.dim > 1 {
        return false;
    }
    for axis in ['x', 'z'] {
        if let Some(shape) = shape_at(shared, pos, axis) {
            if shape.inside().iter().any(|p| name_at(shared, *p) == "nether_portal") {
                continue;
            }
            if crate::happen::tell(crate::happen::Of::PortalMade, || about![shared.dim, shape.corner.0, shape.corner.1, shape.corner.2, "fire"]).no() {
                return false;
            }
            fill(shared, &shape);
            return true;
        }
    }
    false
}

fn fill(shared: &Shared, shape: &Shape) {
    let Some(state) = shared.world.blocks().parse_state(&format!("nether_portal[axis={}]", shape.axis)).ok() else { return };
    let edits: Vec<(Pos, u16)> = shape.inside().into_iter().map(|p| (p, state)).collect();
    shared.edit_many(&edits);
    shared.portals.add(shape.corner, shape.axis);
}

/// A block changed at `pos`: portal blocks beside it that have lost what held
/// them go (and those beside them, and so on).
pub fn neighbour_changed(shared: &Shared, pos: Pos) {
    let blocks = shared.world.blocks();
    for d in [(0, 1, 0), (0, -1, 0), (1, 0, 0), (-1, 0, 0), (0, 0, 1), (0, 0, -1)] {
        let p = (pos.0 + d.0, pos.1 + d.1, pos.2 + d.2);
        let Some(state) = shared.world.block_at_resident(p.0, p.1, p.2) else { continue };
        if blocks.name_of(state) != "nether_portal" {
            continue;
        }
        let axis = blocks.property(state, "axis").unwrap_or("x");
        // Held above and below, and on both sides along its axis.
        let sides: [Pos; 4] = if axis == "x" { [(0, 1, 0), (0, -1, 0), (1, 0, 0), (-1, 0, 0)] } else { [(0, 1, 0), (0, -1, 0), (0, 0, 1), (0, 0, -1)] };
        let held = sides.iter().all(|s| {
            let n = name_at(shared, (p.0 + s.0, p.1 + s.1, p.2 + s.2));
            n == "nether_portal" || frame(n)
        });
        if !held {
            let _ = shared.edit_block(p, 0);
        }
    }
}

/// Whether the player's body (feet or head) is in a portal.
pub fn inside(shared: &Shared, feet: (f64, f64, f64)) -> bool {
    let (x, y, z) = (feet.0.floor() as i32, feet.1.floor() as i32, feet.2.floor() as i32);
    [y, y + 1].iter().any(|&y| shared.world.block_at_resident(x, y, z).is_some_and(|s| shared.world.blocks().name_of(s) == "nether_portal"))
}

/// Where a trip from `from` in `here` arrives in `there`: the portal found or
/// built there, and the place to stand in it. Generates what it must, so it
/// is for a blocking thread.
pub fn destination(here: &Shared, there: &Shared, from: (f64, f64, f64)) -> (f64, f64, f64) {
    let scale = if there.dim == 1 { 1.0 / 8.0 } else { 8.0 };
    let limit = f64::from(crate::world::MAX_HORIZONTAL - 16);
    let (x, z) = ((from.0 * scale).clamp(-limit, limit).floor() as i32, (from.2 * scale).clamp(-limit, limit).floor() as i32);
    let y = (from.1.floor() as i32).clamp(1, if there.dim == 1 { 120 } else { 300 });
    let axis = nearby_axis(here, from);
    let cell = (from.0.floor() as i32, from.1.floor() as i32, from.2.floor() as i32);
    // A portal that was gone through before leads where it led, while that one still stands.
    if let Some(to) = here.portals.linked(cell).filter(|&to| inside(there, to)) {
        return to;
    }
    let radius = if there.dim == 1 { 16 } else { 128 };
    let to = match known_near(there, (x, y, z), radius) {
        Some(shape) => shape.standing_place(),
        None => build(there, (x, y, z), axis).standing_place(),
    };
    // Both ways, so the way back is the way that was come.
    here.portals.link(cell, to);
    there.portals.link((to.0.floor() as i32, to.1.floor() as i32, to.2.floor() as i32), from);
    to
}

/// The axis of the portal the player stands in, so the new one faces the same way.
pub fn nearby_axis(shared: &Shared, feet: (f64, f64, f64)) -> char {
    let (x, y, z) = (feet.0.floor() as i32, feet.1.floor() as i32, feet.2.floor() as i32);
    shared.world.block_at(x, y, z).and_then(|s| shared.world.blocks().property(s, "axis")).map_or('x', |a| a.chars().next().unwrap_or('x'))
}

/// The nearest portal known within `radius` (along x and z) that still stands.
fn known_near(shared: &Shared, target: Pos, radius: i32) -> Option<Shape> {
    let mut near: Vec<(Pos, char)> = shared.portals.list().into_iter().filter(|(p, _)| (p.0 - target.0).abs() <= radius && (p.2 - target.2).abs() <= radius).collect();
    near.sort_by_key(|(p, _)| {
        let (dx, dy, dz) = (i64::from(p.0 - target.0), i64::from(p.1 - target.1), i64::from(p.2 - target.2));
        dx * dx + dy * dy + dz * dz
    });
    for (corner, axis) in near {
        if name_at(shared, corner) != "nether_portal" {
            shared.portals.forget(corner);
            continue;
        }
        match shape_at(shared, corner, axis) {
            Some(shape) => return Some(shape),
            None => shared.portals.forget(corner),
        }
    }
    None
}

/// Builds a portal near `target`: on open ground with room around it if any
/// is near, else on a platform of obsidian made at the target's height.
fn build(shared: &Shared, target: Pos, axis: char) -> Shape {
    let (rx, rz) = right(axis);
    let (side_x, side_z) = (rz.abs(), rx.abs());
    let (low, high) = if shared.dim == 1 { (32, 120 - 5) } else { (shared.limits().0 + 2, shared.limits().1 - 9) };
    let blocks = shared.world.blocks();
    let solid = |p: Pos| shared.world.block_at(p.0, p.1, p.2).is_some_and(|s| !blocks.is_air(s) && blocks.liquid_of(s).is_none() && !crate::mobs::walk_through(blocks.name_of(s)));
    let open = |p: Pos| shared.world.block_at(p.0, p.1, p.2).is_some_and(|s| blocks.is_air(s));
    // A frame 4 wide and 5 tall, standing on solid ground, with air where it
    // goes and a step of air on either side to walk out onto.
    let fits = |c: Pos| {
        (-1..=2).all(|i| {
            let (x, z) = (c.0 + rx * i, c.2 + rz * i);
            solid((x, c.1 - 1, z))
                && (0..4).all(|y| open((x, c.1 + y, z)))
                && [-1, 1].iter().all(|s| solid((x + side_x * s, c.1 - 1, z + side_z * s)) && (0..3).all(|y| open((x + side_x * s, c.1 + y, z + side_z * s))))
        })
    };
    let mut found = None;
    'search: for r in 0..=16i32 {
        for dx in -r..=r {
            for dz in -r..=r {
                if dx.abs() != r && dz.abs() != r {
                    continue;
                }
                let (x, z) = (target.0 + dx, target.2 + dz);
                for y in (low..=high).rev() {
                    if fits((x, y, z)) {
                        found = Some((x, y, z));
                        break 'search;
                    }
                }
            }
        }
    }
    let obsidian = blocks.state_of("obsidian").unwrap_or(0);
    let mut edits: Vec<(Pos, u16)> = Vec::new();
    let corner = match found {
        Some(c) => c,
        None => {
            // A platform three wide under the frame, with room cleared above.
            let c = (target.0, target.1.clamp(low.max(70.min(high)), high), target.2);
            for i in -1..=2 {
                for s in -1..=1 {
                    let (x, z) = (c.0 + rx * i + side_x * s, c.2 + rz * i + side_z * s);
                    edits.push(((x, c.1 - 1, z), obsidian));
                    for y in 0..4 {
                        edits.push(((x, c.1 + y, z), 0));
                    }
                }
            }
            c
        }
    };
    for i in -1..=2 {
        for y in -1..=3 {
            let edge = i == -1 || i == 2 || y == -1 || y == 3;
            let p = (corner.0 + rx * i, corner.1 + y, corner.2 + rz * i);
            if edge {
                edits.push((p, obsidian));
            }
        }
    }
    shared.edit_many(&edits);
    let shape = Shape { corner, axis, width: 2, height: 3 };
    fill(shared, &shape);
    shape
}

// --- the end portal -----------------------------------------------------------

/// Which way each `facing` points, as (x, z).
fn facing_step(facing: &str) -> Option<(i32, i32)> {
    Some(match facing {
        "north" => (0, -1),
        "south" => (0, 1),
        "west" => (-1, 0),
        "east" => (1, 0),
        _ => return None,
    })
}

/// An eye of ender put into an empty end portal frame. Returns whether it went
/// in; the portal opens when it completes a ring of twelve facing inwards.
pub fn insert_eye(shared: &Shared, held: &str, pos: Pos) -> bool {
    if held != "ender_eye" {
        return false;
    }
    let blocks = shared.world.blocks();
    let Some(state) = shared.world.block_at(pos.0, pos.1, pos.2) else { return false };
    if blocks.name_of(state) != "end_portal_frame" || blocks.property(state, "eye") != Some("false") {
        return false;
    }
    let _ = shared.edit_block(pos, blocks.changed(state, &[("eye", "true")]));
    // The eye settling in: a puff of smoke and its sound.
    shared.players.broadcast_near(crate::players::frame(&titan_protocol::packets::play::LevelEvent { event: 1503, pos, data: 0 }), pos.0, pos.2);
    open_end_portal(shared, pos);
    true
}

fn sound(shared: &Shared, name: &str, pos: Pos) {
    if let Some(sound) = crate::sounds::id(name) {
        let at = (f64::from(pos.0) + 0.5, f64::from(pos.1) + 0.5, f64::from(pos.2) + 0.5);
        shared.players.broadcast_near(crate::players::frame(&titan_protocol::packets::play::Sound { sound, source: titan_protocol::packets::play::sound_source::BLOCKS, pos: at, volume: 1.0, pitch: 1.0 }), pos.0, pos.2);
    }
}

/// Opens the portal of the ring a frame belongs to, if all twelve frames of it hold eyes.
fn open_end_portal(shared: &Shared, frame_pos: Pos) {
    let blocks = shared.world.blocks();
    let frame_at = |p: Pos| shared.world.block_at(p.0, p.1, p.2).filter(|s| blocks.name_of(*s) == "end_portal_frame");
    let Some(facing) = frame_at(frame_pos).and_then(|s| blocks.property(s, "facing")).and_then(facing_step) else { return };
    let side = (facing.1.abs(), facing.0.abs());
    for o in -1..=1 {
        let centre = (frame_pos.0 + facing.0 * 2 + side.0 * o, frame_pos.1, frame_pos.2 + facing.1 * 2 + side.1 * o);
        let ring = (-1..=1).flat_map(|k| {
            [((centre.0 + k, centre.2 - 2), "south"), ((centre.0 + k, centre.2 + 2), "north"), ((centre.0 - 2, centre.2 + k), "east"), ((centre.0 + 2, centre.2 + k), "west")]
        });
        let whole = ring.into_iter().all(|((x, z), want)| frame_at((x, centre.1, z)).is_some_and(|s| blocks.property(s, "facing") == Some(want) && blocks.property(s, "eye") == Some("true")));
        if whole {
            let Some(portal) = blocks.state_of("end_portal") else { return };
            let spots: Vec<Pos> = (-1..=1).flat_map(|dx| (-1..=1).map(move |dz| (centre.0 + dx, centre.1, centre.2 + dz))).collect();
            // What stood inside is broken as it would be by hand, so it drops (`EnderEyeItem.useOn`).
            for p in spots.iter().copied() {
                if let Some(old) = shared.world.block_at(p.0, p.1, p.2)
                    && !matches!(blocks.name_of(old), "air" | "end_portal")
                {
                    crate::building::break_by_world(shared, p, old);
                }
            }
            let edits: Vec<(Pos, u16)> = spots.into_iter().map(|p| (p, portal)).collect();
            shared.edit_many(&edits);
            shared.players.global_event(&shared.rules, 1038, centre);
            return;
        }
    }
}

/// Whether the player's body is in an end gateway.
pub fn in_gateway(shared: &Shared, feet: (f64, f64, f64)) -> bool {
    let (x, z) = (feet.0.floor() as i32, feet.2.floor() as i32);
    [feet.1, feet.1 + 1.0].iter().any(|y| shared.world.block_at_resident(x, y.floor() as i32, z).is_some_and(|s| shared.world.blocks().name_of(s) == "end_gateway"))
}

/// Where the gateway a body is in goes, if it was told where (`TheEndGatewayBlockEntity.getPortalPosition`).
/// May read land in, so it is for a blocking thread.
pub fn gateway_exit(shared: &Shared, feet: (f64, f64, f64)) -> Option<(f64, f64, f64)> {
    let (to, exact) = told_exit(shared, feet)?;
    let blocks = shared.world.blocks();
    let whole = |p: Pos| shared.world.block_at(p.0, p.1, p.2).is_some_and(|s| crate::physics::boxes_of(s) == [[0, 0, 0, 64, 64, 64]] && blocks.name_of(s) != "bedrock");
    let mut on = to;
    if !exact {
        // On the highest ground within five blocks.
        let (low, high) = shared.limits();
        let mut best: Option<Pos> = None;
        for x in to.0 - 5..=to.0 + 5 {
            for z in to.2 - 5..=to.2 + 5 {
                if (x, z) != (to.0, to.2) {
                    let floor = best.map_or(low, |b| b.1 + 1);
                    best = (floor..=high).rev().map(|y| (x, y, z)).find(|p| whole(*p)).or(best);
                }
            }
        }
        // Two blocks above the exit portal when nothing safe stands around it (`TheEndGatewayBlockEntity.getPortalPosition`).
        on = best.map_or((to.0, to.1 + 2, to.2), |b| (b.0, b.1 + 1, b.2));
    }
    Some((f64::from(on.0) + 0.5, f64::from(on.1), f64::from(on.2) + 0.5))
}

fn told_exit(shared: &Shared, feet: (f64, f64, f64)) -> Option<(Pos, bool)> {
    let (x, z) = (feet.0.floor() as i32, feet.2.floor() as i32);
    let at = [feet.1, feet.1 + 1.0].map(|y| (x, y.floor() as i32, z)).into_iter().find(|p| name_at(shared, *p) == "end_gateway")?;
    let told = shared.world.entities().shown(at)?;
    let field = |k: &str| told.data.iter().find(|(key, _)| key == k).map(|(_, t)| t);
    let to: Vec<i32> = field("exit_portal").map(crate::script::snbt::entries)?.iter().filter_map(crate::nbt::Tag::as_int).collect();
    let &[x, y, z] = to.as_slice() else { return None };
    (x.abs() < 30_000_000 && z.abs() < 30_000_000 && y.abs() < 20_000_000).then(|| ((x, y, z), field("ExactTeleport").and_then(crate::script::snbt::number).is_some_and(|n| n != 0.0)))
}

/// Whether a body is in a gateway that goes somewhere (`EndGatewayBlock.entityInside`).
/// A gateway without an exit portal is still generating and takes nobody, so its cooldown stays untouched.
pub fn by_gateway(shared: &Shared, feet: (f64, f64, f64)) -> bool {
    if !in_gateway(shared, feet) || told_exit(shared, feet).is_none() {
        return false;
    }
    let (x, z) = (feet.0.floor() as i32, feet.2.floor() as i32);
    let Some(at) = [feet.1, feet.1 + 1.0].map(|y| (x, y.floor() as i32, z)).into_iter().find(|p| name_at(shared, *p) == "end_gateway") else {
        return false;
    };
    shared.portals.gateway_ready(shared, at, shared.world_ticks())
}

/// Whether the player's body is in an end portal.
pub fn in_end_portal(shared: &Shared, feet: (f64, f64, f64)) -> bool {
    let (x, z) = (feet.0.floor() as i32, feet.2.floor() as i32);
    [feet.1, feet.1 + 0.5].iter().any(|y| shared.world.block_at_resident(x, y.floor() as i32, z).is_some_and(|s| shared.world.blocks().name_of(s) == "end_portal"))
}

/// Where a player arrives in the end: on the obsidian platform at (100, 49, 0),
/// made (or made again) as the game makes it. Also builds the way back.
pub fn end_arrival(end: &Shared) -> (f64, f64, f64) {
    let blocks = end.world.blocks();
    let obsidian = blocks.state_of("obsidian").unwrap_or(0);
    let mut edits = Vec::new();
    for dz in -2..=2 {
        for dx in -2..=2 {
            for dy in -1..3 {
                let at = (100 + dx, 49 + dy, dz);
                let block = if dy == -1 { obsidian } else { 0 };
                if end.world.block_at(at.0, at.1, at.2) != Some(block) {
                    edits.push((at, block));
                }
            }
        }
    }
    end.edit_many(&edits);
    exit_podium(end);
    (100.5, 49.0, 0.5)
}

/// The exit portal on top of the main island, as `EndPodiumFeature` builds it:
/// closed until the dragon has been beaten.
fn exit_podium(end: &Shared) {
    let blocks = end.world.blocks();
    let name = |p: Pos| end.world.block_at(p.0, p.1, p.2).map_or("", |s| blocks.name_of(s));
    // Already built: its pillar of bedrock stands at the middle.
    if (1..128).any(|y| name((0, y, 0)) == "bedrock") {
        return;
    }
    let Some(top) = (1..128).rev().find(|&y| !matches!(name((0, y, 0)), "air" | "")) else { return };
    podium(end, (0, top, 0), end.fight.beaten());
}

/// The game's `EndPodiumFeature`: the exit portal round its pillar of bedrock, open or closed.
pub fn podium(end: &Shared, origin: Pos, open: bool) {
    let blocks = end.world.blocks();
    let id = |spec: &str| blocks.parse_state(spec).unwrap_or(0);
    let (bedrock, stone) = (id("bedrock"), id("end_stone"));
    let portal = if open { id("end_portal") } else { 0 };
    let mut edits = Vec::new();
    for z in -4..=4 {
        for y in origin.1 - 1..=origin.1 + 32 {
            for x in -4..=4 {
                let d = f64::from(x * x + (y - origin.1) * (y - origin.1) + z * z);
                let inside = d < 6.25;
                if !inside && d >= 12.25 {
                    continue;
                }
                let block = if y < origin.1 {
                    if inside { bedrock } else { stone }
                } else if y > origin.1 {
                    0
                } else if !inside {
                    bedrock
                } else {
                    portal
                };
                edits.push(((origin.0 + x, y, origin.2 + z), block));
            }
        }
    }
    for y in 0..4 {
        edits.push(((origin.0, origin.1 + y, origin.2), bedrock));
    }
    for (facing, (dx, dz)) in [("north", (0, -1)), ("east", (1, 0)), ("south", (0, 1)), ("west", (-1, 0))] {
        edits.push(((origin.0 + dx, origin.1 + 2, origin.2 + dz), id(&format!("wall_torch[facing={facing}]"))));
    }
    end.edit_many(&edits);
}

/// Eyes of ender thrown into the air, flying towards the nearest stronghold
/// (`EyeOfEnder`): up and away for four seconds, then they either drop to be
/// picked up again (four times in five) or break.
#[derive(Default)]
pub struct Eyes {
    list: std::sync::Mutex<Vec<Eye>>,
}

struct Eye {
    core: Core,
    /// The eye it is, as an item.
    stack: Vec<u8>,
    /// Where it flies to, if anyone told it.
    target: Option<(f64, f64, f64)>,
    age: u32,
    survives: bool,
}

has_core!(Eye);

impl Thing for Eye {
    fn core(&self) -> &Core {
        &self.core
    }

    fn core_mut(&mut self) -> &mut Core {
        &mut self.core
    }

    fn kind(&self) -> &'static str {
        "eye_of_ender"
    }

    fn size(&self) -> (f64, f64) {
        (0.25, 0.25)
    }

    fn write(&self, _: &Shared, _: &Names, f: &mut Fields) {
        crate::things::item_field(f, "Item", &self.stack);
    }

    fn read(&mut self, _: &Shared, _: &Names, t: &Tag) {
        self.stack = crate::things::item(t, "Item").unwrap_or_else(eye);
    }

    fn looks(&self, out: &mut Vec<titan_protocol::packets::play::DataEntry>) -> u8 {
        out.push(titan_protocol::packets::play::DataEntry::Raw(8, crate::things::serial::STACK, self.stack.clone()));
        0
    }
}

fn eye() -> Vec<u8> {
    crate::drops::item_named("ender_eye").map_or_else(|| vec![0], |eye| crate::drops::stack_of(eye, 1))
}

impl Keeper for Eyes {
    fn each(&self, f: &mut dyn FnMut(&mut dyn Thing) -> bool) {
        let _ = self.list().iter_mut().all(|t| f(t));
    }

    fn take(&self, _: &Shared, id: i32) -> bool {
        let mut list = self.list();
        list.iter().position(|t| t.id == id).map(|i| list.remove(i)).is_some()
    }

    /// (One a command makes was never told where to go: it hangs where it is for four seconds
    /// and breaks.)
    fn make(&self, _: &Shared, kind: &'static str, core: Core, set: &mut dyn FnMut(&mut dyn Thing) -> bool) -> bool {
        if kind != "eye_of_ender" {
            return false;
        }
        let mut t = Eye { core, stack: eye(), target: None, age: 0, survives: false };
        if set(&mut t) {
            self.list().push(t);
        }
        true
    }
}

impl Eyes {
    fn list(&self) -> std::sync::MutexGuard<'_, Vec<Eye>> {
        self.list.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Throws an eye from `eyes` towards the stronghold nearest it. Returns
    /// false if the world has none (the eye is kept).
    pub fn throw(&self, shared: &Shared, eyes: (f64, f64, f64)) -> bool {
        let Some((sx, sz)) = shared.world.nearest_stronghold(eyes.0.floor() as i32, eyes.2.floor() as i32) else { return false };
        let (dx, dz) = (f64::from(sx) - eyes.0, f64::from(sz) - eyes.2);
        let far = dx.hypot(dz);
        // Far away it heads for a point twelve blocks off and eight up; close by, the place itself.
        let target = if far > 12.0 { (eyes.0 + dx / far * 12.0, eyes.1 + 8.0, eyes.2 + dz / far * 12.0) } else { (f64::from(sx), eyes.1, f64::from(sz)) };
        let pos = eyes;
        sound(shared, "entity.ender_eye.launch", (pos.0.floor() as i32, pos.1.floor() as i32, pos.2.floor() as i32));
        let survives = shared.drops.roll() < 0.8;
        let mut thrown = Eye { core: Core::new(shared, pos, (0.0, 0.0, 0.0)), stack: eye(), target: Some(target), age: 0, survives };
        crate::things::born(shared, &mut thrown);
        self.list().push(thrown);
        true
    }

    /// One tick: eyes drift towards their mark, rising, and come down at the end.
    pub fn tick(&self, shared: &Shared) {
        let mut list = self.list();
        if list.is_empty() {
            return;
        }
        let mut done = Vec::new();
        for (i, e) in list.iter_mut().enumerate() {
            e.age += 1;
            // `EyeOfEnder.tick`: a little faster each tick towards the mark, bobbing up to it.
            if let Some(target) = e.target {
                let (dx, dz) = (target.0 - e.pos.0, target.2 - e.pos.2);
                let flat = dx.hypot(dz);
                let speed = e.vel.0.hypot(e.vel.2) + (flat - e.vel.0.hypot(e.vel.2)) * 0.0025;
                let angle = dz.atan2(dx);
                let mut vy = e.vel.1;
                if flat < 1.0 {
                    vy *= 0.8;
                }
                vy += ((if e.pos.1 < target.1 { 1.0 } else { -1.0 }) - vy) * 0.015;
                e.vel = (angle.cos() * speed, vy, angle.sin() * speed);
                e.pos = (e.pos.0 + e.vel.0, e.pos.1 + e.vel.1, e.pos.2 + e.vel.2);
            }
            // Players' own games fly it on between these, as they do in the game (every fourth tick):
            // told where it is every tick and never how fast, it jumped about in the sky.
            if e.age % 4 == 1 {
                shared.players.broadcast(crate::players::frame(&titan_protocol::packets::play::EntityPositionSync { entity_id: e.id, x: e.pos.0, y: e.pos.1, z: e.pos.2, yaw: 0.0, pitch: 0.0, head_yaw: 0.0, on_ground: false }));
                shared.players.broadcast(crate::players::frame(&titan_protocol::packets::play::SetEntityMotion { entity_id: e.id, velocity: e.vel }));
            }
            if e.age >= 80 {
                done.push(i);
            }
        }
        let gone: Vec<Eye> = done.into_iter().rev().map(|i| list.swap_remove(i)).collect();
        drop(list);
        for e in gone {
            shared.players.broadcast(crate::players::frame(&titan_protocol::packets::play::RemoveEntities { entity_ids: vec![e.id] }));
            let at = (e.pos.0.floor() as i32, e.pos.1.floor() as i32, e.pos.2.floor() as i32);
            if e.survives {
                shared.drops.spawn(&shared.players, shared.next_entity_id(), e.pos, e.stack.clone());
            } else {
                // It breaks: its particles and sound.
                shared.players.broadcast_near(crate::players::frame(&titan_protocol::packets::play::LevelEvent { event: 2003, pos: at, data: 0 }), at.0, at.2);
                sound(shared, "entity.ender_eye.death", at);
            }
        }
    }
}

#[cfg(test)]
mod ring_tests {
    use crate::script::tests::{flat, say};

    #[test]
    fn a_ring_of_frames_built_by_hand_opens_and_stays_open() {
        let shared = flat(None);
        let name = |x: i32, y: i32, z: i32| shared.world.blocks().name_of(shared.world.block_at(x, y, z).unwrap());
        let mut frames = Vec::new();
        for k in -1..=1 {
            for (x, z, facing) in [(30 + k, 28, "south"), (30 + k, 32, "north"), (28, 30 + k, "east"), (32, 30 + k, "west")] {
                say(&shared, &format!("setblock {x} -59 {z} end_portal_frame[facing={facing}]")).unwrap();
                frames.push((x, -59, z));
            }
        }
        for at in frames {
            assert!(super::insert_eye(&shared, "ender_eye", at));
        }
        assert_eq!(name(30, -59, 30), "end_portal");
        for _ in 0..60 {
            let now = shared.advance_world();
            shared.run_scheduled(now);
            crate::redstone::tick(&shared, now);
        }
        assert_eq!((name(30, -59, 30), name(29, -59, 31), name(31, -59, 29)), ("end_portal", "end_portal", "end_portal"));
    }

    /// The game breaks what stood in the 3x3 before putting the portal there, so it drops.
    #[test]
    fn opening_an_end_portal_breaks_what_stood_inside() {
        let shared = flat(None);
        let name = |x: i32, y: i32, z: i32| shared.world.blocks().name_of(shared.world.block_at(x, y, z).unwrap());
        say(&shared, "setblock 30 -59 30 torch").unwrap();
        let mut frames = Vec::new();
        for k in -1..=1 {
            for (x, z, facing) in [(30 + k, 28, "south"), (30 + k, 32, "north"), (28, 30 + k, "east"), (32, 30 + k, "west")] {
                say(&shared, &format!("setblock {x} -59 {z} end_portal_frame[facing={facing}]")).unwrap();
                frames.push((x, -59, z));
            }
        }
        for at in frames {
            assert!(super::insert_eye(&shared, "ender_eye", at));
        }
        assert_eq!(name(30, -59, 30), "end_portal");
        let dropped: Vec<String> = shared
            .drops
            .seen()
            .iter()
            .filter_map(|d| shared.drops.stack(d.0))
            .filter_map(|s| crate::container::item_of(&s).and_then(crate::drops::item_name).map(str::to_owned))
            .collect();
        assert_eq!(dropped, vec!["torch".to_owned()], "the torch inside is broken, not swallowed");
    }

    fn run(shared: &std::sync::Arc<crate::state::Shared>, ticks: i64) {
        for _ in 0..ticks {
            let now = shared.advance_world();
            shared.run_scheduled(now);
            crate::support::settle(shared);
            crate::redstone::tick(shared, now);
            crate::hopper::tick(shared, now);
        }
    }

    /// Fire a command puts in a frame lights it, as lightning's does; elsewhere it burns, and
    /// in thin air it is gone.
    #[test]
    fn fire_from_a_command_lights_a_portal() {
        let shared = flat(None);
        let name = |x: i32, y: i32, z: i32| shared.world.blocks().name_of(shared.world.block_at(x, y, z).unwrap());
        for x in [10, 30] {
            say(&shared, &format!("fill {x} -60 10 {} -56 10 obsidian", x + 3)).unwrap();
            say(&shared, &format!("fill {} -59 10 {} -57 10 air", x + 1, x + 2)).unwrap();
        }
        say(&shared, "setblock 11 -59 10 fire").unwrap();
        assert_eq!((name(11, -59, 10), name(12, -57, 10)), ("nether_portal", "nether_portal"));
        assert!(crate::fire::put(&shared, (32, -59, 10), "LIGHTNING"));
        assert_eq!(name(31, -58, 10), "nether_portal");
        say(&shared, "setblock 20 -60 20 fire").unwrap();
        let _ = say(&shared, "setblock 20 -50 20 fire");
        assert_eq!((name(20, -60, 20), name(20, -50, 20)), ("fire", "air"));
    }

    /// Rails a command puts down meet, and power switches the points where three do.
    #[test]
    fn rails_from_a_command_join_and_a_lever_switches_the_points() {
        let shared = flat(None);
        let shape = |x: i32, z: i32| shared.world.blocks().property(shared.world.block_at(x, -60, z).unwrap(), "shape").unwrap_or("none").to_owned();
        say(&shared, "setblock 10 -60 10 rail").unwrap();
        say(&shared, "setblock 11 -60 10 rail").unwrap();
        assert_eq!((shape(10, 10), shape(11, 10)), ("east_west".to_owned(), "east_west".to_owned()));
        // A third one, to the south: a corner, and which turns on the lever.
        say(&shared, "setblock 9 -60 10 rail").unwrap();
        say(&shared, "setblock 10 -60 11 rail").unwrap();
        run(&shared, 4);
        assert_eq!(shape(10, 10), "east_west", "it had both its ends");
        say(&shared, "setblock 10 -60 9 stone").unwrap();
        run(&shared, 4);
        assert_eq!(shape(10, 10), "east_west", "a plain block changes nothing");
        say(&shared, "setblock 10 -60 9 redstone_block").unwrap();
        run(&shared, 4);
        let on = shape(10, 10);
        say(&shared, "setblock 10 -60 9 air").unwrap();
        run(&shared, 4);
        assert_eq!((on.as_str(), shape(10, 10).as_str()), ("south_west", "south_east"));
    }

    #[test]
    fn a_hopper_fills_a_bookshelf_nobody_has_touched() {
        let shared = flat(None);
        say(&shared, "setblock 10 -60 10 chiseled_bookshelf[facing=north]").unwrap();
        say(&shared, "setblock 10 -59 10 hopper[facing=down]{Items:[{Slot:0b,id:\"minecraft:book\",count:3}]}").unwrap();
        run(&shared, 40);
        let state = shared.world.block_at(10, -60, 10).unwrap();
        for i in 0..3 {
            assert_eq!(shared.world.blocks().property(state, &format!("slot_{i}_occupied")), Some("true"), "place {i}");
        }
    }

    #[test]
    fn a_gateway_goes_where_a_command_told_it() {
        let shared = flat(None);
        say(&shared, "setblock 10 -58 10 end_gateway").unwrap();
        let feet = (10.5, -58.0, 10.5);
        assert!(!super::by_gateway(&shared, feet), "it goes nowhere outside the end");
        say(&shared, "setblock 10 -58 10 air").unwrap();
        say(&shared, "setblock 10 -58 10 end_gateway{exit_portal:[I;200,-40,300],ExactTeleport:1b}").unwrap();
        assert!(super::by_gateway(&shared, feet));
        assert_eq!(super::gateway_exit(&shared, feet), Some((200.5, -40.0, 300.5)));
        // Not to the very block: on the highest ground near it.
        say(&shared, "data merge block 10 -58 10 {ExactTeleport:0b}").unwrap();
        say(&shared, "forceload add 200 300").unwrap();
        say(&shared, "setblock 203 -50 301 stone").unwrap();
        assert_eq!(super::gateway_exit(&shared, feet), Some((203.5, -49.0, 301.5)));
    }

    /// An end gateway cools down for forty ticks after taking someone (`EndGatewayBlock.entityInside`).
    #[test]
    fn a_gateway_cools_down_after_a_trip() {
        let shared = flat(None);
        say(&shared, "setblock 10 -58 10 end_gateway{exit_portal:[I;200,-40,300],ExactTeleport:1b}").unwrap();
        let feet = (10.5, -58.0, 10.5);
        // Both portal checks in the same tick see it before it cools.
        assert!(super::by_gateway(&shared, feet));
        assert!(super::by_gateway(&shared, feet));
        for _ in 0..39 {
            shared.advance_world();
            assert!(!super::by_gateway(&shared, feet), "still cooling down");
        }
        shared.advance_world();
        assert!(super::by_gateway(&shared, feet), "ready again after forty ticks");
    }

    /// With no safe ground near the exit portal, the body arrives two blocks above it.
    #[test]
    fn a_gateway_with_no_ground_lands_above_its_exit() {
        let shared = flat(None);
        say(&shared, "setblock 10 -58 10 end_gateway{exit_portal:[I;200,-40,300],ExactTeleport:0b}").unwrap();
        say(&shared, "forceload add 200 300").unwrap();
        let _ = say(&shared, "fill 195 -64 295 205 -50 305 air");
        let _ = say(&shared, "fill 195 -60 295 205 -50 305 air");
        assert_eq!(super::gateway_exit(&shared, (10.5, -58.0, 10.5)), Some((200.5, -38.0, 300.5)));
    }

    /// A gateway with no exit portal takes nobody and does not start cooling down.
    #[test]
    fn a_gateway_with_no_exit_does_not_cool_down() {
        let shared = flat(None);
        say(&shared, "setblock 10 -58 10 end_gateway").unwrap();
        let feet = (10.5, -58.0, 10.5);
        assert!(!super::by_gateway(&shared, feet));
        assert_eq!(super::gateway_exit(&shared, feet), None);
        shared.advance_world();
        say(&shared, "data merge block 10 -58 10 {exit_portal:[I;200,-40,300],ExactTeleport:1b}").unwrap();
        assert!(super::by_gateway(&shared, feet), "an arrival should not have used up the cooldown");
    }

    /// In a stronghold the game made: the frames that came without an eye get one, and the portal opens.
    #[test]
    fn a_strongholds_portal_opens() {
        use titan_protocol::packets::play::{PlayerMove, UseItemOn};
        let config = crate::config::Config { world_type: "vanilla".to_owned(), seed: 1, online_mode: false, plugins: false, default_gamemode: "survival".to_owned(), ..crate::config::Config::default() };
        let shared = crate::state::Shared::new(config, Default::default()).unwrap();
        let blocks = shared.world.blocks();
        let mut frames = Vec::new();
        for x in -7 * 16..-5 * 16 {
            for z in -112 * 16..-111 * 16 {
                for y in -60..60 {
                    if shared.world.block_at(x, y, z).is_some_and(|s| blocks.name_of(s) == "end_portal_frame") {
                        frames.push((x, y, z));
                    }
                }
            }
        }
        assert_eq!(frames.len(), 12);
        let slot = shared.players.reserve(uuid::Uuid::from_u128(9), "Finder", shared.next_entity_id()).unwrap();
        let hotbar = crate::building::Hotbar::default();
        let middle = (frames.iter().map(|f| f.0).sum::<i32>() / 12, frames[0].1, frames.iter().map(|f| f.2).sum::<i32>() / 12);
        for at in &frames {
            slot.record_stack(36, &crate::drops::stack_of(crate::drops::item_named("ender_eye").unwrap(), 1));
            slot.apply_move(&PlayerMove { position: Some((f64::from(at.0) + 0.5, f64::from(at.1) + 1.0, f64::from(at.2) + 0.5)), rotation: Some((0.0, 90.0)), on_ground: true });
            crate::building::handle_use(&shared, &slot, &hotbar, &UseItemOn { off_hand: false, pos: *at, face: 1, cursor: [0.5; 3], inside: false, sequence: 1 });
            let state = shared.world.block_at(at.0, at.1, at.2).unwrap();
            assert_eq!(blocks.property(state, "eye"), Some("true"), "{at:?}");
        }
        assert_eq!(blocks.name_of(shared.world.block_at(middle.0, middle.1, middle.2).unwrap()), "end_portal", "{frames:?} round {middle:?}");
    }

    /// As a player does it: standing in the middle, a frame put down each way they turn, then an eye in each.
    #[test]
    fn a_player_builds_the_ring_and_fills_it() {
        use titan_protocol::packets::play::{PlayerMove, UseItemOn};
        let shared = flat(None);
        let name = |x: i32, y: i32, z: i32| shared.world.blocks().name_of(shared.world.block_at(x, y, z).unwrap());
        let slot = shared.players.reserve(uuid::Uuid::from_u128(9), "Builder", shared.next_entity_id()).unwrap();
        let hotbar = crate::building::Hotbar::default();
        let hold = |item: &str| slot.record_stack(36, &crate::drops::stack_of(crate::drops::item_named(item).unwrap(), 12));
        let click = |pos: (i32, i32, i32), face: u8| crate::building::handle_use(&shared, &slot, &hotbar, &UseItemOn { off_hand: false, pos, face, cursor: [0.5; 3], inside: false, sequence: 1 });
        let mut ring = Vec::new();
        for k in -1..=1 {
            ring.extend([((30 + k, 28), 180.0f32), ((30 + k, 32), 0.0), ((28, 30 + k), 90.0), ((32, 30 + k), -90.0)]);
        }
        hold("end_portal_frame");
        for ((x, z), yaw) in &ring {
            slot.apply_move(&PlayerMove { position: Some((30.5, -60.0, 30.5)), rotation: Some((*yaw, 30.0)), on_ground: true });
            click((*x, -61, *z), 1);
            assert_eq!(name(*x, -60, *z), "end_portal_frame", "{x} {z}");
            hold("end_portal_frame");
        }
        hold("ender_eye");
        for ((x, z), yaw) in &ring {
            slot.apply_move(&PlayerMove { position: Some((30.5, -60.0, 30.5)), rotation: Some((*yaw, 30.0)), on_ground: true });
            click((*x, -60, *z), 1);
            let state = shared.world.block_at(*x, -60, *z).unwrap();
            assert_eq!(shared.world.blocks().property(state, "eye"), Some("true"), "{x} {z} {:?}", shared.world.blocks().property(state, "facing"));
            hold("ender_eye");
        }
        assert_eq!(name(30, -60, 30), "end_portal");
    }
}
