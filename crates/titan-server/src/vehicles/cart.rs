//! How minecarts run (after `AbstractMinecart` and `OldMinecartBehavior`), and what those
//! with a furnace, TNT, a hopper or a command block in them do.

use titan_protocol::packets::play::{CartStep, DataEntry, EntityEvent, PlayerInput};
use uuid::Uuid;

use super::{After, Vehicle, is_rail};
use crate::nbt::Tag;
use crate::physics::{Aabb, World};
use crate::players::frame;
use crate::state::Shared;
use crate::things::{self, Fields, V3};

pub const SIZE: (f64, f64) = (0.98, 0.7);
/// Where the block shown in it, how high that sits, and whether its furnace burns are in its
/// entity data (a command block's command is where the last is).
const SHOWN: u8 = 11;
const OFFSET: u8 = 12;
const OWN: u8 = 13;
/// The number of a text with looks among the game's data types.
const COMPONENT: i32 = 5;
const USUAL_OFFSET: i32 = 6;

type Step = (i32, i32, i32);

pub struct Running {
    /// It is turned about.
    pub(super) flipped: bool,
    /// With the minecart experiment on: whether it has run at all, and was on rails last; the
    /// way it went this tick, for players to be told, and the detector rails on it.
    pub(super) begun: bool,
    pub(super) on_rails: bool,
    pub(super) steps: Vec<CartStep>,
    pub(super) crossed: Vec<Step>,
    /// On rails that push or work it, so never at rest.
    pub keen: bool,
    /// A block shown in it other than its own, and how high.
    shown: Option<u16>,
    offset: i32,
    /// A hopper switched off by an activator rail.
    pub off: bool,
    /// Ticks until its TNT goes off (-1: it is not lit), how hard, and who lit it.
    pub(super) fuse: i32,
    power: (f32, f32),
    lit_by: Option<(Uuid, i32)>,
    /// How long its furnace still burns, and which way that pushes.
    pub(super) fuel: i32,
    push: (f64, f64),
    /// A command block's command, how it went, and when.
    command: String,
    pub success: i32,
    ran: i64,
    /// What a spawner or command block has besides, as it was given.
    pub(super) own: Fields,
}

impl Default for Running {
    fn default() -> Self {
        Self { flipped: false, begun: false, on_rails: false, steps: Vec::new(), crossed: Vec::new(), keen: false, shown: None, offset: USUAL_OFFSET, off: false, fuse: -1, power: (4.0, 1.0), lit_by: None, fuel: 0, push: (0.0, 0.0), command: String::new(), success: 0, ran: 0, own: Vec::new() }
    }
}

/// The two ends of a rail of this shape, as steps out of its block.
pub(super) fn exits(shape: &str) -> (Step, Step) {
    const N: Step = (0, 0, -1);
    const S: Step = (0, 0, 1);
    const E: Step = (1, 0, 0);
    const W: Step = (-1, 0, 0);
    let low = |s: Step| (s.0, -1, s.2);
    match shape {
        "east_west" => (W, E),
        "ascending_east" => (low(W), E),
        "ascending_west" => (W, low(E)),
        "ascending_north" => (N, low(S)),
        "ascending_south" => (low(N), S),
        "south_east" => (S, E),
        "south_west" => (S, W),
        "north_west" => (N, W),
        "north_east" => (N, E),
        _ => (N, S),
    }
}

/// The rail in a block: its state and shape.
pub(super) fn rail(shared: &Shared, (x, y, z): Step) -> Option<(u16, &'static str)> {
    let blocks = shared.world.blocks();
    let state = shared.world.block_at_resident(x, y, z).filter(|s| is_rail(blocks.name_of(*s)))?;
    Some((state, blocks.property(state, "shape")?))
}

