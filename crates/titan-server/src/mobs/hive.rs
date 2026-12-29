//! Bees and their hives (the game's `BeehiveBlockEntity` and `BeehiveBlock`): going in and
//! coming out, the honey they bring, and what they do when a hive is robbed, broken or burns.
//! Bees that are in are part of what the hive keeps, saved with it and carried by its item.

use super::*;
use crate::blockentity::Occupant;

type Pos = (i32, i32, i32);

/// The most bees a hive has room for.
const ROOM: usize = 3;
/// How long a bee stays in, with nectar and without.
const STAY: (i32, i32) = (2400, 600);

/// What of a bee a hive does not keep.
const LEFT_OUT: [&str; 26] = [
    "Air", "drop_chances", "equipment", "Brain", "CanPickUpLoot", "DeathTime", "fall_distance", "FallFlying", "Fire", "HurtTime", "LeftHanded", "Motion", "NoGravity", "OnGround", "PortalCooldown", "Pos",
    "Rotation", "sleeping_pos", "CannotEnterHiveTicks", "TicksSincePollination", "CropsGrownSincePollination", "hive_pos", "Passengers", "leash", "UUID", "PersistenceRequired",
];

pub fn is_hive(name: &str) -> bool {
    matches!(name, "bee_nest" | "beehive")
}

fn hive_at(shared: &Shared, at: Pos) -> Option<u16> {
    shared.world.block_at_resident(at.0, at.1, at.2).filter(|s| is_hive(shared.world.blocks().name_of(*s)))
}

/// A nest the land came with, or a tree grew, has two or three bees in it.
pub fn fill(shared: &Shared, at: Pos, roll: &mut dyn FnMut() -> u32) {
    let bees = (0..2 + roll() % 2).map(|_| Occupant::new((roll() % 599) as i32)).collect();
    shared.world.entities().set_bees(at, bees);
}

/// Whether there is fire right by a hive: its bees keep out of it, and leave it.
fn burning(shared: &Shared, at: Pos) -> bool {
    let blocks = shared.world.blocks();
    (-1..=1).any(|x| (-1..=1).any(|y| (-1..=1).any(|z| shared.world.block_at_resident(at.0 + x, at.1 + y, at.2 + z).is_some_and(|s| matches!(blocks.name_of(s), "fire" | "soul_fire")))))
}

/// Whether a lit campfire below smokes a place (`CampfireBlock.isSmokeyPos`): five blocks
/// down at most, and nothing solid between them, but for what stands on the fire itself.
pub fn smoked(shared: &Shared, at: Pos) -> bool {
    let blocks = shared.world.blocks();
    let lit = |y: i32| shared.world.block_at_resident(at.0, y, at.2).is_some_and(|s| blocks.name_of(s).ends_with("campfire") && blocks.property(s, "lit") == Some("true"));
    for y in (at.1 - 5..at.1).rev() {
        if lit(y) {
            return true;
        }
        if !passable(shared, at.0, y, at.2) {
            return lit(y - 1);
        }
    }
    false
}

/// What a bee makes of its hive: one that is gone it forgets, and with none it looks for one
/// with room within twenty blocks now and then, when it would go in.
pub(super) fn mind(shared: &Shared, m: &mut Mob) {
    let beat = |every: i64| (shared.world_ticks() + i64::from(m.id)).rem_euclid(every) == 0;
    match m.hive {
        Some(at) => {
            if beat(30) && shared.world.is_resident(at.0 >> 4, at.2 >> 4) && hive_at(shared, at).is_none() {
                m.hive = None;
            }
        }
        None if beat(200) && m.angry == 0 && m.charge == 0 && m.view.stay_out == 0 && (m.sheared || bees_stay_in(shared, (cell(m.pos.0), cell(m.pos.1), cell(m.pos.2)))) => {
            let here = (cell(m.pos.0), cell(m.pos.1), cell(m.pos.2));
            let far = |p: &Pos| (p.0 - here.0).pow(2) + (p.1 - here.1).pow(2) + (p.2 - here.2).pow(2);
            let mut near: Vec<Pos> = Vec::new();
            for cx in (here.0 - 20) >> 4..=(here.0 + 20) >> 4 {
                for cz in (here.2 - 20) >> 4..=(here.2 + 20) >> 4 {
                    if shared.world.is_resident(cx, cz) {
                        near.extend(shared.world.find_in_chunk(cx, cz, is_hive));
                    }
                }
            }
            m.hive = near.into_iter().filter(|p| far(p) <= 400 && shared.world.entities().bees_in(*p) < ROOM).min_by_key(far);
        }
        None => {}
    }
}

