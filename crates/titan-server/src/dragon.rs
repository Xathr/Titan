//! The fight with the ender dragon, in the end.
//!
//! When a player first comes to the end the dragon rises over the main island
//! and the crystals light on top of the obsidian spikes. The dragon circles
//! the island, now and then swoops at a player, and lands on the exit portal
//! for a while; a crystal near it heals it. Hitting any part of it hurts it
//! (the head most), and a crystal that is hit blows up. Once it dies the exit
//! portal opens, the dragon egg is left on top of it, an end gateway forms,
//! and everyone in the end is given its experience. Whether it has been beaten
//! is kept in `dragon.txt` of the end's folder.

use std::path::PathBuf;
use std::sync::Mutex;

use titan_protocol::packets::play::{BossChange, BossEvent, DataEntry, DamageEvent, EntityEvent, EntityPositionSync, HurtAnimation, RemoveEntities, SetEntityData, SpawnMob, SpawnObject};
use uuid::Uuid;

use crate::players::frame;
use crate::state::Shared;

const DRAGON_TYPE: i32 = 44;
const CRYSTAL_TYPE: i32 = 46;
/// Where a living creature's health is in its entity data, and the dragon's phase.
const HEALTH: u8 = 9;
const PHASE: u8 = 16;
/// The dragon's phases as the client draws them.
const PHASE_CIRCLING: i32 = 0;
const PHASE_STRAFING: i32 = 1;
const PHASE_PERCHED: i32 = 6;
const PHASE_DYING: i32 = 9;
const MAX_HEALTH: f32 = 200.0;
/// The boss bar's id: one fight, one bar.
const BAR: Uuid = Uuid::from_u128(0xD7A6_0000_0000_4000_8000_0000_0000_0001);
/// How long the dragon takes to die, in ticks.
const DEATH_TICKS: u32 = 200;
/// Its parts (head, neck, body, tail, wings) have the ids after its own.
const PARTS: i32 = 8;

#[derive(Clone, Copy, PartialEq)]
enum Phase {
    Circling,
    Strafing(Uuid),
    Perched,
    Dying,
}

struct Dragon {
    id: i32,
    uuid: Uuid,
    pos: (f64, f64, f64),
    yaw: f32,
    health: f32,
    phase: Phase,
    /// Ticks left in the phase.
    timer: u32,
    /// Where it is on its circle, in radians.
    angle: f64,
    /// Ticks until it may hit again.
    cooldown: u32,
}

struct Crystal {
    id: i32,
    uuid: Uuid,
    pos: (f64, f64, f64),
}

#[derive(Default)]
struct State {
    loaded: bool,
    killed: bool,
    /// How many gateways the dragon's deaths have opened.
    gateways: u32,
    dragon: Option<Dragon>,
    crystals: Vec<Crystal>,
    rng: u64,
    /// Ticks until a dragon called back by four crystals rises.
    respawn: u32,
}

#[derive(Default)]
pub struct Fight {
    state: Mutex<State>,
    file: Mutex<Option<PathBuf>>,
}

