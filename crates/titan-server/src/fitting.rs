//! What a block put down by hand takes from what is round it: rails curve and climb to
//! meet other rails, a door hinges away from its neighbour, a head hangs on the wall the
//! player looks at, dripstone tapers to its tip, and a candle joins the candles already
//! there.

use crate::placement::Placement;
use crate::state::Shared;

type Pos = (i32, i32, i32);

const NORTH: Pos = (0, 0, -1);
const SOUTH: Pos = (0, 0, 1);
const WEST: Pos = (-1, 0, 0);
const EAST: Pos = (1, 0, 0);

fn add(a: Pos, b: Pos) -> Pos {
    (a.0 + b.0, a.1 + b.1, a.2 + b.2)
}

fn way(name: &str) -> Pos {
    match name {
        "north" => NORTH,
        "south" => SOUTH,
        "west" => WEST,
        _ => EAST,
    }
}

/// The way the player faces, of the four.
fn facing(yaw: f32) -> &'static str {
    ["south", "west", "north", "east"][((yaw / 90.0 + 0.5).floor() as i64).rem_euclid(4) as usize]
}

fn opposite(name: &str) -> &'static str {
    match name {
        "north" => "south",
        "south" => "north",
        "west" => "east",
        "east" => "west",
        "up" => "down",
        _ => "up",
    }
}

/// The six ways, the one the player looks along most first (`Direction.orderedByNearest`,
/// near enough: where two are as near as each other the game's order is its own).
fn looking(yaw: f32, pitch: f32) -> [&'static str; 6] {
    let (yaw, pitch) = (f64::from(yaw).to_radians(), f64::from(pitch).to_radians());
    let look = (-yaw.sin() * pitch.cos(), -pitch.sin(), yaw.cos() * pitch.cos());
    let mut ways = [("east", look.0), ("west", -look.0), ("up", look.1), ("down", -look.1), ("south", look.2), ("north", -look.2)];
    ways.sort_by(|a, b| b.1.total_cmp(&a.1));
    ways.map(|w| w.0)
}

/// The property that counts how many of a block share one place, and the most there may be.
fn amount(name: &str) -> Option<(&'static str, u8)> {
    Some(match name {
        "sea_pickle" => ("pickles", 4),
        "snow" => ("layers", 8),
        "turtle_egg" => ("eggs", 4),
        "pink_petals" | "wildflowers" => ("flower_amount", 4),
        "leaf_litter" => ("segment_amount", 4),
        _ if name == "candle" || name.ends_with("_candle") => ("candles", 4),
        _ => return None,
    })
}

/// One more of what is already there: a candle used on candles (or beside them, where the
/// next place holds some) joins them. Where, and the block with one more in it.
pub fn stacked(shared: &Shared, held: u16, clicked: Pos, beside: Pos, face: u8, sneaking: bool) -> Option<(Pos, u16)> {
    let blocks = shared.world.blocks();
    let name = blocks.name_of(held);
    let (property, most) = amount(name)?;
    [clicked, beside].into_iter().enumerate().find_map(|(i, pos)| {
        let there = shared.world.block_at(pos.0, pos.1, pos.2).filter(|s| blocks.name_of(*s) == name)?;
        let now: u8 = blocks.property(there, property)?.parse().ok()?;
        // Snow is piled from above; the rest are not added to while sneaking.
        let may = if name == "snow" { i == 1 || face == 1 } else { !sneaking };
        (may && now < most).then(|| (pos, blocks.changed(there, &[(property, (now + 1).to_string().as_str())])))
    })
}

/// Whether a block can be put where this one is.
fn gives_way(shared: &Shared, pos: Pos) -> bool {
    let blocks = shared.world.blocks();
    shared.world.block_at(pos.0, pos.1, pos.2).is_none_or(|s| blocks.is_air(s) || blocks.liquid_of(s).is_some() || crate::building::replaceable(blocks.name_of(s)))
}

fn state_at(shared: &Shared, pos: Pos) -> u16 {
    shared.world.block_at(pos.0, pos.1, pos.2).unwrap_or(0)
}

