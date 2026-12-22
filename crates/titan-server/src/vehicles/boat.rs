//! How boats and rafts float (after `AbstractBoat`).

use titan_protocol::packets::play::{DataEntry, EntityEvent};

use super::{After, Vehicle};
use crate::fluid::Fluid;
use crate::physics::{Aabb, World};
use crate::players::frame;
use crate::state::Shared;
use crate::things::V3;

pub const SIZE: (f64, f64) = (1.375, 0.5625);
/// Where the paddles and the time over bubbles are in its entity data.
pub const PADDLES: (u8, u8) = (11, 12);
const BUBBLE_TIME: u8 = 13;

/// How it lies.
#[derive(Clone, Copy, Default, PartialEq, Debug)]
enum Lies {
    #[default]
    None,
    InWater,
    UnderWater,
    UnderFlowing,
    OnLand,
    InAir,
}

#[derive(Default)]
pub struct Afloat {
    lies: Lies,
    /// How long it has been under water.
    sunk: u32,
    /// How fast it was falling.
    falling: f64,
    /// How long it still has over a bubble column.
    bubbles: i32,
    pub paddles: (bool, bool),
}

/// How high the water in a block stands, and whether it is a source.
fn water(shared: &Shared, x: i32, y: i32, z: i32) -> Option<(f64, bool)> {
    let blocks = shared.world.blocks();
    let fluid = |y: i32| shared.world.block_at_resident(x, y, z).and_then(|s| blocks.fluid_of(s)).filter(|f| f.0 == Fluid::Water);
    let (_, level) = fluid(y)?;
    let height = if fluid(y + 1).is_some() { 1.0 } else if level == 0 || level >= 8 { 8.0 / 9.0 } else { f64::from(8 - level) / 9.0 };
    Some((height, level == 0))
}

/// The columns of blocks a box is in.
fn columns(area: &Aabb) -> impl Iterator<Item = (i32, i32)> + use<> {
    let (x, z) = (area.min[0].floor() as i32..area.max[0].ceil() as i32, area.min[2].floor() as i32..area.max[2].ceil() as i32);
    x.flat_map(move |x| z.clone().map(move |z| (x, z)))
}

impl Vehicle {
    /// Under water so long that nobody stays or gets in.
    pub(super) fn sunk(&self) -> bool {
        self.is_boat() && self.boat.sunk >= 60
    }

    pub(super) fn looks_afloat(&self, out: &mut Vec<DataEntry>) {
        if self.boat.paddles != (false, false) {
            out.extend([DataEntry::Bool(PADDLES.0, self.boat.paddles.0), DataEntry::Bool(PADDLES.1, self.boat.paddles.1)]);
        }
        if self.boat.bubbles > 0 {
            out.push(DataEntry::Int(BUBBLE_TIME, self.boat.bubbles));
        }
    }

    /// How it lies, and how high the water is there.
    fn lie(&self, shared: &Shared) -> (Lies, f64, f64) {
        let area = self.area(SIZE);
        // Under water?
        let top = area.max[1] + 0.001;
        let mut under = false;
        for (x, z) in columns(&area) {
            for y in area.max[1].floor() as i32..top.ceil() as i32 {
                if let Some((height, source)) = water(shared, x, y, z).filter(|w| top < f64::from(y) + w.0) {
                    if !source {
                        return (Lies::UnderFlowing, area.max[1], 0.0);
                    }
                    let _ = height;
                    under = true;
                }
            }
        }
        if under {
            return (Lies::UnderWater, area.max[1], 0.0);
        }
        let (mut level, mut within) = (f64::MIN, false);
        for (x, z) in columns(&area) {
            for y in area.min[1].floor() as i32..(area.min[1] + 0.001).ceil() as i32 {
                if let Some((height, _)) = water(shared, x, y, z) {
                    level = level.max(f64::from(y) + height);
                    within |= area.min[1] < f64::from(y) + height;
                }
            }
        }
        if within {
            return (Lies::InWater, level, 0.0);
        }
        match (World { shared, on_lava: false }).underfoot(&area) {
            Some(grip) => (Lies::OnLand, level, grip),
            None => (Lies::InAir, level, 0.0),
        }
    }