impl Fight {
    fn state(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Where the fight is kept (the end's folder of the world).
    pub fn set_folder(&self, dir: PathBuf) {
        *self.file.lock().unwrap_or_else(|e| e.into_inner()) = Some(dir.join("dragon.txt"));
    }

    /// Whether the dragon has been beaten (so the exit portal is open).
    pub fn beaten(&self) -> bool {
        let mut state = self.state();
        self.load(&mut state);
        state.killed
    }

    fn load(&self, state: &mut State) {
        if state.loaded {
            return;
        }
        state.loaded = true;
        state.rng = if cfg!(test) { 7 } else { std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(7, |d| d.as_nanos() as u64) | 1 };
        let Some(file) = self.file.lock().unwrap_or_else(|e| e.into_inner()).clone() else { return };
        let Ok(text) = std::fs::read_to_string(file) else { return };
        for line in text.lines() {
            match line.split_once('=').map(|(k, v)| (k.trim(), v.trim())) {
                Some(("killed", v)) => state.killed = v == "true",
                Some(("gateways", v)) => state.gateways = v.parse().unwrap_or(0),
                _ => {}
            }
        }
    }

    fn save(&self, state: &State) {
        let Some(file) = self.file.lock().unwrap_or_else(|e| e.into_inner()).clone() else { return };
        if let Err(err) = std::fs::write(file, format!("killed = {}\ngateways = {}\n", state.killed, state.gateways)) {
            tracing::warn!(%err, "could not save the dragon fight");
        }
    }

    /// What a player arriving in the end is shown: the dragon, its bar and the crystals.
    pub fn join_packets(&self, out: &mut Vec<u8>) -> Result<(), titan_protocol::ProtocolError> {
        let state = self.state();
        if let Some(d) = &state.dragon {
            titan_protocol::encode_typed(out, &SpawnMob { entity_id: d.id, uuid: d.uuid, kind: DRAGON_TYPE, x: d.pos.0, y: d.pos.1, z: d.pos.2, yaw: d.yaw })?;
            titan_protocol::encode_typed(out, &SetEntityData { entity_id: d.id, entries: vec![DataEntry::Float(HEALTH, d.health), DataEntry::Int(PHASE, phase_number(d.phase))] })?;
            titan_protocol::encode_typed(out, &bar_add(d.health))?;
        }
        for c in &state.crystals {
            titan_protocol::encode_typed(out, &crystal_spawn(c))?;
        }
        Ok(())
    }

    /// The bar is taken down for a player leaving the end.
    pub fn leave_packet() -> BossEvent {
        BossEvent { id: BAR, change: BossChange::Remove }
    }

    /// An end crystal put on obsidian or bedrock (with room over it). In the
    /// end, four on the rim of the exit portal, one each side, call the
    /// dragon back once it has been beaten. Returns whether it was put down.
    pub fn place_crystal(&self, shared: &Shared, on: (i32, i32, i32)) -> bool {
        let blocks = shared.world.blocks();
        let name = |p: (i32, i32, i32)| shared.world.block_at(p.0, p.1, p.2).map_or("", |s| blocks.name_of(s));
        if !matches!(name(on), "obsidian" | "bedrock") || !matches!(name((on.0, on.1 + 1, on.2)), "air" | "cave_air") || !matches!(name((on.0, on.1 + 2, on.2)), "air" | "cave_air") {
            return false;
        }
        let pos = (f64::from(on.0) + 0.5, f64::from(on.1 + 1), f64::from(on.2) + 0.5);
        let mut state = self.state();
        self.load(&mut state);
        if state.crystals.iter().any(|c| (c.pos.0 - pos.0).abs() < 1.0 && (c.pos.1 - pos.1).abs() < 1.0 && (c.pos.2 - pos.2).abs() < 1.0) {
            return false;
        }
        let c = Crystal { id: shared.next_entity_id(), uuid: Uuid::new_v4(), pos };
        shared.players.broadcast(frame(&crystal_spawn(&c)));
        state.crystals.push(c);
        if shared.dim == 2 && state.killed && state.dragon.is_none() && state.respawn == 0 {
            if let Some(top) = podium_top(shared) {
                let rim = f64::from(top - 3 + 1);
                let on_side = |dx: f64, dz: f64| state.crystals.iter().any(|c| (c.pos.1 - rim).abs() < 0.5 && (c.pos.0 - 0.5 - dx * 3.0).abs() < 1.6 && (c.pos.2 - 0.5 - dz * 3.0).abs() < 1.6);
                if on_side(1.0, 0.0) && on_side(-1.0, 0.0) && on_side(0.0, 1.0) && on_side(0.0, -1.0) {
                    // Called back: in ten seconds the crystals go, the way home shuts and the dragon rises.
                    state.respawn = 200;
                }
            }
        }
        true
    }

    /// One tick of the fight (in the end only).
    pub fn tick(&self, shared: &Shared, ticks: i64) {
        if shared.dim != 2 {
            return;
        }
        let players = shared.players.positions();
        let mut state = self.state();
        self.load(&mut state);
        if players.is_empty() {
            return;
        }
        if state.respawn > 0 {
            state.respawn -= 1;
            if state.respawn == 0 {
                let gone: Vec<i32> = state.crystals.drain(..).map(|c| c.id).collect();
                shared.players.broadcast(frame(&RemoveEntities { entity_ids: gone }));
                if let Some(top) = podium_top(shared) {
                    let floor = top - 3;
                    let edits: Vec<_> = (-2..=2i32).flat_map(|x| (-2..=2i32).map(move |z| (x, z))).filter(|&(x, z)| x * x + z * z < 7 && (x, z) != (0, 0)).map(|(x, z)| ((x, floor, z), 0u16)).collect();
                    shared.edit_many(&edits);
                    crate::explosion::explode(shared, (0.5, f64::from(top), 0.5), 0.0, crate::explosion::By::Block);
                }
                state.killed = false;
                begin(shared, &mut state);
                self.save(&state);
            }
        }
        if !state.killed && state.dragon.is_none() {
            begin(shared, &mut state);
        }
        let State { dragon, crystals, rng, .. } = &mut *state;
        let Some(d) = dragon.as_mut() else { return };
        let mut roll = || {
            *rng ^= *rng << 13;
            *rng ^= *rng >> 7;
            *rng ^= *rng << 17;
            (*rng >> 11) as f64 / (1u64 << 53) as f64
        };
        let podium = podium_top(shared);
        d.timer = d.timer.saturating_sub(1);
        d.cooldown = d.cooldown.saturating_sub(1);
        let targets = shared.players.targets();
        // Where it is heading this tick, and how fast.
        let (goal, speed): ((f64, f64, f64), f64) = match d.phase {
            Phase::Circling => {
                d.angle += 0.012;
                if d.timer == 0 {
                    let near: Vec<_> = targets.iter().filter(|(_, p)| p.0.hypot(p.2) < 150.0).collect();
                    if !near.is_empty() && roll() < 0.7 {
                        let (who, _) = near[(roll() * near.len() as f64) as usize % near.len()];
                        d.phase = Phase::Strafing(*who);
                        d.timer = 200;
                    } else if podium.is_some() && roll() < 0.4 {
                        d.phase = Phase::Perched;
                        d.timer = 160;
                    } else {
                        d.timer = 200 + (roll() * 200.0) as u32;
                    }
                    set_phase(shared, d);
                }
                ((d.angle.cos() * 60.0, 80.0 + (d.angle * 3.0).sin() * 10.0, d.angle.sin() * 60.0), 0.7)
            }
            Phase::Strafing(who) => match targets.iter().find(|(id, _)| *id == who) {
                Some((_, p)) if d.timer > 0 => {
                    let (dx, dy, dz) = (p.0 - d.pos.0, p.1 + 1.0 - d.pos.1, p.2 - d.pos.2);
                    if dx * dx + dy * dy + dz * dz < 16.0 && d.cooldown == 0 {
                        // A hit, and the player thrown away from it.
                        let flat = dx.hypot(dz).max(0.01);
                        shared.players.hit_player(who, 10.0, d.id, (dx / flat * 2.0, dz / flat * 2.0));
                        d.cooldown = 40;
                        circle(shared, d);
                    }
                    ((p.0, p.1 + 1.0, p.2), 1.0)
                }
                _ => {
                    circle(shared, d);
                    ((d.angle.cos() * 60.0, 80.0, d.angle.sin() * 60.0), 0.7)
                }
            },
            Phase::Perched => match podium {
                Some(top) if d.timer > 0 => ((0.5, f64::from(top) + 1.0, 0.5), 0.5),
                _ => {
                    circle(shared, d);
                    ((d.angle.cos() * 60.0, 80.0, d.angle.sin() * 60.0), 0.7)
                }
            },
            Phase::Dying => ((d.pos.0, d.pos.1 + 0.1, d.pos.2), 0.1),
        };
        let (dx, dy, dz) = (goal.0 - d.pos.0, goal.1 - d.pos.1, goal.2 - d.pos.2);
        let far = (dx * dx + dy * dy + dz * dz).sqrt();
        if far > 0.001 {
            let step = speed.min(far);
            d.pos = (d.pos.0 + dx / far * step, d.pos.1 + dy / far * step, d.pos.2 + dz / far * step);
            if dx.hypot(dz) > 0.01 {
                // The dragon's model faces the other way to other creatures'.
                d.yaw = 180.0 + (-dx).atan2(dz).to_degrees() as f32;
            }
        }
        // A crystal within reach heals it, a point every half second.
        if d.phase != Phase::Dying && ticks % 10 == 0 && d.health < MAX_HEALTH {
            let healed = crystals.iter().any(|c| (c.pos.0 - d.pos.0).powi(2) + (c.pos.1 - d.pos.1).powi(2) + (c.pos.2 - d.pos.2).powi(2) < 32.0 * 32.0);
            if healed {
                d.health = (d.health + 1.0).min(MAX_HEALTH);
                show_health(shared, d);
            }
        }
        shared.players.broadcast(frame(&EntityPositionSync { entity_id: d.id, x: d.pos.0, y: d.pos.1, z: d.pos.2, yaw: d.yaw, pitch: 0.0, head_yaw: d.yaw, on_ground: false }));
        if d.phase == Phase::Dying {
            // It breaks up in bursts of light: big ones at the end.
            if d.timer % 10 == 0 {
                let spread = (8.0 * roll() - 4.0, 4.0 * roll() - 2.0, 8.0 * roll() - 4.0);
                let kind = if d.timer < 20 { "explosion_emitter" } else { "explosion" };
                crate::particles::show(shared, kind, (d.pos.0 + spread.0, d.pos.1 + 2.0 + spread.1, d.pos.2 + spread.2), (0.0, 0.0, 0.0), 0.0, 1);
            }
        }
        let dead = d.phase == Phase::Dying && d.timer == 0;
        if dead {
            finish(shared, &mut state);
            self.save(&state);
        }
    }

    /// A player hit `entity_id` (with `damage`, from `from`). Returns whether it
    /// was the dragon (any part of it) or a crystal.
    pub fn attack(&self, shared: &Shared, by: (Uuid, i32), from: (f64, f64, f64), entity_id: i32, damage: f32) -> bool {
        let mut state = self.state();
        // A crystal that is hit blows up, wherever it is.
        if let Some(i) = state.crystals.iter().position(|c| c.id == entity_id) {
            let crystal = state.crystals.remove(i);
            drop(state);
            shared.players.broadcast(frame(&RemoveEntities { entity_ids: vec![crystal.id] }));
            crate::explosion::explode(shared, crystal.pos, 6.0, crate::explosion::By::Block);
            return true;
        }
        if shared.dim != 2 {
            return false;
        }
        let Some(d) = state.dragon.as_mut() else { return false };
        if !(d.id..=d.id + PARTS).contains(&entity_id) || d.phase == Phase::Dying {
            return false;
        }
        let reach = (d.pos.0 - from.0).powi(2) + (d.pos.1 - from.1).powi(2) + (d.pos.2 - from.2).powi(2);
        if reach > 14.0 * 14.0 {
            return true;
        }
        // The head (the first part) takes it all; the rest a quarter and a point.
        let damage = if entity_id == d.id + 1 { damage } else { damage / 4.0 + damage.min(1.0) };
        d.health -= damage;
        let kind = crate::config_data::registry_entry_id("damage_type", "player_attack").unwrap_or(0);
        shared.players.broadcast(frame(&DamageEvent { entity_id: d.id, kind, attacker: Some(by.1) }));
        shared.players.broadcast(frame(&HurtAnimation { entity_id: d.id, yaw: 0.0 }));
        if d.health <= 0.0 {
            d.health = 0.0;
            d.phase = Phase::Dying;
            d.timer = DEATH_TICKS;
            set_phase(shared, d);
            shared.players.global_event(&shared.rules, 1028, (d.pos.0.floor() as i32, d.pos.1.floor() as i32, d.pos.2.floor() as i32));
        } else if d.phase == Phase::Perched {
            // Hurt while sitting, it takes off.
            circle(shared, d);
        }
        show_health(shared, d);
        true
    }
}

fn phase_number(phase: Phase) -> i32 {
    match phase {
        Phase::Circling => PHASE_CIRCLING,
        Phase::Strafing(_) => PHASE_STRAFING,
        Phase::Perched => PHASE_PERCHED,
        Phase::Dying => PHASE_DYING,
    }
}

fn bar_add(health: f32) -> BossEvent {
    BossEvent { id: BAR, change: BossChange::Add { title: "Ender Dragon".to_owned(), progress: health / MAX_HEALTH, color: 5, notches: 0, flags: 2 | 4 } }
}

fn crystal_spawn(c: &Crystal) -> SpawnObject {
    SpawnObject { entity_id: c.id, uuid: c.uuid, kind: CRYSTAL_TYPE, x: c.pos.0, y: c.pos.1, z: c.pos.2, data: 0, velocity: (0.0, 0.0, 0.0), yaw: 0.0, pitch: 0.0 }
}

fn set_phase(shared: &Shared, d: &Dragon) {
    shared.players.broadcast(frame(&SetEntityData { entity_id: d.id, entries: vec![DataEntry::Int(PHASE, phase_number(d.phase))] }));
}

fn show_health(shared: &Shared, d: &Dragon) {
    shared.players.broadcast(frame(&SetEntityData { entity_id: d.id, entries: vec![DataEntry::Float(HEALTH, d.health)] }));
    shared.players.broadcast(frame(&BossEvent { id: BAR, change: BossChange::Progress(d.health / MAX_HEALTH) }));
}

fn circle(shared: &Shared, d: &mut Dragon) {
    d.phase = Phase::Circling;
    d.timer = 200 + (d.angle.to_bits() % 200) as u32;
    d.angle = d.pos.2.atan2(d.pos.0);
    set_phase(shared, d);
}

/// The top of the exit portal's pillar, if it is built.
fn podium_top(shared: &Shared) -> Option<i32> {
    (1..128).rev().find(|&y| shared.world.block_at_resident(0, y, 0).is_some_and(|s| shared.world.blocks().name_of(s) == "bedrock"))
}

/// The dragon rises over the island; the crystals light on the spikes.
fn begin(shared: &Shared, state: &mut State) {
    let first = shared.reserve_entity_ids(1 + PARTS);
    let d = Dragon { id: first, uuid: Uuid::new_v4(), pos: (0.0, 128.0, 0.0), yaw: 0.0, health: MAX_HEALTH, phase: Phase::Circling, timer: 300, angle: 0.0, cooldown: 0 };
    shared.players.broadcast(frame(&SpawnMob { entity_id: d.id, uuid: d.uuid, kind: DRAGON_TYPE, x: d.pos.0, y: d.pos.1, z: d.pos.2, yaw: 0.0 }));
    shared.players.broadcast(frame(&SetEntityData { entity_id: d.id, entries: vec![DataEntry::Float(HEALTH, d.health), DataEntry::Int(PHASE, PHASE_CIRCLING)] }));
    shared.players.broadcast(frame(&bar_add(d.health)));
    state.dragon = Some(d);
    if state.crystals.is_empty() {
        for spike in titan_worldgen::feature::end_spikes(shared.world.seed() as i64) {
            let c = Crystal { id: shared.next_entity_id(), uuid: Uuid::new_v4(), pos: (f64::from(spike.x) + 0.5, f64::from(spike.height + 1), f64::from(spike.z) + 0.5) };
            shared.players.broadcast(frame(&crystal_spawn(&c)));
            state.crystals.push(c);
        }
    }
}

/// The dragon is dead: it goes, the portal opens, the egg and a gateway appear,
/// and everyone near is given its experience.
fn finish(shared: &Shared, state: &mut State) {
    let Some(d) = state.dragon.take() else { return };
    shared.players.broadcast(frame(&EntityEvent { entity_id: d.id, event: 3 }));
    shared.players.broadcast(frame(&RemoveEntities { entity_ids: vec![d.id] }));
    shared.players.broadcast(frame(&BossEvent { id: BAR, change: BossChange::Remove }));
    let first = !state.killed;
    // Its experience falls as orbs where it died.
    shared.orbs.drop_xp(shared, d.pos, if first { 12_000 } else { 500 });
    state.killed = true;
    let blocks = shared.world.blocks();
    if let Some(top) = podium_top(shared) {
        // The portal round the pillar's foot, and the egg on top.
        let floor = top - 3;
        let portal = blocks.state_of("end_portal").unwrap_or(0);
        let mut edits = Vec::new();
        for x in -2..=2i32 {
            for z in -2..=2i32 {
                if x * x + z * z < 7 && (x, z) != (0, 0) {
                    edits.push(((x, floor, z), portal));
                }
            }
        }
        if first {
            edits.push(((0, top + 1, 0), blocks.state_of("dragon_egg").unwrap_or(0)));
        }
        shared.edit_many(&edits);
    }
    // A gateway to the outer islands, at the next of the twenty places round the island.
    let spot = gateway_spot(shared.world.seed() as i64, state.gateways);
    state.gateways += 1;
    if let Some((x, y, z)) = spot {
        let (gateway, bedrock) = (blocks.state_of("end_gateway").unwrap_or(0), blocks.state_of("bedrock").unwrap_or(0));
        let mut edits = Vec::new();
        for dy in -2..=2i32 {
            for dx in -1..=1i32 {
                for dz in -1..=1i32 {
                    let block = match (dx, dy, dz) {
                        (0, 0, 0) => gateway,
                        (_, 0, _) => 0,
                        (0, -2 | 2, 0) => bedrock,
                        _ if dx != 0 && dz != 0 || dy.abs() == 2 => 0,
                        _ => bedrock,
                    };
                    edits.push(((x + dx, y + dy, z + dz), block));
                }
            }
        }
        shared.edit_many(&edits);
    }
}

/// Where the `n`th gateway forms: one of twenty places round the island, in
/// an order shuffled by the world's seed, as the game picks them.
pub fn gateway_spot(seed: i64, n: u32) -> Option<(i32, i32, i32)> {
    let mut random = titan_worldgen::random::LegacyRandom::new(seed);
    let mut order: Vec<i32> = (0..20).collect();
    for i in (2..=order.len()).rev() {
        let swap_to = random.next_int_bounded(i as i32) as usize;
        order.swap(i - 1, swap_to);
    }
    let index = *order.get(order.len().checked_sub(1 + n as usize)?)?;
    let angle = 2.0 * (-std::f64::consts::PI + 0.157_079_632_679_489_66 * f64::from(index));
    Some(((96.0 * angle.cos()).floor() as i32, 75, (96.0 * angle.sin()).floor() as i32))
}

/// Where an end gateway takes a player: from near the middle, out to the land
/// about a thousand blocks further the same way; from the outer islands, back
/// to the platform. Generates what it must, so it is for a blocking thread.
pub fn gateway_destination(end: &Shared, from: (f64, f64, f64)) -> (f64, f64, f64) {
    let flat = from.0.hypot(from.2);
    if flat > 500.0 {
        return crate::portal::end_arrival(end);
    }
    let (dx, dz) = if flat < 0.01 { (1.0, 0.0) } else { (from.0 / flat, from.2 / flat) };
    let blocks = end.world.blocks();
    let solid = |x: i32, y: i32, z: i32| end.world.block_at(x, y, z).is_some_and(|s| blocks.name_of(s) == "end_stone");
    for step in 0..16 {
        let reach = 1024.0 + f64::from(step) * 16.0;
        let (cx, cz) = ((dx * reach).floor() as i32, (dz * reach).floor() as i32);
        // The highest end stone round there with room over it.
        let mut best: Option<(i32, i32, i32)> = None;
        for x in cx - 5..=cx + 5 {
            for z in cz - 5..=cz + 5 {
                if let Some(y) = (1..120).rev().find(|&y| solid(x, y, z)) {
                    if best.is_none_or(|b| y > b.1) {
                        best = Some((x, y, z));
                    }
                }
            }
        }
        if let Some((x, y, z)) = best {
            return (f64::from(x) + 0.5, f64::from(y + 1), f64::from(z) + 0.5);
        }
    }
    // No land out there: a small island is made to stand on.
    let (x, z) = ((dx * 1024.0).floor() as i32, (dz * 1024.0).floor() as i32);
    let stone = blocks.state_of("end_stone").unwrap_or(0);
    let edits: Vec<_> = (-2..=2).flat_map(|a| (-2..=2).map(move |b| ((x + a, 74, z + b), stone))).collect();
    end.edit_many(&edits);
    (f64::from(x) + 0.5, 75.0, f64::from(z) + 0.5)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The gateways go round the island in the order the game picks.
    #[test]
    fn gateways_take_the_twenty_places_in_turn() {
        let spots: Vec<_> = (0..20).map(|n| gateway_spot(1, n).unwrap()).collect();
        let mut unique = spots.clone();
        unique.sort();
        unique.dedup();
        assert_eq!(unique.len(), 20);
        assert!(spots.iter().all(|&(x, y, z)| y == 75 && (x * x + z * z - 96 * 96).abs() < 200));
        assert_eq!(gateway_spot(1, 20), None);
    }

    /// The exit portal stays shut until the dragon dies; its death opens it,
    /// leaves the egg on top and makes a gateway.
    #[test]
    fn beating_the_dragon_opens_the_way_home() {
        // A seed of its own: the island round the exit portal is the same every time.
        let config = crate::config::Config { world_dir: PathBuf::new(), world_type: "flat".to_owned(), online_mode: false, seed: 7, ..Default::default() };
        let overworld = Shared::new(config, Default::default()).unwrap().with_nether().unwrap();
        let end = overworld.dimension(2);
        crate::portal::end_arrival(&end);
        let name = |pos: (i32, i32, i32)| end.world.blocks().name_of(end.world.block_at(pos.0, pos.1, pos.2).unwrap()).to_owned();
        let top = podium_top(&end).expect("the podium");
        assert_eq!(name((2, top - 3, 0)), "air", "shut before the fight");
        assert!(!end.fight.beaten());
        let id = {
            let mut state = end.fight.state();
            end.fight.load(&mut state);
            begin(&end, &mut state);
            assert_eq!(state.crystals.len(), 10);
            state.dragon.as_ref().unwrap().id
        };
        // A wing takes a quarter and a point; the head takes it all.
        assert!(end.fight.attack(&end, (Uuid::nil(), 0), (0.0, 128.0, 0.0), id + 3, 8.0));
        assert_eq!(end.fight.state().dragon.as_ref().unwrap().health, MAX_HEALTH - 3.0);
        assert!(end.fight.attack(&end, (Uuid::nil(), 0), (0.0, 128.0, 0.0), id + 1, 500.0));
        assert!(end.fight.state().dragon.as_ref().unwrap().phase == Phase::Dying);
        assert!(!end.fight.attack(&end, (Uuid::nil(), 0), (0.0, 128.0, 0.0), id + 1, 5.0), "no more hits while dying");
        finish(&end, &mut end.fight.state());
        assert!(end.fight.beaten());
        assert_eq!(name((2, top - 3, 0)), "end_portal");
        assert_eq!(name((0, top + 1, 0)), "dragon_egg");
        let (x, y, z) = gateway_spot(end.world.seed() as i64, 0).unwrap();
        assert_eq!(name((x, y, z)), "end_gateway");
        assert!(crate::portal::in_gateway(&end, (f64::from(x) + 0.5, f64::from(y) - 1.0, f64::from(z) + 0.5)));
        // Four crystals on the rim, one each side, call it back.
        let rim = top - 3;
        for (i, (cx, cz)) in [(3, 0), (-3, 0), (0, 3), (0, -3)].into_iter().enumerate() {
            assert_eq!(end.fight.state().respawn, 0, "not before the fourth");
            assert!(end.fight.place_crystal(&end, (cx, rim, cz)), "crystal {i}");
        }
        assert_eq!(end.fight.state().respawn, 200);
        assert!(!end.fight.place_crystal(&end, (0, rim + 50, 0)), "only on obsidian or bedrock");
    }
}
