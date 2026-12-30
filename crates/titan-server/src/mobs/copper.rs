//! Copper golems: carrying things from copper chests to other chests, weathering as
//! copper does, being waxed and scraped, and turning to statues and back
//! (after the game's `CopperGolem` and `CopperGolemStatueBlockEntity`).
//!
//! `look` is how weathered one is (0 to 3), `sheared` whether it is waxed, and `work`
//! keeps the tick it weathers next, in two halves, as a golem has no workplace.

use super::*;

const WEATHER_STATE: u8 = 16;
const DOING: u8 = 17;
/// The game's numbers for these two kinds of data.
const DOING_TYPE: i32 = 37;
const WEATHER_TYPE: i32 = 38;
/// Ticks it stands at a chest.
const AT_CHEST: u16 = 60;
/// The slot of the flower on its head, which is the saddle's.
const ANTENNA: u8 = SADDLE_SLOT;
const AGES: [&str; 4] = ["unaffected", "exposed", "weathered", "oxidized"];

pub(super) fn when(m: &Mob) -> Option<i64> {
    m.work.map(|(low, high, _)| i64::from(high) << 32 | i64::from(low as u32))
}

pub(super) fn set_when(m: &mut Mob, tick: i64) {
    m.work = Some((tick as i32, (tick >> 32) as i32, 0));
}

/// What players are told of its copper and of what it is doing.
pub(super) fn look(m: &Mob) -> Vec<DataEntry> {
    vec![DataEntry::Listed(WEATHER_STATE, WEATHER_TYPE, m.look.clamp(0, 3)), DataEntry::Listed(DOING, DOING_TYPE, i32::from(m.view.at_chest.map_or(0, |(_, what)| what)))]
}

/// As the game saves it.
pub(super) fn to_game(look: i32, waxed: bool, work: Option<(i32, i32, i32)>) -> Vec<(String, crate::nbt::Tag)> {
    use crate::nbt::Tag;
    let next = if waxed { -2 } else { work.map_or(-1, |(low, high, _)| i64::from(high) << 32 | i64::from(low as u32)) };
    vec![("weather_state".to_owned(), Tag::String(AGES[look.clamp(0, 3) as usize].to_owned())), ("next_weather_age".to_owned(), Tag::Long(next))]
}

/// How weathered one the game saved is.
pub(super) fn age_from_game(tag: &crate::nbt::Tag) -> Option<i32> {
    let age = tag.get("weather_state")?.as_str()?;
    AGES.iter().position(|a| *a == age).map(|i| i as i32)
}

/// Whether one the game saved is waxed, and when it weathers next.
pub(super) fn wait_from_game(tag: &crate::nbt::Tag) -> (bool, Option<(i32, i32, i32)>) {
    let next = tag.get("next_weather_age").and_then(crate::script::snbt::number).map_or(-1, |n| n as i64);
    (next == -2, (next >= 0).then_some((next as i32, (next >> 32) as i32, 0)))
}

pub(super) fn heard(shared: &Shared, m: &Mob, name: &str) {
    if let Some(sound) = crate::sounds::id(name) {
        shared.players.broadcast_near(frame(&EntitySound { sound, source: sound_source::NEUTRAL, entity_id: m.id, volume: 1.0, pitch: 1.0 }), cell(m.pos.0), cell(m.pos.2));
    }
}

fn event(shared: &Shared, m: &Mob, event: i32) {
    let pos = (cell(m.pos.0), cell(m.pos.1), cell(m.pos.2));
    shared.players.broadcast_near(frame(&titan_protocol::packets::play::LevelEvent { event, pos, data: 0 }), pos.0, pos.2);
}

/// It weathers with time unless waxed, a stage every seven hours or so, and one that is
/// all green turns to a statue. True if it did, and is gone.
pub(super) fn weathers(shared: &Shared, m: &mut Mob, rng: &mut Rng) -> bool {
    if m.kind != Kind::CopperGolem || m.sheared || m.dead > 0 {
        return false;
    }
    let now = shared.world_ticks();
    let wait = |rng: &mut Rng| 504_000 + (rng.next() % 48_001) as i64;
    let Some(next) = when(m) else {
        let next = now + wait(rng);
        set_when(m, next);
        return false;
    };
    if m.look >= 3 {
        return rng.range(0.0, 1.0) <= 0.0058 && to_statue(shared, m, rng);
    }
    if now >= next {
        m.look += 1;
        set_when(m, next + wait(rng));
        show_variety(shared, m);
    }
    false
}