    /// The height of the water over it as it falls in (`getWaterLevelAbove`).
    fn water_above(&self, shared: &Shared) -> f64 {
        let area = self.area(SIZE);
        let last = (area.max[1] - self.boat.falling).ceil() as i32;
        for y in area.max[1].floor() as i32..last {
            let highest = columns(&area).filter_map(|(x, z)| water(shared, x, y, z)).fold(0.0f64, |h, w| h.max(w.0));
            if highest < 1.0 {
                return f64::from(y) + highest;
            }
        }
        f64::from(last + 1)
    }

    /// Its tick.
    pub(super) fn float(&mut self, shared: &Shared, solid: &[Aabb], after: &mut After) {
        let was = self.boat.lies;
        let (lies, level, grip) = self.lie(shared);
        self.boat.lies = lies;
        self.boat.sunk = if matches!(lies, Lies::UnderWater | Lies::UnderFlowing) { self.boat.sunk + 1 } else { 0 };
        if self.boat.sunk >= 60 && !self.riders.is_empty() {
            after.ejects.push(self.id);
        }
        let (depths, push) = (World { shared, on_lava: false }).current(&self.area(SIZE), self.vel);
        (self.wet, self.boiling) = (depths.0 > 0.0, depths.1 > 0.0);
        if self.steered() {
            // Its rider's game moves it.
            self.vel = (0.0, 0.0, 0.0);
        } else {
            if self.boat.paddles != (false, false) {
                self.boat.paddles = (false, false);
                self.tell_data(shared, vec![DataEntry::Bool(PADDLES.0, false), DataEntry::Bool(PADDLES.1, false)]);
            }
            self.vel = (self.vel.0 + push.0, self.vel.1 + push.1, self.vel.2 + push.2);
            self.drift(shared, was, (level, grip));
            let before = self.vel.1;
            self.slide_among(shared, SIZE, 0.0, solid);
            self.boat.falling = if self.on_ground { 0.0 } else { before };
            // It never falls hard.
            self.fall = 0.0;
        }
        self.over_bubbles(shared, after);
        self.breaks_lilies(shared);
    }

    /// A boat goes through lily pads, which come off (`LilyPadBlock.entityInside`).
    fn breaks_lilies(&self, shared: &Shared) {
        let area = self.area(SIZE);
        let within = |i: usize| (area.min[i] + 1.0e-5).floor() as i32..=(area.max[i] - 1.0e-5).floor() as i32;
        for x in within(0) {
            for y in within(1) {
                for z in within(2) {
                    // (A pad fills its block but for a sixteenth round it, and is as high as three thirty-seconds.)
                    let near = |i: usize, b: i32| area.max[i] > f64::from(b) + 0.0625 && area.min[i] < f64::from(b) + 0.9375;
                    if let Some(state) = shared.world.block_at_resident(x, y, z).filter(|s| shared.world.blocks().name_of(*s) == "lily_pad" && near(0, x) && near(2, z) && area.min[1] < f64::from(y) + 0.09375) {
                        crate::building::smash(shared, (x, y, z), state);
                    }
                }
            }
        }
    }

