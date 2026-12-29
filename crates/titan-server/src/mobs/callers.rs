//! Those that come to a village of their own accord: zombies laying siege to it
//! (`VillageSiege`), the cats it draws (`CatSpawner`), and the wandering trader,
//! who makes for its bell and stays about it.

use std::collections::HashSet;

use super::raiding::{at, claims, near_village, section, walk};
use super::{Kept, Kind, Light, Mob, Rng, STAYS, cell, firm, make, standable};
use crate::state::Shared;

type Pos = (i32, i32, i32);
type Away = std::collections::HashMap<(i32, i32), Vec<Kept>>;

/// When the dice are thrown for a siege: midnight (the `roll_village_siege` marker).
const ROLL: i64 = 18_000;

/// The siege there may be, and how long until the next cat.
#[derive(Default)]
pub(super) struct Due {
    tonight: bool,
    /// Where the zombies come from, and how many are still to.
    siege: Option<(Pos, u32)>,
    cat: u32,
}

/// One tick of what comes to villages. `dark`: the sun is down, and monsters may come.
pub(super) fn tick(shared: &Shared, due: &mut Due, dark: bool, list: &mut Vec<Mob>, away: &Away, ticks: i64, rng: &mut Rng) {
    besiege(shared, due, dark, list, away, ticks, rng);
    due.cat = due.cat.saturating_sub(1);
    if due.cat == 0 {
        due.cat = 1200;
        bring_cat(shared, list, away, rng);
    }
}

fn besiege(shared: &Shared, due: &mut Due, dark: bool, list: &mut Vec<Mob>, away: &Away, ticks: i64, rng: &mut Rng) {
    if !dark {
        (due.tonight, due.siege) = (false, None);
        return;
    }
    if shared.clock_total(crate::clock::OVERWORLD).rem_euclid(24_000) == ROLL {
        due.tonight = rng.next() % 10 == 0;
    }
    // (Somebody in a village is looked for once a second, not every tick.)
    if !due.tonight || ticks % if due.siege.is_some() { 3 } else { 20 } != 0 {
        return;
    }
    let village = || claims(list, away).into_iter().map(section).collect::<HashSet<Pos>>();
    match due.siege {
        None => {
            let here: Vec<Pos> = shared.players.lively().into_iter().map(at).collect();
            if here.is_empty() {
                return;
            }
            let village = village();
            let Some(p) = here.into_iter().find(|p| near_village(&village, *p, 1) && shared.world.biome_at(p.0, p.1, p.2) != "mushroom_fields") else { return };
            for _ in 0..10 {
                let (sin, cos) = rng.range(0.0, std::f64::consts::TAU).sin_cos();
                let from = (p.0 + cell(cos * 32.0), p.1, p.2 + cell(sin * 32.0));
                if landing(shared, &village, from, rng).is_some() {
                    due.siege = Some((from, 20));
                    return;
                }
            }
            due.tonight = false;
        }
        Some((_, 0)) => (due.tonight, due.siege) = (false, None),
        Some((from, left)) => {
            if let Some(p) = landing(shared, &village(), from, rng) {
                list.push(make(shared, Kind::Zombie, (f64::from(p.0) + 0.5, f64::from(p.1), f64::from(p.2) + 0.5), None, rng));
            }
            due.siege = Some((from, left - 1));
        }
    }
}

/// A dark spot in the village within eight blocks of where a siege comes from.
fn landing(shared: &Shared, village: &HashSet<Pos>, from: Pos, rng: &mut Rng) -> Option<Pos> {
    let light = Light::now(shared);
    (0..10).find_map(|_| {
        let (x, z) = (from.0 + (rng.next() % 16) as i32 - 8, from.2 + (rng.next() % 16) as i32 - 8);
        let y = shared.world.top_block(x, z)?.0 + 1;
        (near_village(village, (x, y, z), 1) && firm(shared, x, y - 1, z) && light.dark(shared, x, y, z, rng)).then_some((x, y, z))
    })
}

