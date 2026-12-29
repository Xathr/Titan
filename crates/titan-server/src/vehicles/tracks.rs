//! How minecarts run with the minecart experiment on (after `NewMinecartBehavior`): as fast as
//! the `max_minecart_speed` rule lets them, a rail at a time however many a tick takes them
//! over, with each stretch of the way told to players so that it looks smooth.

use titan_protocol::packets::play::{CartStep, MoveMinecart};

use super::cart::{SIZE, bump, exits, rail};
use super::{After, Near, Vehicle, shove};
use crate::physics::{Aabb, World};
use crate::players::frame;
use crate::state::Shared;
use crate::things::V3;

type Pos = (i32, i32, i32);

const LEAST: f64 = 1.0e-5;

fn add(a: V3, b: V3) -> V3 {
    (a.0 + b.0, a.1 + b.1, a.2 + b.2)
}

fn sub(a: V3, b: V3) -> V3 {
    (a.0 - b.0, a.1 - b.1, a.2 - b.2)
}

fn times(a: V3, k: f64) -> V3 {
    (a.0 * k, a.1 * k, a.2 * k)
}

fn dot(a: V3, b: V3) -> f64 {
    a.0 * b.0 + a.1 * b.1 + a.2 * b.2
}

fn long(a: V3) -> f64 {
    dot(a, a).sqrt()
}

/// How far along the ground.
fn across(a: V3) -> f64 {
    a.0.hypot(a.2)
}

/// One long that way, or nothing if it is no way at all.
fn unit(a: V3) -> V3 {
    let l = long(a);
    if l < LEAST { (0.0, 0.0, 0.0) } else { times(a, 1.0 / l) }
}

/// The middle of the bottom of a block.
fn bottom(p: Pos) -> V3 {
    (f64::from(p.0) + 0.5, f64::from(p.1), f64::from(p.2) + 0.5)
}

/// Whether going this way on a rail is going down it.
fn descends(way: V3, shape: &str) -> bool {
    match shape {
        "ascending_east" => way.0 < 0.0,
        "ascending_west" => way.0 > 0.0,
        "ascending_north" => way.2 > 0.0,
        "ascending_south" => way.2 < 0.0,
        _ => false,
    }
}

/// How far it has yet to go this tick, and what has been done to its speed already.
#[derive(Default)]
struct Trip {
    left: f64,
    under_way: bool,
    sloped: bool,
    halted: bool,
    boosted: bool,
}

/// Who and what is about it, and what comes of meeting them.
pub(super) struct About<'a> {
    pub round: &'a [&'a Near],
    pub others: &'a mut [Vehicle],
    pub let_be: &'a [i32],
    pub now: i64,
    pub after: &'a mut After,
}