fn to_statue(shared: &Shared, m: &mut Mob, rng: &mut Rng) -> bool {
    let at = (cell(m.pos.0), cell(m.pos.1), cell(m.pos.2));
    let blocks = shared.world.blocks();
    if shared.world.block_at_resident(at.0, at.1, at.2).is_none_or(|s| !blocks.is_air(s)) {
        return false;
    }
    let pose = ["standing", "sitting", "running", "star"][(rng.next() % 4) as usize];
    let facing = ["south", "west", "north", "east"][((m.yaw / 90.0).round() as i32).rem_euclid(4) as usize];
    let Ok(statue) = blocks.parse_state(&format!("oxidized_copper_golem_statue[copper_golem_pose={pose},facing={facing}]")) else { return false };
    if !shared.edit_block(at, statue).unwrap_or(false) {
        return false;
    }
    crate::building::furnish(shared, at, statue);
    if let Some(name) = &m.name {
        shared.world.entities().name_shown(at, name);
    }
    leave_chest(shared, m);
    let flower = m.gear.iter().find(|g| g.0 == ANTENNA).map(|g| g.stack().to_raw());
    for stack in m.carry.take().into_iter().chain(flower) {
        shared.drops.spawn(&shared.players, shared.next_entity_id(), (m.pos.0, m.pos.1 + 0.5, m.pos.2), stack);
    }
    heard(shared, m, "entity.copper_golem.become_statue");
    true
}

/// Lets the lid of the chest it stands at fall shut.
fn leave_chest(shared: &Shared, m: &mut Mob) {
    if m.view.at_chest.take().is_some() {
        if let Some(parts) = m.chest.and_then(|c| crate::container::chest_parts(shared, c)) {
            crate::container::lid(shared, &parts, false);
        }
        show_variety(shared, m);
    }
}

/// A copper golem's errand: it takes up to 16 of something out of a copper
/// chest near it and carries them to a chest that already holds
/// that item (or, failing one, an empty one), then goes back for more.
/// Returns whether it has somewhere to be.
pub(super) fn mind(shared: &Shared, m: &mut Mob, ticks: i64, rng: &mut Rng) -> bool {
    m.searched = m.searched.saturating_sub(1);
    let here = (cell(m.pos.0), cell(m.pos.1), cell(m.pos.2));
    let item = |s: &Vec<u8>| crate::container::item_of(s);
    if m.chest.is_none() && m.searched == 0 {
        m.searched = 100;
        m.chest = match &m.carry {
            None => nearest_block(shared, here, 16, |name, _, pos| name.contains("copper_chest") && chest_contents(shared, pos).is_some_and(|c| c.iter().any(|s| item(s).is_some()))),
            Some(carried) => {
                let what = item(carried);
                let store = |name: &str| name == "chest" || name == "trapped_chest";
                nearest_block(shared, here, 16, |name, _, pos| store(name) && chest_contents(shared, pos).is_some_and(|c| c.iter().any(|s| what.is_some() && item(s) == what) && c.iter().any(|s| item(s).is_none() || item(s) == what)))
                    .or_else(|| nearest_block(shared, here, 16, |name, _, pos| store(name) && chest_contents(shared, pos).is_some_and(|c| c.iter().all(|s| item(s).is_none()))))
            }
        };
    }
    let Some(chest) = m.chest else { return false };
    if m.view.at_chest.is_none() && gap(m.pos, chest) > 2.5 * 2.5 {
        head_to(m, chest, 2.0, ticks, rng);
        return true;
    }
    // At the chest: its lid goes up, and three seconds later the thing is done.
    m.target = None;
    m.hunting = false;
    let _held = shared.world.entities().hold(&crate::container::chest_parts(shared, chest).unwrap_or_else(|| vec![chest]));
    let Some(mut slots) = chest_contents(shared, chest) else {
        leave_chest(shared, m);
        m.chest = None;
        return true;
    };
    let Some((left, doing)) = m.view.at_chest else {
        let found = slots.iter().any(|s| item(s).is_some());
        let doing = match &m.carry {
            None => if found { 1 } else { 2 },
            Some(c) => if deposit(&mut slots, c.clone()).as_ref() == Some(c) { 4 } else { 3 },
        };
        m.view.at_chest = Some((AT_CHEST, doing));
        m.yaw = (chest.2 as f64 + 0.5 - m.pos.2).atan2(chest.0 as f64 + 0.5 - m.pos.0).to_degrees() as f32 - 90.0;
        if let Some(parts) = crate::container::chest_parts(shared, chest) {
            crate::container::lid(shared, &parts, true);
        }
        show_variety(shared, m);
        return true;
    };
    if left == AT_CHEST - 8 {
        heard(shared, m, ["", "entity.copper_golem.item_get", "entity.copper_golem.no_item_get", "entity.copper_golem.item_drop", "entity.copper_golem.item_no_drop"][usize::from(doing)]);
    }
    if left > 0 {
        m.view.at_chest = Some((left - 1, doing));
        return true;
    }
    match m.carry.take() {
        None => {
            if let Some(i) = slots.iter().position(|s| item(s).is_some()) {
                let count = crate::drops::count_of(&slots[i]);
                let take = count.min(16);
                m.carry = with_count(&slots[i], take);
                slots[i] = if take == count { vec![0] } else { with_count(&slots[i], count - take).unwrap_or_else(|| vec![0]) };
                shared.world.entities().set_chest(chest, slots);
            }
            m.searched = if m.carry.is_some() { 0 } else { 100 };
        }
        Some(carried) => {
            m.carry = deposit(&mut slots, carried);
            shared.world.entities().set_chest(chest, slots);
            m.searched = if m.carry.is_some() { 100 } else { 0 };
        }
    }
    shared.redstone.changed(chest);
    leave_chest(shared, m);
    m.chest = None;
    show_hands(shared, m);
    true
}