/// Fits a block about to be put down to its place. `None` where it cannot go.
pub fn fit(shared: &Shared, placement: &mut Placement, clicked: Pos, cursor: [f32; 3], (yaw, pitch): (f32, f32), sneaking: bool) -> Option<()> {
    let blocks = shared.world.blocks();
    let name = blocks.name_of(placement.state);
    let pos = placement.pos;
    if crate::vehicles::is_rail(name) {
        // A rail lies the way the player faces, until it meets others.
        let shape = if matches!(facing(yaw), "east" | "west") { "east_west" } else { "north_south" };
        placement.state = blocks.changed(placement.state, &[("shape", shape)]);
    } else if blocks.property(placement.state, "hinge").is_some() {
        let hinge = hinge(shared, pos, facing(yaw), (f64::from(clicked.0) + f64::from(cursor[0]) - f64::from(pos.0), f64::from(clicked.2) + f64::from(cursor[2]) - f64::from(pos.2)));
        let facing = facing(yaw);
        placement.state = blocks.changed(placement.state, &[("hinge", hinge), ("facing", facing)]);
        if let Some((_, upper)) = placement.extra.as_mut() {
            *upper = blocks.changed(*upper, &[("hinge", hinge), ("facing", facing)]);
        }
    } else if (name.ends_with("_head") || name.ends_with("_skull")) && !name.contains("wall") && name != "piston_head" {
        // On the floor, turned as the player is; or on the wall they look at.
        let wall = looking(yaw, pitch).into_iter().filter(|d| !matches!(*d, "up" | "down")).find(|d| !gives_way(shared, add(pos, way(d))));
        placement.state = looking(yaw, pitch).into_iter().find_map(|d| match d {
            "up" => None,
            "down" => Some(blocks.changed(placement.state, &[("rotation", ((f64::from(yaw) * 16.0 / 360.0 + 0.5).floor() as i64 & 15).to_string().as_str())])),
            _ => {
                let on = blocks.def_named(&name.replace("_head", "_wall_head").replace("_skull", "_wall_skull"))?;
                wall.map(|wall| on.with(on.default_state(), &[("facing", opposite(wall))]))
            }
        })?;
    } else if name.ends_with("_coral_fan") {
        // A coral fan lies on the ground, or grows out from the side of a block; never from under one.
        let from = (pos.0 - clicked.0, pos.1 - clicked.1, pos.2 - clicked.2);
        if from.1 < 0 {
            return None;
        }
        if let Some(side) = ["north", "south", "west", "east"].into_iter().find(|s| way(s) == from) {
            let wall = blocks.state_of(&name.replace("_coral_fan", "_coral_wall_fan"))?;
            placement.state = blocks.changed(wall, &[("facing", side)]);
        }
    } else if name == "bell" {
        // Hung under a block, stood on one, or fixed to the wall that was clicked (between two walls, to both).
        let from = (pos.0 - clicked.0, pos.1 - clicked.1, pos.2 - clicked.2);
        let holds = |d: Pos| crate::support::sturdy(state_at(shared, add(pos, d)), (-d.0, -d.1, -d.2));
        placement.state = if from.1 != 0 || from == (0, 0, 0) {
            blocks.changed(placement.state, &[("attachment", if from.1 < 0 { "ceiling" } else { "floor" }), ("facing", facing(yaw))])
        } else {
            let towards = (-from.0, 0, -from.2);
            let side = ["north", "south", "west", "east"].into_iter().find(|s| way(s) == towards).unwrap_or("north");
            let both = holds(towards) && holds(from);
            blocks.changed(placement.state, &[("attachment", if both { "double_wall" } else { "single_wall" }), ("facing", side)])
        };
    } else if blocks.property(placement.state, "thickness").is_some() && blocks.property(placement.state, "vertical_direction").is_some() {
        // It points away from what it hangs from or stands on: the way the player does not look, if it can.
        let first = if pitch < 0.0 { "down" } else { "up" };
        let tip = [first, opposite(first)].into_iter().find(|tip| spike_holds(shared, pos, name, tip))?;
        placement.state = blocks.changed(placement.state, &[("vertical_direction", tip)]);
        placement.state = blocks.changed(placement.state, &[("thickness", thickness(shared, pos, name, tip, !sneaking))]);
    }
    Some(())
}

/// What the block just put down does to those round it.
pub fn after(shared: &Shared, pos: Pos, state: u16) {
    let blocks = shared.world.blocks();
    // (Rails have met those beside them as they came: see `rail_laid`.)
    if blocks.property(state, "thickness").is_some() {
        taper(shared, pos);
    }
}

/// A rail has come to be at `pos`, by whatever way: it meets those round it, and they it.
pub fn rail_laid(shared: &Shared, pos: Pos) {
    turn(shared, pos, true);
}

/// Something that gives power changed near a plain rail: where three meet, it is a set of points.
pub fn switched(shared: &Shared, pos: Pos) {
    if [NORTH, SOUTH, WEST, EAST].iter().filter(|d| Rail::near(shared, add(pos, **d)).is_some()).count() == 3 {
        turn(shared, pos, false);
    }
}

