//! Trees: straight trunks with blob, spruce and pine foliage, the beehive
//! decorator, and fallen logs. These follow the game's `TreeFeature` step by
//! step, including every random number it draws.

use std::collections::{HashMap, HashSet};

use serde_json::Value;

use super::{Ctx, HEIGHT, IntProvider, MAX_GEN_Y, MIN_Y, Region, Wg, base_name, bare, type_of};
use crate::density::Data;
use crate::surface::{AIR, Palette};

type Pos = (i32, i32, i32);

/// Leaves in all the states trees need: by distance to a log (1 to 7) and
/// whether they hold water.
#[derive(Debug, Clone, Copy)]
pub(super) struct Leaves {
    /// `[waterlogged as usize][distance]` (distance 0 is unused).
    states: [[u16; 8]; 2],
}

impl Leaves {
    pub(super) fn register(spec: &Value, palette: &mut Palette) -> Option<Self> {
        let name = super::block_name(spec)?;
        let mut states = [[0u16; 8]; 2];
        for (water, row) in states.iter_mut().enumerate() {
            for (distance, slot) in row.iter_mut().enumerate().skip(1) {
                *slot = palette.id(&format!("{name}[distance={distance},persistent=false,waterlogged={}]", water == 1));
            }
        }
        Some(Self { states })
    }

    fn state(&self, distance: usize, waterlogged: bool) -> u16 {
        self.states[usize::from(waterlogged)][distance]
    }
}

/// What leaves a palette entry is, if it is one of the tree leaves: its distance and whether it is waterlogged.
pub(super) type LeafInfo = HashMap<u16, (usize, bool, Leaves)>;

pub(super) fn register_leaf_info(info: &mut LeafInfo, leaves: Leaves) {
    for (water, row) in leaves.states.iter().enumerate() {
        for (distance, &id) in row.iter().enumerate().skip(1) {
            info.insert(id, (distance, water == 1, leaves));
        }
    }
}

/// What runs after the tree is made.
#[derive(Debug, Clone)]
enum Decor {
    Beehive(f32),
    Cocoa(f32),
    TrunkVine,
    LeaveVine(f32),
    /// Pale moss: a patch on the ground, and moss hanging from logs and leaves.
    PaleMoss { ground: f32, trunk: f32, leaves: f32, patch: std::sync::Arc<super::moss::Patch>, hanging: [u16; 2] },
    /// Shelf mushrooms on the sides of the trunk: the chance, and the mushroom by `age * 4 + facing`.
    ShelfMushroom(f32, [u16; 8]),
    /// A creaking heart in place of a log that has logs on every side.
    CreakingHeart(f32, u16),
    /// Blocks hung on some of the leaves (mangrove propagules).
    AttachedToLeaves { probability: f32, radius_xz: i32, radius_y: i32, empty: i32, directions: Vec<(i32, i32, i32)>, source: std::sync::Arc<super::StateSource> },
    /// Blocks scattered on the ground around the trunk, picked by weight.
    /// Replaces the ground around the trunk's foot (podzol under giant spruces).
    AlterGround { tag: HashSet<String>, block: u16 },
    PlaceOnGround { tries: i32, radius: i32, height: i32, states: Vec<(u16, u32)>, total: u32 },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Trunk {
    Straight,
    Fancy,
    Forking,
    MegaJungle,
    DarkOak,
    Giant,
    Cherry,
    Upwards,
    Bending,
    Poplar,
}

#[derive(Debug, Clone)]
enum Foliage {
    Blob { radius: IntProvider, offset: IntProvider, height: i32 },
    Spruce { radius: IntProvider, offset: IntProvider, trunk_height: IntProvider },
    Pine { radius: IntProvider, offset: IntProvider, height: IntProvider },
    Fancy { radius: IntProvider, offset: IntProvider, height: i32 },
    Acacia { radius: IntProvider, offset: IntProvider },
    MegaJungle { radius: IntProvider, offset: IntProvider, height: i32 },
    Bush { radius: IntProvider, offset: IntProvider, height: i32 },
    DarkOak { radius: IntProvider, offset: IntProvider },
    MegaPine { radius: IntProvider, offset: IntProvider, crown: IntProvider },
    Cherry { radius: IntProvider, offset: IntProvider, height: IntProvider, wide_hole: f32, corner_hole: f32, hanging: f32, hanging_extension: f32 },
    RandomSpread { radius: IntProvider, offset: IntProvider, height: IntProvider, attempts: i32 },
    Poplar { radius: IntProvider, offset: IntProvider, height: IntProvider, side_hole: f32 },
}

/// What the cherry trunk placer is told.
#[derive(Debug)]
struct CherryTrunk {
    branch_count: IntProvider,
    horizontal_length: IntProvider,
    start: (i32, i32),
    end: IntProvider,
}

/// What the upwards-branching trunk placer (mangroves) is told.
#[derive(Debug)]
struct Upwards {
    steps: IntProvider,
    length: IntProvider,
    probability: f32,
    through: HashSet<String>,
}

/// What the mangrove root placer is told.
#[derive(Debug)]
struct Roots {
    offset: IntProvider,
    /// The root block, dry and waterlogged.
    root: [u16; 2],
    above: Option<(u16, f32)>,
    through: HashSet<String>,
    muddy_in: HashSet<String>,
    muddy: u16,
    max_width: i32,
    max_length: i32,
    skew: f32,
}

#[derive(Debug, Clone, Copy)]
struct Size {
    limit: i32,
    upper_limit: i32,
    lower: i32,
    middle: i32,
    upper: i32,
    min_clipped: Option<i32>,
}

#[derive(Debug)]
pub(super) struct Tree {
    /// The log standing up, and lying along the x and z axes.
    log: [u16; 3],
    trunk: Trunk,
    leaves: Leaves,
    base_height: i32,
    rand_a: i32,
    rand_b: i32,
    foliage: Foliage,
    size: Size,
    decorators: Vec<Decor>,
    cherry: Option<CherryTrunk>,
    upwards: Option<Upwards>,
    roots: Option<Roots>,
    /// The poplar trunk: how many side branches, and how much trunk stands above them.
    poplar: Option<(IntProvider, IntProvider)>,
    /// The bending trunk (azalea): how far it leans over and from what height it has leaves.
    bending: Option<(IntProvider, i32)>,
    /// Leaves picked by weight for each one placed (azalea: some in flower).
    mixed_leaves: Vec<(Leaves, u32)>,
    /// Whether the block under the trunk is replaced whatever it is.
    soil_always: bool,
    ignore_vines: bool,
    /// Whether a block of dirt goes under the trunk (the `soil_beneath_tree` provider).
    soil: Option<u16>,
    bee_nest: u16,
    /// Vines with one side set: on the east, west, south and north side.
    vines: [u16; 4],
    /// Cocoa pods by `age * 4 + facing` (north, east, south, west).
    cocoa: [u16; 12],
}

fn int(v: &Value, key: &str, default: i32) -> i32 {
    v.get(key).and_then(Value::as_i64).map_or(default, |n| n as i32)
}

fn vine(dir: &str, palette: &mut Palette) -> u16 {
    let flags: Vec<String> = ["east", "north", "south", "up", "west"].iter().map(|d| format!("{d}={}", *d == dir)).collect();
    palette.id(&format!("vine[{}]", flags.join(",")))
}

fn provider(v: &Value, key: &str) -> Option<IntProvider> {
    IntProvider::parse(v.get(key)?)
}

pub(super) fn parse_tree(data: &Data, config: &Value, palette: &mut Palette) -> Option<Tree> {
    let tag = |name: &str| {
        let mut set = HashSet::new();
        super::tag_members(data, bare(name.trim_start_matches('#')), &mut set);
        set
    };
    let roots = match config.get("root_placer") {
        None => None,
        Some(placer) if type_of(placer) == "mangrove_root_placer" => {
            let m = &placer["mangrove_root_placement"];
            let muddy_in = match &m["muddy_roots_in"] {
                Value::String(name) if name.starts_with('#') => tag(name),
                Value::String(name) => HashSet::from([bare(name).to_owned()]),
                Value::Array(list) => list.iter().filter_map(|n| n.as_str().map(|n| bare(n).to_owned())).collect(),
                _ => return None,
            };
            let root = super::block_name(&placer["root_provider"])?.to_owned();
            let above = match placer.get("above_root_placement") {
                Some(a) => Some((palette.id(&super::state_spec(&a["above_root_provider"])?), a["above_root_placement_chance"].as_f64()? as f32)),
                None => None,
            };
            Some(Roots {
                offset: provider(placer, "trunk_offset_y")?,
                root: [palette.id(&format!("{root}[waterlogged=false]")), palette.id(&format!("{root}[waterlogged=true]"))],
                above,
                through: tag(m["can_grow_through"].as_str()?),
                muddy_in,
                muddy: palette.id(&super::state_spec(&m["muddy_roots_provider"])?),
                max_width: int(m, "max_root_width", 8),
                max_length: int(m, "max_root_length", 15),
                skew: m["random_skew_chance"].as_f64()? as f32,
            })
        }
        Some(_) => return None,
    };
    let trunk = &config["trunk_placer"];
    let trunk_kind = match type_of(trunk) {
        "straight_trunk_placer" => Trunk::Straight,
        "fancy_trunk_placer" => Trunk::Fancy,
        "forking_trunk_placer" => Trunk::Forking,
        "mega_jungle_trunk_placer" => Trunk::MegaJungle,
        "dark_oak_trunk_placer" => Trunk::DarkOak,
        "giant_trunk_placer" => Trunk::Giant,
        "cherry_trunk_placer" => Trunk::Cherry,
        "upwards_branching_trunk_placer" => Trunk::Upwards,
        "bending_trunk_placer" => Trunk::Bending,
        "poplar_trunk_placer" => Trunk::Poplar,
        _ => return None,
    };
    let placer = &config["foliage_placer"];
    let radius = provider(placer, "radius")?;
    let offset = provider(placer, "offset")?;
    let foliage = match type_of(placer) {
        "blob_foliage_placer" => Foliage::Blob { radius, offset, height: int(placer, "height", 0) },
        "spruce_foliage_placer" => Foliage::Spruce { radius, offset, trunk_height: provider(placer, "trunk_height")? },
        "pine_foliage_placer" => Foliage::Pine { radius, offset, height: provider(placer, "height")? },
        "acacia_foliage_placer" => Foliage::Acacia { radius, offset },
        "jungle_foliage_placer" | "mega_jungle_foliage_placer" => Foliage::MegaJungle { radius, offset, height: int(placer, "height", 0) },
        "cherry_foliage_placer" => Foliage::Cherry {
            radius,
            offset,
            height: provider(placer, "height")?,
            wide_hole: placer["wide_bottom_layer_hole_chance"].as_f64()? as f32,
            corner_hole: placer["corner_hole_chance"].as_f64()? as f32,
            hanging: placer["hanging_leaves_chance"].as_f64()? as f32,
            hanging_extension: placer["hanging_leaves_extension_chance"].as_f64()? as f32,
        },
        "poplar_foliage_placer" => Foliage::Poplar { radius, offset, height: provider(placer, "height")?, side_hole: placer["side_hole_chance"].as_f64()? as f32 },
        "random_spread_foliage_placer" => Foliage::RandomSpread { radius, offset, height: provider(placer, "foliage_height")?, attempts: int(placer, "leaf_placement_attempts", 0) },
        "mega_pine_foliage_placer" => Foliage::MegaPine { radius, offset, crown: provider(placer, "crown_height")? },
        "dark_oak_foliage_placer" => Foliage::DarkOak { radius, offset },
        "bush_foliage_placer" => Foliage::Bush { radius, offset, height: int(placer, "height", 0) },
        "fancy_foliage_placer" => Foliage::Fancy { radius, offset, height: int(placer, "height", 0) },
        _ => return None,
    };
    let size = &config["minimum_size"];
    let three = match type_of(size) {
        "two_layers_feature_size" => false,
        "three_layers_feature_size" => true,
        _ => return None,
    };
    let mut decorators = Vec::new();
    for decorator in config["decorators"].as_array()? {
        decorators.push(match type_of(decorator) {
            "beehive" => Decor::Beehive(decorator["probability"].as_f64()? as f32),
            "cocoa" => Decor::Cocoa(decorator["probability"].as_f64()? as f32),
            "trunk_vine" => Decor::TrunkVine,
            "leave_vine" => Decor::LeaveVine(decorator["probability"].as_f64()? as f32),
            "pale_moss" => Decor::PaleMoss {
                ground: decorator["ground_probability"].as_f64()? as f32,
                trunk: decorator["trunk_probability"].as_f64()? as f32,
                leaves: decorator["leaves_probability"].as_f64()? as f32,
                patch: std::sync::Arc::new(super::moss::parse_patch(data, data.configured_feature("minecraft:pale_moss_patch")?, palette, false)?),
                hanging: [palette.id("pale_hanging_moss[tip=false]"), palette.id("pale_hanging_moss[tip=true]")],
            },
            "shelf_mushroom" => Decor::ShelfMushroom(decorator["probability"].as_f64()? as f32, shelf_states(palette)),
            "creaking_heart" => Decor::CreakingHeart(decorator["probability"].as_f64()? as f32, palette.id("creaking_heart[axis=y,creaking_heart_state=dormant,natural=true]")),
            "attached_to_leaves" => Decor::AttachedToLeaves {
                probability: decorator["probability"].as_f64()? as f32,
                radius_xz: int(decorator, "exclusion_radius_xz", 0),
                radius_y: int(decorator, "exclusion_radius_y", 0),
                empty: int(decorator, "required_empty_blocks", 0),
                directions: decorator["directions"]
                    .as_array()?
                    .iter()
                    .map(|d| match d.as_str()? {
                        "down" => Some((0, -1, 0)),
                        "up" => Some((0, 1, 0)),
                        "north" => Some((0, 0, -1)),
                        "south" => Some((0, 0, 1)),
                        "west" => Some((-1, 0, 0)),
                        "east" => Some((1, 0, 0)),
                        _ => None,
                    })
                    .collect::<Option<Vec<_>>>()?,
                source: std::sync::Arc::new(super::StateSource::parse(data, &decorator["block_provider"], palette)?),
            },
            "alter_ground" => {
                let mut provider = decorator["provider"].clone();
                if let Some(name) = provider.as_str() {
                    provider = data.state_provider(name)?.clone();
                }
                if type_of(&provider) != "rule_based" || provider["rules"].as_array()?.len() != 1 || provider.get("fallback").is_some() {
                    return None;
                }
                let rule = &provider["rules"][0];
                if type_of(&rule["if_true"]) != "matching_block_tag" {
                    return None;
                }
                let mut tag = HashSet::new();
                super::tag_members(data, rule["if_true"]["tag"].as_str()?, &mut tag);
                Decor::AlterGround { tag, block: palette.id(&super::state_spec(&rule["then"])?) }
            }
            "place_on_ground" => {
                let provider = &decorator["block_state_provider"];
                if type_of(provider) != "weighted" {
                    return None;
                }
                let states = provider["entries"]
                    .as_array()?
                    .iter()
                    .map(|e| Some((palette.id(&super::state_spec(&e["data"])?), e["weight"].as_u64()? as u32)))
                    .collect::<Option<Vec<_>>>()?;
                let total = states.iter().map(|s| s.1).sum();
                Decor::PlaceOnGround { tries: int(decorator, "tries", 128), radius: int(decorator, "radius", 2), height: int(decorator, "height", 1), states, total }
            }
            _ => return None,
        });
    }
    let mut soil_always = false;
    let soil = match config.get("below_trunk_provider") {
        Some(Value::String(name)) if bare(name) == "soil_beneath_tree" => Some(palette.id("dirt")),
        // A plain block goes under the trunk whatever was there.
        Some(block @ Value::Object(_)) if block.get("type").is_none() => {
            soil_always = true;
            Some(palette.id(&super::state_spec(block)?))
        }
        None => None,
        _ => return None,
    };
    // Leaves may be one block, or several picked by weight.
    let foliage_provider = &config["foliage_provider"];
    let mut mixed_leaves = Vec::new();
    if type_of(foliage_provider) == "weighted" {
        for entry in foliage_provider["entries"].as_array()? {
            mixed_leaves.push((Leaves::register(&entry["data"], palette)?, entry["weight"].as_u64()? as u32));
        }
    }
    let log_name = super::block_name(&config["trunk_provider"])?.to_owned();
    let log = [palette.id(&format!("{log_name}[axis=y]")), palette.id(&format!("{log_name}[axis=x]")), palette.id(&format!("{log_name}[axis=z]"))];
    let leaves = match mixed_leaves.first() {
        Some((first, _)) => *first,
        None => Leaves::register(foliage_provider, palette)?,
    };
    Some(Tree {
        log,
        trunk: trunk_kind,
        leaves,
        base_height: int(trunk, "base_height", 0),
        rand_a: int(trunk, "height_rand_a", 0),
        rand_b: int(trunk, "height_rand_b", 0),
        foliage,
        size: {
            let upper = int(size, "upper_size", 1);
            Size {
                limit: int(size, "limit", 1),
                upper_limit: if three { int(size, "upper_limit", 1) } else { 0 },
                lower: int(size, "lower_size", 0),
                middle: if three { int(size, "middle_size", 1) } else { upper },
                upper,
                min_clipped: size.get("min_clipped_height").and_then(Value::as_i64).map(|n| n as i32),
            }
        },
        decorators,
        upwards: if trunk_kind == Trunk::Upwards {
            Some(Upwards {
                steps: provider(trunk, "extra_branch_steps")?,
                length: provider(trunk, "extra_branch_length")?,
                probability: trunk["place_branch_per_log_probability"].as_f64()? as f32,
                through: tag(trunk["can_grow_through"].as_str()?),
            })
        } else {
            None
        },
        roots,
        poplar: if trunk_kind == Trunk::Poplar { Some((provider(trunk, "branch_amount")?, provider(trunk, "trunk_height_above_branches")?)) } else { None },
        bending: if trunk_kind == Trunk::Bending { Some((provider(trunk, "bend_length")?, int(trunk, "min_height_for_leaves", 1))) } else { None },
        mixed_leaves,
        soil_always,
        cherry: if trunk_kind == Trunk::Cherry {
            Some(CherryTrunk {
                branch_count: provider(trunk, "branch_count")?,
                horizontal_length: provider(trunk, "branch_horizontal_length")?,
                start: (trunk["branch_start_offset_from_top"]["min_inclusive"].as_i64()? as i32, trunk["branch_start_offset_from_top"]["max_inclusive"].as_i64()? as i32),
                end: provider(trunk, "branch_end_offset_from_top")?,
            })
        } else {
            None
        },
        vines: [vine("east", palette), vine("west", palette), vine("south", palette), vine("north", palette)],
        cocoa: std::array::from_fn(|i| palette.id(&format!("cocoa[age={},facing={}]", i / 4, ["north", "east", "south", "west"][i % 4]))),
        ignore_vines: config["ignore_vines"].as_bool().unwrap_or(false),
        soil,
        bee_nest: palette.id("bee_nest[facing=south]"),
    })
}

impl Foliage {
    fn height(&self, random: &mut Wg, tree_height: i32) -> i32 {
        match self {
            Self::Blob { height, .. } | Self::Fancy { height, .. } => *height,
            Self::Acacia { .. } => 0,
            Self::DarkOak { .. } => 4,
            Self::Cherry { height, .. } | Self::RandomSpread { height, .. } | Self::Poplar { height, .. } => height.sample(random),
            Self::MegaPine { crown, .. } => crown.sample(random),
            Self::MegaJungle { height, .. } | Self::Bush { height, .. } => *height,
            Self::Spruce { trunk_height, .. } => 4.max(tree_height - trunk_height.sample(random)),
            Self::Pine { height, .. } => height.sample(random),
        }
    }

