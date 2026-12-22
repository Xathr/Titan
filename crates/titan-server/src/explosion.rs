//! Explosions and TNT. An explosion sends rays out from its centre the way
//! the game does: each loses strength as it goes and more through tough
//! blocks, and every block it still reaches is destroyed.

use std::collections::{BTreeMap, BTreeSet};

use titan_protocol::WriteExt;
use titan_protocol::packets::play::{RemoveEntities, SpawnObject};

use crate::players::frame;
use crate::state::Shared;

type Pos = (i32, i32, i32);

/// Primed TNT in the `minecraft:entity_type` registry, and how long its fuse is.
const TNT: i32 = 138;
const FUSE: i64 = 80;
/// The explosion packet, the big-explosion particle, and how strong TNT is.
const EXPLODE_PACKET: i32 = 0x25;
const EXPLOSION_EMITTER: i32 = 29;
pub const TNT_POWER: f32 = 4.0;

/// TNT about to go off: when, its entity, and where it sits.
pub type Primed = (i64, i32, (f64, f64, f64));

/// How much an explosion of `power` hurts, by how hard it caught them: how near they were (1 at
/// the middle of it, 0 at twice its power away), by how much of them was in the open.
pub fn damage_of(hard: f64, power: f32) -> f32 {
    ((hard * hard + hard) / 2.0 * 7.0 * f64::from(power) * 2.0 + 1.0) as f32
}

/// The blocks an explosion of `power` at `center` destroys
/// (or, with `immune`, those a gust reaches: nothing but those blocks stops it).
fn reached(shared: &Shared, center: (f64, f64, f64), power: f32, immune: Option<&[String]>) -> BTreeSet<Pos> {
    let blocks = shared.world.blocks();
    let mut out = BTreeSet::new();
    for i in 0..16 {
        for j in 0..16 {
            for k in 0..16 {
                // Only the rays through the faces of a 16 by 16 by 16 cube.
                if !(i == 0 || i == 15 || j == 0 || j == 15 || k == 0 || k == 15) {
                    continue;
                }
                let (mut dx, mut dy, mut dz) = (f64::from(i) / 15.0 * 2.0 - 1.0, f64::from(j) / 15.0 * 2.0 - 1.0, f64::from(k) / 15.0 * 2.0 - 1.0);
                let length = (dx * dx + dy * dy + dz * dz).sqrt();
                dx /= length;
                dy /= length;
                dz /= length;
                let mut strength = power * (0.7 + shared.drops.roll() as f32 * 0.6);
                let (mut x, mut y, mut z) = center;
                while strength > 0.0 {
                    let pos = (x.floor() as i32, y.floor() as i32, z.floor() as i32);
                    if !shared.world.is_resident(pos.0 >> 4, pos.2 >> 4) {
                        break;
                    }
                    let Some(state) = shared.world.block_at(pos.0, pos.1, pos.2) else { break };
                    if !blocks.is_air(state) {
                        let name = blocks.name_of(state);
                        strength -= match immune {
                            Some(list) => if list.iter().any(|n| crate::script::bare(n) == name) { f32::INFINITY } else { 0.0 },
                            None => (crate::mining::blast_resistance(name) + 0.3) * 0.3,
                        };
                        if strength > 0.0 && blocks.liquid_of(state).is_none() {
                            out.insert(pos);
                        }
                    }
                    x += dx * 0.3;
                    y += dy * 0.3;
                    z += dz * 0.3;
                    strength -= 0.225;
                }
            }
        }
    }
    out
}

/// The packet that makes clients show and hear an explosion.
pub fn packet(center: (f64, f64, f64), power: f32, block_count: i32) -> Vec<u8> {
    let mut body = Vec::new();
    body.write_f64(center.0);
    body.write_f64(center.1);
    body.write_f64(center.2);
    body.write_f32(power);
    body.write_i32(block_count);
    body.write_bool(true);
    body.write_varint(EXPLOSION_EMITTER);
    match crate::sounds::id("entity.generic.explode") {
        Some(sound) => {
            body.write_bool(true);
            // A sound from the registry: its number plus one (zero would mean one spelt out).
            body.write_varint(sound + 1);
        }
        None => body.write_bool(false),
    }
    body.write_varint(0);
    let mut out = Vec::new();
    let _ = titan_protocol::encode_frame(&mut out, EXPLODE_PACKET, &body);
    out
}

