//! Structure templates: ready-made shapes of blocks the game keeps in files
//! and stamps into the world, turned one of four ways. Sulfur springs, the
//! desert well and fossils are made of them.

use std::collections::HashSet;

use serde_json::Value;

use super::{Ctx, Heightmap, IntProvider, MAX_GEN_Y, MIN_Y, Region, Wg, bare, tag_members};
use crate::density::Data;
use crate::surface::{AIR, Palette};

type Pos = (i32, i32, i32);

/// A block state turned a quarter, a half or three quarters round (clockwise).
fn rotated(spec: &str, rotation: usize) -> String {
    if spec.contains("axis=") {
        if rotation % 2 == 1 {
            if spec.contains("axis=x") {
                return spec.replace("axis=x", "axis=z");
            }
            if spec.contains("axis=z") {
                return spec.replace("axis=z", "axis=x");
            }
        }
        return spec.to_owned();
    }
    const ROUND: [&str; 4] = ["north", "east", "south", "west"];
    let Some((name, rest)) = spec.split_once('[') else { return spec.to_owned() };
    if rotation == 0 || !(rest.contains("facing=") || rest.contains("shape=") || rest.contains("rotation=") || ROUND.iter().any(|s| rest.contains(&format!("{s}=")))) {
        return spec.to_owned();
    }
    let side = |name: &str| ROUND.iter().position(|s| *s == name);
    // What faces or joins one side now does so a turn further round.
    let turn = |name: &str| side(name).map_or_else(|| name.to_owned(), |f| ROUND[(f + rotation) % 4].to_owned());
    let rail = name.ends_with("rail");
    let mut props: Vec<(String, String)> = rest
        .trim_end_matches(']')
        .split(',')
        .filter_map(|p| p.split_once('='))
        .map(|(key, value)| match (key, side(key), side(value)) {
            ("shape", _, _) if rail => (key.to_owned(), rail_shape(value, &turn)),
            // Skulls, banners and signs that stand: sixteen ways round.
            ("rotation", _, _) => (key.to_owned(), value.parse::<usize>().map_or_else(|_| value.to_owned(), |r| ((r + rotation * 4) % 16).to_string())),
            ("facing", _, Some(f)) => (key.to_owned(), ROUND[(f + rotation) % 4].to_owned()),
            (_, Some(k), _) => (ROUND[(k + rotation) % 4].to_owned(), value.to_owned()),
            _ => (key.to_owned(), value.to_owned()),
        })
        .collect();
    props.sort();
    format!("{name}[{}]", props.iter().map(|(k, v)| format!("{k}={v}")).collect::<Vec<_>>().join(","))
}

/// A block state seen in a mirror: 1 flips north for south (the game's
/// LEFT_RIGHT), 2 flips east for west (FRONT_BACK).
fn mirrored(spec: &str, mirror: u8) -> String {
    let Some((name, rest)) = spec.split_once('[') else { return spec.to_owned() };
    if mirror == 0 {
        return spec.to_owned();
    }
    let (a, b) = if mirror == 1 { ("north", "south") } else { ("east", "west") };
    let flip = |side: &str| if side == a { b.to_owned() } else if side == b { a.to_owned() } else { side.to_owned() };
    // Stairs facing along the flip turn about; across a north-south flip both
    // corner kinds change hands, across an east-west one only outer corners do.
    let along = name.ends_with("_stairs") && (rest.contains(&format!("facing={a}")) || rest.contains(&format!("facing={b}")));
    let swap = |shape: &str| {
        if let Some(kind) = shape.strip_suffix("_left") {
            format!("{kind}_right")
        } else if let Some(kind) = shape.strip_suffix("_right") {
            format!("{kind}_left")
        } else {
            shape.to_owned()
        }
    };
    let rail = name.ends_with("rail");
    let mut props: Vec<(String, String)> = rest
        .trim_end_matches(']')
        .split(',')
        .filter_map(|p| p.split_once('='))
        .map(|(key, value)| match key {
            "facing" => (key.to_owned(), flip(value)),
            "hinge" if name.ends_with("_door") => (key.to_owned(), if value == "left" { "right" } else { "left" }.to_owned()),
            // `Mirror.mirror` of the sixteen ways round.
            "rotation" => (key.to_owned(), value.parse::<usize>().map_or_else(|_| value.to_owned(), |r| if mirror == 1 { (24 - r) % 16 } else { (16 - r) % 16 }.to_string())),
            "shape" if along && (mirror == 1 || value.starts_with("outer")) => (key.to_owned(), swap(value)),
            "shape" if rail => (key.to_owned(), rail_shape(value, &|side| flip(side))),
            _ if key == a || key == b => (flip(key), value.to_owned()),
            _ => (key.to_owned(), value.to_owned()),
        })
        .collect();
    props.sort();
    format!("{name}[{}]", props.iter().map(|(k, v)| format!("{k}={v}")).collect::<Vec<_>>().join(","))
}

/// A block state seen in a mirror (0 none, 1 north for south, 2 east for west), then turned.
pub fn turned_state(spec: &str, mirror: u8, rotation: usize) -> String {
    let name = spec.split_once('[').map_or(spec, |(n, _)| n);
    // Two the game never turns, one it only turns, and two that say which way with one word.
    if matches!(name, "fire" | "chorus_plant") {
        return spec.to_owned();
    }
    if matches!(name, "crafter" | "jigsaw") {
        const ROUND: [&str; 4] = ["north", "east", "south", "west"];
        let turn = |side: &str| ROUND.iter().position(|s| *s == side).map_or(side.to_owned(), |i| {
            let flipped = if mirror == 1 && i % 2 == 0 || mirror == 2 && i % 2 == 1 { i + 2 } else { i };
            ROUND[(flipped + rotation) % 4].to_owned()
        });
        let Some((front, top)) = spec.split_once("orientation=").and_then(|(_, r)| r.split([',', ']']).next()?.split_once('_')) else { return spec.to_owned() };
        return with_prop(spec, "orientation", &format!("{}_{}", turn(front), turn(top)));
    }
    let mirror = if name.ends_with("anvil") { 0 } else { mirror };
    rotated(&mirrored(spec, mirror), rotation)
}

/// A rail's shape with each side it runs to changed, named as the game names
/// it (north or south first).
fn rail_shape(shape: &str, change: &dyn Fn(&str) -> String) -> String {
    if let Some(side) = shape.strip_prefix("ascending_") {
        return format!("ascending_{}", change(side));
    }
    let Some((one, two)) = shape.split_once('_') else { return shape.to_owned() };
    let (one, two) = (change(one), change(two));
    if one == "east" || one == "west" {
        if two == "north" || two == "south" {
            return format!("{two}_{one}");
        }
        // A straight run along x.
        return "east_west".to_owned();
    }
    if two == "north" || two == "south" {
        return "north_south".to_owned();
    }
    format!("{one}_{two}")
}

/// A state with one of its properties changed.
fn with_prop(spec: &str, key: &str, value: &str) -> String {
    let Some((name, rest)) = spec.split_once('[') else { return spec.to_owned() };
    let props: Vec<String> = rest.trim_end_matches(']').split(',').map(|p| if p.split_once('=').is_some_and(|(k, _)| k == key) { format!("{key}={value}") } else { p.to_owned() }).collect();
    format!("{name}[{}]", props.join(","))
}

/// Whether the game sorts a block among the full ones (they are placed first).
/// Whether a block is a whole cube to stand against (`isCollisionShapeFullBlock`
/// and no shape that changes): the game lists a template's whole blocks first.
fn full_block(name: &str) -> bool {
    const PARTIAL_ENDS: [&str; 34] = [
        "_slab", "_stairs", "_spike", "_wall", "_fence", "_fence_gate", "_pane", "_door", "_trapdoor", "_button", "_pressure_plate", "_sign", "_banner", "_bed", "_carpet", "torch", "lantern", "rail", "candle", "_head", "_skull", "_coral", "_coral_fan", "_sapling", "_mushroom", "_tulip", "cauldron", "anvil", "campfire", "chest", "chain", "_bars", "_rod", "_cluster",
    ];
    !(matches!(
        name,
        "air" | "cave_air" | "void_air" | "water" | "lava" | "structure_void" | "ladder" | "composter" | "grindstone" | "mud" | "soul_sand" | "farmland" | "dirt_path" | "snow" | "scaffolding" | "lectern" | "enchanting_table" | "end_portal_frame" | "hopper" | "brewing_stand" | "bell" | "cactus" | "cake" | "flower_pot" | "vine" | "lever" | "tripwire" | "tripwire_hook" | "redstone_wire" | "repeater" | "comparator" | "daylight_detector" | "stonecutter" | "honey_block" | "conduit" | "pointed_dripstone" | "sea_pickle" | "kelp" | "kelp_plant" | "seagrass" | "tall_seagrass" | "short_grass" | "tall_grass" | "fern" | "large_fern" | "dead_bush" | "decorated_pot" | "bamboo" | "sculk_sensor" | "sculk_shrieker" | "sculk_vein" | "glow_lichen" | "big_dripleaf" | "small_dripleaf" | "azalea" | "flowering_azalea" | "dragon_egg" | "poppy" | "dandelion" | "cobweb" | "sweet_berry_bush" | "wheat" | "carrots" | "potatoes" | "beetroots" | "sugar_cane" | "lily_pad" | "sniffer_egg" | "turtle_egg" | "frogspawn" | "moss_carpet" | "pink_petals" | "leaf_litter" | "shulker_box"
    ) || name.starts_with("potted_")
        || name.ends_with("shulker_box")
        || PARTIAL_ENDS.iter().any(|end| name.ends_with(end)))
}

struct Block {
    pos: Pos,
    /// The state for each of the four turns.
    states: [u16; 4],
    /// The same with water in it, for blocks that can hold water.
    wet: Option<[u16; 4]>,
    /// A chest or the like, whose contents the game seeds as it is placed.
    container: bool,
    /// The loot table it is filled from, if it has one.
    loot: Option<std::sync::Arc<str>>,
    /// What else it holds, for the server to put in it.
    data: Option<std::sync::Arc<str>>,
}

pub(super) struct Template {
    size: Pos,
    blocks: Vec<Block>,
    /// The creatures it comes with.
    creatures: Vec<(Pos, String)>,
    /// Entities spelled out, of a pack's template: the block, and the rest.
    entities: Vec<(Pos, String)>,
    markers: Vec<(Pos, String)>,
    /// For a template whose connectors are placed as they are: what each turns into afterwards.
    finals: Vec<(Pos, u16)>,
}

