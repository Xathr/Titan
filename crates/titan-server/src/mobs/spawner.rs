//! Spawners, in blocks and in minecarts (the game's `BaseSpawner`).

use super::*;
use crate::nbt::Tag;

/// What a spawner makes, and how much of it.
struct Order<'a> {
    kind: Kind,
    count: i32,
    /// How many of the kind may be about before it holds back, and how far off it puts them.
    most: i32,
    range: i32,
    /// What it makes in full, if that is more than a kind of creature.
    entity: Option<&'a Tag>,
    /// The light it asks for instead of the creature's own rules: from the blocks, from the sky.
    lit: Option<[(i32, i32); 2]>,
    /// The table its creatures are dressed from, and the odds that they drop it.
    dress: Option<(&'a str, f32)>,
}

/// One go of a spawner. False if nothing came of it, so that it tries again next tick.
fn make_some(shared: &Shared, (x, y, z): (i32, i32, i32), order: &Order<'_>, light: &Light, list: &mut Vec<Mob>, rng: &mut Rng) -> bool {
    let (attr, reach) = (order.kind.attr(), f64::from(order.range));
    let mut made = false;
    let place = order.entity.and_then(|e| e.get("Pos")).and_then(Tag::as_list).map(|l| l.iter().filter_map(crate::script::snbt::number).collect::<Vec<_>>());
    for _ in 0..order.count {
        // Nearer more often, and a level up or down.
        let mut off = || (rng.unit() - rng.unit()) * reach + 0.5;
        let (dx, dz) = (off(), off());
        let at = match place.as_deref() {
            Some(&[x, y, z]) if x.is_finite() && y.is_finite() && z.is_finite() => (x, y, z),
            _ => (f64::from(x) + dx, f64::from(y + (rng.next() % 3) as i32 - 1), f64::from(z) + dz),
        };
        let spot = (cell(at.0), cell(at.1), cell(at.2));
        if !shared.world.is_resident(spot.0 >> 4, spot.2 >> 4) {
            continue;
        }
        let body = physics::Aabb::of(at, attr.width, attr.height);
        let world = physics::World { shared, on_lava: false };
        if world.collides(&body) || (order.kind.hostile() && shared.rules.difficulty() == 0) {
            continue;
        }
        let wet = in_water_spawner(order.kind) || order.kind == Kind::Strider;
        let right = match order.lit {
            Some([block, sky]) => light.at(shared, spot.0, spot.1, spot.2).is_some_and(|(s, b)| (block.0..=block.1).contains(&i32::from(b)) && (sky.0..=sky.1).contains(&i32::from(s))),
            None => own_rules(shared, order.kind, spot, light, true, rng),
        };
        let depths = world.fluid_depths(&body);
        if !right || (!wet && (depths.0 > 0.0 || depths.1 > 0.0)) {
            continue;
        }
        let near = |p: f64, half: f64, c: i32| p + half > f64::from(c - order.range) && p - half < f64::from(c + 1 + order.range);
        let about = list.iter().filter(|m| m.kind == order.kind && m.dead == 0 && near(m.pos.0, attr.width / 2.0, x) && near(m.pos.2, attr.width / 2.0, z) && near(m.pos.1 + attr.height / 2.0, attr.height / 2.0, y)).count();
        if about as i32 >= order.most {
            return true;
        }
        let m = born(shared, order.kind, at, order.entity, order.dress, rng);
        // The spawner's burst of flame and smoke, and the puff round what was made.
        shared.players.broadcast_near(frame(&titan_protocol::packets::play::LevelEvent { event: 2004, pos: (x, y, z), data: 0 }), x, z);
        shared.players.broadcast_near(frame(&EntityEvent { entity_id: m.id, event: 20 }), spot.0, spot.2);
        list.push(m);
        made = true;
    }
    made
}

/// A creature a spawner makes. One that is said more of than its kind comes with only that.
pub(super) fn born(shared: &Shared, kind: Kind, at: (f64, f64, f64), entity: Option<&Tag>, dress: Option<(&str, f32)>, rng: &mut Rng) -> Mob {
    let mut m = make(shared, kind, at, None, rng);
    if let Some(entity) = entity {
        let had: Vec<u8> = std::mem::take(&mut m.gear).iter().map(|g| g.0).collect();
        script::dress_over(shared, &mut m, entity);
        if !had.is_empty() {
            script::show_gear(shared, &m, &had);
        }
    }
    if let Some((table, chance)) = dress {
        gear::dress_from(shared, &mut m, table, chance);
    }
    m
}

fn anyone_near(players: &[(f64, f64, f64)], at: (i32, i32, i32), reach: f64) -> bool {
    let c = (f64::from(at.0) + 0.5, f64::from(at.1) + 0.5, f64::from(at.2) + 0.5);
    players.iter().any(|p| (p.0 - c.0).powi(2) + (p.1 - c.1).powi(2) + (p.2 - c.2).powi(2) < reach * reach)
}