/// What set an explosion off, which decides whether blocks go and how much of them is left.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum By {
    /// A bed or an end crystal.
    Block,
    /// A creeper, a ghast's fireball, a wither: these leave the blocks alone with mob
    /// griefing off, and hurt players more or less with the difficulty.
    Monster,
    Tnt,
}

/// An explosion: blocks go (dropping what they drop), TNT caught in it is
/// lit, and players and creatures near it are hurt and thrown back.
pub fn explode(shared: &Shared, center: (f64, f64, f64), power: f32, by: By) {
    use crate::gamerules::rule;
    let by_monster = by == By::Monster;
    let breaks_blocks = !by_monster || shared.rules.on(rule::MOB_GRIEFING);
    // With decay, only one item in `power` is left.
    let decays = shared.rules.on(match by {
        By::Block => rule::BLOCK_EXPLOSION_DROP_DECAY,
        By::Monster => rule::MOB_EXPLOSION_DROP_DECAY,
        By::Tnt => rule::TNT_EXPLOSION_DROP_DECAY,
    });
    let blocks = shared.world.blocks();
    let hit = if breaks_blocks { reached(shared, center, power, None) } else { BTreeSet::new() };
    shared.players.broadcast_near(packet(center, power, hit.len() as i32).into(), center.0.floor() as i32, center.2.floor() as i32);
    // What falls out is gathered into a few stacks rather than one item per block.
    let mut loot: BTreeMap<i32, u32> = BTreeMap::new();
    for pos in &hit {
        let Some(state) = shared.world.block_at(pos.0, pos.1, pos.2) else { continue };
        let name = blocks.name_of(state);
        if !crate::mining::breakable(name) {
            continue;
        }
        if name == "tnt" {
            let _ = shared.edit_block(*pos, 0);
            prime(shared, *pos, 10 + (shared.drops.roll() * 20.0) as i64);
            continue;
        }
        let kept = crate::building::kept_by(shared, *pos, Some(state));
        let contents = shared.world.entities().contents(*pos);
        if shared.edit_block(*pos, 0).is_err() {
            continue;
        }
        let at = (f64::from(pos.0) + 0.5, f64::from(pos.1) + 0.5, f64::from(pos.2) + 0.5);
        for stack in crate::script::loot::block(shared, *pos, state, None, kept, decays.then_some(power)) {
            // What is all alike goes together.
            if let Some(item) = crate::container::item_of(&stack).filter(|i| stack == crate::drops::stack_of(*i, crate::drops::count_of(&stack))) {
                *loot.entry(item).or_default() += crate::drops::count_of(&stack);
            } else {
                shared.drops.spawn(&shared.players, shared.next_entity_id(), at, stack);
            }
        }
        for stack in contents.into_iter().flatten().filter(|s| s.first().is_some_and(|c| *c != 0)) {
            shared.drops.spawn(&shared.players, shared.next_entity_id(), at, stack);
        }
    }
    for (item, mut count) in loot {
        let most = crate::iteminfo::max_stack(item);
        while count > 0 {
            let n = count.min(most);
            let at = (center.0 + shared.drops.roll() * 2.0 - 1.0, center.1 + 0.5, center.2 + shared.drops.roll() * 2.0 - 1.0);
            shared.drops.spawn(&shared.players, shared.next_entity_id(), at, crate::drops::stack_of(item, n));
            count -= n;
        }
    }
    // Everyone near enough is hurt and pushed away.
    let harm = Harm { cause: "explosion", monster: by_monster };
    blow(shared, center, power, Some(&harm), 1.0, None, false);
    if breaks_blocks {
        shared.props.blast(shared, center, power);
    }
}

/// What an explosion does to those it hurts.
struct Harm {
    cause: &'static str,
    /// Whether it hurts more or less with the difficulty.
    monster: bool,
}