/// The spot on the track nearest a place (`getPos`).
fn on_track(shared: &Shared, (x, y, z): V3) -> Option<V3> {
    let (cx, mut cy, cz) = (x.floor() as i32, y.floor() as i32, z.floor() as i32);
    if rail(shared, (cx, cy - 1, cz)).is_some() {
        cy -= 1;
    }
    let (_, shape) = rail(shared, (cx, cy, cz))?;
    let (a, b) = exits(shape);
    let end = |s: Step| (f64::from(cx) + 0.5 + f64::from(s.0) * 0.5, f64::from(cy) + 0.0625 + f64::from(s.1) * 0.5, f64::from(cz) + 0.5 + f64::from(s.2) * 0.5);
    let (p, q) = (end(a), end(b));
    let d = (q.0 - p.0, (q.1 - p.1) * 2.0, q.2 - p.2);
    let t = along(d, (x, z), p, (cx, cz));
    let rise = if d.1 < 0.0 { 1.0 } else if d.1 > 0.0 { 0.5 } else { 0.0 };
    Some((p.0 + d.0 * t, p.1 + d.1 * t + rise, p.2 + d.2 * t))
}

/// How far along a rail from its one end to the other a place is.
fn along(d: V3, (x, z): (f64, f64), from: V3, cell: (i32, i32)) -> f64 {
    if d.0 == 0.0 {
        z - f64::from(cell.1)
    } else if d.2 == 0.0 {
        x - f64::from(cell.0)
    } else {
        ((x - from.0) * d.0 + (z - from.2) * d.2) * 2.0
    }
}

impl Vehicle {
    /// Its tick.
    pub(super) fn run(&mut self, shared: &Shared, solid: &[Aabb], now: i64, after: &mut After) {
        let start = self.pos;
        let turned = self.rot.0;
        if !self.floats() {
            self.vel.1 -= if self.wet { 0.005 } else { 0.04 };
        }
        let mut cell = self.cell();
        if rail(shared, (cell.0, cell.1 - 1, cell.2)).is_some() {
            cell.1 -= 1;
        }
        let found = rail(shared, cell);
        let name = found.map_or("", |(state, _)| shared.world.blocks().name_of(state));
        self.cart.keen = matches!(name, "powered_rail" | "activator_rail") || self.kind == "furnace_minecart" && self.cart.fuel > 0 || self.cart.fuse >= 0;
        let mut landed = None;
        if let Some((state, shape)) = found {
            let powered = shared.world.blocks().property(state, "powered") == Some("true");
            self.follow(shared, cell, shape, (name == "powered_rail").then_some(powered), solid);
            if name == "activator_rail" {
                self.activated(shared, powered, now, after);
            }
        } else {
            let most = self.top_speed();
            self.vel = (self.vel.0.clamp(-most, most), self.vel.1, self.vel.2.clamp(-most, most));
            if self.on_ground {
                self.vel = (self.vel.0 * 0.5, self.vel.1 * 0.5, self.vel.2 * 0.5);
            }
            landed = self.slide_among(shared, SIZE, 0.0, solid);
            self.bubbled(shared);
            if !self.on_ground {
                self.vel = (self.vel.0 * 0.95, self.vel.1 * 0.95, self.vel.2 * 0.95);
            }
        }
        // It looks the way it goes.
        let went = (start.0 - self.pos.0, start.2 - self.pos.2);
        if went.0 * went.0 + went.1 * went.1 > 0.001 {
            self.rot.0 = went.1.atan2(went.0).to_degrees() as f32 + if self.cart.flipped { 180.0 } else { 0.0 };
        }
        let change = crate::script::wrap(self.rot.0 - turned);
        if !(-170.0..170.0).contains(&change) {
            self.rot.0 += 180.0;
            self.cart.flipped = !self.cart.flipped;
        }
        self.rot.0 %= 360.0;
        self.settled(shared, landed, after);
    }

    /// What is left of its tick once it has moved: `landed` is how far it fell, if it came down.
    pub(super) fn settled(&mut self, shared: &Shared, landed: Option<f64>, after: &mut After) {
        // Water and lava round it.
        let (depths, push) = (World { shared, on_lava: false }).current(&self.area(SIZE), self.vel);
        (self.wet, self.boiling) = (depths.0 > 0.0, depths.1 > 0.0);
        self.vel = (self.vel.0 + push.0, self.vel.1 + push.1, self.vel.2 + push.2);
        match self.kind {
            "furnace_minecart" => self.burn(shared),
            "tnt_minecart" => self.fizz(shared, landed, after),
            _ => {}
        }
    }

