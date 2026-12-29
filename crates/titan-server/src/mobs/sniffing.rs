//! A sniffer about its business (the game's `SnifferAi`): it scents the air, sniffs out a spot
//! with something in it, goes there and digs it up, and is pleased with itself.

use super::copper::heard;
use super::*;

type Cell = (i32, i32, i32);

const IDLES: u8 = 0;
const HAPPY: u8 = 1;
const SCENTS: u8 = 2;
const SNIFFS: u8 = 3;
const SEARCHES: u8 = 4;
const DIGS: u8 = 5;
const RISES: u8 = 6;
/// Where its state is in its data, and the number of that kind of data.
const STATE: (u8, i32) = (18, 36);
/// How long it leaves the ground alone after digging something up.
const RESTS: u16 = 9600;

#[derive(Default)]
pub(super) struct Nose {
    state: u8,
    /// Ticks of what it is at yet, or before it does something next.
    left: u16,
    rest: u16,
    spot: Option<(f64, f64, f64)>,
    dug: Vec<Cell>,
}

pub(super) fn data(m: &Mob) -> Option<DataEntry> {
    (m.kind == Kind::Sniffer && m.view.nose.state != IDLES).then(|| DataEntry::Raw(STATE.0, STATE.1, vec![m.view.nose.state]))
}

/// Digging and getting up, it stays where it is.
pub(super) fn still(m: &Mob) -> bool {
    matches!(m.view.nose.state, DIGS | RISES)
}

/// It hurries to where it smelt something.
pub(super) fn hurries(m: &mut Mob) {
    if m.view.nose.state == SEARCHES {
        m.view.speed_mod = Some(1.25);
    }
}

/// With its nose to the ground it is quiet.
pub(super) fn quiet(m: &Mob) -> bool {
    matches!(m.view.nose.state, DIGS | SEARCHES)
}

fn goes(shared: &Shared, m: &mut Mob, state: u8, ticks: u16) {
    m.view.nose.left = ticks;
    if m.view.nose.state == state {
        return;
    }
    m.view.nose.state = state;
    shared.players.broadcast_near(frame(&SetEntityData { entity_id: m.id, entries: vec![DataEntry::Raw(STATE.0, STATE.1, vec![state])] }), cell(m.pos.0), cell(m.pos.2));
    match state {
        SCENTS => heard(shared, m, "entity.sniffer.scenting"),
        SNIFFS => heard(shared, m, "entity.sniffer.sniffing"),
        RISES => heard(shared, m, "entity.sniffer.digging_stop"),
        HAPPY => heard(shared, m, "entity.sniffer.happy"),
        DIGS => shared.players.broadcast_near(frame(&EntityEvent { entity_id: m.id, event: 63 }), cell(m.pos.0), cell(m.pos.2)),
        _ => {}
    }
}

fn stops(shared: &Shared, m: &mut Mob) {
    if m.view.nose.spot.take().is_some() {
        m.target = None;
        m.path.clear();
    }
    goes(shared, m, IDLES, 5);
}

/// The block its nose is at: over two blocks ahead of it.
fn snout(m: &Mob) -> Cell {
    let turned = f64::from(m.yaw).to_radians();
    (cell(m.pos.0 - turned.sin() * 2.25), cell(m.pos.1 + 0.2), cell(m.pos.2 + turned.cos() * 2.25))
}

fn diggable(shared: &Shared, m: &Mob, at: Cell) -> bool {
    crate::script::packs::in_tag("block", "sniffer_diggable_block", block_here(shared, at.0, at.1, at.2)) && !m.view.nose.dug.contains(&at)
}