/// What it holds and the flower on its head, for all to see.
fn show_hands(shared: &Shared, m: &Mob) {
    let flower = m.gear.iter().find(|g| g.0 == ANTENNA).map_or_else(|| vec![0], |g| g.stack().to_raw());
    let entries = vec![(0, m.carry.clone().unwrap_or_else(|| vec![0])), (ANTENNA, flower)];
    shared.players.broadcast_near(frame(&titan_protocol::packets::play::SetEquipment { entity_id: m.id, entries }), cell(m.pos.0), cell(m.pos.2));
}

/// What using something on a copper golem took.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Took {
    Nothing,
    One,
    Wear,
}

impl Mobs {
    /// A player used something on a copper golem: an empty hand takes what it carries, shears the
    /// flower, honeycomb waxes it, an axe scrapes it. `None` if this does nothing to it.
    pub fn use_on_copper_golem(&self, shared: &Shared, entity: i32, held: Option<&str>, player: (f64, f64, f64)) -> Option<Took> {
        let mut state = self.state();
        let m = state.list.iter_mut().find(|m| m.id == entity && m.kind == Kind::CopperGolem && m.dead == 0)?;
        match held {
            None => {
                let stack = m.carry.take()?;
                let to = (player.0 - m.pos.0, player.2 - m.pos.2);
                let far = to.0.hypot(to.1).max(0.01);
                shared.drops.spawn_moving(&shared.players, shared.next_entity_id(), (m.pos.0, m.pos.1 + 0.6, m.pos.2), (to.0 / far * 0.3, 0.3, to.1 / far * 0.3), stack, 10);
                leave_chest(shared, m);
                m.chest = None;
                show_hands(shared, m);
                Some(Took::Nothing)
            }
            Some("shears") => {
                let i = m.gear.iter().position(|g| g.0 == ANTENNA)?;
                let flower = m.gear.remove(i).stack().to_raw();
                shared.drops.spawn(&shared.players, shared.next_entity_id(), (m.pos.0, m.pos.1 + 1.5, m.pos.2), flower);
                heard(shared, m, "entity.copper_golem.shear");
                show_hands(shared, m);
                Some(Took::Wear)
            }
            Some("honeycomb") if !m.sheared => {
                m.sheared = true;
                m.work = None;
                event(shared, m, 3003);
                heard(shared, m, "item.honeycomb.wax_on");
                Some(Took::One)
            }
            Some(axe) if axe.ends_with("_axe") && (m.sheared || m.look > 0) => {
                heard(shared, m, "item.axe.scrape");
                if m.sheared {
                    m.sheared = false;
                    event(shared, m, 3004);
                } else {
                    m.look -= 1;
                    event(shared, m, 3005);
                }
                m.work = None;
                show_variety(shared, m);
                Some(Took::Wear)
            }
            _ => None,
        }
    }

