//! Choosing the block state to place, from the block's own properties.
//!
//! Rules key on which properties a block has (`axis`, `facing`, `half`, ...),
//! not on block names, so every block with those properties behaves alike.

use crate::world::WorldBlocks;

/// A right-click on a block face.
pub struct Click {
    pub pos: (i32, i32, i32),
    /// 0 down, 1 up, 2 north, 3 south, 4 west, 5 east.
    pub face: u8,
    /// Where on the face the click landed, 0 to 1 on each axis.
    pub cursor: [f32; 3],
    pub yaw: f32,
    pub pitch: f32,
}

/// Where a block goes and what state it has.
#[derive(Debug, PartialEq, Eq)]
pub struct Placement {
    pub pos: (i32, i32, i32),
    pub state: u16,
    /// A second block placed with the first: the top of a door, the head of a bed.
    pub extra: Option<((i32, i32, i32), u16)>,
}

const HORIZONTAL: [&str; 4] = ["south", "west", "north", "east"];

fn face_name(face: u8) -> &'static str {
    ["down", "up", "north", "south", "west", "east"][usize::from(face.min(5))]
}

fn opposite(name: &str) -> &'static str {
    match name {
        "north" => "south",
        "south" => "north",
        "west" => "east",
        "east" => "west",
        "up" => "down",
        _ => "up",
    }
}

/// The compass direction a player with this yaw faces.
fn horizontal(yaw: f32) -> &'static str {
    HORIZONTAL[((yaw / 90.0 + 0.5).floor() as i64).rem_euclid(4) as usize]
}