/// A cat comes where five beds are slept in and fewer than five cats live, or to a witch's hut
/// without one.
fn bring_cat(shared: &Shared, list: &mut Vec<Mob>, away: &Away, rng: &mut Rng) {
    let here = shared.players.positions();
    if here.is_empty() {
        return;
    }
    let p = at(here[(rng.next() % here.len() as u64) as usize]);
    let mut off = || (8 + (rng.next() % 24) as i32) * if rng.next() % 2 == 0 { -1 } else { 1 };
    let to = (p.0 + off(), p.1, p.2 + off());
    if !standable(shared, to.0, to.1, to.2) || shared.world.blocks().fluid_of(shared.world.block_at_resident(to.0, to.1, to.2).unwrap_or(0)).is_some() {
        return;
    }
    let spot = (f64::from(to.0) + 0.5, f64::from(to.1), f64::from(to.2) + 0.5);
    let cats = |list: &[Mob], across: f64| list.iter().filter(|m| m.kind == Kind::Cat && m.dead == 0 && (m.pos.0 - spot.0).abs() <= across && (m.pos.2 - spot.2).abs() <= across && (m.pos.1 - spot.1).abs() <= 8.5).count();
    let village: HashSet<Pos> = claims(list, away).into_iter().map(section).collect();
    let hut = if near_village(&village, to, 2) {
        let beds: HashSet<Pos> = list.iter().filter(|m| m.kind == Kind::Villager && m.dead == 0).filter_map(|m| m.bed).chain(away.values().flatten().filter(|k| k.kind == Kind::Villager).filter_map(|k| k.bed)).collect();
        let slept = beds.iter().filter(|b| [b.0 - to.0, b.1 - to.1, b.2 - to.2].iter().map(|d| i64::from(*d).pow(2)).sum::<i64>() <= 48 * 48).count();
        if slept <= 4 || cats(list, 48.5) >= 5 {
            return;
        }
        false
    } else {
        if !shared.world.haunts_known(to.0 >> 4, to.2 >> 4) || shared.world.haunt_at(to) != Some("swamp_hut") || cats(list, 16.5) > 0 {
            return;
        }
        true
    };
    let mut cat = make(shared, Kind::Cat, spot, None, rng);
    if hut {
        cat.marks.set |= STAYS;
    }
    list.push(cat);
}

/// Where a wandering trader comes to: a bell within 48 blocks of the player, or the player.
pub(super) fn meeting_place(list: &[Mob], player: Pos) -> Pos {
    let far = |p: &Pos| i64::from(p.0 - player.0).pow(2) + i64::from(p.1 - player.1).pow(2) + i64::from(p.2 - player.2).pow(2);
    list.iter().filter(|m| m.kind == Kind::Villager).filter_map(|m| m.meet).filter(|p| far(p) <= 48 * 48).min_by_key(far).unwrap_or(player)
}

/// A wandering trader with nowhere to go makes for its place, and keeps within sixteen blocks
/// of it after (`WanderToPositionGoal`, `MoveTowardsRestrictionGoal`).
pub(super) fn keep_about(m: &mut Mob) {
    let Some((post, arrived)) = m.view.post else { return };
    let to = (f64::from(post.0) + 0.5, f64::from(post.1), f64::from(post.2) + 0.5);
    let far = (to.0 - m.pos.0).hypot(to.2 - m.pos.2);
    if far <= 2.0 {
        m.view.post = Some((post, true));
    }
    if m.target.is_some() || m.panic > 0 || far <= if arrived { 16.0 } else { 2.0 } {
        return;
    }
    let part = (10.0 / far).min(1.0);
    walk(m, (m.pos.0 + (to.0 - m.pos.0) * part, m.pos.1, m.pos.2 + (to.2 - m.pos.2) * part), None);
    // (The ground there is found as it plans its way.)
    m.view.goal = None;
}

/// Counts down how long a trader or its llama stays. Whether its time is up.
pub(super) fn leaves(m: &mut Mob, traders: &[(uuid::Uuid, u32)]) -> bool {
    use super::leads::End;
    if m.kind == Kind::WanderingTrader {
        if m.view.leaves == 0 || m.view.customer.is_some() {
            return false;
        }
        m.view.leaves -= 1;
        return m.view.leaves == 0;
    }
    let trader = match m.view.lead.as_ref().map(|l| l.to) {
        // Somebody else's now.
        Some(End::Fence(_)) => return false,
        Some(End::Being(who)) => match traders.iter().find(|t| t.0 == who) {
            Some(t) => Some(t.1),
            None => return false,
        },
        None => None,
    };
    if m.tamed || m.rider.is_some() || m.marks.has(STAYS) || m.marks.has(super::AGE_LOCKED) {
        return false;
    }
    // (One led by a trader that never goes goes nonetheless, as in the game.)
    m.view.leaves = trader.unwrap_or(m.view.leaves).saturating_sub(1);
    m.view.leaves == 0
}