fn turn(shared: &Shared, pos: Pos, first: bool) {
    let state = state_at(shared, pos);
    let Some(shape) = shared.world.blocks().property(state, "shape").filter(|_| is_rail(shared, pos)) else { return };
    Rail::new(shared, pos, state).place(crate::redstone::fed(shared, pos), first, shape);
}

/// The spikes above and below a place taper anew to their tips, after one of them changed.
pub fn taper(shared: &Shared, pos: Pos) {
    let blocks = shared.world.blocks();
    for step in [1, -1] {
        // Each one that changes is looked at by the next.
        for n in 1..=12 {
            let at = (pos.0, pos.1 + step * n, pos.2);
            let state = state_at(shared, at);
            let (Some(now), Some(tip)) = (blocks.property(state, "thickness"), blocks.property(state, "vertical_direction")) else { break };
            let next = thickness(shared, at, blocks.name_of(state), tip, now == "tip_merge");
            if next == now || shared.edit_block(at, blocks.changed(state, &[("thickness", next)])).is_err() {
                break;
            }
        }
    }
}

/// Whether a spike at `pos` pointing `tip` has something to hold on to.
fn spike_holds(shared: &Shared, pos: Pos, name: &str, tip: &str) -> bool {
    let blocks = shared.world.blocks();
    let back = if tip == "down" { (0, 1, 0) } else { (0, -1, 0) };
    let behind = state_at(shared, add(pos, back));
    crate::support::sturdy(behind, (0, -back.1, 0)) || blocks.name_of(behind) == name && blocks.property(behind, "vertical_direction") == Some(tip)
}

/// How thick a spike is at `pos`, from what is before and behind it (`calculateSpeleothemThickness`).
fn thickness(shared: &Shared, pos: Pos, name: &str, tip: &str, merge: bool) -> &'static str {
    let blocks = shared.world.blocks();
    let forward = if tip == "down" { (0, -1, 0) } else { (0, 1, 0) };
    let pointing = |state: u16, way: &str| blocks.property(state, "thickness").is_some() && blocks.property(state, "vertical_direction") == Some(way);
    let before = state_at(shared, add(pos, forward));
    if pointing(before, opposite(tip)) && blocks.name_of(before) == name {
        return if merge || blocks.property(before, "thickness") == Some("tip_merge") { "tip_merge" } else { "tip" };
    }
    if !pointing(before, tip) {
        return "tip";
    }
    if matches!(blocks.property(before, "thickness"), Some("tip" | "tip_merge")) {
        return "frustum";
    }
    if pointing(state_at(shared, (pos.0 - forward.0, pos.1 - forward.1, pos.2 - forward.2)), tip) { "middle" } else { "base" }
}

/// Which side a door hinges on (`DoorBlock.getHinge`): away from a door beside it, so the
/// two open as a pair; else towards the more solid side; else the side that was clicked.
fn hinge(shared: &Shared, pos: Pos, facing: &str, (click_x, click_z): (f64, f64)) -> &'static str {
    let blocks = shared.world.blocks();
    let step = way(facing);
    // (Left is a quarter turn anticlockwise seen from above.)
    let left = (step.2, 0, -step.0);
    let right = (-step.2, 0, step.0);
    let full = |p: Pos| {
        let state = state_at(shared, p);
        i32::from(crate::support::sturdy(state, (0, 1, 0)) && crate::support::sturdy(state, NORTH) && crate::support::sturdy(state, EAST))
    };
    let above = |p: Pos| (p.0, p.1 + 1, p.2);
    let balance = -full(add(pos, left)) - full(above(add(pos, left))) + full(add(pos, right)) + full(above(add(pos, right)));
    let door = |p: Pos| {
        let state = state_at(shared, p);
        blocks.property(state, "hinge").is_some() && blocks.property(state, "half") == Some("lower")
    };
    let (door_left, door_right) = (door(add(pos, left)), door(add(pos, right)));
    if door_left && !door_right || balance > 0 {
        return "right";
    }
    if door_right && !door_left || balance < 0 {
        return "left";
    }
    if step.0 < 0 && click_z < 0.5 || step.0 > 0 && click_z > 0.5 || step.2 < 0 && click_x > 0.5 || step.2 > 0 && click_x < 0.5 { "right" } else { "left" }
}

/// A rail and the places its two ends lead to (the game's `RailState`).
struct Rail<'a> {
    shared: &'a Shared,
    pos: Pos,
    state: u16,
    /// Powered, detector and activator rails never curve.
    straight: bool,
    ends: Vec<Pos>,
}

fn is_rail(shared: &Shared, pos: Pos) -> bool {
    crate::vehicles::is_rail(shared.world.blocks().name_of(state_at(shared, pos)))
}