pub(super) fn run_blocks(shared: &Shared, players: &[(f64, f64, f64)], light: &Light, list: &mut Vec<Mob>, rng: &mut Rng, spawners: &mut std::collections::HashMap<(i32, i32, i32), (Kind, u32)>) {
    for (&(x, y, z), (kind, delay)) in spawners.iter_mut() {
        if !anyone_near(players, (x, y, z), SPAWNER_REACH) || !shared.world.is_resident(x >> 4, z >> 4) {
            continue;
        }
        if *delay > 0 {
            *delay -= 1;
            continue;
        }
        // (One given something of its own is run with those.) The spawner is gone (broken): it makes nothing more.
        let Some(state) = shared.world.block_at_resident(x, y, z).filter(|s| shared.world.blocks().name_of(*s) == "spawner" && shared.world.entities().cage((x, y, z)).is_none()) else {
            *delay = u32::MAX;
            continue;
        };
        // It waits again only once something has come of it; failing, it tries next tick.
        let order = Order { kind: *kind, count: 4, most: 6, range: 4, entity: None, lit: None, dress: None };
        if make_some(shared, (x, y, z), &order, light, list, rng) {
            *delay = rng.range(SPAWNER_DELAY.0, SPAWNER_DELAY.1) as u32;
            // (The creature in it slows down again.)
            if let Some(block) = crate::statistics::block_id(state) {
                shared.players.broadcast_near(frame(&titan_protocol::packets::play::BlockEvent { pos: (x, y, z), action: 1, param: 0, block }), x, z);
            }
        }
    }
    spawners.retain(|_, (_, delay)| *delay != u32::MAX);
}

/// The minecarts with a spawner in them.
pub(super) fn run_carts(shared: &Shared, players: &[(f64, f64, f64)], light: &Light, list: &mut Vec<Mob>, rng: &mut Rng) {
    for (id, at, mut own) in shared.vehicles.spawners_due(|at, reach| anyone_near(players, at, reach)) {
        if turn(shared, at, &mut own, light, list, rng) {
            shared.players.broadcast(frame(&EntityEvent { entity_id: id, event: 1 }));
            shared.vehicles.set_spawner(id, own);
        }
    }
}

/// The spawners that have something of their own.
pub(super) fn run_cages(shared: &Shared, players: &[(f64, f64, f64)], light: &Light, list: &mut Vec<Mob>, rng: &mut Rng) {
    for (at, mut own) in shared.world.entities().cages_due(|at, reach| anyone_near(players, at, reach) && shared.world.is_resident(at.0 >> 4, at.2 >> 4)) {
        let Some(state) = shared.world.block_at_resident(at.0, at.1, at.2).filter(|s| shared.world.blocks().name_of(*s) == "spawner") else { continue };
        let before = own.iter().find(|f| f.0 == "SpawnData").cloned();
        if turn(shared, at, &mut own, light, list, rng) {
            let same = own.iter().find(|f| f.0 == "SpawnData") == before.as_ref();
            shared.world.entities().set_cage(at, false, own, false);
            if !same {
                crate::script::blocks::show(shared, at);
            }
            if let Some(block) = crate::statistics::block_id(state) {
                shared.players.broadcast_near(frame(&titan_protocol::packets::play::BlockEvent { pos: at, action: 1, param: 0, block }), at.0, at.2);
            }
        }
    }
}

/// What a spawner says of the light its creatures come in: from the blocks and from the sky.
pub(super) fn light_asked(data: &Tag) -> Option<[(i32, i32); 2]> {
    let rules = data.get("custom_spawn_rules")?;
    let between = |key: &str| -> (i32, i32) {
        let n = |t: &Tag| crate::script::snbt::number(t).map(|n| n as i32);
        match rules.get(key) {
            Some(Tag::List(l)) if l.len() == 2 => (n(&l[0]).unwrap_or(0), n(&l[1]).unwrap_or(15)),
            Some(t @ Tag::Compound(_)) => (t.get("min_inclusive").and_then(n).unwrap_or(0), t.get("max_inclusive").and_then(n).unwrap_or(15)),
            Some(t) => n(t).map_or((0, 15), |v| (v, v)),
            None => (0, 15),
        }
    };
    Some([between("block_light_limit"), between("sky_light_limit")])
}

/// The table a spawner dresses its creatures from, and the odds that they drop it.
pub(super) fn dressed_from(data: &Tag) -> Option<(&str, f32)> {
    let e = data.get("equipment")?;
    Some((e.get("loot_table")?.as_str()?.trim_start_matches("minecraft:"), e.get("slot_drop_chances").and_then(crate::script::snbt::number).unwrap_or(0.085) as f32))
}

