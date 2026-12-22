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

/// How much an explosion of `power` hurts something `distance` blocks from its centre.
pub fn damage_at(distance: f64, power: f32) -> f32 {
    let impact = (1.0 - distance / (f64::from(power) * 2.0)).clamp(0.0, 1.0);
    ((impact * impact + impact) / 2.0 * 7.0 * f64::from(power) * 2.0 + 1.0) as f32
}

/// The blocks an explosion of `power` at `center` destroys.
fn reached(shared: &Shared, center: (f64, f64, f64), power: f32) -> BTreeSet<Pos> {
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
                        strength -= (crate::mining::blast_resistance(blocks.name_of(state)) + 0.3) * 0.3;
                        if strength > 0.0 && blocks.fluid_of(state).is_none() {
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

/// What always comes out of an explosion whole.
fn always_survives(name: &str) -> bool {
    matches!(name, "beacon" | "conduit" | "dragon_egg" | "decorated_pot") || name.ends_with("shulker_box") || name.ends_with("_head") && name != "piston_head" || name.ends_with("_skull")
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
    let hit = if breaks_blocks { reached(shared, center, power) } else { BTreeSet::new() };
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
        let contents = shared.world.entities().chest(*pos).or_else(|| shared.world.entities().furnace(*pos).map(|f| f.items.to_vec()));
        if shared.edit_block(*pos, 0).is_err() {
            continue;
        }
        let property = |p: &str| blocks.property(state, p).map(str::to_owned);
        for (item, count) in crate::drops::drops_for_block(name, property, || shared.drops.roll()) {
            let count = if decays && !always_survives(name) { (0..count).filter(|_| shared.drops.roll() <= 1.0 / f64::from(power)).count() as u32 } else { count };
            if count == 0 {
                continue;
            }
            *loot.entry(item).or_default() += count;
        }
        let at = (f64::from(pos.0) + 0.5, f64::from(pos.1) + 0.5, f64::from(pos.2) + 0.5);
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
    let reach = f64::from(power) * 2.0;
    for (uuid, at) in shared.players.targets() {
        let (dx, dy, dz) = (at.0 - center.0, at.1 + 0.9 - center.1, at.2 - center.2);
        let distance = (dx * dx + dy * dy + dz * dz).sqrt();
        if distance < reach {
            let flat = (dx * dx + dz * dz).sqrt().max(0.01);
            let damage = damage_at(distance, power);
            let damage = if by_monster { shared.rules.monster_damage(damage) } else { damage };
            shared.players.hit_player(uuid, damage, 0, (dx / flat, dz / flat));
        }
    }
    shared.mobs.blast(shared, center, power);
    if breaks_blocks {
        shared.props.blast(shared, center, power);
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
        assert_eq!(damage_at(0.0, 4.0), 57.0);
        assert!(damage_at(4.0, 4.0) < damage_at(1.0, 4.0));
        assert_eq!(damage_at(8.0, 4.0), 1.0);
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