impl Template {
    /// A template whose states are already known (made so by [`register_states`]),
    /// seen in a `mirror` (as [`mirrored`] takes it), with its connectors as the
    /// blocks they turn into; with `hold` they stand as plain blocks until the
    /// whole of it is placed.
    fn known_as(name: &str, ctx: &Ctx, palette: usize, mirror: u8, hold: bool) -> Option<Self> {
        let raw = crate::templates::raw(name)?;
        let states: &Vec<String> = if palette == 0 { &raw.palette } else { raw.other_palettes.get(palette - 1)? };
        let id = |spec: &str| {
            let spec = spec.strip_suffix("[level=0]").unwrap_or(spec);
            let flipped = mirrored(spec, mirror);
            [0, 1, 2, 3].map(|r| if spec == "air" { AIR } else { ctx.ids.get(&rotated(&flipped, r)).copied().unwrap_or(AIR) })
        };
        let place = |pos: Pos| match mirror {
            1 => (pos.0, pos.1, -pos.2),
            2 => (-pos.0, pos.1, pos.2),
            _ => pos,
        };
        let plain = ctx.ids.get("bedrock").copied().unwrap_or(AIR);
        let wet_of = |spec: &str| (spec.contains("waterlogged=false") && !spec.contains("type=double")).then(|| id(&spec.replace("waterlogged=false", "waterlogged=true")));
        let container = |spec: &str| is_container(super::base_name(spec));
        // Full blocks first, then the rest, then those with data (connectors among them); each by height, then x, then z.
        let mut blocks: Vec<(u8, Pos, Block)> = raw
            .blocks
            .iter()
            .map(|&(pos, state, data)| {
                let spec = &states[state];
                let group = if data { 2 } else if full_block(super::base_name(spec)) { 0 } else { 1 };
                (group, pos, Block { pos: place(pos), states: id(spec), wet: wet_of(spec), container: data && container(spec), loot: raw.loot.get(&pos).map(|t| t.as_str().into()), data: raw.data.get(&pos).cloned() })
            })
            // A connector that turns into structure void is no block at all (`JigsawReplacementProcessor`).
            .chain(raw.jigsaws.iter().filter(|j| hold || j.final_state.trim_start_matches("minecraft:") != "structure_void").map(|j| (2, j.pos, if hold { Block { pos: place(j.pos), states: [plain; 4], wet: None, container: false, loot: None, data: None } } else { Block { pos: place(j.pos), states: id(&j.final_state), wet: wet_of(&j.final_state), container: false, loot: None, data: None } })))
            .collect();
        blocks.sort_by_key(|(group, pos, _)| (*group, pos.1, pos.0, pos.2));
        let finals = if hold { raw.jigsaws.iter().map(|j| (place(j.pos), if j.final_state == "air" { AIR } else { ctx.ids.get(j.final_state.as_str()).copied().unwrap_or(AIR) })).collect() } else { Vec::new() };
        let creatures = raw.creatures.iter().map(|(pos, kind)| (place(*pos), kind.clone())).collect();
        // The game goes through its markers by height, then x, then z.
        let mut markers: Vec<(Pos, Pos, String)> = raw.markers.iter().map(|(pos, note)| (*pos, place(*pos), note.clone())).collect();
        markers.sort_by_key(|(pos, _, _)| (pos.1, pos.0, pos.2));
        let markers = markers.into_iter().map(|(_, at, note)| (at, note)).collect();
        Some(Self { size: raw.size, blocks: blocks.into_iter().map(|(_, _, b)| b).collect(), creatures, entities: raw.entities.clone(), markers, finals })
    }

    fn load(name: &str, palette: &mut Palette) -> Option<Self> {
        let raw = crate::templates::raw(name)?;
        let id = |palette: &mut Palette, spec: &str| {
            // The plain fluid block is a source, as the terrain places it.
            let spec = spec.strip_suffix("[level=0]").unwrap_or(spec);
            [0, 1, 2, 3].map(|r| palette.id(&rotated(spec, r)))
        };
        // Spikes change shape once placed, so every shape of them must be known.
        for spec in raw.palette.iter().filter(|s| s.contains("thickness=tip")) {
            for thickness in ["tip_merge", "frustum", "middle", "base"] {
                for wet in ["waterlogged=false", "waterlogged=true"] {
                    palette.id(&spec.replace("thickness=tip", &format!("thickness={thickness}")).replace("waterlogged=false", wet).replace("waterlogged=true", wet));
                }
            }
        }
        let states: Vec<([u16; 4], Option<[u16; 4]>)> = raw
            .palette
            .iter()
            .map(|spec| {
                let wet = spec.contains("waterlogged=false").then(|| id(palette, &spec.replace("waterlogged=false", "waterlogged=true")));
                (id(palette, spec), wet)
            })
            .collect();
        // The game keeps full blocks first, then the rest, then those with data; each by height, then x, then z.
        let mut order: Vec<&(Pos, usize, bool)> = raw.blocks.iter().collect();
        let group = |b: &(Pos, usize, bool)| if b.2 { 2 } else if full_block(super::base_name(&raw.palette[b.1])) { 0 } else { 1 };
        order.sort_by_key(|b| (group(b), b.0.1, b.0.0, b.0.2));
        Some(Self { size: raw.size, blocks: order.into_iter().map(|&(pos, state, _)| Block { pos, states: states[state].0, wet: states[state].1, container: false, loot: raw.loot.get(&pos).map(|t| t.as_str().into()), data: raw.data.get(&pos).cloned() }).collect(), creatures: Vec::new(), entities: raw.entities.clone(), markers: Vec::new(), finals: Vec::new() })
    }

    fn size(&self, rotation: usize) -> Pos {
        if rotation % 2 == 1 { (self.size.2, self.size.1, self.size.0) } else { self.size }
    }
}

/// A spot of the template turned about its corner.
fn turn(pos: Pos, rotation: usize) -> Pos {
    match rotation {
        1 => (-pos.2, pos.1, pos.0),
        2 => (-pos.0, pos.1, -pos.2),
        3 => (pos.2, pos.1, -pos.0),
        _ => pos,
    }
}

/// What a rule looks for in the template's block.
enum Input {
    Always,
    Block(String),
    /// The block, a share of the time.
    RandomBlock(String, f32),
    /// Exactly this state.
    State(u16),
    /// This state, a share of the time.
    RandomState(u16, f32),
    Tag(HashSet<String>),
}

impl Input {
    fn test(&self, ctx: &Ctx, state: u16, roll: &mut crate::random::LegacyRandom) -> bool {
        match self {
            Self::Always => true,
            Self::Block(block) => block == ctx.name(state),
            Self::RandomBlock(block, share) => block == ctx.name(state) && roll.next_float() < *share,
            Self::State(s) => *s == state,
            Self::RandomState(s, share) => *s == state && roll.next_float() < *share,
            Self::Tag(set) => set.contains(ctx.name(state)),
        }
    }

    fn parse(data: &Data, v: &Value, palette: &mut Palette) -> Option<Self> {
        let block = || v["block"].as_str().map(|b| bare(b).to_owned());
        let share = || v["probability"].as_f64().map(|p| p as f32);
        let state = |palette: &mut Palette| Some(palette.id(&super::spec_of_state(&v["block_state"])?));
        let made = match bare(v["predicate_type"].as_str()?) {
            "always_true" => Some(Self::Always),
            "block_match" => block().map(Self::Block),
            "random_block_match" => block().zip(share()).map(|(b, p)| Self::RandomBlock(b, p)),
            "blockstate_match" => state(palette).map(Self::State),
            "random_blockstate_match" => state(palette).zip(share()).map(|(s, p)| Self::RandomState(s, p)),
            "tag_match" => {
                let mut set = HashSet::new();
                tag_members(data, bare(v["tag"].as_str()?.trim_start_matches('#')), &mut set);
                Some(Self::Tag(set))
            }
            _ => None,
        };
        crate::packs::known(made, v)
    }
}

/// The game's `axis_aligned_linear_pos`: a chance that grows from `chance.0`
/// to `chance.1` as the block lies from `dist.0` to `dist.1` blocks from the
/// piece's place along one axis.
struct LinearPos {
    chance: (f32, f32),
    dist: (i32, i32),
    /// 0 x, 1 y, 2 z; none counts all three together (`linear_pos`).
    axis: Option<usize>,
}

impl LinearPos {
    fn test(&self, at: (i32, i32, i32), reference: (i32, i32, i32), roll: &mut crate::random::LegacyRandom) -> bool {
        let away = [at.0 - reference.0, at.1 - reference.1, at.2 - reference.2];
        let along = self.axis.map_or_else(|| away.iter().map(|n| n.abs()).sum(), |axis| away[axis]);
        let dist = along.abs() as f32 as i32;
        let r = roll.next_float();
        let delta = (dist as f32 - self.dist.0 as f32) / (self.dist.1 as f32 - self.dist.0 as f32);
        let chance = if delta < 0.0 { self.chance.0 } else if delta > 1.0 { self.chance.1 } else { self.chance.0 + delta * (self.chance.1 - self.chance.0) };
        r <= chance
    }
}

pub(super) struct Rule {
    input: Input,
    /// What must be in the world where the block will go.
    location: Input,
    position: Option<LinearPos>,
    /// The block put in its place, for each of the four turns.
    output: [u16; 4],
    /// The loot table it is given to hold, and what else.
    loot: Option<std::sync::Arc<str>>,
    data: Option<std::sync::Arc<str>>,
}

/// The first of the rules that fits a block, as it is in the template, where it will go.
fn rule_for<'a>(rules: &'a [Rule], ctx: &Ctx, region: &Region, state: u16, pos: Pos, reference: Pos) -> Option<&'a Rule> {
    let mut roll = crate::random::LegacyRandom::new(crate::random::position_seed(pos.0, pos.1, pos.2));
    rules.iter().find(|rule| {
        rule.input.test(ctx, state, &mut roll)
            && (matches!(rule.location, Input::Always) || rule.location.test(ctx, region.get(pos.0, pos.1, pos.2), &mut roll))
            && rule.position.as_ref().is_none_or(|p| p.test(pos, reference, &mut roll))
    })
}