    fn radius(&self, random: &mut Wg, trunk_height: i32) -> i32 {
        match self {
            Self::Blob { radius, .. } | Self::Spruce { radius, .. } | Self::Fancy { radius, .. } | Self::Acacia { radius, .. } | Self::DarkOak { radius, .. } | Self::MegaPine { radius, .. } | Self::Cherry { radius, .. } | Self::RandomSpread { radius, .. } | Self::Poplar { radius, .. } | Self::MegaJungle { radius, .. } | Self::Bush { radius, .. } => radius.sample(random),
            Self::Pine { radius, .. } => {
                let base = radius.sample(random);
                base + random.next_int_bounded((trunk_height + 1).max(1))
            }
        }
    }

    fn offset(&self, random: &mut Wg) -> i32 {
        match self {
            Self::Blob { offset, .. } | Self::Spruce { offset, .. } | Self::Pine { offset, .. } | Self::Fancy { offset, .. } | Self::Acacia { offset, .. } | Self::DarkOak { offset, .. } | Self::MegaPine { offset, .. } | Self::Cherry { offset, .. } | Self::RandomSpread { offset, .. } | Self::Poplar { offset, .. } | Self::MegaJungle { offset, .. } | Self::Bush { offset, .. } => offset.sample(random),
        }
    }

    fn skip(&self, random: &mut Wg, dx: i32, y: i32, dz: i32, radius: i32, double: bool) -> bool {
        match self {
            Self::Cherry { wide_hole, corner_hole, .. } => {
                if y == -1 && (dx == radius || dz == radius) && random.next_float() < *wide_hole {
                    return true;
                }
                let corner = dx == radius && dz == radius;
                if radius > 2 {
                    corner || (dx + dz > radius * 2 - 2 && random.next_float() < *corner_hole)
                } else {
                    corner && random.next_float() < *corner_hole
                }
            }
            Self::DarkOak { .. } => {
                if y == -1 && !double {
                    dx == radius && dz == radius
                } else {
                    y == 1 && dx + dz > radius * 2 - 2
                }
            }
            // The poplar's crown has its own rule, which needs more than this is given.
            Self::RandomSpread { .. } | Self::Poplar { .. } => false,
            Self::Blob { .. } => dx == radius && dz == radius && (random.next_int_bounded(2) == 0 || y == 0),
            Self::Spruce { .. } | Self::Pine { .. } => dx == radius && dz == radius && radius > 0,
            Self::MegaJungle { .. } | Self::MegaPine { .. } => dx + dz >= 7 || dx * dx + dz * dz > radius * radius,
            Self::Bush { .. } => dx == radius && dz == radius && random.next_int_bounded(2) == 0,
            Self::Acacia { .. } => {
                if y == 0 {
                    (dx > 1 || dz > 1) && dx != 0 && dz != 0
                } else {
                    dx == radius && dz == radius && radius > 0
                }
            }
            Self::Fancy { .. } => ((dx as f32 + 0.5) * (dx as f32 + 0.5) + (dz as f32 + 0.5) * (dz as f32 + 0.5)) > (radius * radius) as f32,
        }
    }
}

/// What a tree has placed so far, in the order the game places it.
struct Placement<'a> {
    region: &'a mut Region,
    ctx: &'a Ctx,
    trunks: Vec<Pos>,
    foliage: Vec<Pos>,
    foliage_set: HashSet<Pos>,
    decorations: Vec<Pos>,
    roots: Vec<Pos>,
}