pub(super) fn mind(shared: &Shared, m: &mut Mob, rng: &mut Rng) {
    m.view.nose.rest = m.view.nose.rest.saturating_sub(1);
    let left = m.view.nose.left.saturating_sub(1);
    m.view.nose.left = left;
    let state = m.view.nose.state;
    let few = |rng: &mut Rng, least: u64, most: u64| (least + rng.next() % (most - least + 1)) as u16;
    // Frightened, fed, courting, afloat, led or carried, it has no nose for anything.
    let able = m.panic == 0 && !m.view.tempted && m.love == 0 && m.mount.is_none() && m.view.lead.is_none() && !water_at(shared, cell(m.pos.0), cell(m.pos.1 + 0.1), cell(m.pos.2));
    let snout = snout(m);
    let ground = (snout.0, snout.1 - 1, snout.2);
    match state {
        SNIFFS | SEARCHES | DIGS if !able || m.baby > 0 => stops(shared, m),
        SNIFFS if left == 0 => {
            goes(shared, m, IDLES, 5);
            let spot = (0..5).filter_map(|i| random_spot(shared, m, 10 + 2 * i, 3, true, rng)).find(|to| diggable(shared, m, (cell(to.0), cell(to.1) - 1, cell(to.2))));
            if let Some(to) = spot {
                m.view.nose.spot = Some(to);
                m.path.clear();
                goes(shared, m, SEARCHES, 600);
            }
        }
        SEARCHES => {
            let to = m.view.nose.spot.unwrap_or(m.pos);
            if (to.0 - m.pos.0).hypot(to.2 - m.pos.2) > 1.0 && left > 0 {
                if m.target.is_none() {
                    m.repath = 0;
                }
                (m.target, m.view.goal, m.high) = (Some((to.0, to.2)), Some(to), to.1);
                return;
            }
            stops(shared, m);
            if m.on_ground && diggable(shared, m, ground) {
                let ticks = few(rng, 160, 180);
                goes(shared, m, DIGS, ticks);
                // (How far along it is, for the seed.)
                m.view.nose.spot = Some((f64::from(ticks), 0.0, 0.0));
            }
        }
        DIGS => {
            m.wait = m.wait.max(5);
            if !diggable(shared, m, ground) {
                m.view.nose.spot = None;
                return goes(shared, m, IDLES, 5);
            }
            let whole = m.view.nose.spot.map_or(0, |s| s.0 as u16);
            if whole - left == 120 {
                let at = (f64::from(snout.0), f64::from(snout.1), f64::from(snout.2));
                for stack in crate::script::loot::named("gameplay/sniffer_digging", &crate::script::loot::Case::at(shared, at)).unwrap_or_default() {
                    shared.drops.spawn(&shared.players, shared.next_entity_id(), at, stack);
                }
                heard(shared, m, "entity.sniffer.drop_seed");
            }
            if left == 0 {
                (m.view.nose.spot, m.view.nose.rest) = (None, RESTS);
                goes(shared, m, RISES, 40);
            }
        }
        RISES => {
            m.wait = m.wait.max(5);
            if left == 0 {
                m.view.nose.dug.insert(0, (cell(m.pos.0), cell(m.pos.1 - 0.01), cell(m.pos.2)));
                m.view.nose.dug.truncate(21);
                let ticks = few(rng, 40, 100);
                goes(shared, m, HAPPY, ticks);
            }
        }
        _ if left > 0 || m.target.is_some() => {}
        IDLES if m.panic == 0 && !m.view.tempted && m.view.flee.is_none() => match rng.next() % 8 {
            0 if m.love == 0 => {
                let ticks = few(rng, 40, 80);
                goes(shared, m, SCENTS, ticks);
            }
            1 if able && m.baby == 0 && m.on_ground && m.view.nose.rest == 0 => {
                let ticks = few(rng, 40, 80);
                goes(shared, m, SNIFFS, ticks);
            }
            2 if m.wait == 0 && m.view.lead.is_none() => {
                if let Some(to) = random_spot(shared, m, 10, 7, true, rng) {
                    (m.target, m.view.goal, m.repath) = (Some((to.0, to.2)), Some(to), 0);
                }
            }
            _ => m.view.nose.left = few(rng, 5, 20),
        },
        IDLES => {}
        _ => goes(shared, m, IDLES, 5),
    }
}

/// What of this is kept, as the game keeps its brain.
pub(super) fn memories(m: &(u16, Vec<Cell>)) -> Vec<(String, crate::nbt::Tag)> {
    use crate::nbt::{compound, Tag};
    let mut out = Vec::new();
    if m.0 > 0 {
        out.push(("minecraft:sniff_cooldown".to_owned(), compound([("value", Tag::Compound(Vec::new())), ("ttl", Tag::Long(i64::from(m.0)))])));
    }
    if !m.1.is_empty() {
        let at = |c: &Cell| compound([("dimension", Tag::String("minecraft:overworld".to_owned())), ("pos", Tag::IntArray(vec![c.0, c.1, c.2]))]);
        out.push(("minecraft:sniffer_explored_positions".to_owned(), compound([("value", Tag::List(m.1.iter().map(at).collect()))])));
    }
    out
}

pub(super) fn kept(m: &Mob) -> (u16, Vec<Cell>) {
    (m.view.nose.rest, m.view.nose.dug.clone())
}

pub(super) fn put(m: &mut Mob, (rest, dug): (u16, Vec<Cell>)) {
    (m.view.nose.rest, m.view.nose.dug) = (rest, dug);
}

pub(super) fn from_game(tag: &crate::nbt::Tag) -> (u16, Vec<Cell>) {
    use crate::nbt::Tag;
    let memory = |name: &str| tag.get("Brain")?.get("memories")?.get(name);
    let rest = memory("minecraft:sniff_cooldown").and_then(|m| m.get("ttl")).and_then(crate::script::snbt::number).map_or(0, |n| n.clamp(0.0, f64::from(RESTS)) as u16);
    let dug = memory("minecraft:sniffer_explored_positions").and_then(|m| m.get("value")).and_then(Tag::as_list).unwrap_or(&[]);
    let at = |t: &Tag| match t.get("pos") {
        Some(Tag::IntArray(p)) if p.len() == 3 => Some((p[0], p[1], p[2])),
        _ => None,
    };
    (rest, dug.iter().filter_map(at).take(21).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mobs::tests::flat_with_a_player;

    #[test]
    fn a_sniffer_sniffs_out_a_spot_digs_there_and_rests() {
        let shared = flat_with_a_player();
        let mut m = make(&shared, Kind::Sniffer, (4.5, -60.0, 4.5), Some((0, 0)), &mut Rng(3));
        (m.baby, m.on_ground) = (0, true);
        let id = m.id;
        shared.mobs.state().list.push(m);
        let mut seen: Vec<u8> = Vec::new();
        for t in 0..6000 {
            shared.mobs.tick(&shared, t);
            let state = shared.mobs.with(id, |m| m.view.nose.state).unwrap();
            if seen.last() != Some(&state) {
                seen.push(state);
            }
            if state == HAPPY {
                break;
            }
        }
        let at = seen.windows(4).position(|w| w == [SEARCHES, DIGS, RISES, HAPPY] || w[1..] == [DIGS, RISES, HAPPY]);
        assert!(at.is_some(), "{seen:?}");
        shared.mobs.with(id, |m| {
            assert!(m.view.nose.rest > 9000);
            assert_eq!(m.view.nose.dug.len(), 1);
            let tag = crate::nbt::compound([("Brain", crate::nbt::compound([("memories", crate::nbt::Tag::Compound(memories(&kept(m))))]))]);
            assert_eq!(from_game(&tag), kept(m));
        });
        assert!(!shared.drops.positions().is_empty(), "a seed");
    }
}