/// What the game does to each block of a template before placing it.
pub(super) enum Processor {
    /// Leaves blocks out at random.
    Rot(f32),
    /// The same, for blocks of these kinds only.
    RotOnly(f32, HashSet<String>),
    /// Leaves alone what is already there, if it is one of these.
    Protected(HashSet<String>),
    /// Swaps blocks for others: the first rule that fits.
    Rule(Vec<Rule>),
    /// Sets each block on the ground of its column, keeping its height within the template.
    Gravity,
    /// The same by another of the world's heights, and so far above it.
    Fall(Heightmap, i32),
    /// Leaves blocks of these kinds out.
    Ignore(HashSet<String>),
    /// Leaves the template's air out.
    IgnoreAir,
    /// Turns up to five blocks of one kind, picked by the seed and the place, into another (sand that hides something).
    Hide { from: &'static str, to: u16, seed: i64 },
    /// Ages stone: cracks, moss, bricks worn to stairs and stairs to slabs, obsidian that cries.
    /// (`mirror` says the template is flipped, which turns the stairs it makes.)
    Age { mossiness: f32, mirror: u8 },
    /// Keeps the lava a block would be put into, unless the block is a whole one.
    KeepLava,
    /// Once all is placed, stairs, walls and bars take the shape the blocks round them give.
    Reshape,
    /// A rule list put to only some of the blocks: from `limit.0` to `limit.1` of them, picked by the world's seed and the template's place.
    Capped { limit: IntProvider, rules: Vec<Rule>, seed: i64 },
    /// Stone made blackstone (the nether's ruined portals): the game's `BlackstoneReplaceProcessor`.
    Blackstone,
}

/// The blackstone kind of a block, as `BlackstoneReplaceProcessor` makes it:
/// the new block as it usually is, keeping only which way stairs face, their
/// half, and a slab's type.
pub(super) fn blackstone_spec(full: &str) -> Option<String> {
    let (base, props) = full.split_once('[').map_or((full, ""), |(b, p)| (b, p.trim_end_matches(']')));
    let to = match base {
        "cobblestone" | "mossy_cobblestone" => "blackstone",
        "stone" => "polished_blackstone",
        "stone_bricks" | "mossy_stone_bricks" => "polished_blackstone_bricks",
        "cobblestone_stairs" | "mossy_cobblestone_stairs" => "blackstone_stairs",
        "stone_stairs" => "polished_blackstone_stairs",
        "stone_brick_stairs" | "mossy_stone_brick_stairs" => "polished_blackstone_brick_stairs",
        "cobblestone_slab" | "mossy_cobblestone_slab" => "blackstone_slab",
        "smooth_stone_slab" | "stone_slab" => "polished_blackstone_slab",
        "stone_brick_slab" | "mossy_stone_brick_slab" => "polished_blackstone_brick_slab",
        "stone_brick_wall" | "mossy_stone_brick_wall" => "polished_blackstone_brick_wall",
        "cobblestone_wall" | "mossy_cobblestone_wall" => "blackstone_wall",
        "chiseled_stone_bricks" => "chiseled_polished_blackstone",
        "cracked_stone_bricks" => "cracked_polished_blackstone_bricks",
        "iron_bars" => "iron_chain",
        _ => return None,
    };
    let prop = |key: &str| props.split(',').find_map(|p| p.strip_prefix(key).and_then(|v| v.strip_prefix('=')));
    Some(if to.ends_with("_stairs") {
        format!("{to}[facing={},half={},shape=straight,waterlogged=false]", prop("facing").unwrap_or("north"), prop("half").unwrap_or("bottom"))
    } else if to.ends_with("_slab") {
        format!("{to}[type={},waterlogged=false]", prop("type").unwrap_or("bottom"))
    } else if to.ends_with("_wall") {
        format!("{to}[east=none,north=none,south=none,up=true,waterlogged=false,west=none]")
    } else if to == "iron_chain" {
        "iron_chain[axis=y,waterlogged=false]".to_owned()
    } else {
        to.to_owned()
    })
}

/// Makes known every state blackstone replacement and the reshaping after it can make.
fn register_blackstone_states(palette: &mut Palette) {
    for plain in ["blackstone", "polished_blackstone", "polished_blackstone_bricks", "chiseled_polished_blackstone", "cracked_polished_blackstone_bricks", "iron_chain[axis=y,waterlogged=false]"] {
        palette.id(plain);
    }
    for slab in ["blackstone_slab", "polished_blackstone_slab", "polished_blackstone_brick_slab"] {
        for kind in ["top", "bottom", "double"] {
            palette.id(&format!("{slab}[type={kind},waterlogged=false]"));
        }
    }
    for stairs in ["blackstone_stairs", "polished_blackstone_stairs", "polished_blackstone_brick_stairs"] {
        for facing in ["north", "east", "south", "west"] {
            for half in ["top", "bottom"] {
                for shape in ["straight", "inner_left", "inner_right", "outer_left", "outer_right"] {
                    palette.id(&format!("{stairs}[facing={facing},half={half},shape={shape},waterlogged=false]"));
                }
            }
        }
    }
    const HEIGHTS: [&str; 3] = ["none", "low", "tall"];
    for wall in ["blackstone_wall", "polished_blackstone_brick_wall"] {
        for sides in 0..81usize {
            let h = |i: u32| HEIGHTS[sides / 3usize.pow(i) % 3];
            for up in [false, true] {
                palette.id(&format!("{wall}[east={},north={},south={},up={up},waterlogged=false,west={}]", h(1), h(0), h(2), h(3)));
            }
        }
    }
}

/// The states of a block for the four turns, by its name as the template would have it.
fn turns(ctx: &Ctx, spec: &str, mirror: u8) -> Option<[u16; 4]> {
    let flipped = mirrored(spec, mirror);
    let mut out = [AIR; 4];
    for (r, slot) in out.iter_mut().enumerate() {
        *slot = *ctx.ids.get(&rotated(&flipped, r))?;
    }
    Some(out)
}

/// The same states of another block (stairs of another stone, say).
fn renamed(ctx: &Ctx, states: [u16; 4], to: &str) -> Option<[u16; 4]> {
    let mut out = [AIR; 4];
    for (r, slot) in out.iter_mut().enumerate() {
        let full = ctx.names.get(usize::from(states[r]))?;
        let props = full.split_once('[').map_or("", |(_, rest)| rest);
        *slot = *ctx.ids.get(&if props.is_empty() { to.to_owned() } else { format!("{to}[{props}") })?;
    }
    Some(out)
}

/// The same states holding water, for blocks that can.
fn wet_states(ctx: &Ctx, states: [u16; 4]) -> Option<[u16; 4]> {
    let mut out = [AIR; 4];
    for (r, slot) in out.iter_mut().enumerate() {
        let full = ctx.names.get(usize::from(states[r]))?;
        // (A double slab has no room for water.)
        if !full.contains("waterlogged=false") || full.contains("type=double") {
            return None;
        }
        *slot = *ctx.ids.get(&full.replace("waterlogged=false", "waterlogged=true"))?;
    }
    Some(out)
}

/// `BlockAgeProcessor`: what a block becomes with age, if anything.
fn aged(ctx: &Ctx, states: [u16; 4], pos: Pos, mossiness: f32, mirror: u8) -> Option<[u16; 4]> {
    let mut roll = crate::random::LegacyRandom::new(crate::random::position_seed(pos.0, pos.1, pos.2));
    let name = ctx.name(states[0]);
    if matches!(name, "stone_bricks" | "stone" | "chiseled_stone_bricks") {
        if roll.next_float() >= 0.5 {
            return None;
        }
        let stairs = |roll: &mut crate::random::LegacyRandom, block: &str| {
            let facing = ["north", "east", "south", "west"][roll.next_int_bounded(4) as usize];
            let half = ["top", "bottom"][roll.next_int_bounded(2) as usize];
            format!("{block}[facing={facing},half={half},shape=straight,waterlogged=false]")
        };
        let plain = ["cracked_stone_bricks".to_owned(), stairs(&mut roll, "stone_brick_stairs")];
        let mossy = ["mossy_stone_bricks".to_owned(), stairs(&mut roll, "mossy_stone_brick_stairs")];
        let from = if roll.next_float() < mossiness { mossy } else { plain };
        turns(ctx, &from[roll.next_int_bounded(2) as usize], mirror)
    } else if name.ends_with("_stairs") {
        if roll.next_float() >= 0.5 {
            return None;
        }
        let mossy = roll.next_float() < mossiness;
        match (mossy, roll.next_int_bounded(2)) {
            (true, 0) => renamed(ctx, states, "mossy_stone_brick_stairs"),
            (true, _) => turns(ctx, "mossy_stone_brick_slab[type=bottom,waterlogged=false]", 0),
            (false, 0) => turns(ctx, "stone_slab[type=bottom,waterlogged=false]", 0),
            (false, _) => turns(ctx, "stone_brick_slab[type=bottom,waterlogged=false]", 0),
        }
    } else if name.ends_with("_slab") {
        (roll.next_float() < mossiness).then(|| renamed(ctx, states, "mossy_stone_brick_slab")).flatten()
    } else if name.ends_with("_wall") {
        (roll.next_float() < mossiness).then(|| renamed(ctx, states, "mossy_stone_brick_wall")).flatten()
    } else if name == "obsidian" {
        (roll.next_float() < 0.15).then(|| ctx.ids.get("crying_obsidian").map(|id| [*id; 4])).flatten()
    } else {
        None
    }
}

const SIDES: [(&str, i32, i32); 4] = [("north", 0, -1), ("east", 1, 0), ("south", 0, 1), ("west", -1, 0)];

fn prop_of<'a>(ctx: &'a Ctx, id: u16, key: &str) -> Option<&'a str> {
    ctx.names.get(usize::from(id))?.split_once('[')?.1.trim_end_matches(']').split(',').find_map(|p| p.strip_prefix(key)?.strip_prefix('='))
}

/// Whether the side of a block toward `side` (0 north, then round) is a whole face.
pub(super) fn side_full(ctx: &Ctx, id: u16, side: usize) -> bool {
    let name = ctx.name(id);
    if name.ends_with("_stairs") {
        let Some(facing) = prop_of(ctx, id, "facing").and_then(|f| SIDES.iter().position(|s| s.0 == f)) else { return false };
        return match prop_of(ctx, id, "shape") {
            Some("straight") => side == facing,
            Some("inner_left") => side == facing || side == (facing + 3) % 4,
            Some("inner_right") => side == facing || side == (facing + 1) % 4,
            _ => false,
        };
    }
    if name.ends_with("_slab") {
        return prop_of(ctx, id, "type") == Some("double");
    }
    !matches!(name, "chest" | "trapped_chest" | "iron_bars") && !name.ends_with("_pane") && ctx.full_collision(id)
}

