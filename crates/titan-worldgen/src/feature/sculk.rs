//! Sculk: the patches the deep dark is covered in. A patch starts from one
//! spot and sends out charges that creep over the stone, turning it to sculk,
//! leaving veins round the edges and now and then a sensor or a shrieker.

use std::collections::HashSet;

use serde_json::Value;

use super::growth::{Multiface, axis, opposite, shuffle, step};
use super::{Ctx, Region, Wg, tag_members};
use crate::density::Data;
use crate::surface::{AIR, Palette};

type Pos = (i32, i32, i32);

/// What a charge costs to grow a sensor or shrieker while the world is made.
const GROWTH_COST: i32 = 50;
const CHARGE_DECAY_RATE: i32 = 5;
const ADDITIONAL_DECAY_RATE: i32 = 10;
/// How far from where it started a charge may wander, squared.
const MAX_SPREAD_SQUARED: i32 = 144;
const MAX_CURSORS: usize = 32;

pub(super) struct SculkPatch {
    charge_count: i32,
    amount_per_charge: i32,
    spread_attempts: i32,
    growth_rounds: i32,
    spread_rounds: i32,
    vein: Multiface,
    sculk: u16,
    /// Dry and waterlogged.
    sensor: [u16; 2],
    shrieker: [u16; 2],
    /// What sculk may take over while the world is made.
    replaceable: HashSet<String>,
    /// What a vein must touch for a charge to prefer going there.
    substrate: HashSet<String>,
    /// The eighteen neighbours that are not corners, in the game's order.
    neighbours: Vec<Pos>,
}

pub(super) fn parse(data: &Data, config: &Value, palette: &mut Palette) -> Option<SculkPatch> {
    let int = |key: &str| config[key].as_i64().map(|v| v as i32);
    let (mut replaceable, mut substrate) = (HashSet::new(), HashSet::new());
    tag_members(data, "sculk_replaceable_world_gen", &mut replaceable);
    tag_members(data, "sculk_replaceable", &mut substrate);
    let mut neighbours = Vec::new();
    for z in -1..=1 {
        for y in -1..=1 {
            for x in -1..=1 {
                if (x == 0 || y == 0 || z == 0) && (x, y, z) != (0, 0, 0) {
                    neighbours.push((x, y, z));
                }
            }
        }
    }
    let wet = |palette: &mut Palette, name: &str| [false, true].map(|w| palette.id(&name.replace("{}", if w { "true" } else { "false" })));
    Some(SculkPatch {
        charge_count: int("charge_count")?,
        amount_per_charge: int("amount_per_charge")?,
        spread_attempts: int("spread_attempts")?,
        growth_rounds: int("growth_rounds")?,
        spread_rounds: int("spread_rounds")?,
        vein: Multiface::of("sculk_vein", palette),
        sculk: palette.id("sculk"),
        sensor: wet(palette, "sculk_sensor[power=0,sculk_sensor_phase=inactive,waterlogged={}]"),
        shrieker: wet(palette, "sculk_shrieker[can_summon=true,shrieking=false,waterlogged={}]"),
        replaceable,
        substrate,
        neighbours,
    })
}

/// One charge creeping through the sculk.
struct Cursor {
    pos: Pos,
    charge: i32,
    update_delay: i32,
    decay_delay: i32,
    /// The faces of the vein it last stood in, once it has stood in sculk.
    facings: Option<u8>,
}

/// How a block treats a charge standing in it.
#[derive(Clone, Copy, PartialEq)]
enum Behaviour {
    Sculk,
    Vein,
    Other,
}

struct Run<'a> {
    patch: &'a SculkPatch,
    ctx: &'a Ctx,
    region: &'a mut Region,
    random: &'a mut Wg,
    origin: Pos,
}