/// The state to place for `held` (the item's default state) and where.
///
/// `None` means the block cannot be placed that way.
pub fn choose(blocks: &WorldBlocks, held: u16, click: &Click, clicked: u16) -> Option<Placement> {
    let (cx, cy, cz) = click.pos;
    let (dx, dy, dz) = titan_protocol::packets::play::face_offset(click.face)?;
    let target = (cx + dx, cy + dy, cz + dz);
    let side = click.face >= 2;
    let Some(def) = blocks.def_of(held) else {
        return Some(Placement { pos: target, state: held, extra: None });
    };

    // Vines, glow lichen and the like cling to the face that was clicked.
    if clings(&def.name) {
        let towards = opposite(face_name(click.face));
        if !def.has(towards) {
            return None; // a vine cannot lie on top of a block
        }
        return Some(Placement { pos: target, state: def.with(held, &[(towards, "true")]), extra: None });
    }
    // Doors and tall plants are two blocks high; beds are two blocks long.
    let has = |p: &str, v: &str| def.values(p).is_some_and(|vals| vals.iter().any(|x| x == v));
    if has("half", "upper") {
        let mut lower: Vec<(&str, &str)> = vec![("half", "lower")];
        if def.has("facing") {
            lower.push(("facing", horizontal(click.yaw)));
        }
        let mut upper = lower.clone();
        upper[0] = ("half", "upper");
        return Some(Placement {
            pos: target,
            state: def.with(held, &lower),
            extra: Some(((target.0, target.1 + 1, target.2), def.with(held, &upper))),
        });
    }
    if has("part", "head") {
        let facing = horizontal(click.yaw);
        let (hx, hz) = match facing {
            "south" => (0, 1),
            "west" => (-1, 0),
            "north" => (0, -1),
            _ => (1, 0),
        };
        return Some(Placement {
            pos: target,
            state: def.with(held, &[("part", "foot"), ("facing", facing)]),
            extra: Some(((target.0 + hx, target.1, target.2 + hz), def.with(held, &[("part", "head"), ("facing", facing)]))),
        });
    }

    // Signs stand on the ground (turned like the player) or hang on a wall.
    if def.name.ends_with("_sign") && !def.name.contains("wall") && !def.name.contains("hanging") {
        return match click.face {
            0 => None,
            1 => {
                let rotation = (((180.0 + click.yaw) * 16.0 / 360.0 + 0.5).floor() as i64 & 15).to_string();
                Some(Placement { pos: target, state: def.with(held, &[("rotation", rotation.as_str())]), extra: None })
            }
            _ => {
                let wall = blocks.def_named(&def.name.replace("_sign", "_wall_sign"))?;
                let state = wall.with(wall.default_state(), &[("facing", face_name(click.face))]);
                Some(Placement { pos: target, state, extra: None })
            }
        };
    }

    // Banners stand on the ground (turned like the player) or hang on a wall.
    if def.name.ends_with("_banner") && !def.name.contains("wall") {
        return match click.face {
            0 => None,
            1 => {
                let rotation = (((180.0 + click.yaw) * 16.0 / 360.0 + 0.5).floor() as i64 & 15).to_string();
                Some(Placement { pos: target, state: def.with(held, &[("rotation", rotation.as_str())]), extra: None })
            }
            _ => {
                let wall = blocks.def_named(&def.name.replace("_banner", "_wall_banner"))?;
                let state = wall.with(wall.default_state(), &[("facing", face_name(click.face))]);
                Some(Placement { pos: target, state, extra: None })
            }
        };
    }

    // A hanging sign hangs from the underside of a block (from a chain,
    // attached), or from the side of one: then it faces across the wall,
    // away from where the player looks (`WallHangingSignBlock`).
    if def.name.ends_with("_hanging_sign") && !def.name.contains("wall") {
        if click.face >= 2 {
            let wall = blocks.def_named(&def.name.replace("_hanging_sign", "_wall_hanging_sign"))?;
            let (look_x, look_z) = (-f64::from(click.yaw.to_radians().sin()), f64::from(click.yaw.to_radians().cos()));
            let facing = if matches!(click.face, 4 | 5) {
                if look_z > 0.0 { "north" } else { "south" }
            } else if look_x > 0.0 {
                "west"
            } else {
                "east"
            };
            return Some(Placement { pos: target, state: wall.with(wall.default_state(), &[("facing", facing)]), extra: None });
        }
        if click.face != 0 {
            return None;
        }
        let rotation = (((180.0 + click.yaw) * 16.0 / 360.0 + 0.5).floor() as i64 & 15).to_string();
        let attached = if blocks.def_of(clicked).is_some_and(|d| d.name.ends_with("chain")) { "true" } else { "false" };
        return Some(Placement { pos: target, state: def.with(held, &[("rotation", rotation.as_str()), ("attached", attached)]), extra: None });
    }

    // Torches turn into their wall form on a side face and need a floor otherwise.
    if def.name.ends_with("torch") && !def.name.contains("wall") && def.values("facing").is_none() {
        return match click.face {
            0 => None,
            1 => Some(Placement { pos: target, state: held, extra: None }),
            _ => {
                let wall = blocks.def_named(&def.name.replace("torch", "wall_torch"))?;
                let state = wall.with(wall.default_state(), &[("facing", face_name(click.face))]);
                Some(Placement { pos: target, state, extra: None })
            }
        };
    }

    let mut changes: Vec<(&str, &str)> = Vec::new();
    let top_half = click.face == 0 || (side && click.cursor[1] > 0.5);

    if def.has("axis") {
        changes.push(("axis", ["y", "y", "z", "z", "x", "x"][usize::from(click.face)]));
    }
    if def.has("type") && def.values("type").is_some_and(|v| v.iter().any(|x| x == "double")) {
        // Clicking the free face of a half slab fills it.
        if blocks.def_of(clicked).is_some_and(|c| c.name == def.name) {
            let kind = def.get(clicked, "type");
            if (kind == Some("bottom") && click.face == 1) || (kind == Some("top") && click.face == 0) {
                return Some(Placement { pos: click.pos, state: def.with(clicked, &[("type", "double")]), extra: None });
            }
        }
        changes.push(("type", if top_half { "top" } else { "bottom" }));
    }
    // Leaves a player puts down never wither.
    if def.has("persistent") {
        changes.push(("persistent", "true"));
    }
    if def.has("hanging") && click.face == 0 {
        changes.push(("hanging", "true"));
    }
    if def.has("orientation") {
        // A crafter faces the player (its front where they look from), its top up,
        // or (facing up or down) towards where they look.
        let looking = horizontal(click.yaw);
        let orientation = if click.pitch > 45.0 {
            format!("up_{looking}")
        } else if click.pitch < -45.0 {
            format!("down_{}", opposite(looking))
        } else {
            format!("{}_up", opposite(looking))
        };
        if let Some(value) = def.values("orientation").and_then(|v| v.iter().find(|o| **o == orientation)) {
            changes.push(("orientation", value));
        }
    } else if def.has("face") {
        changes.push(("face", ["ceiling", "floor", "wall", "wall", "wall", "wall"][usize::from(click.face)]));
        changes.push(("facing", if side { face_name(click.face) } else { horizontal(click.yaw) }));
    } else if let Some(values) = def.values("facing") {
        let looking = horizontal(click.yaw);
        let four = values.len() == 4;
        if four && def.has("shape") {
            // Stairs climb away from the player.
            changes.push(("facing", looking));
            changes.push(("half", if top_half { "top" } else { "bottom" }));
        } else if four && def.has("half") && def.has("open") {
            // Trapdoors lie against the clicked side, or face the player.
            changes.push(("facing", if side { face_name(click.face) } else { opposite(looking) }));
            changes.push(("half", if top_half { "top" } else { "bottom" }));
        } else if four && !def.has("half") && click.face < 2 && def.name.ends_with("ladder") {
            return None;
        } else if four && def.name.ends_with("ladder") {
            changes.push(("facing", face_name(click.face)));
        } else if four && def.name.ends_with("anvil") {
            // An anvil sits a quarter turn clockwise from where the player looks.
            changes.push(("facing", match looking {
                "north" => "east",
                "east" => "south",
                "south" => "west",
                _ => "north",
            }));
        } else if four {
            // (A campfire's logs lie the way the player looks.)
            changes.push(("facing", if def.name.ends_with("campfire") { looking } else { opposite(looking) }));
        } else if def.name == "observer" {
            // An observer watches the way the player looks, its output towards them.
            changes.push(("facing", if click.pitch > 45.0 {
                "down"
            } else if click.pitch < -45.0 {
                "up"
            } else {
                looking
            }));
        } else if def.name == "hopper" {
            // A hopper empties into the block it was put against, or straight down.
            changes.push(("facing", if side { opposite(face_name(click.face)) } else { "down" }));
        } else if values.len() == 6 {
            let towards = if click.pitch > 45.0 {
                "up"
            } else if click.pitch < -45.0 {
                "down"
            } else {
                opposite(looking)
            };
            changes.push(("facing", towards));
        }
    }
    // Redstone dust goes down as a cross, and takes its shape from what is round it.
    if def.name == "redstone_wire" {
        changes.extend([("north", "side"), ("south", "side"), ("east", "side"), ("west", "side")]);
    }
    let state = def.with(held, &changes);
    Some(Placement { pos: target, state, extra: None })
}