fn sound(shared: &Shared, name: &str, at: Pos) {
    crate::redstone::sound(shared, name, at, 1.0, 1.0);
}

/// Bees going into their hives this tick become part of them; those that have been in long
/// enough come out in front once it is day and dry, the nectar they brought filling the
/// hive a step (now and then two). From fire they flee whatever the hour.
pub(super) fn tick(shared: &Shared, list: &mut Vec<Mob>, ticks: i64, rng: &mut Rng) {
    let kept = shared.world.entities();
    let mut i = 0;
    while i < list.len() {
        if std::mem::take(&mut list[i].view.entering) {
            let hive = list[i].hive.filter(|h| hive_at(shared, *h).is_some() && !burning(shared, *h));
            let mut inside = hive.map_or_else(Vec::new, |h| kept.bees(h));
            if let (Some(hive), true) = (hive, inside.len() < ROOM) {
                let bee = list.swap_remove(i);
                shared.players.broadcast_near(frame(&RemoveEntities { entity_ids: vec![bee.id] }), cell(bee.pos.0), cell(bee.pos.2));
                sound(shared, "block.beehive.enter", hive);
                inside.push(kept_of(&bee));
                kept.set_bees(hive, inside);
                continue;
            }
            // Full: it looks for another.
            if inside.len() >= ROOM {
                list[i].hive = None;
            }
        }
        i += 1;
    }
    for (hive, due) in kept.tick_hives(|p| shared.world.is_resident(p.0 >> 4, p.2 >> 4)) {
        let Some(state) = hive_at(shared, hive) else { continue };
        let stay_in = bees_stay_in(shared, hive);
        if rng.unit() < 0.005 {
            sound(shared, "block.beehive.work", hive);
        }
        let fled = (ticks + i64::from(hive.0)) % 10 == 0 && burning(shared, hive);
        if !fled && (!due || stay_in || front(shared, hive, state).1) {
            continue;
        }
        let (out, stay): (Vec<Occupant>, Vec<Occupant>) = kept.bees(hive).into_iter().partition(|b| fled || b.ticks > b.least);
        kept.set_bees(hive, stay);
        for bee in out {
            let Some(mut bee) = release(shared, hive, state, bee, rng) else { continue };
            if bee.sheared && !fled {
                bee.sheared = false;
                bee.view.crops_grown = 0;
                let blocks = shared.world.blocks();
                let now = hive_at(shared, hive).unwrap_or(state);
                let level = blocks.property(now, "honey_level").and_then(|l| l.parse::<u8>().ok()).unwrap_or(0);
                if level < 5 {
                    let more = if rng.next() % 100 == 0 { 2 } else { 1 };
                    let _ = shared.edit_block(hive, blocks.changed(now, &[("honey_level", &(level + more).min(5).to_string())]));
                }
            }
            show(shared, &bee);
            list.push(bee);
        }
    }
}

/// A bee as its hive keeps it.
fn kept_of(bee: &Mob) -> Occupant {
    let mut tag = Kept::of(bee).to_game();
    if let crate::nbt::Tag::Compound(fields) = &mut tag {
        fields.retain(|(k, _)| !LEFT_OUT.contains(&k.as_str()));
    }
    Occupant { bee: tag, ticks: 0, least: if bee.sheared { STAY.0 } else { STAY.1 } }
}

/// The way out of a hive, and whether it is blocked.
fn front(shared: &Shared, hive: Pos, state: u16) -> ((f64, f64), bool) {
    let step = match shared.world.blocks().property(state, "facing") {
        Some("north") => (0, -1),
        Some("east") => (1, 0),
        Some("west") => (-1, 0),
        _ => (0, 1),
    };
    ((f64::from(step.0), f64::from(step.1)), !passable(shared, hive.0 + step.0, hive.1, hive.2 + step.1))
}

/// A bee come out of its hive, in front of it (or in the middle, where that is blocked).
fn release(shared: &Shared, hive: Pos, state: u16, o: Occupant, rng: &mut Rng) -> Option<Mob> {
    use crate::nbt::Tag;
    let mut tag = o.bee;
    if let Tag::Compound(fields) = &mut tag {
        fields.retain(|(k, _)| !LEFT_OUT.contains(&k.as_str()));
        crate::script::snbt::put(fields, "Pos", Tag::List(vec![Tag::Double(0.0), Tag::Double(0.0), Tag::Double(0.0)]));
    }
    let mut kept = Kept::from_game(&tag, rng).filter(|k| k.kind == Kind::Bee)?;
    let a = kept.kind.attr();
    let (step, blocked) = front(shared, hive, state);
    let out = if blocked { 0.0 } else { 0.55 + a.width / 2.0 };
    kept.pos = (f64::from(hive.0) + 0.5 + out * step.0, f64::from(hive.1) + 0.5 - a.height / 2.0, f64::from(hive.2) + 0.5 + out * step.1);
    // It has grown while it was in.
    if kept.baby != ALWAYS_A_BABY {
        kept.baby = kept.baby.saturating_sub(o.ticks.max(0) as u32);
    }
    let mut bee = back(shared, kept, Some((hive.0 >> 4, hive.2 >> 4)), rng);
    (bee.hive, bee.view.stay_out) = (Some(hive), 400);
    sound(shared, "block.beehive.exit", hive);
    Some(bee)
}