pub(super) fn place(patch: &SculkPatch, region: &mut Region, random: &mut Wg, origin: Pos, ctx: &Ctx) -> bool {
    let mut run = Run { patch, ctx, region, random, origin };
    if !run.can_spread_from(origin) {
        return false;
    }
    for round in 0..patch.spread_rounds + patch.growth_rounds {
        let mut cursors: Vec<Cursor> = Vec::new();
        for _ in 0..patch.charge_count {
            let mut charge = patch.amount_per_charge;
            while charge > 0 {
                let current = charge.min(1000);
                if cursors.len() < MAX_CURSORS {
                    cursors.push(Cursor { pos: origin, charge: current, update_delay: 0, decay_delay: 1, facings: None });
                }
                charge -= current;
            }
        }
        let spread_veins = round < patch.spread_rounds;
        for _ in 0..patch.spread_attempts {
            for cursor in &mut cursors {
                run.update(cursor, spread_veins);
            }
            cursors.retain(|c| c.charge > 0);
        }
    }
    true
}

impl Run<'_> {
    fn get(&self, pos: Pos) -> u16 {
        self.region.get(pos.0, pos.1, pos.2)
    }

    fn set(&mut self, pos: Pos, id: u16) {
        self.region.set(pos.0, pos.1, pos.2, id);
    }

    fn behaviour(&self, id: u16) -> Behaviour {
        if id == self.patch.sculk {
            Behaviour::Sculk
        } else if self.patch.vein.faces(id).is_some() {
            Behaviour::Vein
        } else {
            Behaviour::Other
        }
    }

    fn air_or_water(&self, id: u16) -> bool {
        id == AIR || self.ctx.name(id) == "water" && self.ctx.is_source(id)
    }

    fn can_spread_from(&self, origin: Pos) -> bool {
        let start = self.get(origin);
        if self.behaviour(start) != Behaviour::Other {
            return true;
        }
        self.air_or_water(start) && (0..6).any(|d| self.ctx.full_collision(self.get(step(origin, d))))
    }

    /// `MultifaceSpreader.spreadAll`: from every face of the block, toward every side.
    fn spread_all(&mut self, state: u16, pos: Pos, same_space_only: bool) -> bool {
        let vein = &self.patch.vein;
        let source_faces = vein.faces(state).map(|(mask, _)| mask);
        let mut spread = false;
        for from_face in 0..6 {
            if source_faces.is_some_and(|mask| mask & (1 << from_face) == 0) {
                continue;
            }
            for toward in 0..6 {
                if axis(toward) == axis(from_face) || source_faces.is_some_and(|mask| mask & (1 << toward) != 0) {
                    continue;
                }
                let candidates = [(pos, toward), (step(pos, toward), from_face), (step(step(pos, toward), from_face), opposite(toward))];
                let count = if same_space_only { 1 } else { 3 };
                let Some(&(target, face)) = candidates[..count].iter().find(|(target, face)| vein.can_spread_into(self.region, self.ctx, pos, *target, *face)) else {
                    continue;
                };
                let old = self.region.get(target.0, target.1, target.2);
                if let Some(new) = vein.state_for_placement(old, self.region, self.ctx, target, face) {
                    spread |= self.region.set(target.0, target.1, target.2, new);
                }
            }
        }
        spread
    }

    /// `SculkVeinBlock.regrow`: a vein put back on the faces a charge remembers.
    fn regrow(&mut self, pos: Pos, existing: u16, faces: u8) -> bool {
        let mask = (0..6).filter(|&d| faces & (1 << d) != 0 && self.ctx.face_full(self.get(step(pos, d)), opposite(d))).fold(0u8, |m, d| m | (1 << d));
        if mask == 0 {
            return false;
        }
        let state = self.patch.vein.state(mask, self.ctx.fluid_of(existing) != 0);
        self.set(pos, state);
        true
    }

    fn attempt_spread_vein(&mut self, behaviour: Behaviour, pos: Pos, state: u16, facings: Option<u8>) -> bool {
        if behaviour != Behaviour::Other {
            return self.spread_all(state, pos, false);
        }
        match facings {
            None => self.spread_all(state, pos, true),
            Some(0) => self.spread_all(state, pos, false),
            Some(faces) => (state == AIR || self.ctx.fluid_of(state) == 1) && self.regrow(pos, state, faces),
        }
    }

    /// A vein lets go of the sculk it was on, and goes if nothing holds it.
    fn discharge_vein(&mut self, state: u16, pos: Pos) {
        let Some((mut mask, waterlogged)) = self.patch.vein.faces(state) else { return };
        for d in 0..6 {
            if mask & (1 << d) != 0 && self.get(step(pos, d)) == self.patch.sculk {
                mask &= !(1 << d);
            }
        }
        let new = if mask != 0 {
            self.patch.vein.state(mask, waterlogged)
        } else if self.ctx.fluid_of(self.get(pos)) == 0 {
            AIR
        } else {
            self.ctx.water
        };
        self.set(pos, new);
    }

    fn discharged(&mut self, behaviour: Behaviour, state: u16, pos: Pos) {
        if behaviour == Behaviour::Vein {
            self.discharge_vein(state, pos);
        }
    }

    /// `SculkVeinBlock.attemptPlaceSculk`: the block a vein is on turns to sculk.
    fn place_sculk(&mut self, pos: Pos) -> bool {
        let state = self.get(pos);
        let mut order: Vec<usize> = (0..6).collect();
        shuffle(&mut order, self.random);
        for support in order {
            let support_pos = step(pos, support);
            if !self.patch.vein.has_face(state, support) || !self.patch.replaceable.contains(self.ctx.name(self.get(support_pos))) {
                continue;
            }
            self.set(support_pos, self.patch.sculk);
            self.spread_all(self.patch.sculk, support_pos, false);
            let skip = opposite(support);
            for d in 0..6 {
                let vein_pos = step(support_pos, d);
                let vein = self.get(vein_pos);
                if d != skip && self.patch.vein.faces(vein).is_some() {
                    self.discharge_vein(vein, vein_pos);
                }
            }
            return true;
        }
        false
    }

    /// `SculkBlock.canPlaceGrowth`: room above, and few sensors about.
    fn can_place_growth(&self, pos: Pos) -> bool {
        if !self.air_or_water(self.get((pos.0, pos.1 + 1, pos.2))) {
            return false;
        }
        let mut found = 0;
        for x in -4..=4 {
            for y in 0..=2 {
                for z in -4..=4 {
                    let id = self.get((pos.0 + x, pos.1 + y, pos.2 + z));
                    if id != AIR && matches!(self.ctx.name(id), "sculk_sensor" | "sculk_shrieker") {
                        found += 1;
                    }
                }
            }
        }
        found <= 2
    }

    fn use_charge(&mut self, behaviour: Behaviour, cursor: &Cursor, spread_veins: bool) -> i32 {
        let charge = cursor.charge;
        match behaviour {
            Behaviour::Other => if cursor.decay_delay > 0 { charge } else { 0 },
            Behaviour::Vein => {
                if spread_veins && self.place_sculk(cursor.pos) {
                    charge - 1
                } else if self.random.next_int_bounded(CHARGE_DECAY_RATE) == 0 {
                    charge / 2
                } else {
                    charge
                }
            }
            Behaviour::Sculk => {
                if charge == 0 || self.random.next_int_bounded(CHARGE_DECAY_RATE) != 0 {
                    return charge;
                }
                let pos = cursor.pos;
                let (dx, dy, dz) = (pos.0 - self.origin.0, pos.1 - self.origin.1, pos.2 - self.origin.2);
                let distance_squared = f64::from(dx) * f64::from(dx) + f64::from(dy) * f64::from(dy) + f64::from(dz) * f64::from(dz);
                let close = distance_squared < 1.0;
                if close || !self.can_place_growth(pos) {
                    if self.random.next_int_bounded(ADDITIONAL_DECAY_RATE) != 0 {
                        return charge;
                    }
                    if close {
                        return charge - 1;
                    }
                    let outer = distance_squared.sqrt() as f32 - 1.0;
                    let factor = (outer * outer / 529.0).min(1.0);
                    return charge - ((charge as f32 * factor * 0.5) as i32).max(1);
                }
                if self.random.next_int_bounded(GROWTH_COST) < charge {
                    let above = (pos.0, pos.1 + 1, pos.2);
                    let kinds = if self.random.next_int_bounded(11) == 0 { self.patch.shrieker } else { self.patch.sensor };
                    let wet = self.ctx.fluid_of(self.get(above)) != 0;
                    self.set(above, kinds[usize::from(wet)]);
                }
                (charge - GROWTH_COST).max(0)
            }
        }
    }

    /// Whether a charge can slip from one block to a diagonal neighbour.
    fn unobstructed(&self, from: Pos, to: Pos) -> bool {
        let delta = (to.0 - from.0, to.1 - from.1, to.2 - from.2);
        if delta.0.abs() + delta.1.abs() + delta.2.abs() == 1 {
            return true;
        }
        let open = |d: usize| !self.ctx.face_full(self.get(step(from, d)), opposite(d));
        let x = if delta.0 < 0 { 4 } else { 5 };
        let y = if delta.1 < 0 { 0 } else { 1 };
        let z = if delta.2 < 0 { 2 } else { 3 };
        if delta.0 == 0 {
            open(y) || open(z)
        } else if delta.1 == 0 {
            open(x) || open(z)
        } else {
            open(x) || open(y)
        }
    }

    fn has_substrate_access(&self, state: u16, pos: Pos) -> bool {
        let Some((mask, _)) = self.patch.vein.faces(state) else { return false };
        (0..6).any(|d| mask & (1 << d) != 0 && self.patch.substrate.contains(self.ctx.name(self.get(step(pos, d)))))
    }

    /// Where a charge goes next: the first neighbouring vein with fresh stone
    /// under it, or else the last sculk or vein looked at.
    fn movement_pos(&mut self, pos: Pos) -> Option<Pos> {
        let mut offsets = self.patch.neighbours.clone();
        shuffle(&mut offsets, self.random);
        let mut chosen = None;
        for offset in offsets {
            let neighbour = (pos.0 + offset.0, pos.1 + offset.1, pos.2 + offset.2);
            let (dx, dz) = (self.origin.0 - neighbour.0, self.origin.2 - neighbour.2);
            if dx * dx + dz * dz > MAX_SPREAD_SQUARED {
                continue;
            }
            let transferee = self.get(neighbour);
            if self.behaviour(transferee) == Behaviour::Other || !self.unobstructed(pos, neighbour) {
                continue;
            }
            chosen = Some(neighbour);
            if self.has_substrate_access(transferee, neighbour) {
                break;
            }
        }
        chosen
    }

    /// `ChargeCursor.update`.
    fn update(&mut self, cursor: &mut Cursor, spread_veins: bool) {
        if cursor.charge <= 0 {
            return;
        }
        if cursor.update_delay > 0 {
            cursor.update_delay -= 1;
            return;
        }
        let mut state = self.get(cursor.pos);
        let mut behaviour = self.behaviour(state);
        if spread_veins && self.attempt_spread_vein(behaviour, cursor.pos, state, cursor.facings) && behaviour != Behaviour::Sculk {
            state = self.get(cursor.pos);
            behaviour = self.behaviour(state);
        }
        cursor.charge = self.use_charge(behaviour, cursor, spread_veins);
        if cursor.charge <= 0 {
            self.discharged(behaviour, state, cursor.pos);
            return;
        }
        self.discharged_and_moved(cursor, behaviour, state);
    }

    fn discharged_and_moved(&mut self, cursor: &mut Cursor, behaviour: Behaviour, state: u16) {
        let Some(transfer) = self.movement_pos(cursor.pos) else {
            self.discharged(behaviour, state, cursor.pos);
            cursor.charge = 0;
            return;
        };
        self.discharged(behaviour, state, cursor.pos);
        cursor.pos = transfer;
        let now = self.get(transfer);
        if self.behaviour(now) != Behaviour::Other {
            cursor.facings = Some(self.patch.vein.faces(now).map_or(0, |(mask, _)| mask));
        }
        cursor.decay_delay = if behaviour == Behaviour::Other { (cursor.decay_delay - 1).max(0) } else { 1 };
        cursor.update_delay = 1;
    }
}