/// How much of a body from `lo` to `hi` an explosion at `center` has a clear way to
/// (`ServerExplosion.getSeenPercent`): spots all through it are tried.
fn seen_part(shared: &Shared, center: (f64, f64, f64), lo: (f64, f64, f64), hi: (f64, f64, f64)) -> f64 {
    let step = |a: f64, b: f64| 1.0 / ((b - a) * 2.0 + 1.0);
    let (sx, sy, sz) = (step(lo.0, hi.0), step(lo.1, hi.1), step(lo.2, hi.2));
    let (off_x, off_z) = ((1.0 - (1.0 / sx).floor() * sx) / 2.0, (1.0 - (1.0 / sz).floor() * sz) / 2.0);
    let along = |s: f64| (0..).map(move |i| f64::from(i) * s).take_while(|t| *t <= 1.0);
    let (mut clear, mut all) = (0u32, 0u32);
    for x in along(sx) {
        for y in along(sy) {
            for z in along(sz) {
                let spot = (lo.0 + (hi.0 - lo.0) * x + off_x, lo.1 + (hi.1 - lo.1) * y, lo.2 + (hi.2 - lo.2) * z + off_z);
                clear += u32::from(open_way(shared, spot, center));
                all += 1;
            }
        }
    }
    f64::from(clear) / f64::from(all.max(1))
}

/// Whether nothing solid is on the line between two spots.
fn open_way(shared: &Shared, from: (f64, f64, f64), to: (f64, f64, f64)) -> bool {
    let d = (to.0 - from.0, to.1 - from.1, to.2 - from.2);
    let steps = ((d.0 * d.0 + d.1 * d.1 + d.2 * d.2).sqrt() * 5.0).ceil().max(1.0) as i32;
    let cell = |p: (f64, f64, f64)| (p.0.floor() as i32, p.1.floor() as i32, p.2.floor() as i32);
    let mut last = None;
    (0..=steps).all(|i| {
        let f = f64::from(i) / f64::from(steps);
        let at = cell((from.0 + d.0 * f, from.1 + d.1 * f, from.2 + d.2 * f));
        if last.replace(at) == Some(at) || !shared.world.is_resident(at.0 >> 4, at.2 >> 4) {
            return true;
        }
        crate::mobs::passable(shared, at.0, at.1, at.2)
    })
}

/// Hurts and throws players and creatures as an explosion does (`ServerExplosion.hurtEntities`).
fn blow(shared: &Shared, center: (f64, f64, f64), power: f32, harm: Option<&Harm>, push: f64, by: Option<(uuid::Uuid, i32)>, soft: bool) {
    let reach = f64::from(power) * 2.0;
    if reach <= 0.0 {
        return;
    }
    // How near they are, how much of them is in the open, and which way they go.
    let caught = |at: (f64, f64, f64), eye: f64, width: f64, height: f64| {
        let near = ((at.0 - center.0).powi(2) + (at.1 - center.1).powi(2) + (at.2 - center.2).powi(2)).sqrt() / reach;
        if near > 1.0 {
            return None;
        }
        let d = (at.0 - center.0, at.1 + eye - center.1, at.2 - center.2);
        let far = (d.0 * d.0 + d.1 * d.1 + d.2 * d.2).sqrt().max(1.0e-4);
        let half = width / 2.0;
        let part = seen_part(shared, center, (at.0 - half, at.1, at.2 - half), (at.0 + half, at.1 + height, at.2 + half));
        let hard = (1.0 - near) * part;
        Some((damage_of(hard, power), (d.0 / far * hard * push, d.1 / far * hard * push, d.2 / far * hard * push)))
    };
    for (uuid, at) in shared.players.targets_all() {
        let Some((damage, thrown)) = caught(at, 1.62, 0.6, 1.8) else { continue };
        let Some(me) = crate::script::select::player_of(shared, uuid).filter(|p| p.mode != 3) else { continue };
        if let Some(harm) = harm {
            let damage = if harm.monster { shared.rules.monster_damage(damage) } else { damage };
            shared.players.strike(uuid, crate::players::Blow { amount: damage, cause: harm.cause, by: by.map_or(0, |b| b.1), ..Default::default() });
        }
        // (Whoever flies in creative is not thrown.)
        if !(me.mode == 1 && me.goes.flying) {
            let keeps = 1.0 - shared.players.attribute(uuid, "explosion_knockback_resistance");
            if soft {
                shared.players.soften(uuid);
            }
            shared.players.fling(uuid, (thrown.0 * keeps, thrown.1 * keeps, thrown.2 * keeps));
        }
    }
    for m in shared.mobs.seen() {
        let Some((damage, thrown)) = caught(m.pos, m.eye, m.size.0, m.size.1) else { continue };
        if let Some(harm) = harm {
            shared.mobs.harm(shared, m.id, damage, harm.cause, by, Some(center));
        }
        shared.mobs.fling(m.id, thrown);
    }
}