    fn top_speed(&self) -> f64 {
        let most = if self.wet { 0.2 } else { 0.4 };
        match self.kind {
            "furnace_minecart" if self.wet => most * 0.75,
            "furnace_minecart" => most * 0.5,
            _ => most,
        }
    }

    /// The way its rider wants to go.
    pub(super) fn wish(&self, shared: &Shared) -> Option<(f64, f64)> {
        let who = self.driver().filter(|_| self.keys != 0)?;
        let way = |more: u8, less: u8| f64::from(u8::from(self.keys & more != 0)) - f64::from(u8::from(self.keys & less != 0));
        let (side, ahead) = (way(PlayerInput::LEFT, PlayerInput::RIGHT), way(PlayerInput::FORWARD, PlayerInput::BACKWARD));
        let long = side.hypot(ahead);
        if long == 0.0 {
            return None;
        }
        let k = 1.0 / long.max(1.0);
        let (sin, cos) = f64::from(shared.players.yaw_of(who)).to_radians().sin_cos();
        Some(((side * cos - ahead * sin) * k, (ahead * cos + side * sin) * k))
    }

    /// Along the track (`moveAlongTrack`). `power` says of a powered rail whether it has any.
    fn follow(&mut self, shared: &Shared, cell: (i32, i32, i32), shape: &str, power: Option<bool>, solid: &[Aabb]) {
        self.fall = 0.0;
        let before = on_track(shared, self.pos);
        let (cx, cy, cz) = cell;
        let mut halts = power == Some(false);
        // Down a slope it speeds up.
        let slide = if self.wet { 0.0078125 * 0.2 } else { 0.0078125 };
        let mut y = f64::from(cy);
        match shape {
            "ascending_east" => self.vel.0 -= slide,
            "ascending_west" => self.vel.0 += slide,
            "ascending_north" => self.vel.2 += slide,
            "ascending_south" => self.vel.2 -= slide,
            _ => {}
        }
        if shape.starts_with("ascending") {
            y += 1.0;
        }
        let (a, b) = exits(shape);
        let mut d = (f64::from(b.0 - a.0), f64::from(b.2 - a.2));
        let length = d.0.hypot(d.1);
        if self.vel.0 * d.0 + self.vel.2 * d.1 < 0.0 {
            d = (-d.0, -d.1);
        }
        let speed = self.vel.0.hypot(self.vel.2).min(2.0);
        (self.vel.0, self.vel.2) = (speed * d.0 / length, speed * d.1 / length);
        // A rider walking sets a slow cart going.
        if self.vel.0 * self.vel.0 + self.vel.2 * self.vel.2 < 0.01 {
            if let Some((x, z)) = self.wish(shared) {
                self.vel.0 += x * 0.001;
                self.vel.2 += z * 0.001;
                halts = false;
            }
        }
        if halts {
            let k = if self.vel.0.hypot(self.vel.2) < 0.03 { 0.0 } else { 0.5 };
            self.vel = (self.vel.0 * k, 0.0, self.vel.2 * k);
        }
        // Onto the line between the rail's ends, and along it.
        let end = |s: Step| (f64::from(cx) + 0.5 + f64::from(s.0) * 0.5, 0.0, f64::from(cz) + 0.5 + f64::from(s.2) * 0.5);
        let (p, q) = (end(a), end(b));
        let line = (q.0 - p.0, 0.0, q.2 - p.2);
        let t = along(line, (self.pos.0, self.pos.2), p, (cx, cz));
        self.pos = (p.0 + line.0 * t, y, p.2 + line.2 * t);
        let (scale, most) = (if self.riders.is_empty() { 1.0 } else { 0.75 }, self.top_speed());
        let want = [(self.vel.0 * scale).clamp(-most, most), 0.0, (self.vel.2 * scale).clamp(-most, most)];
        let done = crate::physics::collide_among(&World { shared, on_lava: false }, &self.area(SIZE), want, false, 0.0, solid);
        self.pos = (self.pos.0 + done[0], self.pos.1 + done[1], self.pos.2 + done[2]);
        let hit = [(want[0] - done[0]).abs() > 1.0e-5, (want[2] - done[2]).abs() > 1.0e-5];
        self.bumped = hit[0] || hit[1];
        self.on_ground = false;
        if hit[0] {
            self.vel.0 = 0.0;
        }
        if hit[1] {
            self.vel.2 = 0.0;
        }
        // Over the end of a slope it goes up or down a block.
        let here = |v: &Self| (v.pos.0.floor() as i32 - cx, v.pos.2.floor() as i32 - cz);
        if let Some(s) = [a, b].into_iter().find(|s| s.1 != 0 && here(self) == (s.0, s.2)) {
            self.pos.1 += f64::from(s.1);
        }
        self.wear_off(0.96);
        let on = on_track(shared, self.pos);
        if let (Some(from), Some(to)) = (before, on) {
            let gain = (from.1 - to.1) * 0.05;
            let speed = self.vel.0.hypot(self.vel.2);
            if speed > 0.0 {
                let k = (speed + gain) / speed;
                (self.vel.0, self.vel.2) = (self.vel.0 * k, self.vel.2 * k);
            }
            self.pos.1 = to.1;
        }
        let out = here(self);
        if out != (0, 0) {
            let speed = self.vel.0.hypot(self.vel.2);
            (self.vel.0, self.vel.2) = (speed * f64::from(out.0), speed * f64::from(out.1));
        }
        if power == Some(true) {
            let speed = self.vel.0.hypot(self.vel.2);
            if speed > 0.01 {
                self.vel.0 += self.vel.0 / speed * 0.06;
                self.vel.2 += self.vel.2 / speed * 0.06;
            } else {
                // Standing against something solid, it is pushed away from it.
                let wall = |x: i32, z: i32| crate::redstone::conducts(shared, (cx + x, cy, cz + z));
                match shape {
                    "east_west" if wall(-1, 0) => self.vel.0 = 0.02,
                    "east_west" if wall(1, 0) => self.vel.0 = -0.02,
                    "north_south" if wall(0, -1) => self.vel.2 = 0.02,
                    "north_south" if wall(0, 1) => self.vel.2 = -0.02,
                    _ => {}
                }
            }
        }
    }