impl Vehicle {
    /// Its tick.
    pub(super) fn run_on(&mut self, shared: &Shared, about: &mut About<'_>) {
        let mut from = self.pos;
        let cell = self.track_cell(shared);
        if !self.cart.begun {
            self.cart.begun = true;
            let found = rail(shared, cell);
            self.cart.on_rails = found.is_some();
            if let Some((_, shape)) = found {
                self.snap(cell, shape, true);
            }
        }
        if !self.floats() {
            self.vel.1 -= if self.wet { 0.005 } else { 0.04 };
        }
        self.cart.keen = self.kind == "furnace_minecart" && self.cart.fuel > 0 || self.cart.fuse >= 0;
        self.bumped = false;
        let mut landed = None;
        let mut trip = Trip::default();
        while !trip.under_way || trip.left > LEAST {
            let before = self.vel;
            let cell = self.track_cell(shared);
            let found = rail(shared, cell);
            if self.cart.on_rails != found.is_some() {
                self.cart.on_rails = found.is_some();
                if let Some((_, shape)) = found {
                    self.snap(cell, shape, false);
                }
            }
            if let Some((state, shape)) = found {
                self.fall = 0.0;
                from = self.pos;
                let blocks = shared.world.blocks();
                let (name, powered) = (blocks.name_of(state), blocks.property(state, "powered") == Some("true"));
                match name {
                    "activator_rail" => self.activated(shared, powered, about.now, about.after),
                    "detector_rail" => self.cart.crossed.push(cell),
                    _ => {}
                }
                self.cart.keen |= matches!(name, "powered_rail" | "activator_rail");
                self.gather(shared, &mut trip, cell, shape, (name == "powered_rail").then_some(powered));
                trip.left = if trip.under_way { trip.left + across(self.vel) - across(before) } else { across(self.vel) };
                trip.left = self.step(shared, cell, shape, trip.left, about);
            } else {
                landed = self.off_track(shared, about).or(landed);
                trip.left = 0.0;
            }
            // It looks the way it went.
            let went = sub(self.pos, from);
            let far = long(went);
            if far > LEAST {
                if went.0 * went.0 + went.2 * went.2 > LEAST {
                    let flipped = self.cart.flipped;
                    let yaw = 180.0 - went.2.atan2(went.0).to_degrees() as f32 + if flipped { 180.0 } else { 0.0 };
                    let pitch = if self.on_ground && !self.cart.on_rails { 0.0 } else { 90.0 - across(went).atan2(went.1).to_degrees() as f32 };
                    self.face(yaw, if flipped { -pitch } else { pitch });
                } else if !self.cart.on_rails {
                    self.rot.1 = if self.on_ground { 0.0 } else { self.rot.1 + 0.2 * crate::script::wrap(-self.rot.1) };
                }
                self.note(far.min(self.fastest(shared)) as f32);
            } else if across(before) > 0.0 {
                self.note(1.0);
            }
            trip.under_way = true;
        }
        self.settled(shared, landed, about.after);
    }

    /// Tells players the way it went.
    pub(super) fn tell_way(&mut self, shared: &Shared, now: i64) {
        if self.cart.steps.is_empty() {
            let far = |a: V3, b: V3| dot(sub(a, b), sub(a, b));
            if far(self.pos, self.told.0) < 7.629_394_531_25e-6 && far(self.vel, self.told.1) <= 1.0e-7 && (now + i64::from(self.id)) % 60 != 0 {
                return;
            }
            self.note(1.0);
        }
        let steps = std::mem::take(&mut self.cart.steps);
        let c = self.cell();
        shared.players.broadcast_near(frame(&MoveMinecart { entity_id: self.id, steps }), c.0, c.2);
        self.passed_on();
    }

    fn note(&mut self, weight: f32) {
        let step = CartStep { pos: self.pos, velocity: self.vel, yaw: self.rot.0, pitch: self.rot.1, weight };
        self.cart.steps.push(step);
    }

    /// The block it is in, or the rail just under it.
    fn track_cell(&self, shared: &Shared) -> Pos {
        let c = self.cell();
        let under = (self.pos.1 - 0.1 - LEAST).floor() as i32;
        if rail(shared, (c.0, under, c.2)).is_some() { (c.0, under, c.2) } else { c }
    }

    /// The most it may go in a tick.
    fn fastest(&self, shared: &Shared) -> f64 {
        let most = f64::from(shared.rules.number(crate::gamerules::rule::MAX_MINECART_SPEED)) * if self.wet { 0.5 } else { 1.0 } / 20.0;
        match self.kind {
            "furnace_minecart" if self.wet => most * 0.75,
            "furnace_minecart" => most * 0.5,
            _ => most,
        }
    }

    fn face(&mut self, mut yaw: f32, mut pitch: f32) {
        if (175.0..=185.0).contains(&(yaw - self.rot.0).abs()) {
            self.cart.flipped = !self.cart.flipped;
            yaw -= 180.0;
            pitch = -pitch;
        }
        self.rot = (yaw % 360.0, pitch.clamp(-45.0, 45.0));
    }