    /// A golem steps down from where its statue was.
    pub fn statue_wakes(&self, shared: &Shared, at: (i32, i32, i32), facing: &str, name: Option<&crate::nbt::Tag>) {
        let mut state = self.state();
        let State { list, rng, .. } = &mut *state;
        let mut m = make(shared, Kind::CopperGolem, (f64::from(at.0) + 0.5, f64::from(at.1), f64::from(at.2) + 0.5), None, rng);
        m.yaw = match facing {
            "south" => 0.0,
            "west" => 90.0,
            "east" => 270.0,
            _ => 180.0,
        };
        m.name = name.and_then(|n| n.as_str().or_else(|| n.get("text")?.as_str())).map(str::to_owned);
        if m.name.is_some() {
            shared.players.broadcast(frame(&SetEntityData { entity_id: m.id, entries: vec![DataEntry::Name(m.name.clone())] }));
        }
        heard(shared, &m, "entity.copper_golem.spawn");
        list.push(m);
    }

    /// Makes the golem last built at a spot as weathered as the copper it was made of.
    pub fn golem_of_copper(&self, shared: &Shared, at: (f64, f64, f64), copper: &str) {
        let age = ["exposed", "weathered", "oxidized"].iter().position(|a| copper.trim_start_matches("waxed_").starts_with(a)).map_or(0, |i| i as i32 + 1);
        if let Some(m) = self.state().list.iter_mut().rev().find(|m| m.kind == Kind::CopperGolem && m.pos == at) {
            m.look = age;
            show_variety(shared, m);
            heard(shared, m, "entity.copper_golem.spawn");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_copper_golem_weathers_is_waxed_and_turns_to_a_statue_and_back() {
        let shared = super::super::tests::flat_with_a_player();
        let mut rng = Rng(3);
        let mut m = make(&shared, Kind::CopperGolem, (5.5, -60.0, 5.5), None, &mut rng);
        assert_eq!(m.look, 0);
        assert!(!weathers(&shared, &mut m, &mut rng));
        assert!(when(&m).unwrap() >= 504_000);
        set_when(&mut m, 0);
        weathers(&shared, &mut m, &mut rng);
        assert_eq!(m.look, 1);
        let id = m.id;
        m.name = Some("Rusty".to_owned());
        shared.mobs.state().list.push(m);
        assert_eq!(shared.mobs.use_on_copper_golem(&shared, id, Some("honeycomb"), (0.0, 0.0, 0.0)), Some(Took::One));
        assert_eq!(shared.mobs.use_on_copper_golem(&shared, id, Some("honeycomb"), (0.0, 0.0, 0.0)), None);
        assert_eq!(shared.mobs.use_on_copper_golem(&shared, id, Some("iron_axe"), (0.0, 0.0, 0.0)), Some(Took::Wear));
        assert_eq!(shared.mobs.use_on_copper_golem(&shared, id, Some("iron_axe"), (0.0, 0.0, 0.0)), Some(Took::Wear));
        assert_eq!(shared.mobs.use_on_copper_golem(&shared, id, Some("iron_axe"), (0.0, 0.0, 0.0)), None);
        let mut m = shared.mobs.state().list.pop().unwrap();
        m.look = 3;
        set_when(&mut m, 0);
        let mut gone = false;
        for _ in 0..5000 {
            gone = weathers(&shared, &mut m, &mut rng);
            if gone {
                break;
            }
        }
        assert!(gone);
        let state = shared.world.block_at(5, -60, 5).unwrap();
        assert_eq!(shared.world.blocks().name_of(state), "oxidized_copper_golem_statue");
        let kept = shared.world.entities().shown((5, -60, 5)).unwrap();
        assert!(kept.data.iter().any(|(k, c)| k == "components" && c.get("minecraft:custom_name").and_then(crate::nbt::Tag::as_str) == Some("Rusty")), "{:?}", kept.data);
    }
}