    /// It slows a little: more (to `empty` of its speed) with nobody in it (`applyNaturalSlowdown`).
    pub(super) fn wear_off(&mut self, empty: f64) {
        if self.kind == "furnace_minecart" {
            let (px, pz) = self.cart.push;
            if px * px + pz * pz > 1.0e-7 {
                // The push turns the way it is going.
                let (vx, vz) = (self.vel.0, self.vel.2);
                let v2 = vx * vx + vz * vz;
                if px * px + pz * pz > 1.0e-4 && v2 > 0.001 {
                    let on = (px * vx + pz * vz) / v2;
                    let (x, z) = (vx * on, vz * on);
                    let long = x.hypot(z);
                    let k = if long < 1.0e-5 { 0.0 } else { px.hypot(pz) / long };
                    self.cart.push = (x * k, z * k);
                }
                let wet = if self.wet { 0.1 } else { 1.0 };
                (self.vel.0, self.vel.2) = ((vx * 0.8 + self.cart.push.0) * wet, (vz * 0.8 + self.cart.push.1) * wet);
            } else {
                (self.vel.0, self.vel.2) = (self.vel.0 * 0.98, self.vel.2 * 0.98);
            }
        }
        let k = if self.riders.is_empty() { empty } else { 0.997 } * if self.wet { 0.95 } else { 1.0 };
        self.vel = (self.vel.0 * k, 0.0, self.vel.2 * k);
    }

    /// Over an activator rail.
    pub(super) fn activated(&mut self, shared: &Shared, powered: bool, now: i64, after: &mut After) {
        match self.kind {
            "hopper_minecart" => self.cart.off = powered,
            "minecart" if powered => {
                if !self.riders.is_empty() {
                    after.ejects.push(self.id);
                }
                if self.hurt == 0 {
                    (self.dir, self.hurt, self.damage) = (-self.dir, 10, 50.0);
                    self.tell_hurt(shared);
                }
            }
            "tnt_minecart" if powered && self.cart.fuse < 0 => self.light(shared, None, None),
            "command_block_minecart" if powered && now - self.cart.ran >= 4 => {
                self.cart.ran = now;
                after.commands.push((self.id, self.pos, self.rot.0, self.cart.command.clone()));
            }
            _ => {}
        }
    }