    /// Onto the middle of a rail (`adjustToRails`).
    fn snap(&mut self, cell: Pos, shape: &str, at_once: bool) {
        let (a, b) = exits(shape);
        let half = |s: Pos| times((f64::from(s.0), f64::from(s.1), f64::from(s.2)), 0.5);
        let (a, b) = (half(a), half(b));
        let flat = |v: V3| (v.0, 0.0, v.2);
        let (mut out, mut back) = (flat(a), flat(b));
        if long(self.vel) > LEAST && dot(self.vel, out) < dot(self.vel, back) || descends(back, shape) {
            std::mem::swap(&mut out, &mut back);
        }
        let turned = if self.cart.flipped { 180.0 } else { 0.0 };
        let mut yaw = 180.0 - out.2.atan2(out.0).to_degrees() as f32 + turned;
        let (before, base) = (self.pos, bottom(cell));
        if a.0 != b.0 && a.2 != b.2 {
            // Round a bend: onto the line from the one end to the other.
            let line = sub(b, a);
            let along = times(line, dot(line, sub(sub(before, base), a)) / dot(line, line));
            self.pos = add(add(base, a), along);
            yaw = 180.0 - along.2.atan2(along.0).to_degrees() as f32 + turned;
        } else {
            self.pos = (if a.2 == b.2 { before.0 } else { base.0 }, base.1, if a.0 == b.0 { before.2 } else { base.2 });
        }
        let mut pitch = 0.0;
        if a.1 != b.1 {
            self.pos.1 += long(sub(add(base, back), self.pos)) + 0.1;
            pitch = if self.cart.flipped { 45.0 } else { -45.0 };
        } else {
            self.pos.1 += 0.1;
        }
        self.face(yaw, pitch);
        let far = long(sub(self.pos, before));
        if far > 0.0 {
            self.note(if at_once { 0.0 } else { far as f32 });
        }
    }

    /// The speed a rail gives it or takes from it (`calculateTrackSpeed`). `power` says of a
    /// powered rail whether it has any.
    fn gather(&mut self, shared: &Shared, trip: &mut Trip, cell: Pos, shape: &str, power: Option<bool>) {
        self.vel.1 = 0.0;
        if !trip.sloped && shape.starts_with("ascending") {
            let slide = (across(self.vel) * 0.02).max(0.0078125) * if self.wet { 0.2 } else { 1.0 };
            match shape {
                "ascending_east" => self.vel.0 -= slide,
                "ascending_west" => self.vel.0 += slide,
                "ascending_north" => self.vel.2 += slide,
                _ => self.vel.2 -= slide,
            }
            trip.sloped = true;
        }
        if !trip.under_way
            && dot(self.vel, self.vel) < 0.01
            && let Some((x, z)) = self.wish(shared)
        {
            let k = 0.001 / x.hypot(z);
            (self.vel.0, self.vel.2) = (self.vel.0 + x * k, self.vel.2 + z * k);
            trip.halted = true;
        }
        if !trip.halted && power == Some(false) && self.vel != (0.0, 0.0, 0.0) {
            self.vel = times(self.vel, if long(self.vel) < 0.03 { 0.0 } else { 0.5 });
            trip.halted = true;
        }
        if !trip.under_way {
            self.wear_off(0.975);
            let (speed, most) = (long(self.vel), self.fastest(shared));
            if speed > most {
                self.vel = times(self.vel, most / speed);
            }
        }
        if !trip.boosted && power == Some(true) {
            let speed = long(self.vel);
            if speed > 0.01 {
                self.vel = times(self.vel, (speed + 0.06) / speed);
                trip.boosted = true;
            } else {
                // Standing against something solid, it is pushed away from it.
                let wall = |x: i32, z: i32| crate::redstone::conducts(shared, (cell.0 + x, cell.1, cell.2 + z));
                let way = match shape {
                    "east_west" if wall(-1, 0) => (1.0, 0.0, 0.0),
                    "east_west" if wall(1, 0) => (-1.0, 0.0, 0.0),
                    "north_south" if wall(0, -1) => (0.0, 0.0, 1.0),
                    "north_south" if wall(0, 1) => (0.0, 0.0, -1.0),
                    _ => return,
                };
                self.vel = times(way, speed + 0.2);
                trip.boosted = true;
            }
        }
    }

