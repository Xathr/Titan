//! What a middle click on a block or a creature picks: the item, with what it is made of.

use crate::menu::Stack;
use crate::nbt::{Tag, compound};
use crate::script::snbt;
use crate::state::Shared;

type Pos = (i32, i32, i32);

/// The name of the item a block gives, where it is not its own.
fn item_named_by(block: &str) -> Option<&str> {
    Some(match block {
        "air" | "cave_air" | "void_air" | "frosted_ice" | "nether_portal" | "end_portal" | "end_gateway" | "water" | "lava" | "fire" | "soul_fire" | "bubble_column" | "moving_piston" | "piston_head" => return None,
        "potted_azalea_bush" => "azalea",
        "potted_flowering_azalea_bush" => "flowering_azalea",
        "cave_vines" | "cave_vines_plant" => "glow_berries",
        "big_dripleaf_stem" => "big_dripleaf",
        "candle_cake" => "cake",
        "powder_snow" => "powder_snow_bucket",
        "water_cauldron" | "lava_cauldron" | "powder_snow_cauldron" => "cauldron",
        "pitcher_crop" => "pitcher_pod",
        "torchflower_crop" => "torchflower_seeds",
        _ if block.ends_with("_candle_cake") => "cake",
        _ => block.strip_prefix("potted_").unwrap_or(block),
    })
}

/// What picking the block at `pos` gives. `all` asks for what it keeps too (Ctrl and a middle
/// click in creative).
pub fn block(shared: &Shared, pos: Pos, all: bool) -> Option<Stack> {
    let blocks = shared.world.blocks();
    let state = shared.world.block_at(pos.0, pos.1, pos.2)?;
    let name = blocks.name_of(state);
    let item = crate::drops::item_of_block(item_named_by(name)?)?;
    let id = crate::drops::item_name(item)?;
    let own = name.ends_with("_banner") || name == "decorated_pot" || name.ends_with("copper_golem_statue");
    let data = (own || all).then(|| crate::script::data::block_nbt(shared, pos)).flatten();
    let mut parts = match data.as_ref().map(crate::script::loot::parts_of_block) {
        Some(Tag::Compound(parts)) => parts,
        _ => Vec::new(),
    };
    let looks = |property: &str| compound([(property, Tag::String(blocks.property(state, property).unwrap_or("").to_owned()))]);
    match name {
        // (The brightest is how one comes anyway.)
        "light" if blocks.property(state, "level") != Some("15") => snbt::put(&mut parts, "block_state", looks("level")),
        "test_block" => snbt::put(&mut parts, "block_state", looks("mode")),
        "bee_nest" | "beehive" if all => snbt::put(&mut parts, "block_state", looks("honey_level")),
        _ if name.ends_with("copper_golem_statue") => snbt::put(&mut parts, "block_state", looks("copper_golem_pose")),
        _ => {}
    }
    if all && let Some(Tag::Compound(mut rest)) = data {
        // What became components is said once.
        rest.retain(|(k, _)| !matches!(k.as_str(), "x" | "y" | "z" | "components" | "CustomName" | "patterns" | "profile" | "note_block_sound" | "sherds" | "bees" | "lock" | "Items"));
        if rest.iter().any(|(k, _)| k != "id") {
            snbt::put(&mut parts, "block_entity_data", Tag::Compound(rest));
        }
    }
    let tag = compound([("id", Tag::String(format!("minecraft:{id}"))), ("count", Tag::Int(1)), ("components", Tag::Compound(parts))]);
    crate::playerdata::item_from_tag(&tag).map(|raw| Stack::from_raw(&raw))
}

/// What picking an entity gives: what a frame shows, a boat, a spawn egg.
pub fn entity(shared: &Shared, id: i32) -> Option<Stack> {
    let plain = |item: i32| Stack::new(item, 1);
    shared.props.picked(id).or_else(|| shared.vehicles.picked(id).map(plain)).or_else(|| shared.mobs.spawn_egg(id).map(plain))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pot_gives_its_plant_and_a_light_how_bright_it_is() {
        let shared = crate::mobs::tests::flat_with_a_player();
        let blocks = shared.world.blocks();
        let at = (4, -40, 4);
        let pick = |text: &str, all: bool| {
            let state = blocks.parse_state(text).unwrap();
            shared.edit_block(at, state).unwrap();
            crate::building::furnish(&shared, at, state);
            block(&shared, at, all).map(|s| (crate::drops::item_name(s.item).unwrap(), Tag::Compound(crate::components::to_nbt(&s.data))))
        };
        for (block, item) in [
            ("potted_poppy", "poppy"), ("potted_azalea_bush", "azalea"), ("potted_crimson_fungus", "crimson_fungus"), ("flower_pot", "flower_pot"), ("red_candle_cake", "cake"), ("cave_vines_plant", "glow_berries"),
            ("big_dripleaf_stem", "big_dripleaf"), ("wall_torch", "torch"), ("oak_wall_sign", "oak_sign"), ("wheat", "wheat_seeds"), ("attached_melon_stem", "melon_seeds"), ("tall_seagrass", "seagrass"), ("redstone_wire", "redstone"),
            ("pale_hanging_moss", "pale_hanging_moss"), ("kelp_plant", "kelp"), ("bamboo_sapling", "bamboo"), ("weeping_vines_plant", "weeping_vines"), ("tripwire", "string"), ("sweet_berry_bush", "sweet_berries"), ("pitcher_crop", "pitcher_pod"), ("torchflower_crop", "torchflower_seeds"),
            ("powder_snow", "powder_snow_bucket"), ("white_wall_banner", "white_banner"), ("skeleton_wall_skull", "skeleton_skull"), ("water_cauldron", "cauldron"),
        ] {
            assert_eq!(pick(block, false).map(|p| p.0), Some(item), "{block}");
        }
        assert!(pick("frosted_ice", false).is_none());
        let light = pick("light[level=3]", false).unwrap();
        assert_eq!(light.1.get("minecraft:block_state").or(light.1.get("block_state")).and_then(|s| s.get("level")).and_then(Tag::as_str), Some("3"));
        // Plain, a chest is any chest; with all it holds it is that one.
        pick("chest", false).unwrap();
        crate::script::data::set_block_nbt(&shared, at, &snbt::parse("{Items:[{Slot:3b,id:\"stick\",count:2}],CustomName:\"Mine\"}").unwrap());
        assert!(block(&shared, at, false).unwrap().data.iter().all(|b| *b == 0));
        let whole = Tag::Compound(crate::components::to_nbt(&block(&shared, at, true).unwrap().data));
        let text = format!("{whole:?}");
        assert!(text.contains("container") && text.contains("stick") && text.contains("Mine"), "{text}");
    }
}