    // ---- a command block ----

    /// Sets the command it runs, from the screen their game opens for it.
    pub(super) fn command(&mut self, shared: &Shared, command: &str, track: bool) {
        self.cart.command = command.to_owned();
        crate::script::snbt::put(&mut self.cart.own, "TrackOutput", Tag::Byte(i8::from(track)));
        if !track {
            self.cart.own.retain(|(k, _)| k != "LastOutput");
        }
        self.show_command(shared);
    }

    /// What its command came to: how often it worked, and what it had to say.
    pub(super) fn commanded(&mut self, shared: &Shared, success: i32, said: Option<Tag>) {
        self.cart.success = success;
        let tracks = self.cart.own.iter().find(|(k, _)| k == "TrackOutput").is_none_or(|(_, v)| v.as_int() != Some(0));
        if let Some(said) = said.filter(|_| tracks) {
            crate::script::snbt::put(&mut self.cart.own, "LastOutput", said);
            self.show_command(shared);
        }
    }

    fn show_command(&self, shared: &Shared) {
        let mut out = Vec::new();
        self.looks_running(&mut out);
        if self.cart.command.is_empty() {
            out.push(DataEntry::Raw(OWN, things::serial::TEXT, vec![0]));
        }
        self.tell_data(shared, out);
    }

    // ---- a furnace ----

    fn burn(&mut self, shared: &Shared) {
        let burning = self.cart.fuel > 0;
        self.cart.fuel = (self.cart.fuel - 1).max(0);
        if self.cart.fuel == 0 {
            self.cart.push = (0.0, 0.0);
            if burning {
                self.show_block(shared);
            }
        }
    }

    /// Somebody at `from` puts coal in, and it goes away from them. Whether it took it.
    pub(super) fn stoke(&mut self, from: V3, held: Option<&str>) -> bool {
        if !matches!(held, Some("coal" | "charcoal")) || self.cart.fuel + 3600 > 32000 {
            return false;
        }
        self.cart.fuel += 3600;
        self.cart.push = (self.pos.0 - from.0, self.pos.2 - from.2);
        self.stir();
        true
    }

    /// Shows everyone its furnace lit or out.
    pub(super) fn show_block(&self, shared: &Shared) {
        let mut out = Vec::new();
        self.looks_running(&mut out);
        if self.kind == "furnace_minecart" && self.cart.fuel == 0 {
            out.push(DataEntry::Bool(OWN, false));
        }
        self.tell_data(shared, out);
    }

    // ---- TNT ----

    pub(super) fn light(&mut self, shared: &Shared, by: Option<(Uuid, i32)>, fuse: Option<i32>) {
        if self.cart.fuse >= 0 || !shared.rules.on(crate::gamerules::rule::TNT_EXPLODES) {
            return;
        }
        self.cart.fuse = fuse.unwrap_or(80);
        self.cart.lit_by = self.cart.lit_by.or(by);
        self.stir();
        shared.players.broadcast(frame(&EntityEvent { entity_id: self.id, event: 70 }));
        if !self.flag("Silent") {
            crate::sounds::play(shared, "entity.tnt.primed", titan_protocol::packets::play::sound_source::BLOCKS, self.pos, 1.0, 1.0);
        }
    }

    fn fizz(&mut self, shared: &Shared, landed: Option<f64>, after: &mut After) {
        let speed2 = self.vel.0 * self.vel.0 + self.vel.2 * self.vel.2;
        let mut force = None;
        if self.cart.fuse > 0 {
            self.cart.fuse -= 1;
        } else if self.cart.fuse == 0 {
            force = Some(speed2);
        }
        if self.bumped && speed2 >= 0.01 {
            force = Some(speed2);
        }
        if let Some(far) = landed.filter(|f| *f >= 3.0) {
            force = Some((far / 10.0).powi(2));
        }
        let Some(force) = force else { return };
        match self.goes_off(shared, force) {
            Some(power) => after.booms.push((self.id, self.pos, power, self.cart.lit_by)),
            None if self.cart.fuse >= 0 => after.lost.push(self.id),
            None => {}
        }
    }