/// The shape a stair, wall or bar takes from the blocks round it (`at` gives them, by offset).
fn reshaped(ctx: &Ctx, here: u16, at: &dyn Fn(i32, i32, i32) -> u16) -> Option<u16> {
    let name = ctx.name(here);
    let full = ctx.names.get(usize::from(here))?;
    let barred = |id: u16| ctx.name(id) == "iron_bars" || ctx.name(id).ends_with("_pane");
    let walled = |id: u16| ctx.name(id).ends_with("_wall");
    // Blocks nothing joins to, whole as they are.
    let aloof = |id: u16| {
        let n = ctx.name(id);
        n.ends_with("leaves") || matches!(n, "barrier" | "melon" | "pumpkin" | "carved_pumpkin" | "jack_o_lantern") || n.ends_with("shulker_box")
    };
    // Whether a wall or bar joins the block on a side.
    let joins = |side: usize| {
        let n = at(SIDES[side].1, 0, SIDES[side].2);
        walled(n) || barred(n) || !aloof(n) && side_full(ctx, n, (side + 2) % 4)
    };
    let text = if name.ends_with("_stairs") {
        let facing = prop_of(ctx, here, "facing").and_then(|f| SIDES.iter().position(|s| s.0 == f))?;
        let half = prop_of(ctx, here, "half");
        let stairs = |id: u16| ctx.name(id).ends_with("_stairs");
        let can_bend = |side: usize| {
            let n = at(SIDES[side].1, 0, SIDES[side].2);
            !stairs(n) || prop_of(ctx, n, "facing") != prop_of(ctx, here, "facing") || prop_of(ctx, n, "half") != half
        };
        let facing_of = |id: u16| prop_of(ctx, id, "facing").and_then(|f| SIDES.iter().position(|s| s.0 == f));
        let behind = at(SIDES[facing].1, 0, SIDES[facing].2);
        let front = at(-SIDES[facing].1, 0, -SIDES[facing].2);
        let left = (facing + 3) % 4;
        let shape = match (facing_of(behind).filter(|_| stairs(behind) && prop_of(ctx, behind, "half") == half), facing_of(front).filter(|_| stairs(front) && prop_of(ctx, front, "half") == half)) {
            (Some(b), _) if b % 2 != facing % 2 && can_bend((b + 2) % 4) => if b == left { "outer_left" } else { "outer_right" },
            (_, Some(f)) if f % 2 != facing % 2 && can_bend(f) => if f == left { "inner_left" } else { "inner_right" },
            _ => "straight",
        };
        with_prop(full, "shape", shape)
    } else if barred(here) {
        let mut text = full.clone();
        for (side, spot) in SIDES.iter().enumerate() {
            text = with_prop(&text, spot.0, if joins(side) { "true" } else { "false" });
        }
        text
    } else if walled(here) {
        // What the bottom of the block above covers: the post in the middle, and the way to each side.
        let above = at(0, 1, 0);
        let above_name = ctx.name(above);
        let (post, arms): (bool, [bool; 4]) = if walled(above) {
            (prop_of(ctx, above, "up") == Some("true"), [0, 1, 2, 3].map(|s| prop_of(ctx, above, SIDES[s].0).is_some_and(|v| v != "none")))
        } else if barred(above) {
            (true, [0, 1, 2, 3].map(|s| prop_of(ctx, above, SIDES[s].0) == Some("true")))
        } else if matches!(above_name, "chest" | "trapped_chest") {
            (true, [false; 4])
        } else {
            let whole = if above_name.ends_with("_slab") {
                prop_of(ctx, above, "type") != Some("top")
            } else if above_name.ends_with("_stairs") {
                prop_of(ctx, above, "half") == Some("bottom")
            } else {
                ctx.full_collision(above)
            };
            (whole, [whole; 4])
        };
        let mut text = full.clone();
        let mut heights = [0u8; 4];
        for (side, spot) in SIDES.iter().enumerate() {
            heights[side] = if !joins(side) { 0 } else if arms[side] { 2 } else { 1 };
            text = with_prop(&text, spot.0, ["none", "low", "tall"][usize::from(heights[side])]);
        }
        let [north, east, south, west] = heights.map(|h| h == 0);
        let corner = north && south && west && east || north != south || west != east;
        let high = heights[0] == 2 && heights[2] == 2 || heights[1] == 2 && heights[3] == 2;
        let up = walled(above) && post || corner || !high && post;
        with_prop(&text, "up", if up { "true" } else { "false" })
    } else {
        return None;
    };
    ctx.ids.get(&text).copied()
}

pub(super) fn parse_processors(data: &Data, value: &Value, palette: &mut Palette) -> Option<Vec<Processor>> {
    let list = match value {
        Value::String(name) => data.processor_list(name)?,
        inline => inline,
    };
    // (A list is its processors, or holds them.)
    let all = list.as_array().or_else(|| list["processors"].as_array())?;
    let mut out = Vec::with_capacity(all.len());
    for p in all {
        match bare(p["processor_type"].as_str()?) {
            // Neither does anything here: connectors are the blocks they turn into from the start.
            "nop" | "jigsaw_replacement" => {}
            _ => out.push(crate::packs::known(parse_processor(data, p, palette), p)?),
        }
    }
    Some(out)
}

fn parse_processor(data: &Data, p: &Value, palette: &mut Palette) -> Option<Processor> {
    Some(match bare(p["processor_type"].as_str()?) {
        "block_rot" => {
            let integrity = p["integrity"].as_f64()? as f32;
            match p.get("rottable_blocks") {
                None => Processor::Rot(integrity),
                Some(kinds) => Processor::RotOnly(integrity, super::block_set(data, kinds)),
            }
        }
        // (A tag, written with or without its `#`.)
        "protected_blocks" => {
            let mut set = super::block_set(data, &p["value"]);
            if let Some(tag) = p["value"].as_str().filter(|t| !t.starts_with('#')) {
                set.clear();
                tag_members(data, bare(tag), &mut set);
            }
            Processor::Protected(set)
        }
        "block_ignore" => Processor::Ignore(p["blocks"].as_array()?.iter().map(|b| Some(super::base_name(&super::spec_of_state(b)?).to_owned())).collect::<Option<_>>()?),
        "gravity" => Processor::Fall(Heightmap::parse(p.get("heightmap").and_then(Value::as_str).unwrap_or("WORLD_SURFACE_WG"))?, p.get("offset").and_then(Value::as_i64).unwrap_or(0) as i32),
        "block_age" => Processor::Age { mossiness: p["mossiness"].as_f64()? as f32, mirror: 0 },
        "lava_submerged_block" => Processor::KeepLava,
        "blackstone_replace" => Processor::Blackstone,
        "rule" => Processor::Rule(parse_rules(data, p, palette)?),
        // `CappedProcessor`: a rule list put to a few of the blocks only, picked once all are decided.
        "capped" if bare(p["delegate"]["processor_type"].as_str()?) == "rule" => Processor::Capped { limit: IntProvider::parse(&p["limit"])?, rules: parse_rules(data, &p["delegate"], palette)?, seed: 0 },
        _ => return None,
    })
}

/// The rules of a `rule` processor.
fn parse_rules(data: &Data, p: &Value, palette: &mut Palette) -> Option<Vec<Rule>> {
    p["rules"]
        .as_array()?
        .iter()
        .map(|rule| {
            let position = match rule.get("position_predicate") {
                None => None,
                Some(p) => match bare(p["predicate_type"].as_str().unwrap_or("")) {
                    "always_true" => None,
                    kind @ ("axis_aligned_linear_pos" | "linear_pos") => Some(LinearPos {
                        chance: (p.get("min_chance").and_then(Value::as_f64).unwrap_or(0.0) as f32, p.get("max_chance").and_then(Value::as_f64).unwrap_or(0.0) as f32),
                        dist: (p.get("min_dist").and_then(Value::as_i64).unwrap_or(0) as i32, p.get("max_dist").and_then(Value::as_i64).unwrap_or(0) as i32),
                        axis: (kind != "linear_pos").then(|| match p.get("axis").and_then(Value::as_str).unwrap_or("y") {
                            "x" => 0,
                            "z" => 2,
                            _ => 1,
                        }),
                    }),
                    _ => return None,
                },
            };
            let input = Input::parse(data, &rule["input_predicate"], palette)?;
            let location = Input::parse(data, &rule["location_predicate"], palette)?;
            let output = super::spec_of_state(&rule["output_state"])?;
            // A buried block of the game's own keeps its table by the structure it is in.
            let modifier = &rule["block_entity_modifier"];
            let (loot, held) = match modifier["type"].as_str().map(bare) {
                Some("append_loot") => (modifier["loot_table"].as_str().map(|t| t.strip_prefix("minecraft:").unwrap_or(t).into()), None),
                Some("append_static") => (modifier["data"]["LootTable"].as_str().map(|t| t.strip_prefix("minecraft:").unwrap_or(t).into()), Some(format!("={}", modifier["data"]).into())),
                _ => (None, None),
            };
            Some(Rule { input, location, position, output: [0, 1, 2, 3].map(|r| palette.id(&rotated(&output, r))), loot, data: held })
        })
        .collect::<Option<_>>()
}

/// Makes every state the packed templates use known, turned each way and (where a block can hold water) wet and dry.
pub(super) fn register_states(palette: &mut Palette) {
    register_portal_states(palette);
    register_blackstone_states(palette);
    for spec in crate::templates::all_states() {
        if spec == "air" || spec.starts_with("jigsaw") || spec.starts_with("structure_") {
            continue;
        }
        let spec = spec.strip_suffix("[level=0]").unwrap_or(&spec);
        for (mirror, rotation) in (0..3u8).flat_map(|m| (0..4).map(move |r| (m, r))) {
            let turned = rotated(&mirrored(spec, mirror), rotation);
            if turned.contains("waterlogged=false") {
                palette.id(&turned.replace("waterlogged=false", "waterlogged=true"));
            }
            palette.id(&turned);
            // Stairs and fences are re-shaped by their neighbours once placed, so every shape must be known.
            let name = super::base_name(&turned);
            if name.ends_with("_stairs") {
                if let Some(old) = turned.split("shape=").nth(1).and_then(|r| r.split([',', ']']).next()) {
                    for shape in ["straight", "inner_left", "inner_right", "outer_left", "outer_right"] {
                        for wet in ["waterlogged=false", "waterlogged=true"] {
                            palette.id(&turned.replace(&format!("shape={old}"), &format!("shape={shape}")).replace("waterlogged=false", wet).replace("waterlogged=true", wet));
                        }
                    }
                }
            } else if (name.ends_with("_pane") || name == "iron_bars") && rotation == 0 && mirror == 0 {
                for sides in 0..16u8 {
                    for wet in [false, true] {
                        let on = |bit: u8| sides & (1 << bit) != 0;
                        palette.id(&format!("{name}[east={},north={},south={},waterlogged={wet},west={}]", on(1), on(0), on(2), on(3)));
                    }
                }
            } else if name.ends_with("_wall") && rotation == 0 && mirror == 0 {
                const HEIGHTS: [&str; 3] = ["none", "low", "tall"];
                for sides in 0..81usize {
                    let h = |i: u32| HEIGHTS[sides / 3usize.pow(i) % 3];
                    for up in [false, true] {
                        for wet in [false, true] {
                            palette.id(&format!("{name}[east={},north={},south={},up={up},waterlogged={wet},west={}]", h(1), h(0), h(2), h(3)));
                        }
                    }
                }
            } else if name.ends_with("_fence") && rotation == 0 && mirror == 0 {
                for sides in 0..16u8 {
                    for wet in [false, true] {
                        let on = |bit: u8| sides & (1 << bit) != 0;
                        palette.id(&format!("{name}[east={},north={},south={},waterlogged={wet},west={}]", on(1), on(0), on(2), on(3)));
                    }
                }
            }
        }
    }
}