    /// Along one rail, no further than its end. How far is left to go (`stepAlongTrack`).
    fn step(&mut self, shared: &Shared, cell: Pos, shape: &str, left: f64, about: &mut About<'_>) -> f64 {
        if left < LEAST {
            return 0.0;
        }
        let from = self.pos;
        let speed = across(self.vel);
        if speed < LEAST {
            self.vel = (0.0, 0.0, 0.0);
            return 0.0;
        }
        let (a, b) = exits(shape);
        let hill = a.1 != b.1;
        let half = |s: Pos| (f64::from(s.0) * 0.5, 0.0, f64::from(s.2) * 0.5);
        let going = (self.vel.0, 0.0, self.vel.2);
        let out = if dot(going, half(a)) < dot(going, half(b)) { half(b) } else { half(a) };
        // (A hair past the end, so that it is in the next block.)
        let mut end = add(add(bottom(cell), out), times(unit(out), LEAST));
        end.1 += 0.1;
        if hill && !descends(going, shape) {
            end.1 += 1.0;
        }
        let way = unit(sub(end, from));
        let moving = times(way, speed / across(way));
        let far = left * if hill { std::f64::consts::SQRT_2 } else { 1.0 };
        let mut to = add(from, times(unit(moving), far));
        let mut left = 0.0;
        if long(sub(from, end)) <= long(sub(from, to)) {
            left = across(sub(end, to));
            to = end;
        }
        self.go(shared, sub(to, from), about);
        if hill {
            let next = rail(shared, (to.0.floor() as i32, to.1.floor() as i32, to.2.floor() as i32));
            if let Some((_, next)) = next.filter(|n| n.1.starts_with("ascending"))
                && dot(self.vel, self.vel) < 0.005
                && descends(self.vel, shape)
                && !descends(self.vel, next)
            {
                // At the bottom of a dip it comes to rest.
                self.vel = (0.0, 0.0, 0.0);
                return 0.0;
            }
            let short = across(sub(end, self.pos));
            self.pos.1 = self.pos.1.max(end.1 + if descends(moving, shape) { short } else { -short });
        }
        if long(sub(self.pos, from)) < LEAST && long(sub(to, from)) > LEAST {
            self.vel = (0.0, 0.0, 0.0);
            return 0.0;
        }
        self.vel = moving;
        left
    }

    /// Where there is no track. How far it fell, if it landed.
    fn off_track(&mut self, shared: &Shared, about: &mut About<'_>) -> Option<f64> {
        let most = self.fastest(shared);
        self.vel = (self.vel.0.clamp(-most, most), self.vel.1, self.vel.2.clamp(-most, most));
        if self.on_ground {
            self.vel = times(self.vel, 0.5);
        }
        let (to, fast) = (add(self.pos, self.vel), self.vel);
        let solid = self.solid(about);
        let landed = self.slide_among(shared, SIZE, 0.0, &solid);
        let stopped = long(sub(self.pos, to)) > LEAST;
        self.meet(shared, stopped, to, fast, about);
        self.bubbled(shared);
        if !self.on_ground {
            self.vel = times(self.vel, 0.95);
        }
        landed
    }

    /// Moves it by so much, unless something is in the way.
    fn go(&mut self, shared: &Shared, by: V3, about: &mut About<'_>) {
        let (to, fast) = (add(self.pos, by), self.vel);
        let stopped = self.shift(shared, by, about);
        self.meet(shared, stopped, to, fast, about);
    }

    /// The bodies in its way: the creatures and players about it and other vehicles.
    fn solid(&self, about: &About<'_>) -> Vec<Aabb> {
        let mine = |id: i32, player: Option<uuid::Uuid>| self.riders.iter().any(|r| if player.is_some() { r.1 == player } else { r.0 == id });
        let bodies = about.round.iter().filter(|n| !mine(n.id, n.player)).map(|n| Aabb::of(n.pos, n.width, n.height));
        bodies.chain(about.others.iter().map(|o| o.area(crate::things::Thing::size(o)))).collect()
    }