impl Placement<'_> {
    fn valid_tree_pos(&self, (x, y, z): Pos) -> bool {
        let id = self.region.get(x, y, z);
        id == AIR || self.ctx.replaceable_by_trees.contains(self.ctx.name(id))
    }

    fn is_log(&self, (x, y, z): Pos) -> bool {
        self.ctx.logs.contains(self.ctx.name(self.region.get(x, y, z)))
    }

    fn is_free(&self, pos: Pos) -> bool {
        self.valid_tree_pos(pos) || self.is_log(pos)
    }

    fn is_vine(&self, (x, y, z): Pos) -> bool {
        self.ctx.name(self.region.get(x, y, z)) == "vine"
    }

    fn set_trunk(&mut self, pos: Pos, block: u16) {
        self.trunks.push(pos);
        self.region.set(pos.0, pos.1, pos.2, block);
    }

    fn set_leaf(&mut self, pos: Pos, block: u16) {
        self.foliage.push(pos);
        self.foliage_set.insert(pos);
        self.region.set(pos.0, pos.1, pos.2, block);
    }

    fn try_place_leaf(&mut self, tree: &Tree, pos: Pos) -> bool {
        if !self.valid_tree_pos(pos) {
            return false;
        }
        let water = self.ctx.name(self.region.get(pos.0, pos.1, pos.2)) == "water";
        self.set_leaf(pos, tree.leaves.state(7, water));
        true
    }

    /// Like `try_place_leaf`, for trees whose leaves are picked by weight each time.
    fn try_place_leaf_picked(&mut self, tree: &Tree, random: &mut Wg, pos: Pos) -> bool {
        if tree.mixed_leaves.is_empty() {
            return self.try_place_leaf(tree, pos);
        }
        if !self.valid_tree_pos(pos) {
            return false;
        }
        let total: u32 = tree.mixed_leaves.iter().map(|l| l.1).sum();
        let mut pick = random.next_int_bounded(total as i32);
        let mut chosen = tree.mixed_leaves[0].0;
        for (leaves, weight) in &tree.mixed_leaves {
            pick -= *weight as i32;
            if pick < 0 {
                chosen = *leaves;
                break;
            }
        }
        let water = self.ctx.name(self.region.get(pos.0, pos.1, pos.2)) == "water";
        self.set_leaf(pos, chosen.state(7, water));
        true
    }

    fn leaves_row(&mut self, tree: &Tree, random: &mut Wg, origin: Pos, radius: i32, y: i32, double_trunk: bool) {
        let extra = i32::from(double_trunk);
        for dx in -radius..=radius + extra {
            for dz in -radius..=radius + extra {
                let (min_dx, min_dz) = if double_trunk { (dx.abs().min((dx - 1).abs()), dz.abs().min((dz - 1).abs())) } else { (dx.abs(), dz.abs()) };
                let corner = matches!(tree.foliage, Foliage::DarkOak { .. }) && y == 0 && double_trunk && (dx == -radius || dx >= radius) && (dz == -radius || dz >= radius);
                if corner || tree.foliage.skip(random, min_dx, y, min_dz, radius, double_trunk) {
                    continue;
                }
                self.try_place_leaf(tree, (origin.0 + dx, origin.1 + y, origin.2 + dz));
            }
        }
    }

    /// A row of leaves with leaves hanging below some of the edge ones.
    fn leaves_row_hanging(&mut self, tree: &Tree, random: &mut Wg, origin: Pos, radius: i32, y: i32, double: bool, chance: f32, extension_chance: f32) {
        self.leaves_row(tree, random, origin, radius, y, double);
        let extra = i32::from(double);
        let log_pos = (origin.0, origin.1 - 1, origin.2);
        // Along each edge, the way the game walks them: north, east, south, west.
        for (along, to_edge) in [((0, -1), (1, 0)), ((1, 0), (0, 1)), ((0, 1), (-1, 0)), ((-1, 0), (0, -1))] {
            let offset_to_edge = if to_edge.0 + to_edge.1 > 0 { radius + extra } else { radius };
            let mut pos = (origin.0 + to_edge.0 * offset_to_edge - along.0 * radius, origin.1 + y - 1, origin.2 + to_edge.1 * offset_to_edge - along.1 * radius);
            for _ in -radius..radius + extra {
                let above = self.foliage_set.contains(&(pos.0, pos.1 + 1, pos.2));
                if above && self.try_extension(tree, random, chance, log_pos, pos) {
                    let lower = (pos.0, pos.1 - 1, pos.2);
                    self.try_extension(tree, random, extension_chance, log_pos, lower);
                }
                pos = (pos.0 + along.0, pos.1, pos.2 + along.1);
            }
        }
    }

    fn try_extension(&mut self, tree: &Tree, random: &mut Wg, chance: f32, log_pos: Pos, pos: Pos) -> bool {
        if (pos.0 - log_pos.0).abs() + (pos.1 - log_pos.1).abs() + (pos.2 - log_pos.2).abs() >= 7 {
            return false;
        }
        if random.next_float() > chance {
            return false;
        }
        self.try_place_leaf(tree, pos)
    }

    fn max_free_height(&self, tree: &Tree, max_tree_height: i32, at: Pos) -> i32 {
        for y in 0..=max_tree_height + 1 {
            let r = if y < tree.size.limit {
                tree.size.lower
            } else if y >= max_tree_height - tree.size.upper_limit {
                tree.size.upper
            } else {
                tree.size.middle
            };
            for x in -r..=r {
                for z in -r..=r {
                    let pos = (at.0 + x, at.1 + y, at.2 + z);
                    let free = self.is_free(pos) || tree.upwards.as_ref().is_some_and(|u| u.through.contains(self.ctx.name(self.region.get(pos.0, pos.1, pos.2))));
                    if !(free && (tree.ignore_vines || !self.is_vine(pos))) {
                        return y - 2;
                    }
                }
            }
        }
        max_tree_height
    }
}

/// The game's `TreeFeature.place` for a straight-trunked tree.
pub(super) fn place_tree(tree: &Tree, region: &mut Region, random: &mut Wg, origin: Pos, ctx: &Ctx) -> bool {
    let tree_height = tree.base_height + random.next_int_bounded(tree.rand_a + 1) + random.next_int_bounded(tree.rand_b + 1);
    let foliage_height = tree.foliage.height(random, tree_height);
    let trunk_height = tree_height - foliage_height;
    let leaf_radius = tree.foliage.radius(random, trunk_height);
    // Trees on roots start their trunk some way above the ground.
    let trunk_origin = match &tree.roots {
        Some(roots) => (origin.0, origin.1 + roots.offset.sample(random), origin.2),
        None => origin,
    };
    let (min_y, max_y) = (origin.1.min(trunk_origin.1), origin.1.max(trunk_origin.1) + tree_height + 1);
    if min_y < MIN_Y + 1 || max_y > MAX_GEN_Y + 1 {
        return false;
    }
    let mut p = Placement { region, ctx, trunks: Vec::new(), foliage: Vec::new(), foliage_set: HashSet::new(), decorations: Vec::new(), roots: Vec::new() };
    let clipped = p.max_free_height(tree, tree_height, trunk_origin);
    if clipped < tree_height && tree.size.min_clipped.is_none_or(|min| clipped < min) {
        return false;
    }
    // The trunk: soil under it, then the logs; each trunk ends in one or more
    // places where leaves are made.
    let below_spots: &[(i32, i32)] = if matches!(tree.trunk, Trunk::MegaJungle | Trunk::DarkOak | Trunk::Giant) { &[(0, 0), (1, 0), (0, 1), (1, 1)] } else { &[(0, 0)] };
    if let Some(roots) = &tree.roots {
        if !place_roots(roots, &mut p, random, origin, trunk_origin) {
            return false;
        }
    }
    let soil = if tree.trunk == Trunk::Upwards { None } else { tree.soil };
    if let Some(dirt) = soil {
        for &(dx, dz) in below_spots {
            let below = (origin.0 + dx, origin.1 - 1, origin.2 + dz);
            let current = p.region.get(below.0, below.1, below.2);
            if tree.soil_always || !p.ctx.cannot_replace_below.contains(p.ctx.name(current)) {
                p.set_trunk(below, dirt);
            }
        }
    }
    let attachments: Vec<(Pos, i32, bool)> = if tree.trunk == Trunk::Fancy {
        fancy_trunk(tree, &mut p, random, clipped, origin).into_iter().map(|pos| (pos, 0, false)).collect()
    } else if tree.trunk == Trunk::Forking {
        forking_trunk(tree, &mut p, random, clipped, origin).into_iter().map(|(pos, offset)| (pos, offset, false)).collect()
    } else if tree.trunk == Trunk::Cherry {
        cherry_trunk(tree, &mut p, random, clipped, origin)
    } else if tree.trunk == Trunk::Upwards {
        upwards_trunk(tree, &mut p, random, clipped, trunk_origin)
    } else if tree.trunk == Trunk::Bending {
        bending_trunk(tree, &mut p, random, clipped, origin)
    } else if tree.trunk == Trunk::Poplar {
        poplar_trunk(tree, &mut p, random, clipped, origin)
    } else if tree.trunk == Trunk::Giant {
        for hh in 0..clipped {
            let spots: &[(i32, i32)] = if hh < clipped - 1 { &[(0, 0), (1, 0), (1, 1), (0, 1)] } else { &[(0, 0)] };
            for &(dx, dz) in spots {
                let pos = (origin.0 + dx, origin.1 + hh, origin.2 + dz);
                if p.is_free(pos) && p.valid_tree_pos(pos) {
                    p.set_trunk(pos, tree.log[0]);
                }
            }
        }
        vec![((origin.0, origin.1 + clipped, origin.2), 0, true)]
    } else if tree.trunk == Trunk::DarkOak {
        dark_oak_trunk(tree, &mut p, random, clipped, origin)
    } else if tree.trunk == Trunk::MegaJungle {
        mega_jungle_trunk(tree, &mut p, random, clipped, origin)
    } else {
        for y in 0..clipped {
            let pos = (origin.0, origin.1 + y, origin.2);
            if p.valid_tree_pos(pos) {
                p.set_trunk(pos, tree.log[0]);
            }
        }
        vec![((origin.0, origin.1 + clipped, origin.2), 0, false)]
    };
    // The leaves, around each place the trunk ends.
    for (top, radius_offset, double) in attachments {
        let offset = tree.foliage.offset(random);
        match &tree.foliage {
            Foliage::Blob { .. } => {
                for yo in (offset - foliage_height..=offset).rev() {
                    let radius = (leaf_radius + radius_offset - 1 - yo / 2).max(0);
                    p.leaves_row(tree, random, top, radius, yo, double);
                }
            }
            Foliage::Fancy { .. } => {
                for yo in (offset - foliage_height..=offset).rev() {
                    let radius = leaf_radius + i32::from(!(yo == offset || yo == offset - foliage_height));
                    p.leaves_row(tree, random, top, radius, yo, double);
                }
            }
            Foliage::MegaJungle { .. } => {
                let leaf_height = if double { foliage_height } else { 1 + random.next_int_bounded(2) };
                for yo in (offset - leaf_height..=offset).rev() {
                    let radius = leaf_radius + radius_offset + 1 - yo;
                    p.leaves_row(tree, random, top, radius, yo, double);
                }
            }
            Foliage::Cherry { hanging, hanging_extension, .. } => {
                let at = (top.0, top.1 + offset, top.2);
                let radius = leaf_radius + radius_offset - 1;
                let fh = foliage_height;
                p.leaves_row(tree, random, at, radius - 2, fh - 3, double);
                p.leaves_row(tree, random, at, radius - 1, fh - 4, double);
                for y in (0..=fh - 5).rev() {
                    p.leaves_row(tree, random, at, radius, y, double);
                }
                p.leaves_row_hanging(tree, random, at, radius, -1, double, *hanging, *hanging_extension);
                p.leaves_row_hanging(tree, random, at, radius - 1, -2, double, *hanging, *hanging_extension);
            }
            Foliage::Poplar { side_hole, .. } => poplar_foliage(tree, &mut p, random, (top.0, top.1 + offset, top.2), leaf_radius + radius_offset - 1, foliage_height, *side_hole),
            Foliage::RandomSpread { attempts, .. } => {
                for _ in 0..*attempts {
                    let spread = |random: &mut Wg, bound: i32| {
                        let a = random.next_int_bounded(bound);
                        a - random.next_int_bounded(bound)
                    };
                    let x = spread(random, leaf_radius);
                    let y = spread(random, foliage_height);
                    let z = spread(random, leaf_radius);
                    p.try_place_leaf_picked(tree, random, (top.0 + x, top.1 + y, top.2 + z));
                }
            }
            Foliage::MegaPine { .. } => {
                let mut prev_radius = 0;
                let height_with_offset = foliage_height;
                let mut yy = top.1 - height_with_offset + offset;
                while yy <= top.1 + offset {
                    let yo = top.1 - yy;
                    let smooth = leaf_radius + radius_offset + ((yo as f32 / height_with_offset as f32) * 3.5_f32).floor() as i32;
                    let jagged = if yo > 0 && smooth == prev_radius && (yy & 1) == 0 { smooth + 1 } else { smooth };
                    p.leaves_row(tree, random, (top.0, yy, top.2), jagged, 0, double);
                    prev_radius = smooth;
                    yy += 1;
                }
            }
            Foliage::DarkOak { .. } => {
                let at = (top.0, top.1 + offset, top.2);
                if double {
                    p.leaves_row(tree, random, at, leaf_radius + 2, -1, true);
                    p.leaves_row(tree, random, at, leaf_radius + 3, 0, true);
                    p.leaves_row(tree, random, at, leaf_radius + 2, 1, true);
                    if random.next_boolean() {
                        p.leaves_row(tree, random, at, leaf_radius, 2, true);
                    }
                } else {
                    p.leaves_row(tree, random, at, leaf_radius + 2, -1, false);
                    p.leaves_row(tree, random, at, leaf_radius + 1, 0, false);
                }
            }
            Foliage::Bush { .. } => {
                for yo in (offset - foliage_height..=offset).rev() {
                    let radius = leaf_radius + radius_offset - 1 - yo;
                    p.leaves_row(tree, random, top, radius, yo, double);
                }
            }
            Foliage::Acacia { .. } => {
                let at = (top.0, top.1 + offset, top.2);
                p.leaves_row(tree, random, at, leaf_radius + radius_offset, -1 - foliage_height, false);
                p.leaves_row(tree, random, at, leaf_radius - 1, -foliage_height, false);
                p.leaves_row(tree, random, at, leaf_radius + radius_offset - 1, 0, false);
            }
            Foliage::Spruce { .. } => {
                let mut radius = random.next_int_bounded(2);
                let (mut max_radius, mut min_radius) = (1, 0);
                for yo in (-foliage_height..=offset).rev() {
                    p.leaves_row(tree, random, top, radius, yo, double);
                    if radius >= max_radius {
                        radius = min_radius;
                        min_radius = 1;
                        max_radius = (max_radius + 1).min(leaf_radius + radius_offset);
                    } else {
                        radius += 1;
                    }
                }
            }
            Foliage::Pine { .. } => {
                let mut radius = 0;
                for yo in (offset - foliage_height..=offset).rev() {
                    p.leaves_row(tree, random, top, radius, yo, double);
                    if radius >= 1 && yo == offset - foliage_height + 1 {
                        radius -= 1;
                    } else if radius < leaf_radius + radius_offset {
                        radius += 1;
                    }
                }
            }
        }
    }
    if p.trunks.is_empty() && p.foliage.is_empty() {
        return false;
    }
    for decorator in &tree.decorators {
        match decorator {
            Decor::AlterGround { tag, block } => alter_ground(&mut p, random, tag, *block),
            Decor::PlaceOnGround { tries, radius, height, states, total } => place_on_ground(&mut p, random, *tries, *radius, *height, states, *total),
            Decor::Beehive(probability) => beehive(tree, &mut p, random, *probability),
            Decor::Cocoa(probability) => cocoa(tree, &mut p, random, *probability),
            Decor::TrunkVine => trunk_vine(tree, &mut p, random),
            Decor::LeaveVine(probability) => leave_vine(tree, &mut p, random, *probability),
            Decor::PaleMoss { ground, trunk, leaves, patch, hanging } => pale_moss(&mut p, random, (*ground, *trunk, *leaves), patch, *hanging),
            Decor::ShelfMushroom(probability, states) => {
                let logs = sorted_logs(&p);
                let ctx = p.ctx;
                let placed = shelf_mushrooms(p.region, ctx, random, &logs, *probability, states);
                p.decorations.extend(placed);
            }
            Decor::CreakingHeart(probability, heart) => creaking_heart(&mut p, random, *probability, *heart),
            Decor::AttachedToLeaves { probability, radius_xz, radius_y, empty, directions, source } => attached_to_leaves(&mut p, random, *probability, (*radius_xz, *radius_y), *empty, directions, source),
        }
    }
    let (filled, min, max) = update_leaves(&mut p);
    update_shape_at_edge(tree, &mut p, &filled, min, max);
    true
}