/// The states a ruined portal can come to have that its templates do not hold.
fn register_portal_states(palette: &mut Palette) {
    for plain in ["netherrack", "magma_block", "crying_obsidian", "cracked_stone_bricks", "mossy_stone_bricks", "lava", "bedrock", "jungle_leaves[distance=7,persistent=true,waterlogged=false]"] {
        palette.id(plain);
    }
    for wet in [false, true] {
        for stairs in ["stone_brick_stairs", "mossy_stone_brick_stairs"] {
            for facing in ["north", "east", "south", "west"] {
                for half in ["top", "bottom"] {
                    for shape in ["straight", "inner_left", "inner_right", "outer_left", "outer_right"] {
                        palette.id(&format!("{stairs}[facing={facing},half={half},shape={shape},waterlogged={wet}]"));
                    }
                }
            }
        }
        for slab in ["stone_slab", "stone_brick_slab", "mossy_stone_brick_slab"] {
            for kind in ["top", "bottom", "double"] {
                palette.id(&format!("{slab}[type={kind},waterlogged={wet}]"));
            }
        }
        const HEIGHTS: [&str; 3] = ["none", "low", "tall"];
        for sides in 0..81usize {
            let side = |n: u32| HEIGHTS[sides / 3usize.pow(n) % 3];
            for up in [false, true] {
                for wall in ["stone_brick_wall", "mossy_stone_brick_wall"] {
                    palette.id(&format!("{wall}[east={},north={},south={},up={up},waterlogged={wet},west={}]", side(0), side(1), side(2), side(3)));
                }
            }
        }
        for sides in 0..16u8 {
            let on = |bit: u8| sides & (1 << bit) != 0;
            palette.id(&format!("iron_bars[east={},north={},south={},waterlogged={wet},west={}]", on(0), on(1), on(2), on(3)));
        }
    }
    for face in ["north", "east", "south", "west"] {
        let on = |side: &str| side == face;
        palette.id(&format!("vine[east={},north={},south={},up=false,west={}]", on("east"), on("north"), on("south"), on("west")));
    }
}

/// 0 nothing, 1 a source of water, 2 a source of lava.
fn source(ctx: &Ctx, id: u16) -> u8 {
    match ctx.fluid_of(id) {
        1 => 1,
        3 if ctx.is_source(id) => 2,
        _ => 0,
    }
}

/// `StructureTemplate.placeInWorld`.
#[allow(clippy::too_many_arguments)]
fn stamp(template: &Template, region: &mut Region, ctx: &Ctx, position: Pos, rotation: usize, bounds: Option<[i32; 4]>, processors: &[Processor], random: &mut Wg, piece: bool) -> bool {
    let all: Vec<&Processor> = processors.iter().collect();
    stamp_with(template, region, ctx, position, rotation, bounds, &all, random, piece)
}

/// `StructureTemplate.placeInWorld`.
#[allow(clippy::too_many_arguments, clippy::too_many_lines)]
fn stamp_with(template: &Template, region: &mut Region, ctx: &Ctx, position: Pos, rotation: usize, bounds: Option<[i32; 4]>, processors: &[&Processor], random: &mut Wg, piece: bool) -> bool {
    stamp_about(template, region, ctx, position, rotation, (0, 0), true, bounds, processors, random, piece)
}

/// What a block of a template holds as it is placed.
struct Held {
    container: bool,
    loot: Option<std::sync::Arc<str>>,
    data: Option<std::sync::Arc<str>>,
}

impl Held {
    /// What a rule gives it to hold.
    fn given(&mut self, rule: &Rule, ctx: &Ctx) {
        if rule.loot.is_some() {
            self.loot.clone_from(&rule.loot);
            self.container = is_container(ctx.name(rule.output[0]));
        }
        if rule.data.is_some() {
            self.data.clone_from(&rule.data);
        }
    }
}

/// Whether what a block holds may come of a loot table, which the game seeds as it is placed.
fn is_container(name: &str) -> bool {
    matches!(name, "chest" | "trapped_chest" | "barrel" | "dispenser" | "dropper" | "hopper") || name.ends_with("shulker_box")
}

/// A spot of a template turned about a pivot.
fn turn_about(pos: Pos, rotation: usize, pivot: (i32, i32)) -> Pos {
    let (px, pz) = pivot;
    match rotation {
        1 => (px + pz - pos.2, pos.1, pz - px + pos.0),
        2 => (px + px - pos.0, pos.1, pz + pz - pos.2),
        3 => (px - pz + pos.2, pos.1, px + pz - pos.0),
        _ => pos,
    }
}

/// `StructureTemplate.placeInWorld`, turned about `pivot`; `waterlog` lets blocks that can hold water take in the water they are put into.
#[allow(clippy::too_many_arguments, clippy::too_many_lines)]
fn stamp_about(template: &Template, region: &mut Region, ctx: &Ctx, position: Pos, rotation: usize, pivot: (i32, i32), waterlog: bool, bounds: Option<[i32; 4]>, processors: &[&Processor], random: &mut Wg, piece: bool) -> bool {
    // The game picks one of the template's palettes; there is only ever one, but the pick is still rolled
    // (for a piece of a larger structure, with a random of its own).
    if !piece {
        random.next_int_bounded(1);
    }
    if template.blocks.is_empty() {
        return false;
    }
    // First decide every block, then place them: the choices do not see the blocks placed.
    let whole = processors.iter().any(|p| matches!(p, Processor::Hide { .. } | Processor::Capped { .. }));
    let reference = region.structure_reference.unwrap_or(position);
    let mut chosen: Vec<(Pos, u16, Option<u16>, Held)> = Vec::with_capacity(template.blocks.len());
    'blocks: for block in &template.blocks {
        let turned = turn_about(block.pos, rotation, pivot);
        let mut pos = (turned.0 + position.0, turned.1 + position.1, turned.2 + position.2);
        // (A processor that looks at the whole template has every block decided, whatever chunk it lies in.)
        if !whole && bounds.is_some_and(|b| pos.0 < b[0] || pos.2 < b[1] || pos.0 > b[2] || pos.2 > b[3]) {
            continue;
        }
        // Rules judge the block as the template has it, before it is turned.
        let (mut states, mut wets) = (block.states, block.wet);
        let mut held = Held { container: block.container, loot: block.loot.clone(), data: block.data.clone() };
        for processor in processors {
            match processor {
                Processor::Rot(integrity) => {
                    // A piece of a larger structure rolls by the block's place; a feature with the feature's random.
                    let roll = if piece { crate::random::LegacyRandom::new(crate::random::position_seed(pos.0, pos.1, pos.2)).next_float() } else { random.next_float() };
                    if roll > *integrity {
                        continue 'blocks;
                    }
                }
                Processor::RotOnly(integrity, kinds) => {
                    // Judged by the block as the template has it, by the block's own place.
                    if kinds.contains(ctx.name(states[0])) && crate::random::LegacyRandom::new(crate::random::position_seed(pos.0, pos.1, pos.2)).next_float() > *integrity {
                        continue 'blocks;
                    }
                }
                Processor::Protected(set) => {
                    if set.contains(ctx.name(region.get(pos.0, pos.1, pos.2))) {
                        continue 'blocks;
                    }
                }
                Processor::Rule(rules) => {
                    if let Some(rule) = rule_for(rules, ctx, region, states[0], pos, reference) {
                        (states, wets) = (rule.output, None);
                        held.given(rule, ctx);
                    }
                }
                Processor::Fall(map, above) => pos.1 = region.height(*map, pos.0, pos.2) + above + block.pos.1,
                Processor::Ignore(kinds) => {
                    if kinds.contains(ctx.name(states[0])) {
                        continue 'blocks;
                    }
                }
                Processor::Gravity => pos.1 = region.height(Heightmap::SurfaceWg, pos.0, pos.2) - 1 + block.pos.1,
                Processor::IgnoreAir => {
                    if states[0] == AIR {
                        continue 'blocks;
                    }
                }
                Processor::Age { mossiness, mirror } => {
                    if let Some(old) = aged(ctx, states, pos, *mossiness, *mirror) {
                        (states, wets) = (old, wet_states(ctx, old));
                    }
                }
                Processor::KeepLava => {
                    let there = region.get(pos.0, pos.1, pos.2);
                    if ctx.name(there) == "lava" && !(ctx.full_collision(states[0]) && !matches!(ctx.name(states[0]), "chest" | "trapped_chest")) {
                        if let Some(&lava) = ctx.ids.get("lava") {
                            (states, wets) = ([lava; 4], None);
                        }
                    }
                }
                Processor::Blackstone => {
                    if let Some(new) = blackstone_spec(ctx.names.get(usize::from(states[0])).map_or("", String::as_str)) {
                        if let Some(&id) = ctx.ids.get(&new) {
                            // Its facing is the template's; turn it as the template is turned.
                            let turned_states = [0, 1, 2, 3].map(|r| ctx.ids.get(&rotated(&new, r)).copied().unwrap_or(id));
                            (states, wets) = (turned_states, None);
                        }
                    }
                }
                Processor::Hide { .. } | Processor::Reshape | Processor::Capped { .. } => {}
            }
        }
        chosen.push((pos, states[rotation], wets.map(|w| w[rotation]), held));
    }
    for processor in processors {
        if let Processor::Capped { limit, rules, seed } = processor {
            let mut roll = crate::random::LegacyRandom::new(*seed).fork_positional().at(position.0, position.1, position.2);
            let limit = limit.sample(&mut roll);
            let count = usize::try_from(limit).unwrap_or(0).min(chosen.len());
            if count == 0 {
                continue;
            }
            let mut order: Vec<usize> = (0..chosen.len()).collect();
            for i in (2..=order.len()).rev() {
                let swap_to = roll.next_int_bounded(i as i32) as usize;
                order.swap(i - 1, swap_to);
            }
            let mut applied = 0;
            for index in order {
                if applied >= count {
                    break;
                }
                let (pos, state, ..) = chosen[index];
                if let Some(rule) = rule_for(rules, ctx, region, state, pos, reference) {
                    let new = rule.output[rotation];
                    if new != state || rule.loot.is_some() || rule.data.is_some() {
                        chosen[index].1 = new;
                        chosen[index].2 = None;
                        chosen[index].3.given(rule, ctx);
                        applied += 1;
                    }
                }
            }
        }
        if let Processor::Hide { from, to, seed } = processor {
            let mut roll = crate::random::LegacyRandom::new(*seed).fork_positional().at(position.0, position.1, position.2);
            let mut order: Vec<usize> = (0..chosen.len()).collect();
            for i in (2..=order.len()).rev() {
                let swap_to = roll.next_int_bounded(i as i32) as usize;
                order.swap(i - 1, swap_to);
            }
            let mut hidden = 0;
            for index in order {
                if hidden >= 5usize.min(chosen.len()) {
                    break;
                }
                if ctx.name(chosen[index].1) == *from {
                    chosen[index].1 = *to;
                    chosen[index].2 = None;
                    hidden += 1;
                }
            }
        }
    }
    let mut placed: Vec<Pos> = Vec::with_capacity(chosen.len());
    let mut to_fill: Vec<(Pos, u16)> = Vec::new();
    let mut locked: HashSet<Pos> = HashSet::new();
    for (pos, state, wet, held) in chosen {
        if !(MIN_Y..=MAX_GEN_Y).contains(&pos.1) || bounds.is_some_and(|b| pos.0 < b[0] || pos.2 < b[1] || pos.0 > b[2] || pos.2 > b[3]) {
            continue;
        }
        let previous = region.get(pos.0, pos.1, pos.2);
        if !region.set(pos.0, pos.1, pos.2, state) {
            continue;
        }
        placed.push(pos);
        if let Some(table) = &held.loot {
            region.note_loot(pos, table);
        }
        if let Some(data) = &held.data {
            region.note_creature(pos, data);
        }
        if held.container {
            // The seed of what it will hold. (The comparison harness has no
            // containers to seed in a village, so it does not roll.)
            #[cfg(test)]
            let rolls = std::env::var("NO_CONTAINERS").is_err();
            #[cfg(not(test))]
            let rolls = true;
            if rolls {
                random.next_long();
            }
        }
        if !waterlog {
            continue;
        }
        if source(ctx, state) != 0 {
            locked.insert(pos);
        } else if let Some(wet) = wet {
            // A block that can hold water keeps the water it is put into.
            if ctx.fluid_of(previous) == 1 {
                region.set(pos.0, pos.1, pos.2, wet);
            }
            if source(ctx, previous) == 0 {
                to_fill.push((pos, wet));
            }
        }
    }
    // Then water beside the new blocks runs into those that can hold it.
    let mut filled = true;
    while filled && !to_fill.is_empty() {
        filled = false;
        to_fill.retain(|&(pos, wet)| {
            let mut kind = source(ctx, region.get(pos.0, pos.1, pos.2));
            for (dx, dy, dz) in [(0, 1, 0), (0, 0, -1), (1, 0, 0), (0, 0, 1), (-1, 0, 0)] {
                if kind != 0 {
                    break;
                }
                let neighbour = (pos.0 + dx, pos.1 + dy, pos.2 + dz);
                let found = source(ctx, region.get(neighbour.0, neighbour.1, neighbour.2));
                if found != 0 && !locked.contains(&neighbour) {
                    kind = found;
                }
            }
            if kind == 0 {
                return true;
            }
            if kind == 1 && region.get(pos.0, pos.1, pos.2) != wet {
                region.set(pos.0, pos.1, pos.2, wet);
            }
            filled = true;
            false
        });
    }
    if processors.iter().any(|p| matches!(p, Processor::Reshape)) {
        for &pos in &placed {
            let here = region.get(pos.0, pos.1, pos.2);
            let settled = reshaped(ctx, here, &|dx, dy, dz| region.get(pos.0 + dx, pos.1 + dy, pos.2 + dz));
            if let Some(id) = settled.filter(|id| *id != here) {
                region.set(pos.0, pos.1, pos.2, id);
            }
        }
    }
    // Last, each new block settles against its neighbours: spikes standing on
    // one another take the shape of their place in the stack.
    for pos in placed.into_iter().filter(|_| !piece) {
        let id = region.get(pos.0, pos.1, pos.2);
        if let Some(settled) = settled_spike(region, ctx, pos, id) {
            if settled != id {
                region.set(pos.0, pos.1, pos.2, settled);
            }
        }
    }
    true
}

