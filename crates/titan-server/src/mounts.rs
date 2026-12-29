//! Leaving on horseback: what a player alone on (a horse, a pig, a boat, a minecart) goes with
//! them when they leave the server, and is there under them when they come back, as the game
//! has it (`RootVehicle` in a player's file). Nobody can make off with it meanwhile.

use std::sync::Arc;

use uuid::Uuid;

use crate::nbt::{Tag, compound};
use crate::script::uuid_of;
use crate::state::Shared;

/// The player leaves: takes what they ride out of the world, if they ride it alone, and gives
/// it as their file keeps it.
pub fn take_along(shared: &Shared, who: Uuid) -> Option<Tag> {
    let (mount, mut entity) = match shared.mobs.led_away(shared, who) {
        Some(mount) => mount,
        None => shared.vehicles.led_away(shared, who)?,
    };
    let own = entity.get("UUID").cloned()?;
    // The creatures in it with them come too.
    let riders = shared.mobs.led_away_on(shared, mount);
    if let (Tag::Compound(fields), false) = (&mut entity, riders.is_empty()) {
        fields.push(("Passengers".to_owned(), Tag::List(riders)));
    }
    Some(compound([("Attach", own), ("Entity", entity)]))
}

/// The player is back: what they rode is put in the world again, with them on it.
pub fn bring_back(shared: &Arc<Shared>, root: &Tag, rider: (Uuid, i32)) -> bool {
    let Some(entity) = root.get("Entity") else { return false };
    let Some(uuid) = entity.get("UUID").and_then(uuid_of) else { return false };
    let Some(name) = entity.get("id").and_then(Tag::as_str).map(|n| n.trim_start_matches("minecraft:")) else { return false };
    let seated = if let Some(kind) = crate::things::named(name) {
        // (It may still be there, where the world was saved before they left.)
        let there = || shared.vehicles.list().iter().find(|v| v.uuid == uuid).map(|v| v.id);
        shared.keep.load(shared);
        let id = there().or_else(|| crate::things::summon(shared, kind, (0.0, 0.0, 0.0), entity));
        id.is_some_and(|id| shared.vehicles.seat(shared, (rider.1, Some(rider.0)), id))
    } else {
        shared.mobs.brought_back(shared, entity, None).is_some_and(|id| shared.mobs.seat(shared, Some(rider), None, id))
    };
    for other in entity.get("Passengers").and_then(Tag::as_list).unwrap_or(&[]) {
        shared.mobs.brought_back(shared, other, Some(uuid));
    }
    shared.vehicles.find_awaited(shared);
    seated
}

/// Whether a tag is something to ride, as a player's file keeps it.
pub fn sound(root: &Tag) -> bool {
    root.get("Entity").is_some_and(|e| e.get("id").is_some() && e.get("UUID").and_then(uuid_of).is_some())
}

#[cfg(test)]
mod tests {
    use super::*;

    const ME: (Uuid, i32) = (Uuid::from_u128(1), 1);

    fn flat() -> Arc<Shared> {
        let config = crate::config::Config { world_dir: std::path::PathBuf::new(), world_type: "flat".into(), ..Default::default() };
        Arc::new(Shared::new(config, crate::state::PlayTiming::default()).unwrap())
    }

    fn nbt(text: &str) -> Tag {
        crate::script::snbt::parse(text).unwrap()
    }

    #[test]
    fn a_horse_leaves_with_its_rider_and_comes_back_under_them() {
        let shared = flat();
        let horse = shared.mobs.summon_with(&shared, "horse", (4.5, -60.0, 4.5), Some(&nbt("{Tame:1b,Variant:3,CustomName:\"Bess\",equipment:{saddle:{id:\"minecraft:saddle\",count:1}}}"))).unwrap();
        assert!(shared.mobs.seat(&shared, Some(ME), None, horse));
        let root = take_along(&shared, ME.0).expect("it comes along");
        assert!(sound(&root));
        assert!(shared.mobs.names_now().is_empty(), "nobody can take it meanwhile");
        assert!(take_along(&shared, ME.0).is_none());
        // Through the player's file and back.
        let root = crate::nbt::read_root(&crate::nbt::write_root(&root)).unwrap();
        assert!(bring_back(&shared, &root, ME));
        let (id, kind) = shared.mobs.mount_id(ME.0).expect("on it again");
        assert_eq!(kind, "horse");
        let now = shared.mobs.nbt_of(id).unwrap();
        assert_eq!((now.get("Variant").and_then(Tag::as_int), now.get("CustomName").and_then(Tag::as_str), now.get("Tame").and_then(Tag::as_int)), (Some(3), Some("Bess"), Some(1)));
        assert_eq!(Some(shared.mobs.names_now()[0].1), root.get("Attach").and_then(uuid_of));
        // Should it still be in the world, there are not two of it.
        shared.mobs.dismount(&shared, ME.0);
        assert!(bring_back(&shared, &root, ME));
        assert_eq!(shared.mobs.names_now().len(), 1);
    }

    #[test]
    fn a_chest_boat_comes_along_with_what_is_in_it_but_not_from_under_others() {
        let shared = flat();
        let boat = crate::things::summon(&shared, "oak_chest_boat", (4.5, -60.0, 4.5), &nbt("{Items:[{Slot:2b,id:\"minecraft:diamond\",count:7}]}")).unwrap();
        assert!(shared.vehicles.seat(&shared, (ME.1, Some(ME.0)), boat));
        let root = take_along(&shared, ME.0).unwrap();
        assert!(shared.vehicles.list().is_empty());
        assert!(!crate::things::seen(&shared).iter().any(|t| t.kind == "item"), "nothing falls out");
        assert!(bring_back(&shared, &root, ME));
        let boat = shared.vehicles.mount_id(ME.0).unwrap();
        let items = crate::things::nbt_of(&shared, boat).unwrap();
        assert_eq!(items.get("Items").and_then(Tag::as_list).map(|l| l.len()), Some(1));
        // A pig in a boat with them comes too; another player in it keeps it here.
        shared.vehicles.dismount(&shared, ME.0);
        let two = crate::things::summon(&shared, "oak_boat", (9.5, -60.0, 4.5), &nbt("{}")).unwrap();
        let pig = shared.mobs.summon_with(&shared, "pig", (9.5, -60.0, 4.5), None).unwrap();
        assert!(shared.vehicles.seat(&shared, (ME.1, Some(ME.0)), two) && shared.vehicles.seat(&shared, (pig, None), two));
        let root = take_along(&shared, ME.0).unwrap();
        assert!(shared.mobs.names_now().is_empty());
        assert!(bring_back(&shared, &root, ME));
        assert_eq!(shared.mobs.names_now().len(), 1);
        assert_eq!(shared.vehicles.list().iter().find(|v| v.uuid == root.get("Attach").and_then(uuid_of).unwrap()).unwrap().seats_for_tests().len(), 2);
        shared.vehicles.dismount(&shared, ME.0);
        let three = crate::things::summon(&shared, "oak_boat", (19.5, -60.0, 4.5), &nbt("{}")).unwrap();
        assert!(shared.vehicles.seat(&shared, (ME.1, Some(ME.0)), three) && shared.vehicles.seat(&shared, (2, Some(Uuid::from_u128(2))), three));
        assert!(take_along(&shared, ME.0).is_none());
    }
}
