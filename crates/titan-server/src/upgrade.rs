//! Structure files written by older versions of the game: what their blocks,
//! connectors and signs are called now, as the game's own upgrades make them.

use crate::nbt::{Tag, compound};

/// The version a file with none written in it is taken to be of, as in the game.
pub const UNKNOWN: i32 = 500;

type Renames = &'static [(&'static str, &'static str)];

/// Blocks renamed in one version after another; each list is gone through once.
const RENAMED: [(i32, Renames); 12] = [
    (1802, &[("stone_slab", "smooth_stone_slab"), ("sign", "oak_sign"), ("wall_sign", "oak_wall_sign")]),
    (2209, &[("bee_hive", "beehive")]),
    (2508, &[("warped_fungi", "warped_fungus"), ("crimson_fungi", "crimson_fungus")]),
    (2528, &[("soul_fire_torch", "soul_torch"), ("soul_fire_wall_torch", "soul_wall_torch"), ("soul_fire_lantern", "soul_lantern")]),
    (2680, &[("grass_path", "dirt_path")]),
    (2690, &[
        ("weathered_copper_block", "oxidized_copper_block"),
        ("semi_weathered_copper_block", "weathered_copper_block"),
        ("lightly_weathered_copper_block", "exposed_copper_block"),
        ("weathered_cut_copper", "oxidized_cut_copper"),
        ("semi_weathered_cut_copper", "weathered_cut_copper"),
        ("lightly_weathered_cut_copper", "exposed_cut_copper"),
        ("weathered_cut_copper_stairs", "oxidized_cut_copper_stairs"),
        ("semi_weathered_cut_copper_stairs", "weathered_cut_copper_stairs"),
        ("lightly_weathered_cut_copper_stairs", "exposed_cut_copper_stairs"),
        ("weathered_cut_copper_slab", "oxidized_cut_copper_slab"),
        ("semi_weathered_cut_copper_slab", "weathered_cut_copper_slab"),
        ("lightly_weathered_cut_copper_slab", "exposed_cut_copper_slab"),
    ]),
    (2691, &[("waxed_copper", "waxed_copper_block"), ("oxidized_copper_block", "oxidized_copper"), ("weathered_copper_block", "weathered_copper"), ("exposed_copper_block", "exposed_copper")]),
    (2696, &[
        ("grimstone", "deepslate"),
        ("grimstone_slab", "cobbled_deepslate_slab"),
        ("grimstone_stairs", "cobbled_deepslate_stairs"),
        ("grimstone_wall", "cobbled_deepslate_wall"),
        ("polished_grimstone", "polished_deepslate"),
        ("grimstone_tiles", "deepslate_tiles"),
        ("grimstone_bricks", "deepslate_bricks"),
    ]),
    (2700, &[("cave_vines_head", "cave_vines"), ("cave_vines_body", "cave_vines_plant")]),
    (2717, &[("azalea_leaves_flowers", "flowering_azalea_leaves")]),
    (3692, &[("grass", "short_grass")]),
    (4541, &[("chain", "iron_chain")]),
];

type Props = Vec<(String, String)>;

/// A block of a version of the game, as it is called and set today.
fn block(mut name: String, props: &mut Props, version: i32) -> String {
    for (since, list) in RENAMED {
        if version < since {
            if let Some((_, new)) = list.iter().find(|(old, _)| *old == name) {
                name = (*new).to_owned();
            }
        }
    }
    let get = |props: &Props, key: &str| props.iter().find(|p| p.0 == key).map(|p| p.1.clone());
    if version < 2503 && name.ends_with("_wall") {
        for (_, value) in props.iter_mut().filter(|p| matches!(p.0.as_str(), "north" | "south" | "east" | "west")) {
            *value = if value == "true" { "low" } else { "none" }.to_owned();
        }
    }
    if version < 2518 && name == "jigsaw" {
        let facing = get(props, "facing").unwrap_or_else(|| "north".to_owned());
        let turned = match facing.as_str() {
            "down" => "down_south".to_owned(),
            "up" => "up_north".to_owned(),
            side => format!("{side}_up"),
        };
        *props = vec![("orientation".to_owned(), turned)];
    }
    if version < 2531 && name == "redstone_wire" {
        let joined = |key: &str| get(props, key).is_some_and(|v| v != "none");
        let (across, along) = (joined("east") || joined("west"), joined("north") || joined("south"));
        for (key, value) in props.iter_mut().filter(|p| p.1 == "none") {
            if matches!(key.as_str(), "east" | "west") && !along || matches!(key.as_str(), "north" | "south") && !across {
                *value = "side".to_owned();
            }
        }
    }
    if version < 2679 && name == "cauldron" {
        if get(props, "level").is_none_or(|l| l == "0") {
            props.clear();
        } else {
            name = "water_cauldron".to_owned();
        }
    }
    if version < 4294 && name == "creaking_heart" {
        for p in props.iter_mut().filter(|p| p.0 == "active") {
            *p = ("creaking_heart_state".to_owned(), if p.1 == "true" { "awake" } else { "uprooted" }.to_owned());
        }
    }
    name
}