    /// How hard it goes off, if it may; the faster it went the harder.
    pub(super) fn goes_off(&self, shared: &Shared, speed2: f64) -> Option<f32> {
        shared.rules.on(crate::gamerules::rule::TNT_EXPLODES).then(|| (f64::from(self.cart.power.0) + f64::from(self.cart.power.1) * shared.drops.roll() * 1.5 * speed2.sqrt().min(5.0)) as f32)
    }

    // ---- showing and keeping ----

    pub(super) fn looks_running(&self, out: &mut Vec<DataEntry>) {
        if let Some(state) = self.cart.shown {
            out.push(DataEntry::OptionalBlock(SHOWN, Some(state)));
        }
        if self.cart.offset != USUAL_OFFSET {
            out.push(DataEntry::Int(OFFSET, self.cart.offset));
        }
        if self.kind == "furnace_minecart" && self.cart.fuel > 0 {
            out.push(DataEntry::Bool(OWN, true));
        }
        if self.kind == "command_block_minecart" && !self.cart.command.is_empty() {
            let mut text = Vec::new();
            titan_protocol::WriteExt::write_string(&mut text, &self.cart.command);
            out.push(DataEntry::Raw(OWN, things::serial::TEXT, text));
            let said = self.cart.own.iter().find(|(k, _)| k == "LastOutput").map_or_else(|| Tag::String(String::new()), |(_, v)| v.clone());
            out.push(DataEntry::Raw(OWN + 1, COMPONENT, crate::nbt::write_network(&said)));
        }
    }

    pub(super) fn write_cart(&self, f: &mut Fields) {
        let mut put = |k: &str, v: Tag| f.push((k.to_owned(), v));
        let c = &self.cart;
        put("FlippedRotation", Tag::Byte(i8::from(c.flipped)));
        put("HasTicked", Tag::Byte(1));
        if let Some(state) = c.shown {
            put("DisplayState", crate::anvil::States::get().entry(state));
        }
        if c.offset != USUAL_OFFSET {
            put("DisplayOffset", Tag::Int(c.offset));
        }
        match self.kind {
            "hopper_minecart" => put("Enabled", Tag::Byte(i8::from(!c.off))),
            "tnt_minecart" => {
                put("fuse", Tag::Int(c.fuse));
                if c.power.0 != 4.0 {
                    put("explosion_power", Tag::Float(c.power.0));
                }
                if c.power.1 != 1.0 {
                    put("explosion_speed_factor", Tag::Float(c.power.1));
                }
            }
            "furnace_minecart" => {
                put("PushX", Tag::Double(c.push.0));
                put("PushZ", Tag::Double(c.push.1));
                put("Fuel", Tag::Short(c.fuel as i16));
            }
            "command_block_minecart" => {
                put("Command", Tag::String(c.command.clone()));
                put("SuccessCount", Tag::Int(c.success));
            }
            _ => {}
        }
        f.extend(c.own.iter().cloned());
    }

    pub(super) fn read_cart(&mut self, t: &Tag) {
        let c = &mut self.cart;
        (c.flipped, c.begun) = (things::yes(t, "FlippedRotation"), true);
        c.shown = t.get("DisplayState").map(|b| crate::anvil::States::get().lookup(b));
        c.offset = things::int(t, "DisplayOffset").unwrap_or(USUAL_OFFSET);
        c.off = things::double(t, "Enabled") == Some(0.0);
        c.fuse = things::int(t, "fuse").unwrap_or(-1);
        let part = |k: &str, usual: f64| things::double(t, k).unwrap_or(usual).clamp(0.0, 128.0) as f32;
        c.power = (part("explosion_power", 4.0), part("explosion_speed_factor", 1.0));
        c.push = (things::double(t, "PushX").unwrap_or(0.0), things::double(t, "PushZ").unwrap_or(0.0));
        c.fuel = things::int(t, "Fuel").unwrap_or(0);
        c.command = t.get("Command").and_then(Tag::as_str).unwrap_or_default().to_owned();
        c.success = things::int(t, "SuccessCount").unwrap_or(0);
        let kept: &[&str] = match self.kind {
            "spawner_minecart" => &["SpawnData", "SpawnPotentials", "Delay", "MinSpawnDelay", "MaxSpawnDelay", "SpawnCount", "MaxNearbyEntities", "RequiredPlayerRange", "SpawnRange"],
            "command_block_minecart" => &["TrackOutput", "LastOutput", "UpdateLastExecution", "LastExecution"],
            _ => &[],
        };
        c.own = kept.iter().filter_map(|k| Some(((*k).to_owned(), t.get(k)?.clone()))).collect();
    }
}

