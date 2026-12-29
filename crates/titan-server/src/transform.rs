//! What an item turns the block it is used on into (the game's `block_transformer`): an axe
//! strips a log, a shovel makes a path, a hoe tills, and a data pack may have them do otherwise.

use std::sync::OnceLock;

use serde_json::Value;
use titan_protocol::packets::play::LevelEvent;

use crate::menu::Stack;
use crate::nbt::Tag;
use crate::players::{PlayerSlot, frame};
use crate::script::bare;
use crate::script::loot::Case;
use crate::state::Shared;

type Pos = (i32, i32, i32);

/// The game's own lists of what dispensers do and what items make of blocks.
pub fn game() -> &'static Value {
    static GAME: OnceLock<Value> = OnceLock::new();
    GAME.get_or_init(|| serde_json::from_str(include_str!("../data/behaviours.json")).unwrap_or_default())
}

/// An entry of one of those lists: a pack's, or the game's.
pub fn entry(registry: &'static str, name: &str) -> &'static Value {
    let theirs = crate::extras::get().entries(registry).find(|(n, _)| *n == bare(name)).map(|(_, v)| v);
    theirs.unwrap_or_else(|| &game()[if registry == "dispense_behavior" { "dispense" } else { "transform" }][bare(name)])
}

/// What a stack's data says of one kind that names an entry. `None` where it says nothing.
pub fn says(stack: &Stack, component: &str) -> Option<Option<String>> {
    crate::components::own(&stack.data, component).map(|own| own.as_ref().and_then(Tag::as_str).map(|n| bare(n).to_owned()))
}

/// Which way a stack turns blocks, if it does.
fn of(stack: &Stack) -> Option<String> {
    says(stack, "block_transformer").unwrap_or_else(|| {
        let name = crate::drops::item_name(stack.item)?;
        ["axe", "shovel", "hoe"].into_iter().find(|kind| name.strip_suffix(kind).is_some_and(|n| n.ends_with('_'))).map(str::to_owned)
    })
}

/// What using it has cost: whether one is used up (where they stack), and how much it is worn.
pub struct Cost {
    pub consumed: bool,
    pub worn: u32,
}

/// The place beside a block on one of its faces, by the face's number.
fn beside(p: Pos, face: i32) -> Pos {
    match face {
        0 => (p.0, p.1 - 1, p.2),
        1 => (p.0, p.1 + 1, p.2),
        2 => (p.0, p.1, p.2 - 1),
        3 => (p.0, p.1, p.2 + 1),
        4 => (p.0 - 1, p.1, p.2),
        _ => (p.0 + 1, p.1, p.2),
    }
}

/// The rest of what a block is part of, that turns with it: a chest's other half, or a door's.
fn other_half(shared: &Shared, at: Pos, state: u16) -> Option<Pos> {
    let blocks = shared.world.blocks();
    let name = blocks.name_of(state);
    if name.ends_with("copper_chest") {
        return crate::container::chest_parts(shared, at).filter(|p| p.len() == 2)?.into_iter().find(|p| *p != at);
    }
    let up = blocks.property(state, "half").filter(|_| name.ends_with("_door"))? == "lower";
    let other = beside(at, i32::from(up));
    shared.world.block_at(other.0, other.1, other.2).is_some_and(|s| blocks.name_of(s) == name).then_some(other)
}

/// Turns the block at `at`, touched on `face`, as the first that applies of `ways` has it
/// (`BlockTransformer.transformBlock`). `None` if none of them does.
pub fn turn(shared: &Shared, ways: &Value, at: Pos, face: i32, who: Option<uuid::Uuid>, tool: &Stack) -> Option<Cost> {
    let blocks = shared.world.blocks();
    let old = shared.world.block_at(at.0, at.1, at.2)?;
    for way in ways.as_array().into_iter().flatten() {
        let side = usize::try_from(face).ok().and_then(|f| ["down", "up", "north", "south", "west", "east"].get(f)).copied().unwrap_or("");
        if way["disallowed_faces"].as_array().is_some_and(|l| l.iter().any(|f| f == side)) {
            continue;
        }
        // (The game's long lists of one block for another are kept as just that.)
        let new = match way["turns"].as_object() {
            Some(turns) => turns.get(blocks.name_of(old)).and_then(Value::as_str).and_then(|to| crate::hands::like(shared, to, old)),
            None => crate::powers::provided(&way["block_state_provider"], shared, at, &|| shared.drops.roll()),
        };
        let Some(new) = new else { continue };
        if let Some(table) = way["loot"].as_str() {
            let middle = (f64::from(at.0) + 0.5, f64::from(at.1) + 0.5, f64::from(at.2) + 0.5);
            let case = Case { me: who.and_then(|w| crate::script::select::player_of(shared, w)), state: Some(old), tool: Some(tool.to_raw()), ..Case::at(shared, middle) };
            // Out of the side that was touched, or from the middle.
            let from = if way["drop_strategy"] == "clicked_face" {
                let d = beside((0, 0, 0), face);
                let out = |mid: f64, d: i32| mid + f64::from(d) * 0.625;
                (out(middle.0, d.0), out(middle.1, d.1) - if d.1 == 0 { 0.125 } else { 0.0 }, out(middle.2, d.2))
            } else {
                middle
            };
            for stack in crate::script::loot::named(table, &case).unwrap_or_default() {
                shared.drops.spawn(&shared.players, shared.next_entity_id(), from, stack);
            }
        }
        let other = other_half(shared, at, old);
        shared.edit_block(at, new).ok()?;
        let turned = blocks.name_of(new);
        // Two halves are of one kind.
        if let Some(p) = other.filter(|_| turned.ends_with("copper_chest") || turned.ends_with("_door")) {
            if let Some(state) = shared.world.block_at(p.0, p.1, p.2).and_then(|s| crate::hands::like(shared, turned, s)) {
                let _ = shared.edit_block(p, state);
            }
        }
        if way["update_from_neighbors"] != false {
            crate::connect::refresh(shared, at);
        }
        if let Some(sound) = way["sound"].as_str().or_else(|| way["sound"]["sound_id"].as_str()) {
            crate::redstone::sound(shared, bare(sound), at, 1.0, 1.0);
        }
        let event = match way["particle"].as_str() {
            Some("scrape") => 3005,
            Some("wax_on") => 3003,
            Some("wax_off") => 3004,
            _ => 0,
        };
        for p in [Some(at), other.filter(|_| way["transform_type"] == "copper_chest")].into_iter().flatten().filter(|_| event != 0) {
            shared.players.broadcast_near(frame(&LevelEvent { event, pos: p, data: 0 }), p.0, p.2);
        }
        return Some(Cost { consumed: way["consume_on_use"] != false, worn: way["item_damage_per_use"].as_u64().unwrap_or(1) as u32 });
    }
    None
}

/// A player uses what they hold on a block, if it is something that turns blocks. True if it did.
pub fn use_on(shared: &Shared, slot: &PlayerSlot<'_>, at: Pos, face: i32) -> bool {
    let held = slot.held_stack();
    let Some(kind) = of(&held) else { return false };
    // Somebody with a shield in the other hand means to raise it, unless they sneak.
    let guard = shared.players.slot_of(slot.uuid(), 45).map(|raw| Stack::from_raw(&raw)).filter(|s| !s.is_empty());
    let guards = guard.is_some_and(|s| crate::components::own(&s.data, "blocks_attacks").map_or_else(|| crate::drops::item_name(s.item) == Some("shield"), |own| own.is_some()));
    if guards && !shared.players.sneaking().contains(&slot.uuid()) {
        return false;
    }
    let Some(cost) = turn(shared, entry("block_transformer", &kind), at, face, Some(slot.uuid()), &held) else { return false };
    if crate::iteminfo::most(&held) > 1 {
        if cost.consumed {
            crate::books::take_one(shared, slot);
        }
    } else if slot.spends() {
        crate::wear::change(shared, slot.uuid(), 36 + slot.selected_hotbar(), cost.worn as i32);
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    const AT: Pos = (4, -60, 4);

    fn put(shared: &Shared, at: Pos, state: &str) {
        shared.edit_block(at, shared.world.blocks().parse_state(state).unwrap()).unwrap();
    }

    fn at(shared: &Shared, p: Pos, key: &str) -> (&'static str, Option<&'static str>) {
        let state = shared.world.block_at(p.0, p.1, p.2).unwrap();
        (shared.world.blocks().name_of(state), shared.world.blocks().property(state, key))
    }

    fn does(shared: &Shared, kind: &str, face: i32) -> bool {
        turn(shared, entry("block_transformer", kind), AT, face, None, &Stack::EMPTY).is_some()
    }

    #[test]
    fn tools_turn_blocks_as_the_games_lists_have_it() {
        let shared = crate::mobs::tests::flat_with_a_player();
        put(&shared, AT, "oak_log[axis=x]");
        assert!(does(&shared, "axe", 1) && !does(&shared, "axe", 1), "stripped once");
        assert_eq!(at(&shared, AT, "axis"), ("stripped_oak_log", Some("x")));
        // A path is made from any side but below, with air over it.
        put(&shared, AT, "dirt");
        assert!(!does(&shared, "shovel", 0) && does(&shared, "shovel", 2));
        assert_eq!(at(&shared, AT, "").0, "dirt_path");
        put(&shared, AT, "coarse_dirt");
        put(&shared, (4, -59, 4), "stone");
        assert!(!does(&shared, "hoe", 2));
        // (Rooted dirt does not mind what is over it, and leaves its roots behind.)
        put(&shared, AT, "rooted_dirt");
        assert!(does(&shared, "hoe", 2));
        assert_eq!(at(&shared, AT, "").0, "dirt");
        assert_eq!(shared.drops.positions().len(), 1);
        // Both halves of a door change, and it stays standing.
        for (y, half) in [(-60, "lower"), (-59, "upper")] {
            put(&shared, (4, y, 4), &format!("waxed_exposed_copper_door[half={half},hinge=right]"));
        }
        assert!(does(&shared, "axe", 2));
        crate::support::settle(&shared);
        assert_eq!((at(&shared, AT, "hinge"), at(&shared, (4, -59, 4), "half")), (("exposed_copper_door", Some("right")), ("exposed_copper_door", Some("upper"))));
    }

    #[test]
    fn a_pack_may_have_them_do_otherwise() {
        let shared = crate::mobs::tests::flat_with_a_player();
        let ways = serde_json::json!([
            { "block_state_provider": { "type": "minecraft:rule_based", "rules": [{ "if_true": { "type": "minecraft:matching_blocks", "blocks": "minecraft:stone" }, "then": { "type": "minecraft:weighted", "entries": [{ "weight": 1, "data": { "id": "minecraft:diorite" } }] } }] }, "disallowed_faces": ["up"], "item_damage_per_use": 3 },
            { "block_state_provider": { "type": "minecraft:rotated", "state": { "id": "minecraft:furnace" }, "direction": "west" }, "consume_on_use": false }
        ]);
        put(&shared, AT, "stone");
        let cost = turn(&shared, &ways, AT, 2, None, &Stack::EMPTY).unwrap();
        assert_eq!((at(&shared, AT, "").0, cost.worn, cost.consumed), ("diorite", 3, true));
        put(&shared, AT, "stone");
        let cost = turn(&shared, &ways, AT, 1, None, &Stack::EMPTY).unwrap();
        assert_eq!((at(&shared, AT, "facing"), cost.worn, cost.consumed), (("furnace", Some("west")), 1, false));
    }
}