    /// Slides it along what is in its way, but not the block under the rail it is on, nor the
    /// one a slope leads up onto. Whether something stopped it.
    fn shift(&mut self, shared: &Shared, by: V3, about: &About<'_>) -> bool {
        let want = [by.0, by.1, by.2];
        let area = self.area(SIZE);
        let reach = area.swept(want);
        let mut boxes = (World { shared, on_lava: false }).colliders(&reach);
        let cell = self.track_cell(shared);
        if let Some((_, shape)) = rail(shared, cell) {
            let up = match shape {
                "ascending_east" => Some((cell.0 + 1, cell.1, cell.2)),
                "ascending_west" => Some((cell.0 - 1, cell.1, cell.2)),
                "ascending_north" => Some((cell.0, cell.1, cell.2 - 1)),
                "ascending_south" => Some((cell.0, cell.1, cell.2 + 1)),
                _ => None,
            };
            let below = (cell.0, cell.1 - 1, cell.2);
            boxes.retain(|b| {
                let of = (b.min[0].floor() as i32, b.min[1].floor() as i32, b.min[2].floor() as i32);
                of != below && Some(of) != up
            });
        }
        boxes.extend(self.solid(about).into_iter().filter(|b| crate::physics::overlaps(b, &reach)));
        let done = crate::physics::collide_with(want, &area, &boxes);
        self.pos = (self.pos.0 + done[0], self.pos.1 + done[1], self.pos.2 + done[2]);
        let hit = [0, 1, 2].map(|i| (want[i] - done[i]).abs() > LEAST);
        self.on_ground = hit[1] && want[1] < 0.0;
        self.bumped = hit[0] || hit[2];
        if hit[0] {
            self.vel.0 = 0.0;
        }
        if hit[2] {
            self.vel.2 = 0.0;
        }
        hit[0] || hit[1] || hit[2]
    }

    /// Takes in a creature it comes to, and pushes what stopped it (`pushAndPickupEntities`).
    fn meet(&mut self, shared: &Shared, stopped: bool, to: V3, fast: V3, about: &mut About<'_>) {
        let area = self.area(SIZE);
        let wide = Aabb { min: [area.min[0] - 0.2, area.min[1], area.min[2] - 0.2], max: [area.max[0] + 0.2, area.max[1], area.max[2] + 0.2] };
        let body = |n: &Near| Aabb::of(n.pos, n.width, n.height);
        let mut taken = false;
        if self.kind == "minecart" && self.riders.is_empty() {
            let boarded = &about.after.boarded;
            if let Some(n) = about.round.iter().find(|n| n.carts && !n.riding && !about.let_be.contains(&n.id) && !boarded.iter().any(|b| b.0 == n.id) && crate::physics::overlaps(&body(n), &wide)) {
                self.riders.push((n.id, None));
                about.after.boarded.push((n.id, self.id));
                taken = true;
            }
        }
        if !stopped {
            return;
        }
        let touch = Aabb { min: area.min.map(|v| v - 1.0e-7), max: area.max.map(|v| v + 1.0e-7) };
        let mut pushed = false;
        if self.kind == "minecart" {
            let mine = |n: &Near| self.riders.iter().any(|r| if n.player.is_some() { r.1 == n.player } else { r.0 == n.id });
            for n in about.round.iter().filter(|n| !mine(n) && (n.player.is_some() || !n.carts || n.riding || !self.riders.is_empty()) && crate::physics::overlaps(&body(n), &touch)) {
                pushed = true;
                // (Players are moved by their own games.)
                if n.player.is_none()
                    && !n.ridden
                    && !n.riding
                    && let Some(by) = shove((n.pos.0 - self.pos.0, n.pos.2 - self.pos.2))
                {
                    about.after.pushed.push((n.id, by));
                }
            }
        }
        for o in about.others.iter_mut().filter(|o| !o.is_boat() && crate::physics::overlaps(&o.area(SIZE), &touch)) {
            pushed = true;
            // (As fast as it came, though it has been stopped.)
            let now = std::mem::replace(&mut self.vel, fast);
            bump(o, self, true);
            self.vel = now;
        }
        if taken && !pushed {
            self.shift(shared, sub(to, self.pos), about);
        }
    }
}