#[cfg(test)]
mod tests {
    use super::super::tests::flat_with_a_player;
    use super::*;

    /// A villager with a bed, and the claims of so many more kept in a chunk nobody is near.
    fn hamlet(shared: &Shared, rng: &mut Rng) -> (Vec<Mob>, Away) {
        let mut list = Vec::new();
        for i in 0..5 {
            let mut m = make(shared, Kind::Villager, (12.5, -60.0, 12.5 + f64::from(i)), None, rng);
            m.bed = Some((12, -60, 12 + i));
            list.push(m);
        }
        (list, Away::new())
    }

    #[test]
    fn zombies_besiege_a_village_one_night_in_ten() {
        let shared = flat_with_a_player();
        let mut rng = Rng(5);
        let (mut list, away) = hamlet(&shared, &mut rng);
        shared.set_clock_total(crate::clock::OVERWORLD, ROLL);
        for x in -4..=6 {
            for z in -4..=6 {
                shared.world.work_out_light(x, z);
            }
        }
        let mut due = Due { cat: 100_000, ..Due::default() };
        let mut nights = 0;
        while !due.tonight {
            nights += 1;
            besiege(&shared, &mut due, true, &mut list, &away, 1, &mut rng);
            assert!(nights < 200);
        }
        shared.set_clock_total(crate::clock::OVERWORLD, ROLL + 1);
        for t in 0..400 {
            besiege(&shared, &mut due, true, &mut list, &away, t, &mut rng);
        }
        let zombies: Vec<&Mob> = list.iter().filter(|m| m.kind == Kind::Zombie).collect();
        assert!((1..=20).contains(&zombies.len()), "{}", zombies.len());
        assert!(!due.tonight && due.siege.is_none(), "and that was it");
        // By day there is none.
        due.tonight = true;
        besiege(&shared, &mut due, false, &mut list, &away, 20, &mut rng);
        assert!(!due.tonight);
    }

    #[test]
    fn cats_come_to_a_village_with_five_beds_until_there_are_enough() {
        let shared = flat_with_a_player();
        let mut rng = Rng(5);
        let (mut list, away) = hamlet(&shared, &mut rng);
        for _ in 0..200 {
            bring_cat(&shared, &mut list, &away, &mut rng);
        }
        let cats = list.iter().filter(|m| m.kind == Kind::Cat).count();
        // (Five within 48 blocks of where the next would be, so a few more at the edges.)
        assert!((5..=14).contains(&cats), "{cats}");
        list.retain(|m| m.kind == Kind::Villager);
        list.pop();
        bring_cat(&shared, &mut list, &away, &mut rng);
        assert_eq!(list.len(), 4, "four beds are too few");
    }

    #[test]
    fn a_trader_goes_to_the_bell_and_leaves_with_its_llama_when_its_time_is_up() {
        let shared = flat_with_a_player();
        let mut rng = Rng(5);
        let (mut list, _) = hamlet(&shared, &mut rng);
        list[2].meet = Some((20, -60, 20));
        assert_eq!(meeting_place(&list, (12, -60, 12)), (20, -60, 20));
        let mut trader = make(&shared, Kind::WanderingTrader, (40.5, -60.0, 20.5), None, &mut rng);
        (trader.view.leaves, trader.view.post) = (3, Some(((20, -60, 20), false)));
        keep_about(&mut trader);
        assert_eq!(trader.target, Some((30.5, 20.5)), "ten blocks at a time");
        let mut llama = make(&shared, Kind::TraderLlama, (41.5, -60.0, 20.5), None, &mut rng);
        super::super::leads::tie_together(&shared, &mut llama, &trader);
        assert!(!leaves(&mut trader, &[]) && !leaves(&mut llama, &[(trader.uuid, 2)]));
        assert!(!leaves(&mut trader, &[]) && leaves(&mut llama, &[(trader.uuid, 1)]) && leaves(&mut trader, &[]));
        // One out of an egg never goes; a llama of somebody's stays too.
        trader.view.leaves = 0;
        llama.tamed = true;
        assert!(!leaves(&mut trader, &[]) && !leaves(&mut llama, &[]));
    }
}