/// The game's `updateShapeAtEdge` after a tree: every face between a block of the
/// tree and one beside it lets both blocks re-check what holds them up. For
/// the blocks trees make, only vines react: one with nothing to hang on goes.
fn update_shape_at_edge(tree: &Tree, p: &mut Placement<'_>, filled: &HashSet<Pos>, min: Pos, max: Pos) {
    let size = (max.0 - min.0 + 1, max.1 - min.1 + 1, max.2 - min.2 + 1);
    let is_full = |x: i32, y: i32, z: i32| filled.contains(&(min.0 + x, min.1 + y, min.2 + z));
    // The faces in the game's order: along z, then along y, then along x.
    let (mut pass_z, mut pass_y, mut pass_x): (Vec<_>, Vec<_>, Vec<_>) = (Vec::new(), Vec::new(), Vec::new());
    for x in 0..size.0 {
        for y in 0..size.1 {
            let mut last = false;
            for z in 0..=size.2 {
                let full = z != size.2 && is_full(x, y, z);
                if !last && full {
                    pass_z.push(((0, 0, -1), (x, y, z)));
                }
                if last && !full {
                    pass_z.push(((0, 0, 1), (x, y, z - 1)));
                }
                last = full;
            }
        }
    }
    for z in 0..size.2 {
        for x in 0..size.0 {
            let mut last = false;
            for y in 0..=size.1 {
                let full = y != size.1 && is_full(x, y, z);
                if !last && full {
                    pass_y.push(((0, -1, 0), (x, y, z)));
                }
                if last && !full {
                    pass_y.push(((0, 1, 0), (x, y - 1, z)));
                }
                last = full;
            }
        }
    }
    for y in 0..size.1 {
        for z in 0..size.2 {
            let mut last = false;
            for x in 0..=size.0 {
                let full = x != size.0 && is_full(x, y, z);
                if !last && full {
                    pass_x.push(((-1, 0, 0), (x, y, z)));
                }
                if last && !full {
                    pass_x.push(((1, 0, 0), (x - 1, y, z)));
                }
                last = full;
            }
        }
    }
    let mut faces = pass_z;
    faces.append(&mut pass_y);
    faces.append(&mut pass_x);
    for (direction, (x, y, z)) in faces {
        let pos = (min.0 + x, min.1 + y, min.2 + z);
        let neighbor = (pos.0 + direction.0, pos.1 + direction.1, pos.2 + direction.2);
        let state = p.region.get(pos.0, pos.1, pos.2);
        let neighbor_state = p.region.get(neighbor.0, neighbor.1, neighbor.2);
        let new = vine_update(tree, p, pos, state, direction).or_else(|| double_plant_update(p, pos, state, direction, neighbor_state)).or_else(|| held_update(p, pos, state, direction));
        if let Some(new) = new {
            if new != state {
                p.region.set(pos.0, pos.1, pos.2, new);
            }
        }
        let neighbor_state = p.region.get(neighbor.0, neighbor.1, neighbor.2);
        let opposite = (-direction.0, -direction.1, -direction.2);
        let state_now = p.region.get(pos.0, pos.1, pos.2);
        let new = vine_update(tree, p, neighbor, neighbor_state, opposite).or_else(|| double_plant_update(p, neighbor, neighbor_state, opposite, state_now)).or_else(|| held_update(p, neighbor, neighbor_state, opposite));
        if let Some(new) = new {
            if new != neighbor_state {
                p.region.set(neighbor.0, neighbor.1, neighbor.2, new);
            }
        }
    }
}

/// `updateShape` for carpets (gone with nothing under them) and hanging
/// mangrove propagules (gone without mangrove leaves above).
fn held_update(p: &Placement<'_>, pos: Pos, state: u16, direction: (i32, i32, i32)) -> Option<u16> {
    let name = p.ctx.names.get(usize::from(state))?;
    let base = base_name(name);
    if base == "pale_moss_carpet" {
        return p.ctx.carpet.reshaped(state, p.region, p.ctx, pos);
    }
    if base.ends_with("_carpet") {
        return (p.region.get(pos.0, pos.1 - 1, pos.2) == AIR).then_some(AIR);
    }
    if base == "mangrove_propagule" && name.contains("hanging=true") && direction == (0, 1, 0) {
        let above = p.ctx.name(p.region.get(pos.0, pos.1 + 1, pos.2));
        return (above != "mangrove_leaves").then_some(AIR);
    }
    None
}

/// The game's `BendingTrunkPlacer` (azalea): straight up, then leaning over to one side.
fn bending_trunk(tree: &Tree, p: &mut Placement<'_>, random: &mut Wg, tree_height: i32, origin: Pos) -> Vec<(Pos, i32, bool)> {
    const SIDES: [(i32, i32); 4] = [(0, -1), (1, 0), (0, 1), (-1, 0)];
    let Some((bend, min_for_leaves)) = &tree.bending else { return Vec::new() };
    let dir = SIDES[random.next_int_bounded(4) as usize];
    let log_height = tree_height - 1;
    let mut pos = origin;
    let mut points = Vec::new();
    for i in 0..=log_height {
        if i + 1 >= log_height + random.next_int_bounded(2) {
            pos = (pos.0 + dir.0, pos.1, pos.2 + dir.1);
        }
        if p.valid_tree_pos(pos) {
            p.set_trunk(pos, tree.log[0]);
        }
        if i >= *min_for_leaves {
            points.push((pos, 0, false));
        }
        pos.1 += 1;
    }
    for _ in 0..=bend.sample(random) {
        if p.valid_tree_pos(pos) {
            p.set_trunk(pos, tree.log[0]);
        }
        points.push((pos, 0, false));
        pos = (pos.0 + dir.0, pos.1, pos.2 + dir.1);
    }
    points
}

/// Every shelf mushroom, by `age * 4 + facing` (north, east, south, west).
fn shelf_states(palette: &mut Palette) -> [u16; 8] {
    std::array::from_fn(|i| palette.id(&format!("shelf_mushroom[age={},facing={}]", i / 4, ["north", "east", "south", "west"][i % 4])))
}

/// The game's `ShelfMushroomDecorator`, for a standing trunk or a fallen log. Returns where mushrooms went.
fn shelf_mushrooms(region: &mut Region, ctx: &Ctx, random: &mut Wg, logs: &[Pos], probability: f32, states: &[u16; 8]) -> Vec<Pos> {
    const SIDES: [(i32, i32); 4] = [(0, -1), (1, 0), (0, 1), (-1, 0)];
    let mut placed = Vec::new();
    if random.next_float() >= probability {
        return placed;
    }
    let (Some(first), Some(last)) = (logs.first(), logs.last()) else { return placed };
    let is_shelf = |region: &Region, pos: Pos| ctx.name(region.get(pos.0, pos.1, pos.2)) == "shelf_mushroom";
    // A mushroom goes where the block can be replaced and there is no water at or beside it.
    let free = |region: &Region, pos: Pos| {
        let here = region.get(pos.0, pos.1, pos.2);
        let water = |p: Pos| ctx.name(region.get(p.0, p.1, p.2)) == "water";
        (here == AIR || ctx.replaceable.contains(ctx.name(here))) && !(water(pos) || water((pos.0 + 1, pos.1, pos.2)) || water((pos.0 - 1, pos.1, pos.2)) || water((pos.0, pos.1, pos.2 - 1)) || water((pos.0, pos.1, pos.2 + 1)))
    };
    let beside_shelf = |region: &Region, pos: Pos| SIDES.iter().any(|(dx, dz)| is_shelf(region, (pos.0 + dx, pos.1, pos.2 + dz)));
    if first.1 == last.1 {
        // A fallen log: mushrooms on its two long sides, never next to one another.
        let facings: [usize; 2] = if first.0 != last.0 { [0, 2] } else { [1, 3] };
        for &log in logs {
            for facing in facings {
                if random.next_float() > 0.25 {
                    continue;
                }
                let spot = (log.0 + SIDES[facing].0, log.1, log.2 + SIDES[facing].1);
                if !free(region, spot) || beside_shelf(region, spot) || beside_shelf(region, log) {
                    continue;
                }
                let age = random.next_int_bounded(2) as usize;
                region.set(spot.0, spot.1, spot.2, states[age * 4 + facing]);
                placed.push(spot);
            }
        }
    } else {
        // A standing tree: on two neighbouring sides, between one and four blocks up, never one right above another.
        let side = random.next_int_bounded(4) as usize;
        let base = first.1;
        'logs: for &log in logs {
            if !(1..=4).contains(&(log.1 - base)) {
                continue;
            }
            for facing in [side, (side + 1) % 4] {
                if random.next_float() > 0.25 {
                    continue;
                }
                let spot = (log.0 + SIDES[facing].0, log.1, log.2 + SIDES[facing].1);
                if !free(region, spot) || is_shelf(region, (spot.0, spot.1 - 1, spot.2)) {
                    continue;
                }
                let age = random.next_int_bounded(2) as usize;
                region.set(spot.0, spot.1, spot.2, states[age * 4 + facing]);
                placed.push(spot);
                continue 'logs;
            }
        }
    }
    placed
}