/// `SpeleothemBlock.calculateSpeleothemThickness` for a spike already in the world.
fn settled_spike(region: &Region, ctx: &Ctx, pos: Pos, id: u16) -> Option<u16> {
    let full = ctx.names.get(usize::from(id))?;
    let name = ctx.name(id);
    if !name.ends_with("_spike") && name != "pointed_dripstone" {
        return None;
    }
    let up = full.contains("vertical_direction=up");
    let toward = if up { 1 } else { -1 };
    let pointing = |y: i32, upward: bool| {
        let other = region.get(pos.0, y, pos.2);
        (ctx.name(other) == name && ctx.names[usize::from(other)].contains(if upward { "vertical_direction=up" } else { "vertical_direction=down" })).then(|| ctx.names[usize::from(other)].as_str())
    };
    let merged = full.contains("thickness=tip_merge");
    let thickness = if let Some(front) = pointing(pos.1 + toward, !up) {
        if merged || front.contains("thickness=tip_merge") { "tip_merge" } else { "tip" }
    } else {
        match pointing(pos.1 + toward, up) {
            None => "tip",
            Some(front) if front.contains("thickness=tip") => "frustum",
            Some(_) if pointing(pos.1 - toward, up).is_none() => "base",
            Some(_) => "middle",
        }
    };
    let current = full.split("thickness=").nth(1)?.split(',').next()?;
    ctx.ids.get(&full.replace(&format!("thickness={current}"), &format!("thickness={thickness}"))).copied()
}

// --- the template feature ---------------------------------------------------------------

pub(super) struct TemplateFeature {
    /// Each choice: the template, the turns it may take, and its weight.
    entries: Vec<(Template, Vec<usize>, i32)>,
    total: i32,
    processors: Vec<Processor>,
}

pub(super) fn parse(data: &Data, config: &Value, palette: &mut Palette) -> Option<TemplateFeature> {
    let entries = config["templates"]
        .as_array()?
        .iter()
        .map(|entry| {
            let rotations = match entry["data"].get("rotations") {
                Some(list) => list.as_array()?.iter().map(|r| ["none", "clockwise_90", "180", "counterclockwise_90"].iter().position(|n| Some(*n) == r.as_str())).collect::<Option<Vec<_>>>()?,
                None => vec![0, 1, 2, 3],
            };
            Some((Template::load(entry["data"]["id"].as_str()?, palette)?, rotations, entry["weight"].as_i64()? as i32))
        })
        .collect::<Option<Vec<_>>>()?;
    let total = entries.iter().map(|e| e.2).sum();
    let processors = match config.get("processors") {
        Some(list) => parse_processors(data, list, palette)?,
        None => Vec::new(),
    };
    (total > 0).then_some(TemplateFeature { entries, total, processors })
}

pub(super) fn place(feature: &TemplateFeature, region: &mut Region, random: &mut Wg, origin: Pos, ctx: &Ctx) -> bool {
    let mut pick = random.next_int_bounded(feature.total);
    let Some((template, rotations, _)) = feature.entries.iter().find(|e| {
        pick -= e.2;
        pick < 0
    }) else {
        return false;
    };
    let rotation = rotations[random.next_int_bounded(rotations.len() as i32) as usize];
    // The template is centred on the spot, whichever way it is turned.
    let (half_x, half_z) = (template.size.0 / 2, template.size.2 / 2);
    let (dx, dz) = match rotation {
        1 => (half_z, -half_x),
        2 => (half_x, half_z),
        3 => (-half_z, half_x),
        _ => (-half_x, -half_z),
    };
    stamp(template, region, ctx, (origin.0 + dx, origin.1, origin.2 + dz), rotation, None, &feature.processors, random, false)
}

// --- fossils ----------------------------------------------------------------------------

pub(super) struct Fossil {
    /// The bones and the ore laid over them, pair by pair.
    shapes: Vec<(Template, Template)>,
    bone_processors: Vec<Processor>,
    overlay_processors: Vec<Processor>,
    max_empty_corners: i32,
}

pub(super) fn parse_fossil(data: &Data, config: &Value, palette: &mut Palette) -> Option<Fossil> {
    let names = |key: &str| -> Option<Vec<&str>> { config[key].as_array()?.iter().map(Value::as_str).collect() };
    let (bones, overlays) = (names("fossil_structures")?, names("overlay_structures")?);
    if bones.is_empty() || bones.len() != overlays.len() {
        return None;
    }
    let shapes = bones.iter().zip(&overlays).map(|(b, o)| Some((Template::load(b, palette)?, Template::load(o, palette)?))).collect::<Option<_>>()?;
    Some(Fossil {
        shapes,
        bone_processors: parse_processors(data, &config["fossil_processors"], palette)?,
        overlay_processors: parse_processors(data, &config["overlay_processors"], palette)?,
        max_empty_corners: config["max_empty_corners_allowed"].as_i64()? as i32,
    })
}

pub(super) fn place_fossil(fossil: &Fossil, region: &mut Region, random: &mut Wg, origin: Pos, ctx: &Ctx) -> bool {
    let rotation = random.next_int_bounded(4) as usize;
    let (bones, overlay) = &fossil.shapes[random.next_int_bounded(fossil.shapes.len() as i32) as usize];
    let (chunk_x, chunk_z) = (origin.0 >> 4, origin.2 >> 4);
    let bounds = [chunk_x * 16 - 16, chunk_z * 16 - 16, chunk_x * 16 + 31, chunk_z * 16 + 31];
    let size = bones.size(rotation);
    let low = (origin.0 - size.0 / 2, origin.2 - size.2 / 2);
    let mut lowest = origin.1;
    for x in 0..size.0 {
        for z in 0..size.2 {
            lowest = lowest.min(region.height(Heightmap::OceanFloorWg, low.0 + x, low.1 + z));
        }
    }
    let target_y = (lowest - 15 - random.next_int_bounded(10)).max(MIN_Y + 10);
    let (size_x, size_z) = (bones.size.0 - 1, bones.size.2 - 1);
    let target = match rotation {
        1 => (low.0 + size_z, target_y, low.1),
        2 => (low.0 + size_x, target_y, low.1 + size_z),
        3 => (low.0, target_y, low.1 + size_x),
        _ => (low.0, target_y, low.1),
    };
    // Mostly buried: not too many of its corners may stick out into the open.
    let far = turn((bones.size.0 - 1, bones.size.1 - 1, bones.size.2 - 1), rotation);
    let (xs, ys, zs) = ([target.0, target.0 + far.0], [target.1, target.1 + far.1], [target.2, target.2 + far.2]);
    let mut empty = 0;
    for x in xs {
        for y in ys {
            for z in zs {
                let id = region.get(x, y, z);
                if id == AIR || matches!(ctx.name(id), "water" | "lava") {
                    empty += 1;
                }
            }
        }
    }
    if empty > fossil.max_empty_corners {
        return false;
    }
    stamp(bones, region, ctx, target, rotation, Some(bounds), &fossil.bone_processors, random, false);
    stamp(overlay, region, ctx, target, rotation, Some(bounds), &fossil.overlay_processors, random, false);
    true
}