fn ends_of(pos: Pos, shape: &str) -> Vec<Pos> {
    let up = |p: Pos| (p.0, p.1 + 1, p.2);
    let (n, s, w, e) = (add(pos, NORTH), add(pos, SOUTH), add(pos, WEST), add(pos, EAST));
    match shape {
        "north_south" => vec![n, s],
        "east_west" => vec![w, e],
        "ascending_east" => vec![w, up(e)],
        "ascending_west" => vec![up(w), e],
        "ascending_north" => vec![up(n), s],
        "ascending_south" => vec![n, up(s)],
        "south_east" => vec![e, s],
        "south_west" => vec![w, s],
        "north_west" => vec![w, n],
        _ => vec![e, n],
    }
}

impl<'a> Rail<'a> {
    fn new(shared: &'a Shared, pos: Pos, state: u16) -> Self {
        let blocks = shared.world.blocks();
        Self { shared, pos, state, straight: blocks.name_of(state) != "rail", ends: ends_of(pos, blocks.property(state, "shape").unwrap_or("north_south")) }
    }

    /// The rail at a place, or just above or below it.
    fn near(shared: &'a Shared, pos: Pos) -> Option<Self> {
        [pos, (pos.0, pos.1 + 1, pos.2), (pos.0, pos.1 - 1, pos.2)].into_iter().find(|p| is_rail(shared, *p)).map(|p| Self::new(shared, p, state_at(shared, p)))
    }

    /// Only the ends that meet a rail which comes back to this one are kept.
    fn keep_joined(&mut self) {
        let (shared, pos) = (self.shared, self.pos);
        self.ends = self.ends.iter().filter_map(|end| Self::near(shared, *end).filter(|rail| rail.leads_to(pos)).map(|rail| rail.pos)).collect();
    }

    fn leads_to(&self, pos: Pos) -> bool {
        self.ends.iter().any(|end| end.0 == pos.0 && end.2 == pos.2)
    }

    fn can_join(&self, pos: Pos) -> bool {
        self.leads_to(pos) || self.ends.len() != 2
    }

    fn set(&mut self, shape: &str) {
        self.state = self.shared.world.blocks().changed(self.state, &[("shape", shape)]);
        let _ = self.shared.edit_block(self.pos, self.state);
    }