/// The game's `PoplarTrunkPlacer`: a straight trunk with a ring of short branches where the crown begins.
fn poplar_trunk(tree: &Tree, p: &mut Placement<'_>, random: &mut Wg, tree_height: i32, origin: Pos) -> Vec<(Pos, i32, bool)> {
    let Some((branches, above)) = &tree.poplar else { return Vec::new() };
    let up_to_branches = tree_height - above.sample(random);
    for y in 0..tree_height {
        let pos = (origin.0, origin.1 + y, origin.2);
        if p.valid_tree_pos(pos) {
            p.set_trunk(pos, tree.log[0]);
        }
        // The game shuffles all six directions at every log, and keeps the four level ones.
        let mut all: [(i32, i32, i32); 6] = [(0, -1, 0), (0, 1, 0), (0, 0, -1), (0, 0, 1), (-1, 0, 0), (1, 0, 0)];
        super::growth::shuffle(&mut all, random);
        if up_to_branches - 1 != y {
            continue;
        }
        let level: Vec<(i32, i32, i32)> = all.into_iter().filter(|d| d.1 == 0).collect();
        for dir in level.iter().take(branches.sample(random).max(0) as usize) {
            let side = (pos.0 + dir.0, pos.1, pos.2 + dir.2);
            if p.valid_tree_pos(side) {
                p.set_trunk(side, if dir.0 != 0 { tree.log[1] } else { tree.log[2] });
            }
        }
    }
    vec![((origin.0, origin.1 + up_to_branches, origin.2), 0, false)]
}

/// The game's `PoplarFoliagePlacer`: rows shaped like a diamond with two corners cut short.
fn poplar_foliage(tree: &Tree, p: &mut Placement<'_>, random: &mut Wg, at: Pos, radius: i32, height: i32, side_hole: f32) {
    let flip = random.next_boolean();
    let partial = |y: i32| height - 1 == y || height - 2 == y;
    // How much is cut off the corner a block is in.
    let cut = |dx: i32, dz: i32, radius: i32, y: i32| {
        let small = if flip { dx > 0 && dz > 0 || dz < 0 && dx < 0 } else { dx > 0 && dz < 0 || dz > 0 && dx < 0 };
        if small { radius - 1 } else if partial(y) { radius + 1 } else { radius }
    };
    let row = |p: &mut Placement<'_>, random: &mut Wg, radius: i32, y: i32| {
        for dx in -radius..=radius {
            for dz in -radius..=radius {
                let (ax, az) = (dx.abs(), dz.abs());
                if partial(y) && (ax == radius || az == radius) {
                    continue;
                }
                let extra = i32::from(random.next_float() <= side_hole);
                if ax + az > radius * 2 - (cut(dx, dz, radius, y) + extra) {
                    continue;
                }
                p.try_place_leaf(tree, (at.0 + dx, at.1 + y, at.2 + dz));
            }
        }
    };
    row(p, random, radius - 2, height - 1);
    row(p, random, radius - 1, height - 2);
    row(p, random, radius - 1, height - 3);
    for y in (1..=height - 4).rev() {
        row(p, random, radius, y);
    }
    // In the widest row, the leaves four or more in from the tip along each axis become branches.
    let y = height - 4;
    let plain_leaf = tree.leaves.state(7, false);
    for dx in -radius..=radius {
        for dz in -radius..=radius {
            let (ax, az) = (dx.abs(), dz.abs());
            let inside = ax + az <= radius * 2 - (cut(dx, dz, radius, y) + 2);
            if !inside || (az != 0 || radius - ax < 4) && (ax != 0 || radius - az < 4) {
                continue;
            }
            let pos = (at.0 + dx, at.1 + y, at.2 + dz);
            if p.region.get(pos.0, pos.1, pos.2) == plain_leaf {
                p.set_leaf(pos, if az == 0 { tree.log[1] } else { tree.log[2] });
            }
        }
    }
    row(p, random, radius - 1, 0);
    row(p, random, (radius - 2).clamp(1, 2), -1);
}

/// The game's `PaleMossDecorator`.
fn pale_moss(p: &mut Placement<'_>, random: &mut Wg, (ground, trunk, leaves): (f32, f32, f32), patch: &super::moss::Patch, hanging: [u16; 2]) {
    let logs = sorted_logs(p);
    let mut shuffled = logs.clone();
    super::growth::shuffle(&mut shuffled, random);
    // The lowest log, the first of them in the shuffled order.
    let Some(&origin) = shuffled.iter().min_by_key(|pos| pos.1) else { return };
    if random.next_float() < ground {
        let ctx = p.ctx;
        // The pale moss patch grows single blocks only.
        super::moss::place_patch(patch, p.region, random, (origin.0, origin.1 + 1, origin.2), ctx, &mut |inner, region, random, at| match &inner.feature {
            super::Feature::Simple(block) => super::place_simple_block(block, region, random, at, ctx),
            _ => false,
        });
    }
    let hang = |p: &mut Placement<'_>, random: &mut Wg, from: Pos, chance: f32| {
        let mut pos = (from.0, from.1 - 1, from.2);
        if !(random.next_float() < chance && p.is_air(pos)) {
            return;
        }
        // A strand grows down while there is room and the toss says so, and ends in a tip.
        while p.is_air((pos.0, pos.1 - 1, pos.2)) && random.next_float() >= 0.5 {
            p.set_decoration(pos, hanging[0]);
            pos.1 -= 1;
        }
        p.set_decoration(pos, hanging[1]);
    };
    for log in logs {
        hang(p, random, log, trunk);
    }
    for leaf in sorted_leaves(p) {
        hang(p, random, leaf, leaves);
    }
}

/// The game's `CreakingHeartDecorator`.
fn creaking_heart(p: &mut Placement<'_>, random: &mut Wg, probability: f32, heart: u16) {
    let mut logs = sorted_logs(p);
    if logs.is_empty() || random.next_float() >= probability {
        return;
    }
    super::growth::shuffle(&mut logs, random);
    let enclosed = logs.into_iter().find(|pos| [(0, -1, 0), (0, 1, 0), (0, 0, -1), (0, 0, 1), (-1, 0, 0), (1, 0, 0)].iter().all(|d| p.is_log((pos.0 + d.0, pos.1 + d.1, pos.2 + d.2))));
    if let Some(pos) = enclosed {
        p.set_decoration(pos, heart);
    }
}

/// The game's `MangroveRootPlacer`: a root down each side of the trunk's
/// foot, stepping outwards and down until it reaches something solid.
fn place_roots(roots: &Roots, p: &mut Placement<'_>, random: &mut Wg, origin: Pos, trunk_origin: Pos) -> bool {
    let can_place = |p: &Placement<'_>, pos: Pos| p.valid_tree_pos(pos) || roots.through.contains(p.ctx.name(p.region.get(pos.0, pos.1, pos.2)));
    let mut positions = Vec::new();
    for y in origin.1..trunk_origin.1 {
        if !can_place(p, (origin.0, y, origin.2)) {
            return false;
        }
    }
    positions.push((trunk_origin.0, trunk_origin.1 - 1, trunk_origin.2));
    for dir in [(0, -1), (1, 0), (0, 1), (-1, 0)] {
        let pos = (trunk_origin.0 + dir.0, trunk_origin.1, trunk_origin.2 + dir.1);
        let mut found = Vec::new();
        if !simulate_roots(roots, p, random, pos, dir, trunk_origin, &mut found, 0) {
            return false;
        }
        positions.append(&mut found);
        positions.push(pos);
    }
    for pos in positions {
        let here = p.region.get(pos.0, pos.1, pos.2);
        if roots.muddy_in.contains(p.ctx.name(here)) {
            p.set_root(pos, roots.muddy);
            continue;
        }
        if !can_place(p, pos) {
            continue;
        }
        let wet = p.has_water(pos);
        p.set_root(pos, roots.root[usize::from(wet)]);
        if let Some((block, chance)) = roots.above {
            let above = (pos.0, pos.1 + 1, pos.2);
            if random.next_float() < chance && p.is_air(above) {
                p.set_root(above, block);
            }
        }
    }
    true
}

#[allow(clippy::too_many_arguments)]
fn simulate_roots(roots: &Roots, p: &Placement<'_>, random: &mut Wg, root_pos: Pos, dir: (i32, i32), root_origin: Pos, found: &mut Vec<Pos>, layer: i32) -> bool {
    if layer == roots.max_length || found.len() as i32 > roots.max_length {
        return false;
    }
    let below = (root_pos.0, root_pos.1 - 1, root_pos.2);
    let next_to = (root_pos.0 + dir.0, root_pos.1, root_pos.2 + dir.1);
    let width = (root_pos.0 - root_origin.0).abs() + (root_pos.1 - root_origin.1).abs() + (root_pos.2 - root_origin.2).abs();
    let potential: Vec<Pos> = if width > roots.max_width - 3 && width <= roots.max_width {
        if random.next_float() < roots.skew { vec![below, (next_to.0, next_to.1 - 1, next_to.2)] } else { vec![below] }
    } else if width > roots.max_width || random.next_float() < roots.skew {
        vec![below]
    } else if random.next_boolean() {
        vec![next_to]
    } else {
        vec![below]
    };
    for pos in potential {
        if !(p.valid_tree_pos(pos) || roots.through.contains(p.ctx.name(p.region.get(pos.0, pos.1, pos.2)))) {
            continue;
        }
        found.push(pos);
        if !simulate_roots(roots, p, random, pos, dir, root_origin, found, layer + 1) {
            return false;
        }
    }
    true
}

/// The game's `UpwardsBranchingTrunkPlacer` (mangroves): a straight trunk
/// with branches that climb away from it.
fn upwards_trunk(tree: &Tree, p: &mut Placement<'_>, random: &mut Wg, tree_height: i32, origin: Pos) -> Vec<(Pos, i32, bool)> {
    const SIDES: [(i32, i32); 4] = [(0, -1), (1, 0), (0, 1), (-1, 0)];
    let Some(up) = &tree.upwards else { return Vec::new() };
    fn place_log(tree: &Tree, up: &Upwards, p: &mut Placement<'_>, pos: Pos) -> bool {
        if p.valid_tree_pos(pos) || up.through.contains(p.ctx.name(p.region.get(pos.0, pos.1, pos.2))) {
            p.set_trunk(pos, tree.log[0]);
            true
        } else {
            false
        }
    }
    let mut attachments = Vec::new();
    for height_pos in 0..tree_height {
        let current = origin.1 + height_pos;
        if place_log(tree, up, p, (origin.0, current, origin.2)) && height_pos < tree_height - 1 && random.next_float() < up.probability {
            let dir = SIDES[random.next_int_bounded(4) as usize];
            let branch_len = up.length.sample(random);
            let branch_pos = (branch_len - up.length.sample(random) - 1).max(0);
            let mut steps = up.steps.sample(random);
            let mut height_along = current + branch_pos;
            let (mut x, mut z) = (origin.0, origin.2);
            let mut index = branch_pos;
            while index < tree_height && steps > 0 {
                if index >= 1 {
                    let placement = current + index;
                    height_along = placement;
                    x += dir.0;
                    z += dir.1;
                    if place_log(tree, up, p, (x, placement, z)) {
                        height_along += 1;
                    }
                    attachments.push(((x, placement, z), 0, false));
                }
                index += 1;
                steps -= 1;
            }
            if height_along - current > 1 {
                attachments.push(((x, height_along, z), 0, false));
                attachments.push(((x, height_along - 2, z), 0, false));
            }
        }
        if height_pos == tree_height - 1 {
            attachments.push(((origin.0, current + 1, origin.2), 0, false));
        }
    }
    attachments
}

/// The game's `AttachedToLeavesDecorator`: hangs a block on some leaves,
/// keeping them apart from each other.
fn attached_to_leaves(p: &mut Placement<'_>, random: &mut Wg, probability: f32, radius: (i32, i32), empty: i32, directions: &[(i32, i32, i32)], source: &super::StateSource) {
    let mut leaves = sorted_leaves(p);
    for i in (2..=leaves.len()).rev() {
        let to = random.next_int_bounded(i as i32) as usize;
        leaves.swap(i - 1, to);
    }
    let mut taken: HashSet<Pos> = HashSet::new();
    for leaf in leaves {
        let dir = directions[random.next_int_bounded(directions.len() as i32) as usize];
        let spot = (leaf.0 + dir.0, leaf.1 + dir.1, leaf.2 + dir.2);
        if taken.contains(&spot) || random.next_float() >= probability {
            continue;
        }
        if !(1..=empty).all(|i| p.is_air((leaf.0 + dir.0 * i, leaf.1 + dir.1 * i, leaf.2 + dir.2 * i))) {
            continue;
        }
        for x in -radius.0..=radius.0 {
            for y in -radius.1..=radius.1 {
                for z in -radius.0..=radius.0 {
                    taken.insert((spot.0 + x, spot.1 + y, spot.2 + z));
                }
            }
        }
        let block = source.get(random);
        p.set_decoration(spot, block);
    }
}