// --- pieces of assembled structures -----------------------------------------------------

/// The templates of pool pieces, made ready as they are first needed.
#[derive(Default)]
pub(super) struct PieceTemplates {
    ready: std::sync::Mutex<std::collections::HashMap<String, std::sync::Arc<Template>>>,
}

impl PieceTemplates {
    fn get(&self, name: &str, ctx: &Ctx) -> Option<std::sync::Arc<Template>> {
        self.get_with(name, ctx, 0, 0)
    }

    /// A template with one of its lists of states.
    fn get_with(&self, location: &str, ctx: &Ctx, palette: usize, mirror: u8) -> Option<std::sync::Arc<Template>> {
        let key = match (palette, mirror) {
            (0, 0) => location.to_owned(),
            _ => format!("{location}#{palette}#{mirror}"),
        };
        let name = key.as_str();
        if let Some(found) = self.ready.lock().unwrap_or_else(|e| e.into_inner()).get(name) {
            return Some(found.clone());
        }
        let made = std::sync::Arc::new(Template::known_as(location, ctx, palette, mirror, false)?);
        let mut ready = self.ready.lock().unwrap_or_else(|e| e.into_inner());
        if ready.len() >= 256 {
            ready.clear();
        }
        ready.insert(name.to_owned(), made.clone());
        Some(made)
    }
}

/// What wears a ruined portal as it is placed, in the game's order.
pub(super) fn portal_processors(ctx: &Ctx, air_pocket: bool, ocean: bool, cold: bool, mossiness: f32, mirror: u8, blackstone: bool) -> Vec<Processor> {
    let all = |name: &str| ctx.ids.get(name).map_or([AIR; 4], |id| [*id; 4]);
    // Some of the gold is gone; lava has cooled, all of it under the sea or in the cold; netherrack still glows here and there.
    let mut rules = vec![Rule { input: Input::RandomBlock("gold_block".to_owned(), 0.3), location: Input::Always, position: None, output: [AIR; 4], loot: None, data: None }];
    rules.push(if ocean {
        Rule { input: Input::Block("lava".to_owned()), location: Input::Always, position: None, output: all("magma_block"), loot: None, data: None }
    } else if cold {
        Rule { input: Input::Block("lava".to_owned()), location: Input::Always, position: None, output: all("netherrack"), loot: None, data: None }
    } else {
        Rule { input: Input::RandomBlock("lava".to_owned(), 0.2), location: Input::Always, position: None, output: all("magma_block"), loot: None, data: None }
    });
    if !cold {
        rules.push(Rule { input: Input::RandomBlock("netherrack".to_owned(), 0.07), location: Input::Always, position: None, output: all("magma_block"), loot: None, data: None });
    }
    let mut processors = Vec::new();
    if !air_pocket {
        processors.push(Processor::IgnoreAir);
    }
    processors.extend([Processor::Rule(rules), Processor::Age { mossiness, mirror }, Processor::Protected(ctx.features_cannot_replace.clone()), Processor::KeepLava]);
    if blackstone {
        processors.push(Processor::Blackstone);
    }
    processors.push(Processor::Reshape);
    processors
}

/// Places the whole of a ruined portal's template: flipped and turned about its
/// pivot, worn by the processors given, its stairs, walls and bars shaped to
/// what is round them once it stands.
#[allow(clippy::too_many_arguments)]
pub(super) fn place_portal(templates: &PieceTemplates, location: &str, position: Pos, rotation: u8, pivot: (i32, i32), mirror: u8, processors: &[Processor], region: &mut Region, ctx: &Ctx, random: &mut Wg) {
    let key = format!("{location}#portal{mirror}");
    let found = templates.ready.lock().unwrap_or_else(|e| e.into_inner()).get(&key).cloned();
    let template = match found {
        Some(template) => template,
        None => {
            let Some(made) = Template::known_as(location, ctx, 0, mirror, true) else { return };
            let made = std::sync::Arc::new(made);
            templates.ready.lock().unwrap_or_else(|e| e.into_inner()).insert(key, made.clone());
            made
        }
    };
    let all: Vec<&Processor> = processors.iter().collect();
    stamp_about(&template, region, ctx, position, usize::from(rotation), pivot, true, None, &all, random, true);
    // Its connectors turn into what they stand for, whatever became of them.
    for &(at, last) in &template.finals {
        let turned = turn_about(at, usize::from(rotation), pivot);
        region.set(turned.0 + position.0, turned.1 + position.1, turned.2 + position.2, last);
    }
}

/// Places the part of a template piece that lies in the chunk at `chunk` (its corner block).
#[allow(clippy::too_many_arguments)]
pub(super) fn place_piece(templates: &PieceTemplates, location: &str, processors: &[Processor], rigid: bool, legacy: bool, wet: bool, position: Pos, rotation: u8, region: &mut Region, ctx: &Ctx, chunk: (i32, i32), random: &mut Wg) {
    let Some(template) = templates.get(location, ctx) else { return };
    // Connectors are already the blocks they turn into; then the piece's own
    // processors, the ground-following of pieces that are not rigid, and (for
    // the older kind of piece, `LegacySinglePoolElement`) no air.
    let mut all: Vec<&Processor> = processors.iter().collect();
    let (gravity, ignore_air) = (Processor::Gravity, Processor::IgnoreAir);
    if !rigid {
        all.push(&gravity);
    }
    if legacy {
        all.push(&ignore_air);
    }
    stamp_about(&template, region, ctx, position, usize::from(rotation), (0, 0), wet, Some([chunk.0, chunk.1, chunk.0 + 15, chunk.1 + 15]), &all, random, true);
    for (at, kind) in &template.creatures {
        let turned = turn(*at, usize::from(rotation));
        let pos = (turned.0 + position.0, turned.1 + position.1, turned.2 + position.2);
        if pos.0 >= chunk.0 && pos.0 <= chunk.0 + 15 && pos.2 >= chunk.1 && pos.2 <= chunk.1 + 15 {
            region.note_creature(pos, kind);
        }
    }
    for (at, rest) in &template.entities {
        let turned = turn(*at, usize::from(rotation));
        let pos = (turned.0 + position.0, turned.1 + position.1, turned.2 + position.2);
        if pos.0 >= chunk.0 && pos.0 <= chunk.0 + 15 && pos.2 >= chunk.1 && pos.2 <= chunk.1 + 15 {
            region.note_creature(pos, &format!("+{rotation} {rest}"));
        }
    }
}

/// Places the part in a chunk of one template of a structure built in code
/// (an igloo, a shipwreck), turned about a pivot, and returns the markers of
/// the template that lie in the chunk, where they are in the world.
#[allow(clippy::too_many_arguments)]
pub(super) fn place_built(templates: &PieceTemplates, location: &str, position: Pos, rotation: u8, mirror: u8, pivot: (i32, i32), keep_air: bool, waterlog: bool, extra: &[Processor], region: &mut Region, ctx: &Ctx, chunk: (i32, i32), random: &mut Wg) -> Vec<(Pos, String)> {
    // Which of the template's lists of states is used follows from where it is put.
    let choices = crate::templates::raw(location).map_or(1, |raw| 1 + raw.other_palettes.len());
    let palette = if choices > 1 { crate::random::LegacyRandom::new(crate::random::position_seed(position.0, position.1, position.2)).next_int_bounded(choices as i32) as usize } else { 0 };
    let Some(template) = templates.get_with(location, ctx, palette, mirror) else { return Vec::new() };
    let ignore_air = Processor::IgnoreAir;
    // A ruin's rot comes first, then the air is left out, then what it hides is picked.
    let mut processors: Vec<&Processor> = extra.iter().filter(|p| matches!(p, Processor::Rot(_))).collect();
    if !keep_air {
        processors.push(&ignore_air);
    }
    processors.extend(extra.iter().filter(|p| !matches!(p, Processor::Rot(_))));
    let inside = |pos: Pos| pos.0 >= chunk.0 && pos.0 <= chunk.0 + 15 && pos.2 >= chunk.1 && pos.2 <= chunk.1 + 15;
    let world = |at: Pos| {
        let turned = turn_about(at, usize::from(rotation), pivot);
        (turned.0 + position.0, turned.1 + position.1, turned.2 + position.2)
    };
    stamp_about(&template, region, ctx, position, usize::from(rotation), pivot, waterlog, Some([chunk.0, chunk.1, chunk.0 + 15, chunk.1 + 15]), &processors, random, true);
    settle_shapes(&template, region, ctx, &world, &inside, usize::from(rotation), keep_air);
    for (at, kind) in &template.creatures {
        if inside(world(*at)) {
            region.note_creature(world(*at), kind);
        }
    }
    template.markers.iter().map(|(at, note)| (world(*at), note.clone())).filter(|(pos, _)| inside(*pos)).collect()
}