/// What a block needs next to it to stay where it is.
#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum Need {
    /// A block (not air) at this offset to rest on or hang from.
    Solid((i32, i32, i32)),
    /// The other half of the same block at this offset.
    Part((i32, i32, i32)),
    /// Ground this plant can grow in at this offset (grass on soil, crops on farmland and so on).
    Ground((i32, i32, i32)),
}

/// Blocks that cling to the faces of the blocks round them.
fn clings(name: &str) -> bool {
    matches!(name, "vine" | "glow_lichen" | "sculk_vein" | "resin_clump")
}

fn step(name: &str) -> (i32, i32, i32) {
    match name {
        "north" => (0, 0, -1),
        "south" => (0, 0, 1),
        "west" => (-1, 0, 0),
        "east" => (1, 0, 0),
        "up" => (0, 1, 0),
        _ => (0, -1, 0),
    }
}

/// What the block `state` depends on. Empty for blocks that float freely.
/// Whether a plant may be planted on a block: grass, flowers, saplings and
/// bushes only on soil, dead bushes and dry grass also on sand and terracotta
/// (the game's `supports_vegetation` and `supports_dry_vegetation`). The game
/// client decides the same before it swings the player's arm, so agreeing
/// with it keeps what the player sees and what happens the same. Blocks that
/// are not such plants may go anywhere.
pub fn ground_suits(plant: &str, ground: &str) -> bool {
    const SOIL: [&str; 11] = ["coarse_dirt", "dirt", "farmland", "grass_block", "moss_block", "mud", "muddy_mangrove_roots", "mycelium", "pale_moss_block", "podzol", "rooted_dirt"];
    let dry = matches!(plant, "dead_bush" | "short_dry_grass" | "tall_dry_grass");
    let green = matches!(
        plant,
        "short_grass" | "fern" | "tall_grass" | "large_fern" | "dandelion" | "poppy" | "blue_orchid" | "allium" | "azure_bluet" | "oxeye_daisy" | "cornflower" | "lily_of_the_valley" | "torchflower" | "sunflower" | "lilac" | "rose_bush" | "peony" | "pitcher_plant" | "sweet_berry_bush" | "bush" | "firefly_bush" | "wildflowers" | "pink_petals" | "closed_eyeblossom" | "open_eyeblossom"
    ) || plant.ends_with("_tulip")
        || plant.ends_with("_sapling") && plant != "bamboo_sapling";
    if dry {
        SOIL.contains(&ground) || matches!(ground, "sand" | "red_sand" | "suspicious_sand") || ground.ends_with("terracotta") && !ground.contains("glazed")
    } else if green {
        SOIL.contains(&ground)
    } else if matches!(plant, "wheat" | "carrots" | "potatoes" | "beetroots" | "melon_stem" | "pumpkin_stem" | "attached_melon_stem" | "attached_pumpkin_stem" | "torchflower_crop" | "pitcher_crop") {
        ground == "farmland"
    } else {
        let on = |tag: &str| crate::script::packs::in_tag("block", tag, ground);
        match plant {
            "nether_wart" => on("supports_nether_wart"),
            "sugar_cane" => ground == "sugar_cane" || on("supports_sugar_cane"),
            "cactus" => ground == "cactus" || on("supports_cactus"),
            "bamboo" | "bamboo_sapling" => on("supports_bamboo"),
            "sweet_berry_bush" => on("supports_vegetation"),
            // (Its ground is the log it hangs on.)
            "cocoa" => on("supports_cocoa"),
            _ => true,
        }
    }
}