/// `DoublePlantBlock.updateShape`: a tall plant whose other half has gone is gone too.
fn double_plant_update(p: &Placement<'_>, pos: Pos, state: u16, direction: (i32, i32, i32), neighbor: u16) -> Option<u16> {
    let name = p.ctx.names.get(usize::from(state))?;
    let lower = name.contains("half=lower");
    if !lower && !name.contains("half=upper") {
        return None;
    }
    let base = base_name(name);
    if !matches!(base, "tall_grass" | "large_fern" | "sunflower" | "lilac" | "rose_bush" | "peony") {
        return None;
    }
    if direction.0 != 0 || direction.2 != 0 {
        return None;
    }
    let towards_partner = if lower { direction.1 == 1 } else { direction.1 == -1 };
    if towards_partner {
        let other = p.ctx.names.get(usize::from(neighbor))?;
        let partner = base_name(other) == base && other.contains(if lower { "half=upper" } else { "half=lower" });
        return Some(if partner { state } else { AIR });
    }
    if lower && direction.1 == -1 {
        let below = p.region.get(pos.0, pos.1 - 1, pos.2);
        if !p.ctx.supports_vegetation.contains(p.ctx.name(below)) {
            return Some(AIR);
        }
    }
    None
}

/// `VineBlock.updateShape` for a vine with one side: it stays if something holds
/// that side (or the vine above it does), and is gone otherwise.
fn vine_update(tree: &Tree, p: &Placement<'_>, pos: Pos, state: u16, direction: (i32, i32, i32)) -> Option<u16> {
    let side = tree.vines.iter().position(|&v| v == state)?;
    if direction == (0, -1, 0) {
        return Some(state);
    }
    // east, west, south, north: where the vine's face points.
    let (dx, dz) = [(1, 0), (-1, 0), (0, 1), (0, -1)][side];
    let held = p.ctx.flags[usize::from(p.region.get(pos.0 + dx, pos.1, pos.2 + dz))] & super::FLAG_GROUND != 0;
    let above = p.region.get(pos.0, pos.1 + 1, pos.2);
    Some(if held || above == state { state } else { AIR })
}

/// The game's `BeehiveDecorator`: sometimes a bee nest on the side of a log.
fn beehive(tree: &Tree, p: &mut Placement<'_>, random: &mut Wg, probability: f32) {
    // The game sorts logs and leaves by height; the first and last are what it looks at.
    let mut log_set = JavaSet::default();
    for &log in &p.trunks {
        log_set.insert(log);
    }
    let mut logs = log_set.in_order();
    logs.sort_by_key(|pos| pos.1);
    let mut leaf_set = JavaSet::default();
    for &leaf in &p.foliage {
        leaf_set.insert(leaf);
    }
    let mut leaves = leaf_set.in_order();
    leaves.sort_by_key(|pos| pos.1);
    if logs.is_empty() {
        return;
    }
    if random.next_float() >= probability {
        return;
    }
    let hive_y = if let Some(first_leaf) = leaves.first() {
        (first_leaf.1 - 1).max(logs[0].1 + 1)
    } else {
        (logs[0].1 + 1 + random.next_int_bounded(3)).min(logs[logs.len() - 1].1)
    };
    // East, south and west of each log at that height.
    let mut places: Vec<Pos> = logs.iter().filter(|pos| pos.1 == hive_y).flat_map(|&(x, y, z)| [(x + 1, y, z), (x, y, z + 1), (x - 1, y, z)]).collect();
    if places.is_empty() {
        return;
    }
    for i in (2..=places.len()).rev() {
        let swap_to = random.next_int_bounded(i as i32) as usize;
        places.swap(i - 1, swap_to);
    }
    let free = |p: &Placement<'_>, (x, y, z): Pos| p.region.get(x, y, z) == AIR;
    let Some(&hive) = places.iter().find(|&&pos| free(p, pos) && free(p, (pos.0, pos.1, pos.2 + 1))) else { return };
    p.decorations.push(hive);
    p.region.set(hive.0, hive.1, hive.2, tree.bee_nest);
    // The nest is given its bees: 2 or 3, each with a random number.
    let bees = 2 + random.next_int_bounded(2);
    for _ in 0..bees {
        random.next_int_bounded(599);
    }
}

/// The logs the way the game's decorators see them: in the order of its hash
/// set, then by height.
fn sorted_logs(p: &Placement<'_>) -> Vec<Pos> {
    let mut set = JavaSet::default();
    for &log in &p.trunks {
        set.insert(log);
    }
    let mut logs = set.in_order();
    logs.sort_by_key(|pos| pos.1);
    logs
}

fn sorted_leaves(p: &Placement<'_>) -> Vec<Pos> {
    let mut set = JavaSet::default();
    for &leaf in &p.foliage {
        set.insert(leaf);
    }
    let mut leaves = set.in_order();
    leaves.sort_by_key(|pos| pos.1);
    leaves
}

impl Placement<'_> {
    fn is_air(&self, (x, y, z): Pos) -> bool {
        self.region.get(x, y, z) == AIR
    }

    fn set_root(&mut self, pos: Pos, block: u16) {
        self.roots.push(pos);
        self.region.set(pos.0, pos.1, pos.2, block);
    }

    /// Whether there is water in the block at `pos` (water itself, or a block holding water).
    fn has_water(&self, (x, y, z): Pos) -> bool {
        let full = self.ctx.names.get(usize::from(self.region.get(x, y, z))).map_or("", String::as_str);
        matches!(base_name(full), "water" | "seagrass" | "tall_seagrass" | "kelp" | "kelp_plant" | "bubble_column") || full.contains("waterlogged=true")
    }

    fn set_decoration(&mut self, pos: Pos, block: u16) {
        self.decorations.push(pos);
        self.region.set(pos.0, pos.1, pos.2, block);
    }
}

/// `TrunkVineDecorator`: vines on the sides of logs.
fn trunk_vine(tree: &Tree, p: &mut Placement<'_>, random: &mut Wg) {
    for (x, y, z) in sorted_logs(p) {
        for (spot, vine) in [((x - 1, y, z), tree.vines[0]), ((x + 1, y, z), tree.vines[1]), ((x, y, z - 1), tree.vines[2]), ((x, y, z + 1), tree.vines[3])] {
            if random.next_int_bounded(3) > 0 && p.is_air(spot) {
                p.set_decoration(spot, vine);
            }
        }
    }
}

/// `LeaveVineDecorator`: vines hanging from the edges of the crown.
fn leave_vine(tree: &Tree, p: &mut Placement<'_>, random: &mut Wg, probability: f32) {
    for (x, y, z) in sorted_leaves(p) {
        for (spot, vine) in [((x - 1, y, z), tree.vines[0]), ((x + 1, y, z), tree.vines[1]), ((x, y, z - 1), tree.vines[2]), ((x, y, z + 1), tree.vines[3])] {
            if random.next_float() < probability && p.is_air(spot) {
                p.set_decoration(spot, vine);
                let mut below = (spot.0, spot.1 - 1, spot.2);
                let mut left = 4;
                while p.is_air(below) && left > 0 {
                    p.set_decoration(below, vine);
                    below = (below.0, below.1 - 1, below.2);
                    left -= 1;
                }
            }
        }
    }
}

/// `CocoaDecorator`: cocoa pods on the low logs.
fn cocoa(tree: &Tree, p: &mut Placement<'_>, random: &mut Wg, probability: f32) {
    if random.next_float() >= probability {
        return;
    }
    let logs = sorted_logs(p);
    let Some(first) = logs.first() else { return };
    let tree_y = first.1;
    // The four sides in the game's order, each with the block on the opposite side.
    const SIDES: [(i32, i32); 4] = [(0, -1), (1, 0), (0, 1), (-1, 0)];
    for &(x, y, z) in logs.iter().filter(|pos| pos.1 - tree_y <= 2) {
        for (facing, (dx, dz)) in SIDES.iter().enumerate() {
            let spot = (x - dx, y, z - dz);
            if !(random.next_float() <= 0.25) || !p.is_air(spot) {
                continue;
            }
            let age = random.next_int_bounded(3) as usize;
            p.set_decoration(spot, tree.cocoa[age * 4 + facing]);
        }
    }
}

/// The game's `GiantTrunkPlacer` and the branches of `MegaJungleTrunkPlacer`.
fn mega_jungle_trunk(tree: &Tree, p: &mut Placement<'_>, random: &mut Wg, tree_height: i32, origin: Pos) -> Vec<(Pos, i32, bool)> {
    for h in 0..tree_height {
        let spots: &[(i32, i32)] = if h < tree_height - 1 { &[(0, 0), (1, 0), (1, 1), (0, 1)] } else { &[(0, 0)] };
        for &(dx, dz) in spots {
            let pos = (origin.0 + dx, origin.1 + h, origin.2 + dz);
            if p.is_free(pos) && p.valid_tree_pos(pos) {
                p.set_trunk(pos, tree.log[0]);
            }
        }
    }
    let mut attachments = vec![((origin.0, origin.1 + tree_height, origin.2), 0, true)];
    let mut branch_height = tree_height - 2 - random.next_int_bounded(4);
    while branch_height > tree_height / 2 {
        let angle = random.next_float() * (std::f32::consts::PI * 2.0);
        let (mut bx, mut bz) = (0, 0);
        for b in 0..5 {
            bx = (1.5 + crate::carver::cos(f64::from(angle)) * b as f32) as i32;
            bz = (1.5 + crate::carver::sin(f64::from(angle)) * b as f32) as i32;
            let pos = (origin.0 + bx, origin.1 + branch_height - 3 + b / 2, origin.2 + bz);
            if p.valid_tree_pos(pos) {
                p.set_trunk(pos, tree.log[0]);
            }
        }
        attachments.push(((origin.0 + bx, origin.1 + branch_height, origin.2 + bz), -2, false));
        branch_height -= 2 + random.next_int_bounded(4);
    }
    attachments
}

pub(super) use super::javaset::JavaSet;

/// Gives each leaf its distance to the nearest log (the game's `updateLeaves`, as
/// rewritten in 26.4: a breadth-first walk out from the logs, taken from the end of
/// a list), and returns the blocks of the tree with the box round them.
fn update_leaves(p: &mut Placement<'_>) -> (HashSet<Pos>, Pos, Pos) {
    let all: Vec<Pos> = p.roots.iter().chain(&p.trunks).chain(&p.foliage).chain(&p.decorations).copied().collect();
    let (mut min, mut max) = ((i32::MAX, i32::MAX, i32::MAX), (i32::MIN, i32::MIN, i32::MIN));
    for &(x, y, z) in &all {
        min = (min.0.min(x), min.1.min(y), min.2.min(z));
        max = (max.0.max(x), max.1.max(y), max.2.max(z));
    }
    let inside = |(x, y, z): Pos| x >= min.0 && x <= max.0 && y >= min.1 && y <= max.1 && z >= min.2 && z <= max.2;
    let mut filled: HashSet<Pos> = p.decorations.iter().copied().collect();
    filled.extend(p.trunks.iter().copied());
    filled.extend(p.roots.iter().copied());
    // The logs come in the order the game's set of logs iterates in.
    let mut trunk_set = JavaSet::default();
    for &log in &p.trunks {
        trunk_set.insert(log);
    }
    let mut current: Vec<Pos> = trunk_set.in_order();
    let mut next: Vec<Pos> = Vec::new();
    let mut distance = 0usize;
    while !current.is_empty() || !next.is_empty() {
        if current.is_empty() {
            current.append(&mut next);
            distance += 1;
        }
        let Some(pos) = current.pop() else { continue };
        let neighbor_distance = distance + 1;
        for (dx, dy, dz) in [(0, -1, 0), (0, 1, 0), (0, 0, -1), (0, 0, 1), (-1, 0, 0), (1, 0, 0)] {
            let neighbor = (pos.0 + dx, pos.1 + dy, pos.2 + dz);
            if !inside(neighbor) || filled.contains(&neighbor) {
                continue;
            }
            let state = p.region.get(neighbor.0, neighbor.1, neighbor.2);
            let existing = if p.ctx.logs.contains(p.ctx.name(state)) { Some(0) } else { p.ctx.leaf_info.get(&state).map(|&(d, _, _)| d) };
            let Some(existing) = existing else { continue };
            if existing < neighbor_distance {
                continue;
            }
            if let Some(&(_, water, leaves)) = p.ctx.leaf_info.get(&state) {
                p.region.set(neighbor.0, neighbor.1, neighbor.2, leaves.state(neighbor_distance, water));
            }
            filled.insert(neighbor);
            if neighbor_distance + 1 < 7 {
                next.push(neighbor);
            }
        }
    }
    for &leaf in &p.foliage {
        filled.insert(leaf);
    }
    (filled, min, max)
}