/// The state an entry of a file's palette is today. A block that is not known is
/// air, and a property that is not known is left as it usually is, as in the game.
pub fn state(entry: &Tag, version: i32) -> u16 {
    let Some(name) = entry.get("id").or_else(|| entry.get("Name")).and_then(Tag::as_str) else { return 0 };
    let props = match entry.get("properties").or_else(|| entry.get("Properties")) {
        Some(Tag::Compound(c)) => c.iter().filter_map(|(k, v)| Some((k.clone(), v.as_str()?.to_owned()))).collect(),
        _ => Vec::new(),
    };
    of(name, props, version)
}

/// The same for a state written as `name[key=value,...]`.
pub fn written(spec: &str, version: i32) -> u16 {
    let (name, rest) = spec.split_once('[').unwrap_or((spec, ""));
    of(name, rest.trim_end_matches(']').split(',').filter_map(|p| p.split_once('=')).map(|(k, v)| (k.trim().to_owned(), v.trim().to_owned())).collect(), version)
}

fn of(name: &str, mut props: Props, version: i32) -> u16 {
    let name = block(name.strip_prefix("minecraft:").unwrap_or(name).to_owned(), &mut props, version);
    let props = props.into_iter().map(|(k, v)| (k, Tag::String(v))).collect();
    crate::anvil::States::get().lookup(&compound([("id", Tag::String(name)), ("properties", Tag::Compound(props))]))
}

/// What a block holds, from an older version: connectors, signs and how many of an item there are.
pub fn held(tag: &mut Tag, version: i32) {
    let Tag::Compound(fields) = tag else { return };
    let id = fields.iter().find(|f| f.0 == "id").and_then(|f| f.1.as_str()).map(|s| s.strip_prefix("minecraft:").unwrap_or(s).to_owned()).unwrap_or_default();
    let mut take = |key: &str| fields.iter().position(|f| f.0 == key).map(|i| fields.remove(i).1);
    if version < 2518 && id == "jigsaw" {
        let empty = || Tag::String("minecraft:empty".to_owned());
        let (name, pool) = (take("attachement_type").unwrap_or_else(empty), take("target_pool").unwrap_or_else(empty));
        fields.extend([("name".to_owned(), name.clone()), ("target".to_owned(), name), ("pool".to_owned(), pool)]);
        return;
    }
    if version < 3439 && matches!(id.as_str(), "sign" | "hanging_sign") {
        // A line was text of its own, holding a component.
        let lines = ["Text1", "Text2", "Text3", "Text4"].map(|k| match take(k) {
            Some(Tag::String(s)) => Tag::String(serde_json::from_str::<serde_json::Value>(&s).map_or(s, |v| v.as_str().or_else(|| v["text"].as_str()).unwrap_or("").to_owned())),
            _ => Tag::String(String::new()),
        });
        fields.push(("front_text".to_owned(), compound([("messages", Tag::List(lines.to_vec()))])));
    }
    if version < 3818 {
        if let Some((_, Tag::List(items))) = fields.iter_mut().find(|f| f.0 == "Items") {
            for item in items {
                if let Tag::Compound(f) = item {
                    for (key, value) in f.iter_mut().filter(|f| f.0 == "Count") {
                        *key = "count".to_owned();
                        *value = Tag::Int(value.as_int().unwrap_or(1));
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn older_files_get_the_names_of_today() {
        let blocks = crate::anvil::States::get();
        let now = |spec: &str, version: i32| {
            let s = written(spec, version);
            (blocks.name(s).to_owned(), s)
        };
        assert_eq!(now("minecraft:chain[axis=x]", 3465).0, "iron_chain");
        assert_eq!(blocks.property(now("chain[axis=x]", 3465).1, "axis"), Some("x"));
        assert_eq!(now("grass", 2975).0, "short_grass");
        assert_eq!(now("stone_slab[type=top]", 1631).0, "smooth_stone_slab");
        assert_eq!(now("stone_slab[type=top]", 3000).0, "stone_slab");
        assert_eq!(now("weathered_copper_block", 2685).0, "oxidized_copper");
        let wall = now("cobblestone_wall[east=true,north=false,up=true]", 2230).1;
        assert_eq!((blocks.property(wall, "east"), blocks.property(wall, "north")), (Some("low"), Some("none")));
        assert_eq!(now("cauldron[level=3]", 2230).0, "water_cauldron");
        assert_eq!(now("cauldron[level=0]", 2230).0, "cauldron");
        assert_eq!(blocks.property(now("jigsaw[facing=up]", 2230).1, "orientation"), Some("up_north"));
        // Neither is known: air, and the block as it usually is.
        assert_eq!(now("fwaystones:stone", 3465).0, "air");
        assert_eq!(now("stone[facing=north]", 3465).0, "stone");
        let mut sign = compound([("id", Tag::String("minecraft:sign".to_owned())), ("Text1", Tag::String("{\"text\":\"Hello\"}".to_owned()))]);
        held(&mut sign, 2975);
        assert_eq!(sign.get("front_text").and_then(|t| t.get("messages")).and_then(Tag::as_list).map(|l| l[0].clone()), Some(Tag::String("Hello".to_owned())));
    }
}