/// `this` cart is pushed by `other`, which ran into it (`pushOtherMinecart`); `new` with the
/// minecart experiment on.
pub fn bump(this: &mut Vehicle, other: &mut Vehicle, new: bool) {
    let d = (other.pos.0 - this.pos.0, other.pos.2 - this.pos.2);
    let far = d.0.hypot(d.1);
    if far * far < 1.0e-4 {
        return;
    }
    // Only one ahead or behind it, not one passing by.
    let (sin, cos) = f64::from(this.rot.0).to_radians().sin_cos();
    if !new && ((d.0 * cos + d.1 * sin) / far).abs() < 0.8 {
        return;
    }
    let k = (1.0 / far).min(1.0) * 0.05 / far;
    let (x, z) = (d.0 * k, d.1 * k);
    let (a, b) = ((this.vel.0, this.vel.2), (other.vel.0, other.vel.2));
    let set = |v: &mut Vehicle, to: (f64, f64)| {
        (v.vel.0, v.vel.2) = to;
        if to.0.abs() + to.1.abs() > 1.0e-4 {
            v.stir();
        }
    };
    match (this.kind == "furnace_minecart", other.kind == "furnace_minecart") {
        (false, true) => {
            set(this, (a.0 * 0.2 + b.0 - x, a.1 * 0.2 + b.1 - z));
            set(other, (b.0 * 0.95, b.1 * 0.95));
        }
        (true, false) => {
            set(other, (b.0 * 0.2 + a.0 + x, b.1 * 0.2 + a.1 + z));
            set(this, (a.0 * 0.95, a.1 * 0.95));
        }
        _ => {
            let mean = ((a.0 + b.0) / 2.0, (a.1 + b.1) / 2.0);
            set(this, (a.0 * 0.2 + mean.0 - x, a.1 * 0.2 + mean.1 - z));
            set(other, (b.0 * 0.2 + mean.0 + x, b.1 * 0.2 + mean.1 + z));
        }
    }
}

/// Where somebody who gets out stands: beside the track first, then behind and ahead.
pub(super) fn step_off(shared: &Shared, pos: V3, size: (f64, f64), yaw: f32) -> V3 {
    // The way it goes is a quarter turn from the way it looks.
    let (ahead, side) = if (yaw.rem_euclid(180.0) - 90.0).abs() < 45.0 { ((0, 1), (1, 0)) } else { ((1, 0), (0, 1)) };
    let cell = (pos.0.floor() as i32, pos.1.floor() as i32, pos.2.floor() as i32);
    let steps = [(0, 1), (0, -1), (-1, 1), (-1, -1), (1, 1), (1, -1), (-1, 0), (1, 0)];
    for height in [1.8, 1.5, 0.6] {
        for dy in [0, 1, -1] {
            for (a, s) in steps {
                let c = (cell.0 + ahead.0 * a + side.0 * s, cell.1 + dy, cell.2 + ahead.1 * a + side.1 * s);
                if let Some(up) = super::boat::floor_at(shared, c) {
                    let spot = (f64::from(c.0) + 0.5, f64::from(c.1) + up, f64::from(c.2) + 0.5);
                    if super::boat::fits(shared, spot, height) {
                        return spot;
                    }
                }
            }
        }
    }
    (pos.0, pos.1 + size.1, pos.2)
}
