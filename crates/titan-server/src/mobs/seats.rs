//! What creatures ride, remembered: one put away (or saved) on another creature, in a boat or
//! in a minecart is back in its seat when it returns. The game keeps riders inside what they
//! ride (`Passengers`); its files are read and written that way.

use super::*;
use crate::nbt::Tag;

/// An entity to be written, with the chunk it goes in.
type Placed = ((i32, i32), Tag);

/// Keeps note of what each creature rides, and now and then puts those that rode another
/// creature back on it, once both are about. (`Vehicles` sees to boats and minecarts.)
pub(super) fn see(shared: &Shared, list: &mut [Mob], ticks: i64) {
    for i in 0..list.len() {
        let m = &list[i];
        if m.mount == m.view.on.map(|on| on.0) {
            continue;
        }
        let on = m.mount.and_then(|id| {
            let uuid = list.iter().find(|o| o.id == id).map(|o| o.uuid);
            Some((id, uuid.or_else(|| shared.vehicles.list().iter().find(|v| v.id == id).map(|v| v.uuid))?))
        });
        list[i].view.on = on;
    }
    if ticks % 10 != 0 {
        return;
    }
    for i in 0..list.len() {
        let Some(uuid) = list[i].view.awaits else { continue };
        if list[i].mount.is_some() || list[i].dead > 0 {
            list[i].view.awaits = None;
            continue;
        }
        let Some(mount) = list.iter().find(|o| o.uuid == uuid && o.dead == 0).map(|o| o.id) else { continue };
        (list[i].mount, list[i].view.on, list[i].view.awaits) = (Some(mount), Some((mount, uuid)), None);
        let passengers = list.iter().filter(|o| o.mount == Some(mount)).map(|o| o.id).collect();
        shared.players.broadcast(frame(&titan_protocol::packets::play::SetPassengers { vehicle: mount, passengers }));
    }
}

impl Mobs {
    /// What a leaving player rides, if they are alone on it, taken out of the world: as the game saves it.
    pub fn led_away(&self, shared: &Shared, rider: Uuid) -> Option<(i32, Tag)> {
        let mut state = self.state();
        let at = state.list.iter().position(|m| m.dead == 0 && m.passengers.is_empty() && m.rider.is_some_and(|r| r.0 == rider))?;
        let m = state.list.remove(at);
        shared.players.broadcast(frame(&RemoveEntities { entity_ids: vec![m.id] }));
        Some((m.id, Kept::of(&m).to_game()))
    }

    /// The creatures that rode something now gone with its player, taken out of the world too.
    pub fn led_away_on(&self, shared: &Shared, mount: i32) -> Vec<Tag> {
        let mut state = self.state();
        let (with, rest): (Vec<Mob>, Vec<Mob>) = std::mem::take(&mut state.list).into_iter().partition(|m| m.dead == 0 && m.mount == Some(mount));
        state.list = rest;
        if !with.is_empty() {
            shared.players.broadcast(frame(&RemoveEntities { entity_ids: with.iter().map(|m| m.id).collect() }));
        }
        with.iter().map(|m| Kept::of(m).to_game()).collect()
    }

    /// Puts back a creature that left with a player, unless it is there still; `on` is what it
    /// rode. Its entity id.
    pub fn brought_back(&self, shared: &Shared, entity: &Tag, on: Option<Uuid>) -> Option<i32> {
        let uuid = entity.get("UUID").and_then(crate::script::uuid_of)?;
        let mut state = self.state();
        if let Some(m) = state.list.iter().find(|m| m.uuid == uuid) {
            return (m.dead == 0).then_some(m.id);
        }
        // (Told to stay, or the reading would pass over a monster.)
        let mut entity = entity.clone();
        if let Tag::Compound(fields) = &mut entity {
            crate::script::snbt::put(fields, "PersistenceRequired", Tag::Byte(1));
        }
        state.away.values_mut().for_each(|kept| kept.retain(|k| k.uuid != uuid));
        let mut kept = Kept::from_game(&entity, &mut state.rng)?;
        kept.mind.on = on;
        let home = (cell(kept.pos.0) >> 4, cell(kept.pos.2) >> 4);
        let home = (kept.saddled || kept.tamed).then_some(home);
        let m = back(shared, kept, home, &mut state.rng);
        let id = m.id;
        state.list.push(m);
        Some(id)
    }

    /// The creatures not yet back in what they rode, and the id for good of that.
    pub fn awaiting(&self) -> Vec<(i32, Uuid)> {
        self.state().list.iter().filter(|m| m.dead == 0 && m.mount.is_none()).filter_map(|m| Some((m.id, m.view.awaits?))).collect()
    }
}

/// An entity of the game's files and all that ride it, each with what it rides.
pub(super) fn unfold<'a>(entity: &'a Tag, on: Option<Uuid>, out: &mut Vec<(&'a Tag, Option<Uuid>)>) {
    out.push((entity, on));
    let own = entity.get("UUID").and_then(crate::script::uuid_of);
    for rider in entity.get("Passengers").and_then(Tag::as_list).unwrap_or(&[]) {
        unfold(rider, own, out);
    }
}