/// Everyone sees how a bee is: angry, without its sting, or carrying nectar.
fn show(shared: &Shared, m: &Mob) {
    let look = if m.angry > 0 { 2 } else { 0 } | if m.charge > 0 { 4 } else { 0 } | if m.sheared { BEE_NECTAR } else { 0 };
    shared.players.broadcast_near(frame(&SetEntityData { entity_id: m.id, entries: vec![DataEntry::Byte(BEE_FLAGS, look)] }), cell(m.pos.0), cell(m.pos.2));
}

fn anger(shared: &Shared, m: &mut Mob, who: Uuid, at: (f64, f64, f64)) {
    m.angry = ANGRY_TICKS;
    (m.prey, m.view.grudge) = (Some(who), Some(who));
    m.target = Some((at.0, at.2));
    m.high = at.1;
    show(shared, m);
}

impl Mobs {
    /// Lets out the bees that were in a hive (`state`) all at once: it was robbed, broken or
    /// blown up. `by` is the player who did it: bees near go for them, but for a smoked hive's.
    pub fn empty_hive(&self, shared: &Shared, hive: Pos, state: u16, bees: Vec<Occupant>, by: Option<Uuid>) {
        if bees.is_empty() {
            return;
        }
        let calm = smoked(shared, hive);
        let by = by.and_then(|who| shared.players.targets().into_iter().find(|t| t.0 == who));
        let mut held = self.state();
        let State { list, rng, .. } = &mut *held;
        for bee in bees {
            let Some(mut bee) = release(shared, hive, state, bee, rng) else { continue };
            bee.view.stay_out = 0;
            if let Some((who, at)) = by.filter(|(_, p)| (p.0 - bee.pos.0).powi(2) + (p.1 - bee.pos.1).powi(2) + (p.2 - bee.pos.2).powi(2) <= 16.0) {
                if calm {
                    bee.view.stay_out = 400;
                } else {
                    anger(shared, &mut bee, who, at);
                }
            }
            show(shared, &bee);
            list.push(bee);
        }
    }

    /// The bees within eight blocks of a hive (six up or down) that are after nobody each go
    /// for one of the players there.
    pub fn anger_near_hive(&self, shared: &Shared, hive: Pos) {
        let near = |p: &(f64, f64, f64)| (p.0 - f64::from(hive.0) - 0.5).abs() <= 8.5 && (p.1 - f64::from(hive.1) - 0.5).abs() <= 6.5 && (p.2 - f64::from(hive.2) - 0.5).abs() <= 8.5;
        let players: Vec<_> = shared.players.targets().into_iter().filter(|(_, p)| near(p)).collect();
        if players.is_empty() {
            return;
        }
        let mut held = self.state();
        let State { list, rng, .. } = &mut *held;
        for m in list.iter_mut().filter(|m| m.kind == Kind::Bee && m.dead == 0 && m.charge == 0 && m.prey.is_none() && near(&m.pos)) {
            let (who, at) = players[(rng.next() % players.len() as u64) as usize];
            anger(shared, m, who, at);
        }
    }

    /// Someone took a hive's honey, or a dispenser did: its bees come out over it, unless a
    /// campfire's smoke keeps them calm.
    pub fn hive_robbed(&self, shared: &Shared, hive: Pos, state: u16, by: Uuid) {
        let kept = shared.world.entities();
        if smoked(shared, hive) || kept.bees_in(hive) == 0 {
            return;
        }
        self.anger_near_hive(shared, hive);
        let bees = kept.bees(hive);
        kept.set_bees(hive, Vec::new());
        self.empty_hive(shared, hive, state, bees, Some(by));
    }