/// Whether a block is a plant that needs particular ground under it.
fn picky_plant(plant: &str) -> bool {
    !ground_suits(plant, "air")
}

/// Blocks that sit on the block below and go when it does (whatever it is).
fn rests_on_floor(name: &str) -> bool {
    name.ends_with("_carpet")
        || name.ends_with("_pressure_plate")
        || name.ends_with("rail")
        || name.ends_with("candle")
        || name.ends_with("_mushroom") && !name.ends_with("_block")
        || name.ends_with("_fungus")
        || name.ends_with("_roots") && name != "mangrove_roots" && name != "muddy_mangrove_roots"
        || matches!(name, "redstone_wire" | "repeater" | "comparator" | "snow" | "sugar_cane" | "cactus" | "azalea" | "flowering_azalea" | "leaf_litter" | "nether_sprouts" | "bamboo" | "bamboo_sapling" | "sea_pickle" | "lily_pad" | "frogspawn" | "sweet_berry_bush" | "flower_pot" | "cake" | "candle_cake")
        || name.starts_with("potted_")
}

pub fn needs(blocks: &WorldBlocks, state: u16) -> Vec<Need> {
    let Some(def) = blocks.def_of(state) else {
        // A block with no properties: plants and the like that sit on what is below.
        let name = blocks.name_of(state);
        return if picky_plant(name) {
            vec![Need::Ground((0, -1, 0))]
        } else if name == "weeping_vines_plant" {
            vec![Need::Solid((0, 1, 0))]
        } else if matches!(name, "kelp_plant" | "twisting_vines_plant") || rests_on_floor(name) {
            vec![Need::Solid((0, -1, 0))]
        } else {
            Vec::new()
        };
    };
    let name = def.name.as_str();
    let facing = def.get(state, "facing");
    if name == "vine" {
        // A vine may hang from the vine above it with nothing behind it, so it is left be.
        return Vec::new();
    }
    if clings(name) {
        // Each side it clings to must still be there.
        let sides: Vec<Need> = ["north", "south", "east", "west", "up", "down"].iter().filter(|d| def.get(state, d) == Some("true")).map(|d| Need::Solid(step(d))).collect();
        return sides;
    }
    if def.has("face") {
        let offset = match def.get(state, "face") {
            Some("floor") => (0, -1, 0),
            Some("ceiling") => (0, 1, 0),
            _ => step(opposite(facing.unwrap_or("north"))),
        };
        return vec![Need::Solid(offset)];
    }
    if def.has("half") && def.values("half").is_some_and(|v| v.iter().any(|x| x == "upper")) {
        return match def.get(state, "half") {
            Some("upper") => vec![Need::Part((0, -1, 0))],
            // (A young pitcher plant is one block high.)
            _ if name == "pitcher_crop" && !matches!(def.get(state, "age"), Some("3" | "4")) => vec![Need::Ground((0, -1, 0))],
            _ if picky_plant(name) => vec![Need::Ground((0, -1, 0)), Need::Part((0, 1, 0))],
            _ if def.has("hinge") => vec![Need::Solid((0, -1, 0)), Need::Part((0, 1, 0))],
            _ => vec![Need::Solid((0, -1, 0)), Need::Part((0, 1, 0))],
        };
    }
    if name.ends_with("wall_sign") {
        return vec![Need::Solid(step(opposite(facing.unwrap_or("north"))))];
    }
    if name.ends_with("_hanging_sign") && !name.contains("wall") {
        return vec![Need::Solid((0, 1, 0))];
    }
    if name.ends_with("_wall_banner") {
        return vec![Need::Solid(step(opposite(facing.unwrap_or("north"))))];
    }
    if name.ends_with("_banner") {
        return vec![Need::Solid((0, -1, 0))];
    }
    if name.ends_with("_sign") && !name.contains("hanging") {
        return vec![Need::Solid((0, -1, 0))];
    }
    if name.ends_with("wall_torch") || name.ends_with("ladder") {
        return vec![Need::Solid(step(opposite(facing.unwrap_or("north"))))];
    }
    if name.ends_with("torch") || (name.ends_with("lantern") && def.get(state, "hanging") == Some("false")) {
        return vec![Need::Solid((0, -1, 0))];
    }
    if name.ends_with("lantern") {
        return vec![Need::Solid((0, 1, 0))];
    }
    if name == "cocoa" {
        return vec![Need::Ground(step(facing.unwrap_or("north")))];
    }
    if matches!(name, "weeping_vines" | "cave_vines" | "cave_vines_plant") {
        return vec![Need::Solid((0, 1, 0))];
    }
    if matches!(name, "kelp" | "twisting_vines") {
        return vec![Need::Solid((0, -1, 0))];
    }
    if picky_plant(name) {
        return vec![Need::Ground((0, -1, 0))];
    }
    if rests_on_floor(name) {
        return vec![Need::Solid((0, -1, 0))];
    }
    Vec::new()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plants_and_floor_blocks_need_what_is_under_them() {
        let blocks = WorldBlocks::load();
        let state = |n: &str| blocks.parse_state(n).unwrap();
        assert_eq!(needs(&blocks, state("short_grass")), vec![Need::Ground((0, -1, 0))]);
        assert_eq!(needs(&blocks, state("wheat")), vec![Need::Ground((0, -1, 0))]);
        assert_eq!(needs(&blocks, state("red_carpet")), vec![Need::Solid((0, -1, 0))]);
        assert_eq!(needs(&blocks, state("tall_grass[half=lower]")), vec![Need::Ground((0, -1, 0)), Need::Part((0, 1, 0))]);
        assert!(needs(&blocks, state("stone")).is_empty() && needs(&blocks, state("oak_leaves")).is_empty());
    }

    #[test]
    fn plants_go_only_where_the_game_lets_them() {
        // Grass and flowers on soil, not on stone or sand.
        assert!(ground_suits("short_grass", "grass_block") && ground_suits("poppy", "dirt") && ground_suits("oak_sapling", "podzol"));
        assert!(!ground_suits("short_grass", "stone") && !ground_suits("red_tulip", "sand") && !ground_suits("fern", "oak_planks"));
        // Dead bushes also on sand and terracotta.
        assert!(ground_suits("dead_bush", "sand") && ground_suits("dead_bush", "orange_terracotta") && !ground_suits("dead_bush", "stone"));
        // Anything else is not this rule's business.
        assert!(ground_suits("stone", "air") && ground_suits("torch", "stone"));
    }

    fn click(pos: (i32, i32, i32), face: u8, cursor_y: f32, yaw: f32, pitch: f32) -> Click {
        Click { pos, face, cursor: [0.5, cursor_y, 0.5], yaw, pitch }
    }

    fn held(blocks: &WorldBlocks, name: &str) -> u16 {
        blocks.def_named(name).unwrap_or_else(|| panic!("no block {name}")).default_state()
    }

    fn place(name: &str, c: &Click, clicked: u16) -> Option<(Placement, String)> {
        let blocks = WorldBlocks::load();
        let p = choose(&blocks, held(&blocks, name), c, clicked)?;
        let def = blocks.def_of(p.state)?;
        let desc = def.name.clone();
        Some((p, desc))
    }

    fn prop(state: u16, key: &str) -> String {
        let blocks = WorldBlocks::load();
        blocks.def_of(state).unwrap().get(state, key).unwrap().to_owned()
    }

    #[test]
    fn banners_stand_on_the_ground_or_hang_on_a_wall() {
        let (_, name) = place("red_banner", &click((0, 64, 0), 1, 0.5, 0.0, 0.0), 1).unwrap();
        assert_eq!(name, "red_banner");
        let (_, name) = place("red_banner", &click((0, 64, 0), 5, 0.5, 0.0, 0.0), 1).unwrap();
        assert_eq!(name, "red_wall_banner");
        assert!(place("red_banner", &click((0, 64, 0), 0, 0.5, 0.0, 0.0), 1).is_none());
    }

    #[test]
    fn hanging_signs_hang_from_the_underside_or_the_side_of_a_block() {
        let (_, name) = place("oak_hanging_sign", &click((0, 64, 0), 5, 0.5, 0.0, 0.0), 1).unwrap();
        assert_eq!(name, "oak_wall_hanging_sign");
        let (p, name) = place("oak_hanging_sign", &click((0, 64, 0), 0, 0.5, 0.0, 0.0), 1).unwrap();
        assert_eq!(name, "oak_hanging_sign");
        assert_eq!((prop(p.state, "rotation").as_str(), prop(p.state, "attached").as_str()), ("8", "false"));
        assert!(place("oak_hanging_sign", &click((0, 64, 0), 1, 0.5, 0.0, 0.0), 1).is_none());
    }

    #[test]
    fn a_chest_faces_the_player_and_starts_single() {
        // Looking south (yaw 0) means the chest's front faces north.
        let (p, _) = place("chest", &click((0, 0, 0), 1, 0.5, 0.0, 0.0), 1).unwrap();
        assert_eq!(prop(p.state, "facing"), "north");
        assert_eq!(prop(p.state, "type"), "single");
    }

    #[test]
    fn logs_follow_the_clicked_face() {
        for (face, axis) in [(0, "y"), (1, "y"), (2, "z"), (3, "z"), (4, "x"), (5, "x")] {
            let (p, _) = place("oak_log", &click((0, 0, 0), face, 0.5, 0.0, 0.0), 1).unwrap();
            assert_eq!(prop(p.state, "axis"), axis, "face {face}");
        }
    }

    #[test]
    fn an_anvil_turns_sideways_to_the_player() {
        // The game puts an anvil a quarter turn clockwise from where the player looks.
        for (yaw, facing) in [(0.0, "west"), (90.0, "north"), (180.0, "east"), (-90.0, "south")] {
            let (p, _) = place("anvil", &click((0, 0, 0), 1, 0.5, yaw, 0.0), 1).unwrap();
            assert_eq!(prop(p.state, "facing"), facing, "yaw {yaw}");
        }
    }

    #[test]
    fn stairs_climb_away_and_flip_on_the_upper_half() {
        // Yaw 0 faces south, 90 west, 180 north, 270 east.
        for (yaw, facing) in [(0.0, "south"), (90.0, "west"), (180.0, "north"), (-90.0, "east"), (359.0, "south")] {
            let (p, _) = place("oak_stairs", &click((0, 0, 0), 1, 0.5, yaw, 0.0), 1).unwrap();
            assert_eq!(prop(p.state, "facing"), facing, "yaw {yaw}");
            assert_eq!(prop(p.state, "half"), "bottom");
        }
        let (p, _) = place("oak_stairs", &click((0, 0, 0), 3, 0.9, 0.0, 0.0), 1).unwrap();
        assert_eq!(prop(p.state, "half"), "top", "upper half of a side face");
        let (p, _) = place("oak_stairs", &click((0, 0, 0), 0, 0.5, 0.0, 0.0), 1).unwrap();
        assert_eq!(prop(p.state, "half"), "top", "underside");
    }

    #[test]
    fn slabs_choose_a_half_and_merge() {
        let blocks = WorldBlocks::load();
        let slab = held(&blocks, "oak_slab");
        let def = blocks.def_named("oak_slab").unwrap();
        let (p, _) = place("oak_slab", &click((0, 0, 0), 3, 0.2, 0.0, 0.0), 1).unwrap();
        assert_eq!(prop(p.state, "type"), "bottom");
        let (p, _) = place("oak_slab", &click((0, 0, 0), 3, 0.8, 0.0, 0.0), 1).unwrap();
        assert_eq!(prop(p.state, "type"), "top");
        // Clicking the top of a bottom slab fills the block.
        let bottom = def.with(slab, &[("type", "bottom")]);
        let (p, _) = place("oak_slab", &click((4, 5, 6), 1, 0.5, 0.0, 0.0), bottom).unwrap();
        assert_eq!((p.pos, prop(p.state, "type")), ((4, 5, 6), "double".to_owned()));
        // Clicking its side does not.
        let (p, _) = place("oak_slab", &click((4, 5, 6), 3, 0.2, 0.0, 0.0), bottom).unwrap();
        assert_eq!(p.pos, (4, 5, 7));
    }

    #[test]
    fn furnaces_face_the_player_and_pistons_face_the_look() {
        let (p, _) = place("furnace", &click((0, 0, 0), 1, 0.5, 0.0, 0.0), 1).unwrap();
        assert_eq!(prop(p.state, "facing"), "north", "looking south, so the front faces north");
        let (p, _) = place("piston", &click((0, 0, 0), 1, 0.5, 0.0, 80.0), 1).unwrap();
        assert_eq!(prop(p.state, "facing"), "up", "looking down puts the head up");
        let (p, _) = place("piston", &click((0, 0, 0), 1, 0.5, 0.0, -80.0), 1).unwrap();
        assert_eq!(prop(p.state, "facing"), "down");
    }

    #[test]
    fn vines_cling_to_the_side_clicked() {
        // The north face of a block: the vine hangs on that block, to its south.
        let (p, name) = place("vine", &click((0, 0, 0), 2, 0.5, 0.0, 0.0), 1).unwrap();
        assert_eq!(name, "vine");
        assert_eq!(p.pos, (0, 0, -1));
        assert_eq!(prop(p.state, "south"), "true");
        assert_eq!(prop(p.state, "north"), "false");
        // Under a block it hangs from it.
        let (p, _) = place("vine", &click((0, 0, 0), 0, 0.5, 0.0, 0.0), 1).unwrap();
        assert_eq!(prop(p.state, "up"), "true");
        // Not on top of one.
        assert!(place("vine", &click((0, 0, 0), 1, 0.5, 0.0, 0.0), 1).is_none());
        // Glow lichen can lie on the ground.
        let (p, _) = place("glow_lichen", &click((0, 0, 0), 1, 0.5, 0.0, 0.0), 1).unwrap();
        assert_eq!(prop(p.state, "down"), "true");
    }

    #[test]
    fn torches_and_lanterns_and_buttons() {
        let blocks = WorldBlocks::load();
        let torch = held(&blocks, "torch");
        let on_floor = choose(&blocks, torch, &click((0, 0, 0), 1, 0.5, 0.0, 0.0), 1).unwrap();
        assert_eq!((on_floor.state, on_floor.pos), (torch, (0, 1, 0)));
        assert!(choose(&blocks, torch, &click((0, 0, 0), 0, 0.5, 0.0, 0.0), 1).is_none(), "no torch on a ceiling");
        let wall = choose(&blocks, torch, &click((0, 0, 0), 5, 0.5, 0.0, 0.0), 1).unwrap();
        assert_eq!(blocks.def_of(wall.state).unwrap().name, "wall_torch");
        assert_eq!(prop(wall.state, "facing"), "east");
        let (p, _) = place("lantern", &click((0, 0, 0), 0, 0.5, 0.0, 0.0), 1).unwrap();
        assert_eq!(prop(p.state, "hanging"), "true");
        let (p, _) = place("lantern", &click((0, 0, 0), 1, 0.5, 0.0, 0.0), 1).unwrap();
        assert_eq!(prop(p.state, "hanging"), "false");
        let (p, _) = place("stone_button", &click((0, 0, 0), 2, 0.5, 0.0, 0.0), 1).unwrap();
        assert_eq!((prop(p.state, "face").as_str(), prop(p.state, "facing").as_str()), ("wall", "north"));
        let (p, _) = place("stone_button", &click((0, 0, 0), 1, 0.5, 90.0, 0.0), 1).unwrap();
        assert_eq!((prop(p.state, "face").as_str(), prop(p.state, "facing").as_str()), ("floor", "west"));
    }

    #[test]
    fn trapdoors_and_ladders() {
        let (p, _) = place("oak_trapdoor", &click((0, 0, 0), 4, 0.9, 0.0, 0.0), 1).unwrap();
        assert_eq!((prop(p.state, "facing").as_str(), prop(p.state, "half").as_str()), ("west", "top"));
        let (p, _) = place("ladder", &click((0, 0, 0), 3, 0.5, 0.0, 0.0), 1).unwrap();
        assert_eq!(prop(p.state, "facing"), "south");
        assert!(place("ladder", &click((0, 0, 0), 1, 0.5, 0.0, 0.0), 1).is_none());
    }

    #[test]
    fn signs_stand_turned_like_the_player_or_hang_on_walls() {
        let (top, name) = place("oak_sign", &click((0, 64, 0), 1, 0.5, 0.0, 0.0), 1).unwrap();
        assert_eq!(name, "oak_sign");
        assert_eq!(prop(top.state, "rotation"), "8", "facing south (yaw 0) turns the sign half way round");
        let (side, name) = place("oak_sign", &click((0, 64, 0), 5, 0.5, 0.0, 0.0), 1).unwrap();
        assert_eq!(name, "oak_wall_sign");
        assert_eq!(prop(side.state, "facing"), "east");
        assert!(place("oak_sign", &click((0, 64, 0), 0, 0.5, 0.0, 0.0), 1).is_none(), "not under a block");
    }

    #[test]
    fn two_part_blocks_place_both_parts() {
        let (p, _) = place("oak_door", &click((0, 0, 0), 1, 0.5, 90.0, 0.0), 1).unwrap();
        assert_eq!((prop(p.state, "half").as_str(), prop(p.state, "facing").as_str()), ("lower", "west"));
        let (top, state) = p.extra.unwrap();
        assert_eq!(top, (0, 2, 0));
        assert_eq!((prop(state, "half").as_str(), prop(state, "facing").as_str()), ("upper", "west"));
        let (p, _) = place("red_bed", &click((0, 0, 0), 1, 0.5, 0.0, 0.0), 1).unwrap();
        assert_eq!((prop(p.state, "part").as_str(), p.extra.unwrap().0), ("foot", (0, 1, 1)));
        let (p, _) = place("tall_grass", &click((0, 0, 0), 1, 0.5, 0.0, 0.0), 1).unwrap();
        assert_eq!(p.extra.unwrap().0, (0, 2, 0));
    }

    #[test]
    fn blocks_say_what_holds_them_up() {
        let b = WorldBlocks::load();
        let lantern = b.def_named("lantern").unwrap();
        let hanging = lantern.with(lantern.default_state(), &[("hanging", "true")]);
        assert_eq!(needs(&b, hanging), vec![Need::Solid((0, 1, 0))]);
        assert_eq!(needs(&b, lantern.with(hanging, &[("hanging", "false")])), vec![Need::Solid((0, -1, 0))]);
        let wall = b.def_named("wall_torch").unwrap();
        let east = wall.with(wall.default_state(), &[("facing", "east")]);
        assert_eq!(needs(&b, east), vec![Need::Solid((-1, 0, 0))], "attached to the block west of it");
        let door = b.def_named("oak_door").unwrap();
        let upper = door.with(door.default_state(), &[("half", "upper")]);
        assert_eq!(needs(&b, upper), vec![Need::Part((0, -1, 0))]);
        assert!(needs(&b, 1).is_empty());
    }

    #[test]
    fn plain_blocks_are_untouched() {
        let blocks = WorldBlocks::load();
        let p = choose(&blocks, 1, &click((0, 0, 0), 1, 0.5, 0.0, 0.0), 1).unwrap();
        assert_eq!(p, Placement { pos: (0, 1, 0), state: 1, extra: None });
    }
}