/// The game's `ForkingTrunkPlacer` (acacia): a trunk that leans, and often a branch.
fn forking_trunk(tree: &Tree, p: &mut Placement<'_>, random: &mut Wg, tree_height: i32, origin: Pos) -> Vec<(Pos, i32)> {
    const SIDES: [(i32, i32); 4] = [(0, -1), (1, 0), (0, 1), (-1, 0)];
    let mut attachments = Vec::new();
    let lean = random.next_int_bounded(4) as usize;
    let lean_height = tree_height - random.next_int_bounded(4) - 1;
    let mut lean_steps = 3 - random.next_int_bounded(3);
    let (mut tx, mut tz) = (origin.0, origin.2);
    let mut end_y: Option<i32> = None;
    for yo in 0..tree_height {
        let yy = origin.1 + yo;
        if yo >= lean_height && lean_steps > 0 {
            tx += SIDES[lean].0;
            tz += SIDES[lean].1;
            lean_steps -= 1;
        }
        if p.valid_tree_pos((tx, yy, tz)) {
            p.set_trunk((tx, yy, tz), tree.log[0]);
            end_y = Some(yy + 1);
        }
    }
    if let Some(y) = end_y {
        attachments.push(((tx, y, tz), 1));
    }
    let (mut tx, mut tz) = (origin.0, origin.2);
    let branch = random.next_int_bounded(4) as usize;
    if branch != lean {
        let branch_pos = lean_height - random.next_int_bounded(2) - 1;
        let mut branch_steps = 1 + random.next_int_bounded(3);
        let mut end_y: Option<i32> = None;
        let mut yo = branch_pos;
        while yo < tree_height && branch_steps > 0 {
            if yo >= 1 {
                let yy = origin.1 + yo;
                tx += SIDES[branch].0;
                tz += SIDES[branch].1;
                if p.valid_tree_pos((tx, yy, tz)) {
                    p.set_trunk((tx, yy, tz), tree.log[0]);
                    end_y = Some(yy + 1);
                }
            }
            yo += 1;
            branch_steps -= 1;
        }
        if let Some(y) = end_y {
            attachments.push(((tx, y, tz), 0));
        }
    }
    attachments
}

// --- the big oak's trunk -----------------------------------------------------------

/// `Mth.floor` for a 32-bit float.
fn floor_f32(v: f32) -> i32 {
    let i = v as i32;
    if v < i as f32 { i - 1 } else { i }
}

/// How wide the big oak's crown is at a height.
fn tree_shape(height: i32, y: i32) -> f32 {
    if (y as f32) < (height as f32) * 0.3 {
        return -1.0;
    }
    let radius = height as f32 / 2.0;
    let adjacent = radius - y as f32;
    let mut distance = ((radius * radius - adjacent * adjacent) as f64).sqrt() as f32;
    if adjacent == 0.0 {
        distance = radius;
    } else if adjacent.abs() >= radius {
        return 0.0;
    }
    distance * 0.5
}

/// A line of logs (or, with `place` off, a check that the way is free).
fn make_limb(tree: &Tree, p: &mut Placement<'_>, start: Pos, end: Pos, place: bool) -> bool {
    if !place && start == end {
        return true;
    }
    let delta = (end.0 - start.0, end.1 - start.1, end.2 - start.2);
    let steps = delta.0.abs().max(delta.1.abs().max(delta.2.abs()));
    let (dx, dy, dz) = (delta.0 as f32 / steps as f32, delta.1 as f32 / steps as f32, delta.2 as f32 / steps as f32);
    for i in 0..=steps {
        let pos = (start.0 + floor_f32(0.5 + i as f32 * dx), start.1 + floor_f32(0.5 + i as f32 * dy), start.2 + floor_f32(0.5 + i as f32 * dz));
        if place {
            if p.valid_tree_pos(pos) {
                let (xd, zd) = ((pos.0 - start.0).abs(), (pos.2 - start.2).abs());
                let most = xd.max(zd);
                let axis = if most > 0 { if xd == most { 1 } else { 2 } } else { 0 };
                p.set_trunk(pos, tree.log[axis]);
            }
        } else if !p.is_free(pos) {
            return false;
        }
    }
    true
}

/// The game's `FancyTrunkPlacer`: a trunk with branches ending in clumps of leaves.
fn fancy_trunk(tree: &Tree, p: &mut Placement<'_>, random: &mut Wg, tree_height: i32, origin: Pos) -> Vec<Pos> {
    let height = tree_height + 2;
    let trunk_height = (f64::from(height) * 0.618).floor() as i32;
    let clusters = ((1.382 + (f64::from(height) / 13.0).powi(2)).floor() as i32).min(1);
    let trunk_top = origin.1 + trunk_height;
    // Where leaves go, and the height of the branch under each.
    // (The first clump is at the height the branch loop starts from, not at the trunk's top.)
    let mut coords: Vec<(Pos, i32)> = vec![((origin.0, origin.1 + height - 5, origin.2), trunk_top)];
    for relative_y in (0..=height - 5).rev() {
        let shape = tree_shape(height, relative_y);
        if shape < 0.0 {
            continue;
        }
        for _ in 0..clusters {
            let radius = f64::from(shape) * (f64::from(random.next_float()) + 0.328);
            let angle = f64::from(random.next_float() * 2.0) * std::f64::consts::PI;
            let x = radius * angle.sin() + 0.5;
            let z = radius * angle.cos() + 0.5;
            let check_start = (origin.0 + x.floor() as i32, origin.1 + relative_y - 1, origin.2 + z.floor() as i32);
            let check_end = (check_start.0, check_start.1 + 5, check_start.2);
            if !make_limb(tree, p, check_start, check_end, false) {
                continue;
            }
            let (dx, dz) = (origin.0 - check_start.0, origin.2 - check_start.2);
            let branch_height = f64::from(check_start.1) - f64::from(dx * dx + dz * dz).sqrt() * 0.381;
            let branch_top = if branch_height > f64::from(trunk_top) { trunk_top } else { branch_height as i32 };
            let base = (origin.0, branch_top, origin.2);
            if !make_limb(tree, p, base, check_start, false) {
                continue;
            }
            coords.push((check_start, base.1));
        }
    }
    make_limb(tree, p, origin, (origin.0, origin.1 + trunk_height, origin.2), true);
    let long_enough = |local_y: i32| f64::from(local_y) >= f64::from(height) * 0.2;
    for &(end, branch_base) in &coords {
        let base = (origin.0, branch_base, origin.2);
        if base == end || !long_enough(branch_base - origin.1) {
            continue;
        }
        make_limb(tree, p, base, end, true);
    }
    coords.iter().filter(|(_, branch_base)| long_enough(branch_base - origin.1)).map(|(pos, _)| *pos).collect()
}

// --- fallen trees ---------------------------------------------------------------

/// The chance of a mushroom on a fallen log, the mushrooms with their weights, and whether they are picked by weight.
type LogMushrooms = (f32, Vec<(u16, u32)>, bool);

#[derive(Debug)]
pub(super) struct Fallen {
    /// The log standing upright, and lying along the x and z axes.
    log: [u16; 3],
    length: IntProvider,
    trunk_vine: bool,
    /// `(probability, mushrooms with weights, whether they are picked by weight)` for the logs.
    mushrooms: Option<LogMushrooms>,
    /// Shelf mushrooms on the log's sides.
    shelf: Option<(f32, [u16; 8])>,
    vines: [u16; 4],
}

pub(super) fn parse_fallen(config: &Value, palette: &mut Palette) -> Option<Fallen> {
    let log_spec = config["trunk_provider"].clone();
    let name = super::block_name(&log_spec)?.to_owned();
    let log = [palette.id(&format!("{name}[axis=y]")), palette.id(&format!("{name}[axis=x]")), palette.id(&format!("{name}[axis=z]"))];
    let mut trunk_vine = false;
    for decorator in config["stump_decorators"].as_array()? {
        match type_of(decorator) {
            "trunk_vine" => trunk_vine = true,
            _ => return None,
        }
    }
    let (mut mushrooms, mut shelf) = (None, None);
    for decorator in config["log_decorators"].as_array()? {
        match type_of(decorator) {
            "shelf_mushroom" => shelf = Some((decorator["probability"].as_f64()? as f32, shelf_states(palette))),
            "attached_to_logs" if decorator["directions"].as_array()?.iter().all(|d| d == "up") => {
                let provider = &decorator["block_provider"];
                let (entries, weighted) = if type_of(provider) == "weighted" {
                    (provider["entries"].as_array()?.iter().map(|e| Some((palette.id(&super::state_spec(&e["data"])?), e["weight"].as_u64()? as u32))).collect::<Option<Vec<_>>>()?, true)
                } else {
                    (vec![(palette.id(&super::state_spec(provider)?), 1)], false)
                };
                mushrooms = Some((decorator["probability"].as_f64()? as f32, entries, weighted));
            }
            _ => return None,
        }
    }
    let vine = |dir: &str, palette: &mut Palette| {
        let flags: Vec<String> = ["east", "north", "south", "up", "west"].iter().map(|d| format!("{d}={}", *d == dir)).collect();
        palette.id(&format!("vine[{}]", flags.join(",")))
    };
    let vines = [vine("east", palette), vine("west", palette), vine("south", palette), vine("north", palette)];
    Some(Fallen { log, length: IntProvider::parse(&config["log_length"])?, trunk_vine, mushrooms, shelf, vines })
}

/// Java's `HashSet` order for block positions: by bucket of the hash table,
/// then by when each was added (the order the game's decorators see logs in).
fn hash_set_order(positions: &[Pos]) -> Vec<Pos> {
    let mut size = 16usize;
    while positions.len() * 4 > size * 3 {
        size *= 2;
    }
    let bucket = |&(x, y, z): &Pos| {
        let hash = y.wrapping_add(z.wrapping_mul(31)).wrapping_mul(31).wrapping_add(x);
        let spread = hash ^ ((hash as u32) >> 16) as i32;
        (spread as u32 as usize) & (size - 1)
    };
    let mut ordered: Vec<(usize, usize, Pos)> = positions.iter().enumerate().map(|(i, p)| (bucket(p), i, *p)).collect();
    ordered.sort_by_key(|&(b, i, _)| (b, i));
    ordered.into_iter().map(|(_, _, p)| p).collect()
}