    /// Water bears it up and slows it, as land does (`floatBoat`).
    fn drift(&mut self, shared: &Shared, was: Lies, (level, grip): (f64, f64)) {
        let gravity = if self.floats() { 0.0 } else { 0.04 };
        let lies = self.boat.lies;
        if was == Lies::InAir && !matches!(lies, Lies::InAir | Lies::OnLand) {
            // It landed on the water: it lies on it at once, where there is room.
            let to = self.water_above(shared) - SIZE.1 + 0.101;
            if !(World { shared, on_lava: false }).collides(&Aabb::of((self.pos.0, to, self.pos.2), SIZE.0, SIZE.1)) {
                self.pos.1 = to;
                self.vel.1 = 0.0;
                self.boat.falling = 0.0;
            }
            self.boat.lies = Lies::InWater;
            return;
        }
        let (down, lift, keeps) = match lies {
            Lies::InWater => (-gravity, (level - self.pos.1) / SIZE.1, 0.9),
            Lies::UnderFlowing => (-7.0e-4, 0.0, 0.9),
            Lies::UnderWater => (-gravity, 0.01, 0.45),
            Lies::InAir => (-gravity, 0.0, 0.9),
            Lies::OnLand => (-gravity, 0.0, grip),
            Lies::None => (-gravity, 0.0, 0.05),
        };
        self.vel = (self.vel.0 * keeps, self.vel.1 + down, self.vel.2 * keeps);
        if lift > 0.0 {
            self.vel.1 = (self.vel.1 + lift * (0.04 / 0.65)) * 0.75;
        }
    }

    /// Over a bubble column it rocks, and after three seconds goes up or down (`tickBubbleColumn`).
    fn over_bubbles(&mut self, shared: &Shared, after: &mut After) {
        match self.bubbles(shared) {
            Some((down, true)) => {
                if self.boat.bubbles == 0 {
                    self.boat.bubbles = 60;
                }
                self.boat.bubbles -= 1;
                self.tell_data(shared, vec![DataEntry::Int(BUBBLE_TIME, self.boat.bubbles)]);
                if self.boat.bubbles == 0 {
                    if down {
                        after.ejects.push(self.id);
                    }
                    shared.players.broadcast(frame(&EntityEvent { entity_id: self.id, event: if down { 71 } else { 72 } }));
                    if !self.steered() {
                        self.vel.1 = if down { self.vel.1 - 0.7 } else { 0.6 };
                    }
                }
            }
            other => {
                if self.boat.bubbles > 0 {
                    self.boat.bubbles = 0;
                    self.tell_data(shared, vec![DataEntry::Int(BUBBLE_TIME, 0)]);
                }
                if other.is_some() && !self.steered() {
                    self.bubbled(shared);
                }
            }
        }
    }
}

/// The floor in a block, for somebody to step onto: how far up in it that is.
pub(super) fn floor_at(shared: &Shared, (x, y, z): (i32, i32, i32)) -> Option<f64> {
    let top = |y: i32| shared.world.block_at_resident(x, y, z).and_then(crate::physics::bounds_of).map(|b| b.max[1]);
    top(y).or_else(|| top(y - 1).filter(|t| *t >= 1.0).map(|t| t - 1.0)).filter(|f| *f < 1.0)
}

/// Whether somebody has room to stand there.
pub(super) fn fits(shared: &Shared, at: V3, height: f64) -> bool {
    !(World { shared, on_lava: false }).collides(&Aabb::of(at, 0.6, height))
}

/// Where somebody who gets out stands: beside it, the way they look, if there is a floor.
pub(super) fn step_off(shared: &Shared, pos: V3, size: (f64, f64), yaw: f32) -> V3 {
    let reach = (size.0 * std::f64::consts::SQRT_2 + 0.6 + 1.0e-5) / 2.0;
    let (sin, cos) = f64::from(yaw).to_radians().sin_cos();
    let most = sin.abs().max(cos.abs());
    let (x, z) = (pos.0 - sin * reach / most, pos.2 + cos * reach / most);
    let cell = (x.floor() as i32, (pos.1 + size.1).floor() as i32, z.floor() as i32);
    if water(shared, cell.0, cell.1 - 1, cell.2).is_none() {
        for height in [1.8, 1.5, 0.6] {
            for y in [cell.1, cell.1 - 1] {
                if let Some(up) = floor_at(shared, (cell.0, y, cell.2)) {
                    let spot = (x, f64::from(y) + up, z);
                    if fits(shared, spot, height) {
                        return spot;
                    }
                }
            }
        }
    }
    (pos.0, pos.1 + size.1, pos.2)
}