/// What a burst does with the blocks it reaches.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Touch {
    Nothing,
    /// Works doors, levers and buttons, rings bells and blows candles out.
    Trigger,
    Break,
}

/// An explosion made to order: a wind charge's, or an enchantment's.
pub struct Burst {
    /// The kind of harm it does, if it does any.
    pub harms: Option<&'static str>,
    pub push: f64,
    /// The blocks that stop it, where the rest do not (none: all do as they usually would).
    pub immune: Vec<String>,
    pub blocks: Touch,
    pub fire: bool,
    pub particle: Option<String>,
    pub large: Option<String>,
    pub sound: Option<String>,
    pub by: Option<(uuid::Uuid, i32)>,
    /// Whether those it throws come down unharmed, to where they were.
    pub soft: bool,
}

impl Burst {
    /// A wind charge's, which pushes this hard.
    pub fn of_wind(push: f64, sound: &str) -> Self {
        let immune = crate::script::game_block_tag("blocks_wind_charge_explosions").into_iter().collect();
        Self { harms: None, push, immune, blocks: Touch::Trigger, fire: false, particle: Some("gust_emitter_small".to_owned()), large: Some("gust_emitter_large".to_owned()), sound: Some(sound.to_owned()), by: None, soft: false }
    }
}

pub fn burst(shared: &Shared, center: (f64, f64, f64), power: f32, how: &Burst) {
    let hit = if how.blocks == Touch::Nothing { BTreeSet::new() } else { reached(shared, center, power, (!how.immune.is_empty()).then_some(&how.immune)) };
    let big = power >= 2.0 && how.blocks != Touch::Nothing;
    if let Some(name) = if big { how.large.as_ref().or(how.particle.as_ref()) } else { how.particle.as_ref() } {
        crate::particles::show(shared, name, center, (0.0, 0.0, 0.0), 0.0, 1);
    }
    if let Some(sound) = &how.sound {
        let pitch = (1.0 + (shared.drops.roll() - shared.drops.roll()) as f32 * 0.2) * 0.7;
        crate::sounds::play(shared, sound, titan_protocol::packets::play::sound_source::BLOCKS, center, 4.0, pitch);
    }
    blow(shared, center, power, how.harms.map(|cause| Harm { cause, monster: false }).as_ref(), how.push, how.by, how.soft);
    let blocks = shared.world.blocks();
    for pos in &hit {
        let Some(state) = shared.world.block_at_resident(pos.0, pos.1, pos.2).filter(|s| !blocks.is_air(*s)) else { continue };
        let name = blocks.name_of(state);
        if how.blocks == Touch::Trigger {
            if name == "bell" {
                shared.mobs.ring_bell(shared, *pos, 2);
            } else if name.ends_with("candle") || name.ends_with("candle_cake") {
                if blocks.property(state, "lit") == Some("true") {
                    let _ = shared.edit_block(*pos, blocks.changed(state, &[("lit", "false")]));
                }
            } else if blocks.property(state, "half") != Some("upper") && blocks.property(state, "powered") != Some("true") || name == "lever" {
                // (A door is worked by its lower half, once; one held open by redstone is not.)
                crate::building::flip(shared, *pos, state);
            }
        } else if crate::mining::breakable(name) {
            if name == "tnt" {
                let _ = shared.edit_block(*pos, 0);
                prime(shared, *pos, 10 + (shared.drops.roll() * 20.0) as i64);
                continue;
            }
            let fallen = crate::script::loot::block(shared, *pos, state, None, None, Some(power));
            if shared.edit_block(*pos, 0).is_ok() {
                for stack in fallen {
                    shared.drops.spawn(&shared.players, shared.next_entity_id(), (f64::from(pos.0) + 0.5, f64::from(pos.1) + 0.5, f64::from(pos.2) + 0.5), stack);
                }
            }
        }
    }
    if how.fire {
        for pos in hit {
            if crate::enchant::chance(3) == 0 {
                crate::fire::put(shared, pos);
            }
        }
    }
}