/// After a template is placed its stairs, fences, panes and walls take the
/// shape their neighbours give them, as `StructureTemplate.placeInWorld` does
/// it: first each face of what was placed is settled against what lies past
/// it (both sides of the face, in the game's order), then every block placed.
/// A neighbour in the next chunk is taken from the template itself where it
/// has a block there (so the part of a structure in the next chunk counts
/// whether or not that chunk is made yet), and from the world otherwise.
fn settle_shapes(template: &Template, region: &mut Region, ctx: &Ctx, world: &dyn Fn(Pos) -> Pos, inside: &dyn Fn(Pos) -> bool, rotation: usize, keep_air: bool) {
    let kept = |b: &&Block| keep_air || b.states[0] != AIR;
    let own: std::collections::HashMap<Pos, u16> = template.blocks.iter().filter(kept).map(|b| (world(b.pos), b.states[rotation])).collect();
    let placed: Vec<(Pos, bool)> = template.blocks.iter().filter(kept).map(|b| (world(b.pos), ctx.name(b.states[0]).ends_with("_stairs"))).filter(|(p, _)| inside(*p)).collect();
    if placed.is_empty() {
        return;
    }
    let filled: std::collections::HashSet<Pos> = placed.iter().map(|(p, _)| *p).collect();
    // Stairs only take a shape if the template made them stairs.
    let made_stairs: std::collections::HashSet<Pos> = placed.iter().filter(|(_, s)| *s).map(|(p, _)| *p).collect();
    let look = |region: &Region, p: Pos| if inside(p) { region.get(p.0, p.1, p.2) } else { own.get(&p).copied().unwrap_or_else(|| region.get(p.0, p.1, p.2)) };
    let settle_own = |region: &mut Region, pos: Pos, side: Option<usize>| {
        if made_stairs.contains(&pos) || !ctx.name(region.get(pos.0, pos.1, pos.2)).ends_with("_stairs") {
            settle_at(region, ctx, pos, &look, side);
        }
    };
    const STEP: [Pos; 6] = [(0, 0, -1), (1, 0, 0), (0, 0, 1), (-1, 0, 0), (0, -1, 0), (0, 1, 0)];
    const OPPOSITE: [usize; 6] = [2, 3, 0, 1, 5, 4];
    let face = |region: &mut Region, pos: Pos, side: usize| {
        settle_own(region, pos, Some(side));
        let next = (pos.0 + STEP[side].0, pos.1 + STEP[side].1, pos.2 + STEP[side].2);
        if inside(next) {
            settle_at(region, ctx, next, &look, Some(OPPOSITE[side]));
        }
    };
    let (mut lo, mut hi) = (placed[0].0, placed[0].0);
    for (p, _) in &placed {
        lo = (lo.0.min(p.0), lo.1.min(p.1), lo.2.min(p.2));
        hi = (hi.0.max(p.0), hi.1.max(p.1), hi.2.max(p.2));
    }
    // `DiscreteVoxelShape.forAllFaces`: faces across z, then across y, then across x.
    for (axis, (first, second)) in [(2usize, (0usize, 1usize)), (1, (2, 0)), (0, (1, 2))] {
        let get = |p: Pos, i: usize| [p.0, p.1, p.2][i];
        let make = |a: i32, b: i32, c: i32| {
            let mut v = [0; 3];
            v[first] = a;
            v[second] = b;
            v[axis] = c;
            (v[0], v[1], v[2])
        };
        let (negative, positive) = match axis {
            2 => (0, 2),
            1 => (4, 5),
            _ => (3, 1),
        };
        for a in get(lo, first)..=get(hi, first) {
            for b in get(lo, second)..=get(hi, second) {
                let mut last = false;
                for c in get(lo, axis)..=get(hi, axis) + 1 {
                    let full = c <= get(hi, axis) && filled.contains(&make(a, b, c));
                    if !last && full {
                        face(region, make(a, b, c), negative);
                    }
                    if last && !full {
                        face(region, make(a, b, c - 1), positive);
                    }
                    last = full;
                }
            }
        }
    }
    for (pos, _) in &placed {
        settle_own(region, *pos, None);
    }
}

/// The shape a stair, fence, pane or wall takes from the blocks round it.
/// `side` is the one neighbour that changed (north, east, south, west, down,
/// up), or none to settle against all of them.
fn settle_at(region: &mut Region, ctx: &Ctx, pos: Pos, look: &dyn Fn(&Region, Pos) -> u16, side: Option<usize>) {
    const SIDES: [(&str, i32, i32); 4] = [("north", 0, -1), ("east", 1, 0), ("south", 0, 1), ("west", -1, 0)];
    let full_name = |id: u16| ctx.names.get(usize::from(id)).map_or("", String::as_str);
    let prop = |id: u16, key: &str| -> Option<&str> { full_name(id).split_once('[')?.1.trim_end_matches(']').split(',').find_map(|p| p.strip_prefix(key)?.strip_prefix('=')) };
    let here = region.get(pos.0, pos.1, pos.2);
    let name = ctx.name(here);
    let kind = if name.ends_with("_stairs") {
        0
    } else if name.ends_with("_fence") {
        1
    } else if name.ends_with("_pane") || name == "iron_bars" {
        2
    } else if name.ends_with("_wall") {
        3
    } else {
        return;
    };
    // Nothing here takes its shape from below, and only walls from above.
    if side == Some(4) || side == Some(5) && kind != 3 {
        return;
    }
    let changed = |s: usize| side.is_none_or(|only| only == s);
    let at = |dx: i32, dy: i32, dz: i32| look(region, (pos.0 + dx, pos.1 + dy, pos.2 + dz));
    let with = |text: String, key: &str, value: &str| -> String {
        let Some((block, rest)) = text.split_once('[') else { return text };
        let props: Vec<String> = rest.trim_end_matches(']').split(',').map(|p| if p.split_once('=').is_some_and(|(k, _)| k == key) { format!("{key}={value}") } else { p.to_owned() }).collect();
        format!("{block}[{}]", props.join(","))
    };
    // Whether a neighbour shows a whole face to this block, and is not one of those that nothing joins.
    let sturdy = |n: u16, side: usize| {
        let n_name = ctx.name(n);
        let toward = SIDES[(side + 2) % 4].0;
        let exception = n_name.ends_with("leaves") || n_name.ends_with("shulker_box") || matches!(n_name, "barrier" | "melon" | "pumpkin" | "carved_pumpkin" | "jack_o_lantern");
        let whole = ctx.full_collision(n) && !matches!(n_name, "chest" | "trapped_chest") && !n_name.ends_with("_trapdoor") && !n_name.ends_with("_door");
        !exception && (whole || n_name.ends_with("_stairs") && prop(n, "facing") == Some(toward))
    };
    // A fence gate joins along its length.
    let gate = |n: u16, side: usize| ctx.name(n).ends_with("_fence_gate") && prop(n, "facing").and_then(|f| SIDES.iter().position(|s| s.0 == f)).is_some_and(|f| f % 2 != side % 2);
    let settled = match kind {
        0 => {
            let Some(facing) = prop(here, "facing").and_then(|f| SIDES.iter().position(|s| s.0 == f)) else { return };
            let half = prop(here, "half");
            let stairs = |id: u16| ctx.name(id).ends_with("_stairs");
            // Whether the stairs may bend toward a side: not if stairs just like them stand there.
            let can_bend = |side: usize| {
                let n = at(SIDES[side].1, 0, SIDES[side].2);
                !stairs(n) || prop(n, "facing") != prop(here, "facing") || prop(n, "half") != half
            };
            let facing_of = |id: u16| prop(id, "facing").and_then(|f| SIDES.iter().position(|s| s.0 == f));
            let behind = at(SIDES[facing].1, 0, SIDES[facing].2);
            let front = at(-SIDES[facing].1, 0, -SIDES[facing].2);
            let left = (facing + 3) % 4;
            let shape = match (facing_of(behind).filter(|_| stairs(behind) && prop(behind, "half") == half), facing_of(front).filter(|_| stairs(front) && prop(front, "half") == half)) {
                (Some(b), _) if b % 2 != facing % 2 && can_bend((b + 2) % 4) => if b == left { "outer_left" } else { "outer_right" },
                (_, Some(f)) if f % 2 != facing % 2 && can_bend(f) => if f == left { "inner_left" } else { "inner_right" },
                _ => "straight",
            };
            with(full_name(here).to_owned(), "shape", shape)
        }
        1 => {
            let mut text = full_name(here).to_owned();
            let nether = name.contains("nether_brick");
            for (side, (key, dx, dz)) in SIDES.into_iter().enumerate().filter(|(s, _)| changed(*s)) {
                let n = at(dx, 0, dz);
                let n_name = ctx.name(n);
                let joined = n_name.ends_with("_fence") && n_name.contains("nether_brick") == nether || gate(n, side) || sturdy(n, side);
                text = with(text, key, if joined { "true" } else { "false" });
            }
            text
        }
        2 => {
            let mut text = full_name(here).to_owned();
            for (side, (key, dx, dz)) in SIDES.into_iter().enumerate().filter(|(s, _)| changed(*s)) {
                let n = at(dx, 0, dz);
                let n_name = ctx.name(n);
                let joined = n_name.ends_with("_pane") || n_name == "iron_bars" || n_name.ends_with("_wall") || sturdy(n, side);
                text = with(text, key, if joined { "true" } else { "false" });
            }
            text
        }
        _ => {
            let above = at(0, 1, 0);
            let above_name = ctx.name(above);
            let above_wall = above_name.ends_with("_wall");
            // Whether the block above covers the top of a side: whole blocks do, and walls reaching that way.
            let above_whole = !above_wall && (ctx.full_collision(above) || matches!(prop(above, "type"), Some("bottom" | "double")) || above_name.ends_with("_stairs") && prop(above, "half") == Some("bottom"));
            let mut text = full_name(here).to_owned();
            let mut heights = [""; 4];
            for (side, (key, dx, dz)) in SIDES.into_iter().enumerate() {
                let joined = if changed(side) {
                    let n = at(dx, 0, dz);
                    let n_name = ctx.name(n);
                    n_name.ends_with("_wall") || n_name.ends_with("_pane") || n_name == "iron_bars" || gate(n, side) || sturdy(n, side)
                } else {
                    prop(here, key).is_some_and(|v| v != "none")
                };
                let covered = above_whole || above_wall && prop(above, key).is_some_and(|v| v != "none");
                heights[side] = if !joined { "none" } else if covered { "tall" } else { "low" };
                text = with(text, key, heights[side]);
            }
            let none = |side: usize| heights[side] == "none";
            let post = if above_wall && prop(above, "up") == Some("true") || (none(0) && none(1) && none(2) && none(3)) || none(0) != none(2) || none(1) != none(3) {
                true
            } else if heights[0] == "tall" && heights[2] == "tall" || heights[1] == "tall" && heights[3] == "tall" {
                false
            } else {
                above_whole || above_wall || above_name.contains("torch") || above_name.ends_with("_sign") || above_name.ends_with("_banner") || above_name.ends_with("_pressure_plate") || above_name.contains("lantern")
            };
            with(text, "up", if post { "true" } else { "false" })
        }
    };
    if let Some(&id) = ctx.ids.get(&settled) {
        if id != here {
            region.set(pos.0, pos.1, pos.2, id);
        }
    }
}

/// Where a spot of a template turned about a pivot is, from the template's corner.
pub(super) fn turned_about(pos: Pos, rotation: u8, pivot: (i32, i32)) -> Pos {
    turn_about(pos, usize::from(rotation), pivot)
}