    /// As [`hive_robbed`](Self::hive_robbed), by a dispenser: nobody is blamed, and the bees
    /// stay in at night, in rain and where the way out is blocked.
    pub fn hive_milked(&self, shared: &Shared, hive: Pos, state: u16) {
        if bees_stay_in(shared, hive) || front(shared, hive, state).1 {
            return;
        }
        let bees = shared.world.entities().bees(hive);
        shared.world.entities().set_bees(hive, Vec::new());
        self.empty_hive(shared, hive, state, bees, None);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mobs::tests::flat_with_a_player;

    const NEST: Pos = (0, -57, 0);

    fn nest(shared: &Shared, bees: usize) -> u16 {
        let state = shared.world.blocks().parse_state("bee_nest[facing=south,honey_level=5]").unwrap();
        shared.edit_block(NEST, state).unwrap();
        shared.world.entities().set_bees(NEST, (0..bees).map(|_| Occupant::new(0)).collect());
        state
    }

    fn bees(shared: &Shared) -> Vec<(bool, bool)> {
        shared.mobs.state().list.iter().filter(|m| m.kind == Kind::Bee).map(|m| (m.sheared, m.angry > 0)).collect()
    }

    #[test]
    fn a_hive_keeps_its_bees_and_lets_them_out() {
        let shared = flat_with_a_player();
        nest(&shared, 2);
        // They are part of what it keeps: saved, read again, and gone with the block.
        let data = crate::script::data::block_nbt(&shared, NEST).unwrap();
        assert_eq!(data.get("bees").and_then(crate::nbt::Tag::as_list).map(<[_]>::len), Some(2));
        shared.world.entities().set_bees(NEST, Vec::new());
        crate::script::data::set_block_nbt(&shared, NEST, &data);
        assert_eq!(shared.world.entities().bees_in(NEST), 2);
        let path = std::env::temp_dir().join(format!("titan-hives-{}.json", std::process::id()));
        shared.world.entities().save(&path).unwrap();
        let again = crate::blockentity::BlockEntities::load(&path);
        std::fs::remove_file(&path).unwrap();
        assert_eq!(again.bees(NEST), shared.world.entities().bees(NEST));
        for t in 1..=650 {
            shared.mobs.tick(&shared, t);
        }
        assert_eq!((shared.world.entities().bees_in(NEST), bees(&shared).len()), (0, 2));
        // A baby with nectar is the same when it comes out.
        let mut bee = shared.mobs.state().list.pop().unwrap();
        (bee.sheared, bee.baby) = (true, 9000);
        let mut o = kept_of(&bee);
        assert_eq!(o.least, 2400);
        o.ticks = 1000;
        let out = release(&shared, NEST, shared.world.block_at(0, -57, 0).unwrap(), o, &mut Rng(4)).unwrap();
        assert_eq!((out.sheared, out.baby, out.hive), (true, 8000, Some(NEST)));
    }

    #[test]
    fn a_robbed_hives_bees_are_cross_unless_smoked() {
        let shared = flat_with_a_player();
        let who = crate::script::tests::player(&shared, "Robber", (0.5, -58.0, 2.5));
        shared.players.set_game_mode("Robber", 0);
        let state = nest(&shared, 3);
        shared.mobs.hive_robbed(&shared, NEST, state, who);
        assert_eq!(bees(&shared), [(false, true); 3]);
        shared.mobs.state().list.clear();
        let state = nest(&shared, 3);
        shared.edit_block((0, -60, 0), shared.world.blocks().parse_state("campfire[lit=true]").unwrap()).unwrap();
        assert!(smoked(&shared, NEST));
        shared.mobs.hive_robbed(&shared, NEST, state, who);
        assert!(bees(&shared).is_empty() && shared.world.entities().bees_in(NEST) == 3);
        // Fire by it drives them out.
        shared.edit_block((1, -57, 0), shared.world.blocks().state_of("fire").unwrap()).unwrap();
        for t in 1..=12 {
            shared.mobs.tick(&shared, t);
        }
        assert_eq!(bees(&shared).len(), 3);
    }

    #[test]
    fn a_hive_taken_with_silk_touch_keeps_its_bees_in_its_item() {
        let shared = flat_with_a_player();
        let state = nest(&shared, 3);
        let kept = crate::building::kept_by(&shared, NEST, Some(state));
        let made = |text: &str| crate::menu::Stack::from_raw(&crate::playerdata::item_from_tag(&crate::script::snbt::parse(text).unwrap()).unwrap());
        let axe = made("{id:\"iron_axe\",count:1,components:{enchantments:{silk_touch:1}}}");
        let fallen = crate::script::loot::block(&shared, NEST, state, Some(&axe), kept, None);
        shared.edit_block(NEST, 0).unwrap();
        assert_eq!(shared.world.entities().bees_in(NEST), 0);
        shared.edit_block(NEST, state).unwrap();
        crate::building::settle_in(&shared, NEST, "bee_nest", &crate::menu::Stack::from_raw(&fallen[0]));
        assert_eq!(shared.world.entities().bees_in(NEST), 3);
    }
}