/// Lights TNT at `pos` (the block is already gone): it flashes, then goes off after `fuse` ticks.
pub fn prime(shared: &Shared, pos: Pos, fuse: i64) {
    // With the rule off TNT does nothing; it is put back.
    if !shared.rules.on(crate::gamerules::rule::TNT_EXPLODES) {
        if let Some(tnt) = shared.world.blocks().state_of("tnt") {
            let _ = shared.edit_block(pos, tnt);
        }
        return;
    }
    let id = shared.next_entity_id();
    let at = (f64::from(pos.0) + 0.5, f64::from(pos.1), f64::from(pos.2) + 0.5);
    shared.players.broadcast(frame(&SpawnObject { entity_id: id, uuid: uuid::Uuid::from_u128(0x7E47_0000_0000_0000_0000_0000_0000_0000 | id as u128), kind: TNT, x: at.0, y: at.1, z: at.2, data: 0, velocity: (0.0, 0.0, 0.0), yaw: 0.0, pitch: 0.0 }));
    if let Some(sound) = crate::sounds::id("entity.tnt.primed") {
        shared.players.broadcast_near(frame(&titan_protocol::packets::play::Sound { sound, source: titan_protocol::packets::play::sound_source::BLOCKS, pos: at, volume: 1.0, pitch: 1.0 }), pos.0, pos.2);
    }
    shared.primed.lock().unwrap_or_else(|e| e.into_inner()).push((shared.world_ticks() + fuse, id, at));
}

/// Flint and steel (or a fire charge) on TNT lights it. True if that is what the click was.
pub fn ignite(shared: &Shared, held: &str, pos: Pos) -> bool {
    let is_tnt = shared.world.block_at(pos.0, pos.1, pos.2).is_some_and(|s| shared.world.blocks().name_of(s) == "tnt");
    if !is_tnt || !matches!(held, "flint_and_steel" | "fire_charge") {
        return false;
    }
    if !shared.rules.on(crate::gamerules::rule::TNT_EXPLODES) {
        return true;
    }
    if shared.edit_block(pos, 0).is_ok() {
        prime(shared, pos, FUSE);
    }
    true
}

/// Sets off every TNT whose fuse has run out.
pub fn tick(shared: &Shared, now: i64) {
    let due: Vec<Primed> = {
        let mut primed = shared.primed.lock().unwrap_or_else(|e| e.into_inner());
        if primed.is_empty() {
            return;
        }
        let (done, still): (Vec<Primed>, Vec<Primed>) = primed.drain(..).partition(|p| p.0 <= now);
        *primed = still;
        done
    };
    if due.is_empty() {
        return;
    }
    shared.players.broadcast(frame(&RemoveEntities { entity_ids: due.iter().map(|p| p.1).collect() }));
    for (_, _, at) in due {
        explode(shared, (at.0, at.1 + 0.06, at.2), TNT_POWER, By::Tnt);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_explosion_hurts_most_at_its_centre_and_not_at_all_beyond_twice_its_power() {
        assert_eq!(damage_of(1.0, 4.0), 57.0);
        assert!(damage_of(0.5, 4.0) < damage_of(0.875, 4.0));
        assert_eq!(damage_of(0.0, 4.0), 1.0);
    }

    #[test]
    fn what_is_left_of_the_blocks_goes_by_the_rules() {
        let left = |by: By, rule: &str, on: &str| {
            let shared = crate::script::tests::flat(None);
            let _ = shared.rules.set(rule, on);
            explode(&shared, (0.5, -60.0, 0.5), 4.0, by);
            let gone = (-8..8).flat_map(|x| (-64..-60).flat_map(move |y| (-8..8).map(move |z| (x, y, z)))).filter(|p| shared.world.block_at(p.0, p.1, p.2) == Some(0)).count();
            (gone, shared.drops.seen().iter().filter_map(|d| shared.drops.stack(d.0)).map(|s| crate::drops::count_of(&s) as usize).sum::<usize>())
        };
        let (gone, whole) = left(By::Tnt, "tnt_explosion_drop_decay", "false");
        assert!(gone > 20 && whole == gone, "{whole} of {gone}");
        let (gone, some) = left(By::Block, "block_explosion_drop_decay", "true");
        assert!(gone > 20 && some * 2 < gone, "{some} of {gone}");
        assert_eq!(left(By::Monster, "mob_griefing", "false"), (0, 0));
    }
}