    /// Up a slope, where the rail at an end lies a block higher (south and west win, as in the game).
    fn climbing(&self, shape: &'static str) -> &'static str {
        let higher = |d: Pos| is_rail(self.shared, (self.pos.0 + d.0, self.pos.1 + 1, self.pos.2 + d.2));
        match shape {
            "north_south" if higher(SOUTH) => "ascending_south",
            "north_south" if higher(NORTH) => "ascending_north",
            "east_west" if higher(WEST) => "ascending_west",
            "east_west" if higher(EAST) => "ascending_east",
            other => other,
        }
    }

    /// Turns to take in a rail that has come to lie beside it.
    fn join(&mut self, other: Pos) {
        self.ends.push(other);
        let to = |d: Pos| self.leads_to(add(self.pos, d));
        let (n, s, w, e) = (to(NORTH), to(SOUTH), to(WEST), to(EAST));
        let mut shape = None;
        if n || s {
            shape = Some("north_south");
        }
        if w || e {
            shape = Some("east_west");
        }
        if !self.straight {
            if s && e && !n && !w {
                shape = Some("south_east");
            }
            if s && w && !n && !e {
                shape = Some("south_west");
            }
            if n && w && !s && !e {
                shape = Some("north_west");
            }
            if n && e && !s && !w {
                shape = Some("north_east");
            }
        }
        let shape = self.climbing(shape.unwrap_or("north_south"));
        self.set(shape);
    }

    /// Whether the rail next door that way could take this one in.
    fn open_to(&self, d: Pos) -> bool {
        Self::near(self.shared, add(self.pos, d)).is_some_and(|mut rail| {
            rail.keep_joined();
            rail.can_join(self.pos)
        })
    }

    /// Lays the rail to meet those round it, and turns them to meet it (`RailState.place`).
    fn place(&mut self, powered: bool, first: bool, default: &str) {
        let (n, s, w, e) = (self.open_to(NORTH), self.open_to(SOUTH), self.open_to(WEST), self.open_to(EAST));
        let (along, across) = (n || s, w || e);
        let corners = [(s && e, "south_east"), (s && w, "south_west"), (n && w, "north_west"), (n && e, "north_east")];
        let mut shape: Option<&str> = None;
        if along && !across {
            shape = Some("north_south");
        }
        if across && !along {
            shape = Some("east_west");
        }
        if !self.straight {
            if s && e && !n && !w {
                shape = Some("south_east");
            }
            if s && w && !n && !e {
                shape = Some("south_west");
            }
            if n && w && !s && !e {
                shape = Some("north_west");
            }
            if n && e && !s && !w {
                shape = Some("north_east");
            }
        }
        if shape.is_none() {
            if along && across {
                shape = Some(default);
            } else if along {
                shape = Some("north_south");
            } else if across {
                shape = Some("east_west");
            }
            // Where three or four meet, which corner wins turns on whether it is powered.
            if !self.straight {
                let order: [usize; 4] = if powered { [0, 1, 3, 2] } else { [2, 3, 1, 0] };
                for i in order {
                    if corners[i].0 {
                        shape = Some(corners[i].1);
                    }
                }
            }
        }
        let shape = match shape.unwrap_or(default) {
            "north_south" => self.climbing("north_south").to_owned(),
            "east_west" => self.climbing("east_west").to_owned(),
            other => other.to_owned(),
        };
        self.ends = ends_of(self.pos, &shape);
        let was = state_at(self.shared, self.pos);
        self.state = self.shared.world.blocks().changed(self.state, &[("shape", shape.as_str())]);
        if first || was != self.state {
            let _ = self.shared.edit_block(self.pos, self.state);
            for end in self.ends.clone() {
                if let Some(mut rail) = Self::near(self.shared, end) {
                    rail.keep_joined();
                    if rail.can_join(self.pos) {
                        rail.join(self.pos);
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use titan_protocol::packets::play::{PlayerMove, UseItemOn};

    /// A flat world and a player who puts things down in it: `put(item, block clicked, its
    /// face, (yaw, pitch))`, standing just south of the block. The floor is at -61.
    struct Hand {
        shared: std::sync::Arc<Shared>,
    }

    impl Hand {
        fn new() -> Self {
            Self { shared: crate::mobs::tests::flat_with_a_player() }
        }

        fn put_as(&self, item: &str, pos: Pos, face: u8, look: (f32, f32), cursor: [f32; 3], sneak: bool) {
            let slot = self.shared.players.reserve(uuid::Uuid::from_u128(77), "Hand", self.shared.next_entity_id()).unwrap();
            slot.record_stack(36, &crate::drops::stack_of(crate::drops::item_named(item).unwrap_or_else(|| panic!("no item {item}")), 8));
            slot.apply_move(&PlayerMove { position: Some((f64::from(pos.0) + 0.5, f64::from(pos.1) + 1.0, f64::from(pos.2) + 2.5)), rotation: Some(look), on_ground: true });
            if sneak {
                slot.set_sneaking(true);
            }
            crate::building::handle_use(&self.shared, &slot, &crate::building::Hotbar::default(), &UseItemOn { off_hand: false, pos, face, cursor, inside: false, sequence: 1 });
        }

        fn put(&self, item: &str, pos: Pos, face: u8, look: (f32, f32)) {
            self.put_as(item, pos, face, look, [0.5; 3], false);
        }

        /// A block, as `name[property=value,...]` with only the properties asked for.
        fn at(&self, pos: Pos, properties: &[&str]) -> String {
            let blocks = self.shared.world.blocks();
            let state = state_at(&self.shared, pos);
            let listed: Vec<String> = properties.iter().map(|p| format!("{p}={}", blocks.property(state, p).unwrap_or("-"))).collect();
            if listed.is_empty() { blocks.name_of(state).to_owned() } else { format!("{}[{}]", blocks.name_of(state), listed.join(",")) }
        }

        fn set(&self, pos: Pos, block: &str) {
            let (name, properties) = block.split_once('[').map_or((block, ""), |(n, p)| (n, p.trim_end_matches(']')));
            let blocks = self.shared.world.blocks();
            let changes: Vec<(&str, &str)> = properties.split(',').filter_map(|p| p.split_once('=')).collect();
            self.shared.edit_block(pos, blocks.changed(blocks.state_of(name).unwrap(), &changes)).unwrap();
        }
    }

    #[test]
    fn rails_turn_and_climb_to_meet_each_other() {
        let hand = Hand::new();
        let shape = |x: i32, y: i32, z: i32| hand.at((x, y, z), &["shape"]);
        // One alone lies the way the player faces.
        hand.put("rail", (30, -61, 30), 1, (90.0, 40.0));
        assert_eq!(shape(30, -60, 30), "rail[shape=east_west]");
        // The next one to the south turns the first to meet it; a third to its east makes a corner of the second.
        hand.put("rail", (30, -61, 31), 1, (0.0, 40.0));
        assert_eq!((shape(30, -60, 30), shape(30, -60, 31)), ("rail[shape=north_south]".to_owned(), "rail[shape=north_south]".to_owned()));
        hand.put("rail", (31, -61, 31), 1, (0.0, 40.0));
        assert_eq!((shape(30, -60, 31), shape(31, -60, 31)), ("rail[shape=north_east]".to_owned(), "rail[shape=east_west]".to_owned()));
        // Up a step: the rail below the higher one climbs to it.
        hand.set((30, -60, 28), "stone");
        hand.put("rail", (30, -60, 28), 1, (0.0, 40.0));
        hand.put("rail", (30, -61, 29), 1, (0.0, 40.0));
        assert_eq!((shape(30, -59, 28), shape(30, -60, 29), shape(30, -60, 30)), ("rail[shape=north_south]".to_owned(), "rail[shape=ascending_north]".to_owned(), "rail[shape=north_south]".to_owned()));
        // Powered rails never curve.
        hand.put("powered_rail", (40, -61, 40), 1, (0.0, 40.0));
        hand.put("powered_rail", (40, -61, 41), 1, (0.0, 40.0));
        hand.put("powered_rail", (41, -61, 41), 1, (0.0, 40.0));
        assert_eq!(shape(40, -60, 41), "powered_rail[shape=east_west]", "it turns to the newer one, but makes no corner");
    }

    #[test]
    fn doors_pair_up_and_beds_go_whole() {
        let hand = Hand::new();
        // Facing north, clicked on the left of the block: the hinge is on the left. A door put to its right hinges on the right.
        hand.put_as("oak_door", (30, -61, 30), 1, (180.0, 40.0), [0.2, 1.0, 0.5], false);
        assert_eq!(hand.at((30, -60, 30), &["half", "facing", "hinge"]), "oak_door[half=lower,facing=north,hinge=left]");
        assert_eq!(hand.at((30, -59, 30), &["half", "hinge"]), "oak_door[half=upper,hinge=left]");
        hand.put_as("oak_door", (31, -61, 30), 1, (180.0, 40.0), [0.2, 1.0, 0.5], false);
        assert_eq!(hand.at((31, -60, 30), &["hinge"]), "oak_door[hinge=right]");
        assert_eq!(hand.at((31, -59, 30), &["hinge"]), "oak_door[hinge=right]");
        // Beside a wall on its right, a door hinges there.
        hand.set((36, -60, 30), "stone");
        hand.set((36, -59, 30), "stone");
        hand.put_as("oak_door", (35, -61, 30), 1, (180.0, 40.0), [0.2, 1.0, 0.5], false);
        assert_eq!(hand.at((35, -60, 30), &["hinge"]), "oak_door[hinge=right]");

        // A bed: take either half away and the other goes too.
        for part in 0..2 {
            let z = 40 + part * 10;
            hand.put("red_bed", (30, -61, z), 1, (180.0, 40.0));
            assert_eq!((hand.at((30, -60, z), &["part"]), hand.at((30, -60, z - 1), &["part"])), ("red_bed[part=foot]".to_owned(), "red_bed[part=head]".to_owned()));
            hand.shared.take_block((30, -60, z - part)).unwrap();
            crate::support::settle(&hand.shared);
            assert_eq!((hand.at((30, -60, z), &[]), hand.at((30, -60, z - 1), &[])), ("air".to_owned(), "air".to_owned()));
        }
    }

    #[test]
    fn more_of_the_same_share_one_place() {
        let hand = Hand::new();
        for n in 1..=5 {
            // The first on the floor, the rest on the candles themselves.
            if n == 1 {
                hand.put("candle", (30, -61, 30), 1, (0.0, 40.0));
            } else {
                hand.put("candle", (30, -60, 30), 2, (0.0, 40.0));
            }
            assert_eq!(hand.at((30, -60, 30), &["candles"]), format!("candle[candles={}]", n.min(4)));
        }
        // Sneaking puts one beside instead.
        hand.put("sea_pickle", (40, -61, 30), 1, (0.0, 40.0));
        hand.put("sea_pickle", (40, -60, 30), 5, (0.0, 40.0));
        assert_eq!(hand.at((40, -60, 30), &["pickles"]), "sea_pickle[pickles=2]");
        hand.put_as("sea_pickle", (40, -60, 30), 5, (0.0, 40.0), [0.5; 3], true);
        assert_eq!((hand.at((40, -60, 30), &["pickles"]), hand.at((41, -60, 30), &["pickles"])), ("sea_pickle[pickles=2]".to_owned(), "sea_pickle[pickles=1]".to_owned()));
        // Snow piles up from above, and from the side where the next place has some.
        hand.put("snow", (50, -61, 30), 1, (0.0, 40.0));
        hand.put("snow", (50, -60, 30), 1, (0.0, 40.0));
        hand.put("snow", (50, -60, 30), 1, (0.0, 40.0));
        assert_eq!(hand.at((50, -60, 30), &["layers"]), "snow[layers=3]");
        hand.put("turtle_egg", (60, -61, 30), 1, (0.0, 40.0));
        hand.put("turtle_egg", (60, -60, 30), 1, (0.0, 40.0));
        assert_eq!(hand.at((60, -60, 30), &["eggs"]), "turtle_egg[eggs=2]");
        hand.put("pink_petals", (70, -61, 30), 1, (0.0, 40.0));
        hand.put("pink_petals", (70, -60, 30), 1, (0.0, 40.0));
        assert_eq!(hand.at((70, -60, 30), &["flower_amount"]), "pink_petals[flower_amount=2]");
    }

    #[test]
    fn heads_sit_on_the_floor_or_hang_on_the_wall_looked_at() {
        let hand = Hand::new();
        // Looking down at the floor: it stands there, turned as the player is.
        hand.put("skeleton_skull", (30, -61, 30), 1, (90.0, 70.0));
        assert_eq!(hand.at((30, -60, 30), &["rotation"]), "skeleton_skull[rotation=4]");
        // Looking north at a wall: it hangs on it, facing back at the player.
        hand.set((40, -60, 29), "stone");
        hand.put("creeper_head", (40, -60, 29), 3, (180.0, 0.0));
        assert_eq!(hand.at((40, -60, 30), &["facing"]), "creeper_wall_head[facing=south]");
        // Looking level with no wall there: on the floor all the same.
        hand.put("zombie_head", (50, -61, 30), 1, (180.0, 10.0));
        assert_eq!(hand.at((50, -60, 30), &[]), "zombie_head");
    }

    #[test]
    fn dripstone_tapers_to_its_tip() {
        let hand = Hand::new();
        let column = |x: i32, n: i32| (0..n).map(|i| hand.at((x, -60 + i, 30), &["thickness"]).replace("pointed_dripstone[thickness=", "").replace(']', "")).collect::<Vec<_>>().join(" ");
        hand.put("pointed_dripstone", (30, -61, 30), 1, (0.0, 40.0));
        assert_eq!(hand.at((30, -60, 30), &["vertical_direction", "thickness"]), "pointed_dripstone[vertical_direction=up,thickness=tip]");
        hand.put("pointed_dripstone", (30, -60, 30), 1, (0.0, 40.0));
        assert_eq!(column(30, 2), "frustum tip");
        hand.put("pointed_dripstone", (30, -59, 30), 1, (0.0, 40.0));
        hand.put("pointed_dripstone", (30, -58, 30), 1, (0.0, 40.0));
        assert_eq!(column(30, 4), "base middle frustum tip");
        // One hung from a ceiling points down, and meets the one below tip to tip.
        hand.set((40, -57, 30), "stone");
        hand.put("pointed_dripstone", (40, -61, 30), 1, (0.0, 40.0));
        hand.put("pointed_dripstone", (40, -57, 30), 0, (0.0, -40.0));
        assert_eq!(hand.at((40, -58, 30), &["vertical_direction", "thickness"]), "pointed_dripstone[vertical_direction=down,thickness=tip]");
        hand.put("pointed_dripstone", (40, -58, 30), 0, (0.0, -40.0));
        assert_eq!(hand.at((40, -59, 30), &["vertical_direction", "thickness"]), "pointed_dripstone[vertical_direction=down,thickness=tip_merge]");
        assert_eq!(hand.at((40, -60, 30), &["vertical_direction", "thickness"]), "pointed_dripstone[vertical_direction=up,thickness=tip_merge]");
        assert_eq!(hand.at((40, -58, 30), &["thickness"]), "pointed_dripstone[thickness=frustum]");
        // In mid air it cannot be put at all.
        hand.set((50, -58, 30), "glass_pane");
        hand.put("pointed_dripstone", (50, -58, 30), 3, (0.0, 0.0));
        assert_eq!(hand.at((50, -58, 31), &[]), "air");
    }

    #[test]
    fn berries_are_picked_and_the_dragon_egg_hops() {
        let hand = Hand::new();
        // (What has been dropped so far, counted and cleared.)
        let dropped = || hand.shared.drops.swept().iter().map(|s| crate::drops::count_of(s)).sum::<u32>();
        hand.set((30, -60, 30), "sweet_berry_bush[age=3]");
        hand.put("stick", (30, -60, 30), 1, (0.0, 40.0));
        assert_eq!(hand.at((30, -60, 30), &["age"]), "sweet_berry_bush[age=1]");
        let berries = dropped();
        assert!((2..=3).contains(&berries), "{berries}");
        // Not yet in berry again: nothing to pick.
        hand.put("stick", (30, -60, 30), 1, (0.0, 40.0));
        assert_eq!(dropped(), 0);
        hand.set((40, -58, 30), "stone");
        hand.set((40, -59, 30), "cave_vines[berries=true]");
        hand.put("stick", (40, -59, 30), 3, (0.0, 0.0));
        assert_eq!(hand.at((40, -59, 30), &["berries"]), "cave_vines[berries=false]");
        assert_eq!(dropped(), 1);

        hand.set((50, -60, 30), "dragon_egg");
        hand.put("stick", (50, -60, 30), 1, (0.0, 40.0));
        assert_eq!(hand.at((50, -60, 30), &[]), "air");
        let blocks = hand.shared.world.blocks();
        let eggs = (34..=66).flat_map(|x| (14..=46).map(move |z| (x, z))).filter(|(x, z)| (-67..=-53).any(|y| blocks.name_of(state_at(&hand.shared, (*x, y, *z))) == "dragon_egg")).count();
        assert_eq!(eggs, 1, "it is somewhere near");
    }

    #[test]
    fn bells_hang_coral_fans_grow_from_walls_and_cauldrons_wash() {
        let hand = Hand::new();
        // A bell under a block hangs from it; on the ground it stands; against a wall it is fixed to it, and between two, to both.
        hand.set((30, -57, 30), "stone");
        hand.put("bell", (30, -57, 30), 0, (0.0, -40.0));
        assert_eq!(hand.at((30, -58, 30), &["attachment"]), "bell[attachment=ceiling]");
        hand.put("bell", (34, -61, 30), 1, (0.0, 40.0));
        assert_eq!(hand.at((34, -60, 30), &["attachment"]), "bell[attachment=floor]");
        hand.set((40, -60, 29), "stone");
        hand.put("bell", (40, -60, 29), 3, (180.0, 0.0));
        assert_eq!(hand.at((40, -60, 30), &["attachment", "facing"]), "bell[attachment=single_wall,facing=north]");
        hand.set((50, -60, 29), "stone");
        hand.set((50, -60, 31), "stone");
        hand.put("bell", (50, -60, 29), 3, (180.0, 0.0));
        assert_eq!(hand.at((50, -60, 30), &["attachment", "facing"]), "bell[attachment=double_wall,facing=north]");
        // A coral fan on the side of a block grows out from it.
        hand.set((60, -60, 29), "stone");
        hand.put("tube_coral_fan", (60, -60, 29), 3, (180.0, 0.0));
        assert_eq!(hand.at((60, -60, 30), &["facing"]), "tube_coral_wall_fan[facing=south]");
        hand.put("tube_coral_fan", (64, -61, 30), 1, (0.0, 40.0));
        assert_eq!(hand.at((64, -60, 30), &[]), "tube_coral_fan");
        // A coloured shulker box used on a cauldron of water takes a third of it; a stick takes none.
        hand.set((70, -60, 30), "water_cauldron[level=3]");
        hand.put("red_shulker_box", (70, -60, 30), 1, (0.0, 40.0));
        assert_eq!(hand.at((70, -60, 30), &["level"]), "water_cauldron[level=2]");
        hand.put("stick", (70, -60, 30), 1, (0.0, 40.0));
        assert_eq!(hand.at((70, -60, 30), &["level"]), "water_cauldron[level=2]");
        // A wall under a block stands tall.
        hand.put("cobblestone_wall", (80, -61, 30), 1, (0.0, 40.0));
        hand.put("cobblestone_wall", (80, -61, 31), 1, (0.0, 40.0));
        hand.put("cobblestone_wall", (80, -61, 32), 1, (0.0, 40.0));
        assert_eq!(hand.at((80, -60, 31), &["north", "south", "up"]), "cobblestone_wall[north=low,south=low,up=false]");
        hand.put("stone", (80, -60, 31), 1, (0.0, 40.0));
        assert_eq!(hand.at((80, -60, 31), &["north", "south", "up"]), "cobblestone_wall[north=tall,south=tall,up=false]");
    }

    #[test]
    fn the_way_looked_along_most_comes_first() {
        assert_eq!(looking(0.0, 0.0)[0], "south");
        assert_eq!(looking(90.0, 0.0)[0], "west");
        assert_eq!(looking(180.0, 10.0)[..2], ["north", "down"]);
        assert_eq!(looking(-90.0, 80.0)[..2], ["down", "east"]);
        assert_eq!(looking(0.0, -80.0)[0], "up");
    }
}