/// The game's `FallenTreeFeature`: a stump, and a log lying beside it.
pub(super) fn place_fallen(tree: &Fallen, region: &mut Region, random: &mut Wg, origin: Pos, ctx: &Ctx) -> bool {
    let valid = |region: &Region, (x, y, z): Pos| {
        let id = region.get(x, y, z);
        id == AIR || ctx.replaceable_by_trees.contains(ctx.name(id))
    };
    let over_solid = |region: &Region, (x, y, z): Pos| ctx.flags[usize::from(region.get(x, y - 1, z))] & super::FLAG_GROUND != 0;
    // The stump.
    region.set(origin.0, origin.1, origin.2, tree.log[0]);
    if tree.trunk_vine {
        let (x, y, z) = origin;
        for (spot, vine) in [((x - 1, y, z), tree.vines[0]), ((x + 1, y, z), tree.vines[1]), ((x, y, z - 1), tree.vines[2]), ((x, y, z + 1), tree.vines[3])] {
            if random.next_int_bounded(3) > 0 && region.get(spot.0, spot.1, spot.2) == AIR {
                region.set(spot.0, spot.1, spot.2, vine);
            }
        }
    }
    // The log: a random side, a bit away from the stump.
    let (dx, dz) = [(0, -1), (1, 0), (0, 1), (-1, 0)][random.next_int_bounded(4) as usize];
    let length = tree.length.sample(random) - 2;
    let away = 2 + random.next_int_bounded(2);
    let mut start = (origin.0 + dx * away, origin.1 + 1, origin.2 + dz * away);
    for _ in 0..6 {
        if valid(region, start) && over_solid(region, start) {
            break;
        }
        start.1 -= 1;
    }
    // Is there room for the whole log, with at most two gaps under it?
    let mut gap = 0;
    let mut at = start;
    for _ in 0..length {
        if !valid(region, at) {
            return true;
        }
        if over_solid(region, at) {
            gap = 0;
        } else {
            gap += 1;
            if gap > 2 {
                return true;
            }
        }
        at = (at.0 + dx, at.1, at.2 + dz);
    }
    let axis_log = if dx != 0 { tree.log[1] } else { tree.log[2] };
    let mut logs = Vec::new();
    let mut at = start;
    for _ in 0..length {
        region.set(at.0, at.1, at.2, axis_log);
        logs.push(at);
        at = (at.0 + dx, at.1, at.2 + dz);
    }
    if let Some((probability, mushrooms, weighted)) = &tree.mushrooms {
        let mut list = hash_set_order(&logs);
        list.sort_by_key(|pos| pos.1);
        for i in (2..=list.len()).rev() {
            let swap_to = random.next_int_bounded(i as i32) as usize;
            list.swap(i - 1, swap_to);
        }
        for pos in list {
            // Util.getRandom over the single direction "up" still draws a number.
            random.next_int_bounded(1);
            let above = (pos.0, pos.1 + 1, pos.2);
            if random.next_float() <= *probability && region.get(above.0, above.1, above.2) == AIR {
                let total: u32 = mushrooms.iter().map(|m| m.1).sum();
                // A single block is not picked, so nothing is drawn for it.
                let mut pick = if *weighted { random.next_int_bounded(total as i32) } else { 0 };
                let chosen = mushrooms.iter().find(|m| {
                    pick -= m.1 as i32;
                    pick < 0
                });
                if let Some(&(block, _)) = chosen {
                    region.set(above.0, above.1, above.2, block);
                }
            }
        }
    }
    if let Some((probability, states)) = &tree.shelf {
        let mut list = hash_set_order(&logs);
        list.sort_by_key(|pos| pos.1);
        shelf_mushrooms(region, ctx, random, &list, *probability, states);
    }
    true
}

#[allow(dead_code)]
const _: (i32, i32) = (HEIGHT, 0);
#[allow(dead_code)]
fn _unused(_: &Data) -> &str {
    base_name("")
}

/// The game's `DarkOakTrunkPlacer`: a 2 by 2 trunk that may lean near the top,
/// with short branches hanging from the crown.
fn dark_oak_trunk(tree: &Tree, p: &mut Placement<'_>, random: &mut Wg, tree_height: i32, origin: Pos) -> Vec<(Pos, i32, bool)> {
    const SIDES: [(i32, i32); 4] = [(0, -1), (1, 0), (0, 1), (-1, 0)];
    let mut attachments = Vec::new();
    let (x, y, z) = origin;
    let lean = SIDES[random.next_int_bounded(4) as usize];
    let lean_height = tree_height - random.next_int_bounded(4);
    let mut lean_steps = 2 - random.next_int_bounded(3);
    let (mut tx, mut tz) = (x, z);
    let end_y = y + tree_height - 1;
    for dy in 0..tree_height {
        if dy >= lean_height && lean_steps > 0 {
            tx += lean.0;
            tz += lean.1;
            lean_steps -= 1;
        }
        let yy = y + dy;
        let air_or_leaves = {
            let id = p.region.get(tx, yy, tz);
            id == AIR || p.ctx.leaves.contains(p.ctx.name(id))
        };
        if !air_or_leaves {
            continue;
        }
        for (dx, dz) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
            let pos = (tx + dx, yy, tz + dz);
            if p.valid_tree_pos(pos) {
                p.set_trunk(pos, tree.log[0]);
            }
        }
    }
    attachments.push(((tx, end_y, tz), 0, true));
    for ox in -1..=2 {
        for oz in -1..=2 {
            if (0..=1).contains(&ox) && (0..=1).contains(&oz) || random.next_int_bounded(3) > 0 {
                continue;
            }
            let length = random.next_int_bounded(3) + 2;
            for branch_y in 0..length {
                let pos = (x + ox, end_y - branch_y - 1, z + oz);
                if p.valid_tree_pos(pos) {
                    p.set_trunk(pos, tree.log[0]);
                }
            }
            attachments.push(((x + ox, end_y, z + oz), 0, false));
        }
    }
    attachments
}

/// The game's `PlaceOnGroundDecorator`: tries a number of random spots around the
/// lowest logs, and puts a block on the ground where the air above is open to the sky.
fn place_on_ground(p: &mut Placement<'_>, random: &mut Wg, tries: i32, radius: i32, height: i32, states: &[(u16, u32)], total: u32) {
    let logs = sorted_logs(p);
    let Some(&first) = logs.first() else { return };
    let min_y = first.1;
    let (mut min_x, mut max_x, mut min_z, mut max_z) = (first.0, first.0, first.2, first.2);
    for pos in logs.iter().filter(|pos| pos.1 == min_y) {
        min_x = min_x.min(pos.0);
        max_x = max_x.max(pos.0);
        min_z = min_z.min(pos.2);
        max_z = max_z.max(pos.2);
    }
    let (lo_x, hi_x, lo_y, hi_y, lo_z, hi_z) = (min_x - radius, max_x + radius, min_y - height, min_y + height, min_z - radius, max_z + radius);
    for _ in 0..tries {
        let x = random.next_int_bounded(hi_x - lo_x + 1) + lo_x;
        let y = random.next_int_bounded(hi_y - lo_y + 1) + lo_y;
        let z = random.next_int_bounded(hi_z - lo_z + 1) + lo_z;
        let above = (x, y + 1, z);
        let open = {
            let id = p.region.get(above.0, above.1, above.2);
            id == AIR || p.ctx.name(id) == "vine"
        };
        if !open || !solid_render(p.ctx, p.region.get(x, y, z)) {
            continue;
        }
        if p.region.height(super::Heightmap::MotionBlockingNoLeaves, x, z) > above.1 {
            continue;
        }
        let mut pick = random.next_int_bounded(total as i32);
        let mut block = states[0].0;
        for &(id, weight) in states {
            pick -= weight as i32;
            if pick < 0 {
                block = id;
                break;
            }
        }
        p.decorations.push(above);
        p.region.set(above.0, above.1, above.2, block);
    }
}

/// Whether a block is a full, opaque cube (the game's `isSolidRender`), near enough
/// for what grows on the ground.
pub(super) fn solid_render(ctx: &Ctx, id: u16) -> bool {
    let name = base_name(ctx.name(id));
    !(id == AIR
        || matches!(name, "water" | "lava" | "vine" | "snow" | "leaf_litter" | "cocoa" | "bamboo" | "red_mushroom" | "brown_mushroom")
        || name.ends_with("leaves")
        || name.ends_with("sapling")
        || name.contains("glass")
        || name.contains("ice") && name != "packed_ice" && name != "blue_ice"
        || super::plant_named(name).is_some_and(|p| !matches!(p.needs, super::Needs::Nothing)))
}

/// The game's `AlterGroundDecorator`: circles of a different ground (podzol) round the
/// foot of the trunk and a few places further out.
fn alter_ground(p: &mut Placement<'_>, random: &mut Wg, tag: &HashSet<String>, block: u16) {
    let logs = sorted_logs(p);
    let Some(first) = logs.first() else { return };
    let min_y = first.1;
    for &(x, y, z) in logs.iter().filter(|pos| pos.1 == min_y) {
        for (cx, cz) in [(x - 1, z - 1), (x + 2, z - 1), (x - 1, z + 2), (x + 2, z + 2)] {
            place_circle(p, tag, block, (cx, y, cz));
        }
        for _ in 0..5 {
            let placement = random.next_int_bounded(64);
            let (xx, zz) = (placement % 8, placement / 8);
            if xx != 0 && xx != 7 && zz != 0 && zz != 7 {
                continue;
            }
            place_circle(p, tag, block, (x - 3 + xx, y, z - 3 + zz));
        }
    }
}

fn place_circle(p: &mut Placement<'_>, tag: &HashSet<String>, block: u16, (x, y, z): Pos) {
    for xx in -2..=2i32 {
        for zz in -2..=2i32 {
            if xx.abs() == 2 && zz.abs() == 2 {
                continue;
            }
            let (px, pz) = (x + xx, z + zz);
            for dy in (-3..=2).rev() {
                let cursor = (px, y + dy, pz);
                let id = p.region.get(cursor.0, cursor.1, cursor.2);
                if tag.contains(p.ctx.name(id)) {
                    p.decorations.push(cursor);
                    p.region.set(cursor.0, cursor.1, cursor.2, block);
                    break;
                }
                if id != AIR && dy < 0 {
                    break;
                }
            }
        }
    }
}

/// The game's `CherryTrunkPlacer`: a short trunk with one to three crooked branches.
fn cherry_trunk(tree: &Tree, p: &mut Placement<'_>, random: &mut Wg, tree_height: i32, origin: Pos) -> Vec<(Pos, i32, bool)> {
    const SIDES: [(i32, i32); 4] = [(0, -1), (1, 0), (0, 1), (-1, 0)];
    let Some(cherry) = &tree.cherry else { return Vec::new() };
    let (lo, hi) = cherry.start;
    let first = (tree_height - 1 + random.next_int_bounded(hi - lo + 1) + lo).max(0);
    let mut second = (tree_height - 1 + random.next_int_bounded(hi - 1 - lo + 1) + lo).max(0);
    if second >= first {
        second += 1;
    }
    let count = cherry.branch_count.sample(random);
    let middle = count == 3;
    let both = count >= 2;
    let trunk_height = if middle { tree_height } else if both { first.max(second) + 1 } else { first + 1 };
    for y in 0..trunk_height {
        let pos = (origin.0, origin.1 + y, origin.2);
        if p.valid_tree_pos(pos) {
            p.set_trunk(pos, tree.log[0]);
        }
    }
    let mut attachments = Vec::new();
    if middle {
        attachments.push(((origin.0, origin.1 + trunk_height, origin.2), 0, false));
    }
    let direction = SIDES[random.next_int_bounded(4) as usize];
    attachments.push((cherry_branch(tree, cherry, p, random, tree_height, origin, direction, first, first < trunk_height - 1), 0, false));
    if both {
        attachments.push((cherry_branch(tree, cherry, p, random, tree_height, origin, (-direction.0, -direction.1), second, second < trunk_height - 1), 0, false));
    }
    attachments
}

#[allow(clippy::too_many_arguments)]
fn cherry_branch(tree: &Tree, cherry: &CherryTrunk, p: &mut Placement<'_>, random: &mut Wg, tree_height: i32, origin: Pos, direction: (i32, i32), offset: i32, middle_continues: bool) -> Pos {
    let sideways = if direction.0 != 0 { tree.log[1] } else { tree.log[2] };
    let mut log_pos = (origin.0, origin.1 + offset, origin.2);
    let end_offset = tree_height - 1 + cherry.end.sample(random);
    let extend = middle_continues || end_offset < offset;
    let distance_to_trunk = cherry.horizontal_length.sample(random) + i32::from(extend);
    let end = (origin.0 + direction.0 * distance_to_trunk, origin.1 + end_offset, origin.2 + direction.1 * distance_to_trunk);
    for _ in 0..if extend { 2 } else { 1 } {
        log_pos = (log_pos.0 + direction.0, log_pos.1, log_pos.2 + direction.1);
        if p.valid_tree_pos(log_pos) {
            p.set_trunk(log_pos, sideways);
        }
    }
    let vertical = if end.1 > log_pos.1 { 1 } else { -1 };
    loop {
        let distance = (log_pos.0 - end.0).abs() + (log_pos.1 - end.1).abs() + (log_pos.2 - end.2).abs();
        if distance == 0 {
            break;
        }
        let chance = (end.1 - log_pos.1).abs() as f32 / distance as f32;
        let grow_vertically = random.next_float() < chance;
        if grow_vertically {
            log_pos.1 += vertical;
        } else {
            log_pos = (log_pos.0 + direction.0, log_pos.1, log_pos.2 + direction.1);
        }
        if p.valid_tree_pos(log_pos) {
            p.set_trunk(log_pos, if grow_vertically { tree.log[0] } else { sideways });
        }
    }
    (end.0, end.1 + 1, end.2)
}