/// One go of a spawner by what it keeps (`own`), which is changed for the next. False if it is to
/// try again next tick.
fn turn(shared: &Shared, at: (i32, i32, i32), own: &mut Vec<(String, Tag)>, light: &Light, list: &mut Vec<Mob>, rng: &mut Rng) -> bool {
        let int = |own: &[(String, Tag)], k: &str, usual: i32| own.iter().find(|f| f.0 == k).and_then(|f| crate::script::snbt::number(&f.1)).map_or(usual, |n| n as i32);
        let data = own.iter().find(|f| f.0 == "SpawnData").map(|f| f.1.clone()).or_else(|| choose(own, rng));
        let wait = data.is_none_or(|data| {
            let Some(entity) = data.get("entity") else { return true };
            let Some(kind) = entity.get("id").and_then(Tag::as_str).and_then(|n| Kind::of_structure(n.trim_start_matches("minecraft:"))) else { return true };
            let order = Order {
                kind,
                count: int(own, "SpawnCount", 4).clamp(0, 256),
                most: int(own, "MaxNearbyEntities", 6),
                range: int(own, "SpawnRange", 4).clamp(0, 128),
                entity: matches!(entity, Tag::Compound(f) if f.len() > 1).then_some(entity),
                lit: light_asked(&data),
                dress: dressed_from(&data),
            };
            make_some(shared, at, &order, light, list, rng)
        });
        if !wait {
            return false;
        }
        let (least, most) = (int(own, "MinSpawnDelay", 200), int(own, "MaxSpawnDelay", 800));
        let delay = if most <= least { least } else { rng.range(f64::from(least), f64::from(most)) as i32 };
        crate::script::snbt::put(own, "Delay", Tag::Short(delay.clamp(0, i32::from(i16::MAX)) as i16));
        if let Some(next) = choose(own, rng) {
            crate::script::snbt::put(own, "SpawnData", next);
        }
        true
}

/// One of what a spawner may make next, by weight.
fn choose(own: &[(String, Tag)], rng: &mut Rng) -> Option<Tag> {
    let all = own.iter().find(|f| f.0 == "SpawnPotentials")?.1.as_list()?;
    let weight = |t: &Tag| t.get("weight").and_then(crate::script::snbt::number).unwrap_or(0.0).clamp(0.0, 1.0e9) as u64;
    let total: u64 = all.iter().map(weight).sum();
    let mut pick = rng.next().checked_rem(total)?;
    all.iter().find(|t| {
        let w = weight(t);
        let here = pick < w;
        pick = pick.saturating_sub(w);
        here
    })?.get("data").cloned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_minecart_spawns_what_it_says_and_waits() {
        let shared = crate::script::tests::flat(None);
        shared.world.work_out_light(0, 0);
        let tag = crate::script::snbt::parse("{Delay: 0s, SpawnRange: 1, SpawnCount: 3, SpawnData: {entity: {id: \"minecraft:zombie\", CustomName: \"Bob\"}, custom_spawn_rules: {block_light_limit: [0, 15], sky_light_limit: [0, 15]}}, SpawnPotentials: [{weight: 1, data: {entity: {id: \"minecraft:pig\"}}}]}").unwrap();
        let cart = crate::things::summon(&shared, "spawner_minecart", (8.5, -60.0, 8.5), &tag).unwrap();
        let light = Light::dimmed(&shared, 0);
        let mut state = shared.mobs.state();
        let State { list, rng, .. } = &mut *state;
        run_carts(&shared, &[(60.5, -60.0, 8.5)], &light, list, rng);
        assert!(list.is_empty(), "nobody near");
        for _ in 0..100 {
            run_carts(&shared, &[(9.5, -60.0, 8.5)], &light, list, rng);
        }
        assert!((1..=3).contains(&list.len()) && list.iter().all(|m| m.kind == Kind::Zombie && m.name.is_some()), "{}", list.len());
        drop(state);
        let now = crate::things::nbt_of(&shared, cart).unwrap();
        assert!(now.get("Delay").and_then(crate::script::snbt::number).is_some_and(|d| d > 90.0));
        assert_eq!(now.get("SpawnData").and_then(|d| d.get("entity")?.get("id")?.as_str()), Some("minecraft:pig"));
    }

    #[test]
    fn a_boat_is_in_the_way_of_a_creature() {
        let shared = crate::script::tests::flat(None);
        crate::things::summon(&shared, "oak_boat", (8.5, -60.0, 8.5), &Tag::Compound(Vec::new())).unwrap();
        let mut solid = Vec::new();
        shared.vehicles.hulls(&mut solid);
        let world = physics::World { shared: &shared, on_lava: false };
        let build = physics::Build { width: 0.6, height: 1.8, step: 0.0, jump: 0.0, gravity: 0.08, on_lava: false, low: false, feel: Default::default() };
        let mut body = physics::Body { pos: (6.0, -60.0, 8.5), vel: (3.0, 0.0, 0.0), on_ground: true, ..Default::default() };
        physics::move_among(&world, &mut body, &build, &solid);
        assert!(body.horizontal_collision && body.pos.0 < 7.6, "{:?}", body.pos);
    }
}