/// Puts riders into what they ride: `rides` says which of `all` ride, and what. One whose mount
/// is not there stays as it is.
pub(super) fn fold(all: Vec<Placed>, mut rides: Vec<(usize, Uuid)>) -> Vec<Placed> {
    if rides.is_empty() {
        return all;
    }
    let places: std::collections::HashMap<Uuid, usize> = all.iter().enumerate().filter_map(|(i, (_, t))| Some((t.get("UUID").and_then(crate::script::uuid_of)?, i))).collect();
    let mut all: Vec<Option<Placed>> = all.into_iter().map(Some).collect();
    // Whoever is ridden by nobody (any more) goes into its mount, until all have.
    while let Some(next) = rides.iter().position(|(i, _)| !rides.iter().any(|(_, on)| places.get(on) == Some(i))) {
        let (i, on) = rides.swap_remove(next);
        let Some(&mount) = places.get(&on).filter(|m| **m != i && all[**m].is_some()) else { continue };
        let Some((_, rider)) = all[i].take() else { continue };
        if let Some((_, Tag::Compound(fields))) = &mut all[mount] {
            match fields.iter_mut().find(|(k, _)| k == "Passengers") {
                Some((_, Tag::List(l))) => l.push(rider),
                _ => fields.push(("Passengers".to_owned(), Tag::List(vec![rider]))),
            }
        }
    }
    all.into_iter().flatten().collect()
}

#[cfg(test)]
mod tests {
    use super::super::tests::flat_with_a_player;
    use super::*;

    #[test]
    fn riders_are_kept_inside_what_they_ride() {
        let id = Uuid::from_u128;
        let entity = |n: u128| ((0, 0), crate::nbt::compound([("UUID", crate::script::uuid_tag(id(n)))]));
        // One on another in a cart (4); one whose mount is nowhere; two that say they ride each other.
        let all = fold((1..=7).map(entity).collect(), vec![(0, id(2)), (1, id(4)), (2, id(99)), (5, id(7)), (6, id(6))]);
        assert_eq!(all.len(), 5);
        let mut out = Vec::new();
        all.iter().for_each(|(_, t)| unfold(t, None, &mut out));
        let got: Vec<_> = out.iter().map(|(t, on)| (crate::script::uuid_of(t.get("UUID").unwrap()).unwrap().as_u128(), on.map(|u| u.as_u128()))).collect();
        assert_eq!(got, [(3, None), (4, None), (2, Some(4)), (1, Some(2)), (5, None), (6, None), (7, None)]);
    }

    #[test]
    fn creatures_put_away_get_back_on_what_they_rode() {
        let shared = std::sync::Arc::new(flat_with_a_player());
        let mut rng = Rng(4);
        assert!(crate::things::summon(&shared, "minecart", (4.5, -60.0, 0.5), &Tag::Compound(Vec::new())).is_some());
        let cart = shared.vehicles.list()[0].id;
        let mut made = |kind: Kind, at: f64| {
            let m = make(&shared, kind, (at, -60.0, 0.5), None, &mut rng);
            let id = m.id;
            shared.mobs.state().list.push(m);
            id
        };
        let (villager, pig, golem) = (made(Kind::Villager, 4.5), made(Kind::Pig, 9.5), made(Kind::SnowGolem, 9.5));
        assert!(shared.vehicles.seat(&shared, (villager, None), cart));
        assert!(shared.mobs.set_mount(golem, Some(pig)));
        // All of them put away, as when no player is near, and back again.
        let kept: Vec<Kept> = {
            let mut state = shared.mobs.state();
            see(&shared, &mut state.list, 1);
            std::mem::take(&mut state.list).iter().map(Kept::of).collect()
        };
        shared.vehicles.tick(&shared);
        assert!(shared.vehicles.list()[0].seats_for_tests().is_empty());
        {
            let mut state = shared.mobs.state();
            for k in kept.into_iter().rev() {
                let m = back(&shared, k, None, &mut Rng(9));
                state.list.push(m);
            }
            see(&shared, &mut state.list, 10);
            let id = |kind: Kind| state.list.iter().find(|m| m.kind == kind).map(|m| m.id);
            assert_eq!(state.list.iter().find(|m| m.kind == Kind::SnowGolem).unwrap().mount, id(Kind::Pig));
        }
        assert_eq!(shared.mobs.awaiting().len(), 1);
        shared.vehicles.find_awaited(&shared);
        let state = shared.mobs.state();
        let villager = state.list.iter().find(|m| m.kind == Kind::Villager).unwrap();
        assert_eq!(villager.mount, Some(cart));
        drop(state);
        assert!(shared.mobs.awaiting().is_empty());
    }
}
