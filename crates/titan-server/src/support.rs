//! What holds blocks up: which blocks need something beside them, and what becomes of them
//! when that goes. Whatever changes a block, those round it are looked at again: a torch falls
//! off, a vine lets go of one side, scaffolding too far out comes down.

use std::sync::{Mutex, OnceLock};

use crate::fluid::Fluid;
use crate::state::Shared;
use crate::world::WorldBlocks;

type Pos = (i32, i32, i32);

const DOWN: Pos = (0, -1, 0);
const UP: Pos = (0, 1, 0);
const ROUND: [Pos; 6] = [DOWN, UP, (0, 0, -1), (0, 0, 1), (-1, 0, 0), (1, 0, 0)];
const SIDES: [(&str, Pos); 4] = [("north", (0, 0, -1)), ("south", (0, 0, 1)), ("west", (-1, 0, 0)), ("east", (1, 0, 0))];
/// The most blocks one look round may take away.
const MOST: usize = 4096;
/// How far scaffolding reaches from what it stands on.
const REACH: u8 = 7;

/// What the game says of a block's sides, a bit each: the first six are whole sides (in the
/// order of `ROUND`), then these.
const MIDDLE_UP: u16 = 64;
const MIDDLE_DOWN: u16 = 128;
const EDGE_UP: u16 = 256;
const SOLID: u16 = 512;
const TOPPED: u16 = 1024;

fn holds() -> &'static [u16] {
    static HOLDS: OnceLock<Vec<u16>> = OnceLock::new();
    HOLDS.get_or_init(|| {
        let pair = |c: &[u8], i: usize| u16::from_be_bytes([c[i], c[i + 1]]);
        include_bytes!("../data/support.bin").chunks_exact(4).flat_map(|c| std::iter::repeat_n(pair(c, 2), usize::from(pair(c, 0)))).collect()
    })
}

fn has(state: u16, what: u16) -> bool {
    holds().get(usize::from(state)).is_some_and(|h| h & what != 0)
}

/// Whether things can stand on, or hang from, the whole of that side of a block.
pub fn sturdy(state: u16, side: Pos) -> bool {
    ROUND.iter().position(|d| *d == side).is_some_and(|i| has(state, 1 << i))
}

/// Whether what clings can cling to that side.
fn clingable(state: u16, side: Pos) -> bool {
    sturdy(state, side) || state != 0 && crate::physics::face_full(state, side)
}

fn add(a: Pos, b: Pos) -> Pos {
    (a.0 + b.0, a.1 + b.1, a.2 + b.2)
}

fn back(a: Pos) -> Pos {
    (-a.0, -a.1, -a.2)
}

fn way(name: &str) -> Pos {
    match name {
        "up" => UP,
        "down" => DOWN,
        _ => SIDES.iter().find(|s| s.0 == name).map_or((0, 0, -1), |s| s.1),
    }
}

/// How a block is held.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Rule {
    Free,
    /// On a whole side, a rim, the middle, either of the two, something solid, or anything at all.
    Whole,
    Rim,
    Middle,
    Plate,
    Solid,
    Any,
    /// Against the block behind it: a whole side of it, or only a solid block.
    Behind,
    BehindSolid,
    /// From the middle, or the whole, of the block above.
    FromMiddle,
    FromWhole,
    WallHangingSign,
    Lantern,
    Attached,
    Bell,
    Rail,
    Wire,
    Pickle,
    Door,
    /// Its other half lying beside it.
    Bed,
    /// A piston's head, on the piston that put it out.
    Head,
    /// On ground of its own kind, one or two blocks high.
    Ground,
    TallGround,
    SmallDripleaf,
    Dripleaf,
    DripleafStem,
    Propagule,
    Seagrass,
    TallSeagrass,
    Lily,
    Frogspawn,
    CactusFlower,
    Cactus,
    Cane,
    Cocoa,
    ChorusFlower,
    ChorusPlant,
    /// A plant that grows on from its tip, up or down.
    Grows,
    Moss,
    MossCarpet,
    Clings,
    Vine,
    Snow,
    Spike,
    Blossom,
    Scaffolding,
    /// Snowy or not, by what lies on it.
    Snowy,
    /// Back to dirt with something solid on it.
    Trodden,
    /// Joins what is beside it: fences, panes, bars, walls and stairs.
    Joins,
}

fn rule_named(name: &str) -> Rule {
    let ends = |all: &[&str]| all.iter().any(|e| name.ends_with(e));
    match name {
        "repeater" | "comparator" => Rule::Rim,
        "cake" => Rule::Solid,
        "pale_moss_carpet" => Rule::MossCarpet,
        "leaf_litter" => Rule::Whole,
        "brown_mushroom" | "red_mushroom" => Rule::Middle,
        "ladder" | "shelf_mushroom" | "tripwire_hook" | "amethyst_cluster" | "ice_crystal" => Rule::Behind,
        "hanging_roots" => Rule::FromWhole,
        "spore_blossom" => Rule::Blossom,
        "bell" => Rule::Bell,
        "lever" => Rule::Attached,
        "redstone_wire" => Rule::Wire,
        "sea_pickle" => Rule::Pickle,
        "pitcher_crop" | "sunflower" | "lilac" | "rose_bush" | "peony" | "tall_grass" | "large_fern" | "pitcher_plant" => Rule::TallGround,
        "small_dripleaf" => Rule::SmallDripleaf,
        "big_dripleaf" => Rule::Dripleaf,
        "big_dripleaf_stem" => Rule::DripleafStem,
        "mangrove_propagule" => Rule::Propagule,
        "seagrass" => Rule::Seagrass,
        "tall_seagrass" => Rule::TallSeagrass,
        "lily_pad" => Rule::Lily,
        "frogspawn" => Rule::Frogspawn,
        "cactus_flower" => Rule::CactusFlower,
        "cactus" => Rule::Cactus,
        "sugar_cane" => Rule::Cane,
        "cocoa" => Rule::Cocoa,
        "chorus_flower" => Rule::ChorusFlower,
        "chorus_plant" => Rule::ChorusPlant,
        "pale_hanging_moss" => Rule::Moss,
        "glow_lichen" | "resin_clump" | "sculk_vein" => Rule::Clings,
        "vine" => Rule::Vine,
        "snow" => Rule::Snow,
        "pointed_dripstone" | "icicle" | "sulfur_spike" => Rule::Spike,
        "scaffolding" => Rule::Scaffolding,
        "grass_block" | "podzol" | "mycelium" => Rule::Snowy,
        "dirt_path" | "farmland" => Rule::Trodden,
        _ if ends(&["_fence", "_pane", "_bars", "_wall", "_stairs"]) => Rule::Joins,
        _ if growth(name).is_some() => Rule::Grows,
        _ if name.starts_with("potted_") => Rule::Free,
        _ if ends(&["_candle_cake"]) || name == "candle_cake" => Rule::Solid,
        _ if ends(&["_candle"]) || name == "candle" => Rule::Middle,
        _ if ends(&["_carpet"]) => Rule::Any,
        _ if ends(&["_pressure_plate"]) => Rule::Plate,
        _ if ends(&["_rail"]) || name == "rail" => Rule::Rail,
        _ if ends(&["wall_torch", "_coral_wall_fan", "_amethyst_bud"]) => Rule::Behind,
        _ if ends(&["torch"]) => Rule::Middle,
        _ if ends(&["_coral", "_coral_fan"]) => Rule::Whole,
        _ if ends(&["_wall_hanging_sign"]) => Rule::WallHangingSign,
        _ if ends(&["_hanging_sign"]) => Rule::FromMiddle,
        _ if ends(&["_wall_sign", "_wall_banner"]) => Rule::BehindSolid,
        _ if ends(&["_sign", "_banner"]) => Rule::Solid,
        _ if ends(&["_button"]) => Rule::Attached,
        _ if ends(&["_door"]) => Rule::Door,
        _ if ends(&["_bed"]) => Rule::Bed,
        "piston_head" => Rule::Head,
        "lantern" => Rule::Lantern,
        _ if ends(&["_lantern"]) && !matches!(name, "sea_lantern" | "jack_o_lantern") => Rule::Lantern,
        _ if ground_tag(name).is_some() => Rule::Ground,
        _ => Rule::Free,
    }
}

/// The game's tag of the ground a plant grows in.
pub fn ground_tag(plant: &str) -> Option<&'static str> {
    Some(match plant {
        "dead_bush" | "short_dry_grass" | "tall_dry_grass" => "supports_dry_vegetation",
        "wheat" | "carrots" | "potatoes" | "beetroots" | "torchflower_crop" | "pitcher_crop" => "supports_crops",
        "melon_stem" | "attached_melon_stem" => "supports_melon_stem",
        "pumpkin_stem" | "attached_pumpkin_stem" => "supports_pumpkin_stem",
        "nether_wart" => "supports_nether_wart",
        "crimson_fungus" => "supports_crimson_fungus",
        "warped_fungus" => "supports_warped_fungus",
        "crimson_roots" => "supports_crimson_roots",
        "warped_roots" => "supports_warped_roots",
        "nether_sprouts" => "supports_nether_sprouts",
        "azalea" | "flowering_azalea" => "supports_azalea",
        "wither_rose" => "supports_wither_rose",
        "bamboo" | "bamboo_sapling" => "supports_bamboo",
        "sugar_cane" => "supports_sugar_cane",
        "cactus" => "supports_cactus",
        // (Its ground is the log it hangs on.)
        "cocoa" => "supports_cocoa",
        "short_grass" | "fern" | "tall_grass" | "large_fern" | "bush" | "red_shrub" | "firefly_bush" | "sweet_berry_bush" | "dandelion" | "golden_dandelion" | "torchflower" | "poppy" | "blue_orchid" | "allium"
        | "azure_bluet" | "red_tulip" | "orange_tulip" | "white_tulip" | "pink_tulip" | "oxeye_daisy" | "cornflower" | "lily_of_the_valley" | "pink_petals" | "wildflowers" | "open_eyeblossom" | "closed_eyeblossom"
        | "sunflower" | "lilac" | "rose_bush" | "peony" | "pitcher_plant" => "supports_vegetation",
        _ if plant.ends_with("_sapling") && !plant.starts_with("potted_") => "supports_vegetation",
        _ => return None,
    })
}

/// The tip, the stem and the way of a plant that grows on from its tip.
fn growth(name: &str) -> Option<(&'static str, &'static str, Pos)> {
    Some(match name {
        "kelp" | "kelp_plant" => ("kelp", "kelp_plant", UP),
        "twisting_vines" | "twisting_vines_plant" => ("twisting_vines", "twisting_vines_plant", UP),
        "weeping_vines" | "weeping_vines_plant" => ("weeping_vines", "weeping_vines_plant", DOWN),
        "cave_vines" | "cave_vines_plant" => ("cave_vines", "cave_vines_plant", DOWN),
        _ => return None,
    })
}

fn rule(state: u16) -> Rule {
    static RULES: OnceLock<Vec<Rule>> = OnceLock::new();
    let rules = RULES.get_or_init(|| {
        let states = crate::anvil::States::get();
        let mut last: (&str, Rule) = ("", Rule::Free);
        (0..holds().len() as u16)
            .map(|s| {
                let name = states.name(s);
                if name != last.0 {
                    last = (name, rule_named(name));
                }
                last.1
            })
            .collect()
    });
    rules.get(usize::from(state)).copied().unwrap_or(Rule::Free)
}

/// A place whose block is asked about.
struct Spot<'a> {
    shared: &'a Shared,
    blocks: &'a WorldBlocks,
    pos: Pos,
    state: u16,
}

impl<'a> Spot<'a> {
    /// The block that way (where nothing is known, something that holds).
    fn at(&self, d: Pos) -> u16 {
        let p = add(self.pos, d);
        self.shared.world.block_at(p.0, p.1, p.2).unwrap_or(if p.1 < self.shared.limits().0 { 0 } else { 1 })
    }

    fn name(&self, d: Pos) -> &'a str {
        self.blocks.name_of(self.at(d))
    }

    fn on(&self, d: Pos, tag: &str) -> bool {
        crate::script::packs::in_tag("block", tag, self.name(d))
    }

    fn of(&self, state: u16, property: &str) -> &'a str {
        self.blocks.property(state, property).unwrap_or("")
    }

    fn is(&self, property: &str) -> &'a str {
        self.of(self.state, property)
    }

    fn facing(&self) -> Pos {
        way(self.is("facing"))
    }

    /// Whether the block that way shows a whole side to this one.
    fn held(&self, d: Pos) -> bool {
        sturdy(self.at(d), back(d))
    }

    fn middle_below(&self) -> bool {
        has(self.at(DOWN), MIDDLE_UP)
    }

    fn middle_above(&self) -> bool {
        has(self.at(UP), MIDDLE_DOWN) && !self.on(UP, "unstable_bottom_center")
    }

    fn watered(&self, d: Pos) -> bool {
        self.blocks.fluid_of(self.at(d)).is_some_and(|f| f.0 == Fluid::Water)
    }

    fn dry(&self, d: Pos) -> bool {
        self.blocks.fluid_of(self.at(d)).is_none()
    }

    /// The same block that way, its other half.
    fn half(&self, d: Pos, half: &str) -> bool {
        self.name(d) == self.blocks.name_of(self.state) && self.of(self.at(d), "half") == half
    }

    /// Whether the block has what it needs (`BlockState.canSurvive`). `whole` asks for the
    /// other half of a tall one too, which is not there yet while it is being put down.
    fn stands(&self, whole: bool) -> bool {
        let me = self.blocks.name_of(self.state);
        let grounded = || ground_tag(me).is_none_or(|tag| self.on(DOWN, tag));
        // (A young pitcher plant is one block high.)
        let short = || me == "pitcher_crop" && !matches!(self.is("age"), "3" | "4");
        let halves = |ground: &dyn Fn() -> bool| match self.is("half") {
            "upper" => !whole || self.half(DOWN, "lower"),
            _ => ground() && (!whole || short() || self.half(UP, "upper")),
        };
        match rule(self.state) {
            Rule::Free | Rule::Scaffolding | Rule::Snowy | Rule::Trodden | Rule::Joins => true,
            Rule::Whole => self.held(DOWN),
            Rule::Rim => has(self.at(DOWN), EDGE_UP),
            Rule::Middle => self.middle_below(),
            Rule::Plate => has(self.at(DOWN), EDGE_UP | MIDDLE_UP),
            Rule::Solid => has(self.at(DOWN), SOLID),
            Rule::Any => !self.blocks.is_air(self.at(DOWN)),
            Rule::Behind => self.held(back(self.facing())),
            Rule::BehindSolid => has(self.at(back(self.facing())), SOLID),
            Rule::FromMiddle => self.middle_above(),
            Rule::FromWhole => self.held(UP),
            // (Held at either end when it is put up; after that it stays.)
            Rule::WallHangingSign => {
                let f = self.facing();
                let end = |d: Pos| if self.on(d, "wall_hanging_signs") { (way(self.of(self.at(d), "facing")).0 == 0) == (f.0 == 0) } else { self.held(d) };
                whole || end((f.2, 0, -f.0)) || end((-f.2, 0, f.0))
            }
            Rule::Lantern => if self.is("hanging") == "true" { self.middle_above() } else { self.middle_below() },
            Rule::Attached => self.held(match self.is("face") {
                "floor" => DOWN,
                "ceiling" => UP,
                _ => back(self.facing()),
            }),
            Rule::Bell => match self.is("attachment") {
                "ceiling" => self.middle_above(),
                "floor" => self.held(DOWN),
                "single_wall" => self.held(self.facing()),
                _ => true,
            },
            Rule::Rail => {
                let climbs = self.is("shape").strip_prefix("ascending_").map(way);
                has(self.at(DOWN), EDGE_UP) && climbs.is_none_or(|d| !whole || has(self.at(d), EDGE_UP))
            }
            Rule::Wire => self.held(DOWN) || self.name(DOWN) == "hopper",
            Rule::Pickle => has(self.at(DOWN), TOPPED) || self.held(DOWN),
            Rule::Door => halves(&|| self.held(DOWN)),
            Rule::Bed => {
                // The head lies the way the bed faces from its foot.
                let (other, d) = if self.is("part") == "foot" { ("head", self.facing()) } else { ("foot", back(self.facing())) };
                !whole || self.name(d) == me && self.of(self.at(d), "part") == other
            }
            Rule::Head => {
                let behind = back(self.facing());
                self.name(behind) == "moving_piston" && self.of(self.at(behind), "facing") == self.is("facing") || piston_of(self.shared, self.pos, self.state).is_some()
            }
            Rule::Ground => grounded(),
            Rule::TallGround => halves(&grounded),
            Rule::SmallDripleaf => halves(&|| self.on(DOWN, "supports_small_dripleaf") || self.watered((0, 0, 0)) && self.on(DOWN, "supports_vegetation")),
            Rule::Dripleaf => matches!(self.name(DOWN), "big_dripleaf" | "big_dripleaf_stem") || self.on(DOWN, "supports_big_dripleaf"),
            Rule::DripleafStem => (self.name(DOWN) == "big_dripleaf_stem" || self.on(DOWN, "supports_big_dripleaf")) && (!whole || matches!(self.name(UP), "big_dripleaf" | "big_dripleaf_stem")),
            Rule::Propagule => if self.is("hanging") == "true" { self.on(UP, "supports_hanging_mangrove_propagule") } else { self.on(DOWN, "supports_mangrove_propagule") },
            Rule::Seagrass => self.held(DOWN) && !self.on(DOWN, "cannot_support_seagrass"),
            Rule::TallSeagrass => halves(&|| self.held(DOWN) && !self.on(DOWN, "cannot_support_seagrass")),
            Rule::Lily => (self.on(DOWN, "supports_lily_pad") || self.blocks.fluid_of(self.at(DOWN)) == Some((Fluid::Water, 0))) && self.dry((0, 0, 0)),
            Rule::Frogspawn => (self.on(DOWN, "supports_frogspawn") || self.blocks.fluid_of(self.at(DOWN)) == Some((Fluid::Water, 0))) && self.dry((0, 0, 0)),
            Rule::CactusFlower => self.on(DOWN, "support_override_cactus_flower") || self.middle_below(),
            Rule::Cactus => {
                SIDES.iter().all(|s| !has(self.at(s.1), SOLID) && self.blocks.fluid_of(self.at(s.1)).is_none_or(|f| f.0 != Fluid::Lava))
                    && (self.name(DOWN) == "cactus" || grounded())
                    && self.blocks.liquid_of(self.at(UP)).is_none()
            }
            Rule::Cane => {
                let near = |d: Pos| self.watered(add(d, DOWN)) || self.on(add(d, DOWN), "supports_sugar_cane_adjacently");
                self.name(DOWN) == "sugar_cane" || grounded() && SIDES.iter().any(|s| near(s.1))
            }
            Rule::Cocoa => self.on(self.facing(), "supports_cocoa"),
            Rule::ChorusFlower => {
                let beside = |d: Pos| self.name(d) == "chorus_plant";
                beside(DOWN)
                    || self.on(DOWN, "supports_chorus_flower")
                    || self.blocks.is_air(self.at(DOWN)) && SIDES.iter().filter(|s| beside(s.1)).count() == 1 && SIDES.iter().all(|s| beside(s.1) || self.blocks.is_air(self.at(s.1)))
            }
            Rule::ChorusPlant => {
                let holds = |d: Pos| self.name(d) == "chorus_plant" || self.on(d, "supports_chorus_plant");
                let between = !self.blocks.is_air(self.at(UP)) && !self.blocks.is_air(self.at(DOWN));
                // (The first branch found decides.)
                for (_, d) in SIDES.iter().filter(|s| self.name(s.1) == "chorus_plant") {
                    if between {
                        return false;
                    }
                    if holds(add(*d, DOWN)) {
                        return true;
                    }
                }
                holds(DOWN)
            }
            Rule::Grows => growth(me).is_none_or(|(tip, stem, on)| {
                let from = back(on);
                let root = self.name(from);
                !(tip == "kelp" && self.on(from, "cannot_support_kelp")) && (root == tip || root == stem || self.held(from))
            }),
            Rule::Moss => self.name(UP) == me || clingable(self.at(UP), DOWN),
            Rule::MossCarpet => if self.is("bottom") == "false" { self.name(DOWN) == me && self.of(self.at(DOWN), "bottom") != "false" } else { !self.blocks.is_air(self.at(DOWN)) },
            Rule::Clings | Rule::Vine => self.clinging().is_some(),
            Rule::Snow => {
                let below = self.at(DOWN);
                !self.on(DOWN, "cannot_support_snow_layer")
                    && (self.on(DOWN, "support_override_snow_layer") || below != 0 && crate::physics::face_full(below, UP) || self.name(DOWN) == "snow" && self.of(below, "layers") == "8")
            }
            Rule::Spike => {
                let from = if self.is("vertical_direction") == "down" { UP } else { DOWN };
                self.held(from) || self.name(from) == me && self.of(self.at(from), "vertical_direction") == self.is("vertical_direction")
            }
            Rule::Blossom => self.middle_above() && !self.watered((0, 0, 0)),
        }
    }

    /// What is left of something that clings to the sides round it, if it still holds anywhere.
    fn clinging(&self) -> Option<u16> {
        let vine = rule(self.state) == Rule::Vine;
        let above = self.at(UP);
        let mut left = self.state;
        let mut any = false;
        for side in ["up", "down", "north", "south", "west", "east"] {
            if self.is(side) != "true" {
                continue;
            }
            let d = way(side);
            let holds = clingable(self.at(d), back(d)) || vine && d.1 == 0 && self.blocks.name_of(above) == "vine" && self.of(above, side) == "true";
            any |= holds;
            if !holds {
                left = self.blocks.changed(left, &[(side, "false")]);
            }
        }
        any.then_some(left)
    }

    /// Pale moss climbs the walls beside it: high where more of it hangs above.
    fn moss_carpet(&self) -> Option<u16> {
        let bottom = |s: u16| self.of(s, "bottom") != "false";
        let base = bottom(self.state);
        let (above, below) = (self.at(UP), self.at(DOWN));
        let carpet = |s: u16| self.blocks.name_of(s) == "pale_moss_carpet";
        let mut any = base;
        let mut now = self.state;
        for (side, d) in SIDES {
            let mut goes = if !clingable(self.at(d), back(d)) { "none" } else if base { "low" } else { self.is(side) };
            if goes == "low" {
                if carpet(above) && !bottom(above) && self.of(above, side) != "none" {
                    goes = "tall";
                }
                if !base && carpet(below) && self.of(below, side) == "none" {
                    goes = "none";
                }
            }
            any |= goes != "none";
            now = self.blocks.changed(now, &[(side, goes)]);
        }
        any.then_some(now)
    }

    fn snowy(&self) -> u16 {
        self.blocks.changed(self.state, &[("snowy", if self.on(UP, "snow") { "true" } else { "false" })])
    }

    /// Whether a path or farmland has something on it that makes dirt of it.
    fn smothered(&self) -> bool {
        let stays = if self.blocks.name_of(self.state) == "farmland" { self.on(UP, "maintains_farmland") } else { self.name(UP).ends_with("_fence_gate") };
        rule(self.state) == Rule::Trodden && has(self.at(UP), SOLID) && !stays
    }

    /// How many blocks this scaffolding is from one that stands on something.
    fn reach(&self) -> u8 {
        let far = |s: u16| self.of(s, "distance").parse::<u8>().unwrap_or(REACH);
        let below = self.at(DOWN);
        let mut found = REACH;
        if self.blocks.name_of(below) == "scaffolding" {
            found = far(below);
        } else if self.held(DOWN) {
            return 0;
        }
        SIDES.iter().filter(|s| self.name(s.1) == "scaffolding").fold(found, |f, s| f.min(far(self.at(s.1)) + 1)).min(REACH)
    }

    fn scaffolding(&self) -> u16 {
        let far = self.reach();
        let bottom = far > 0 && self.name(DOWN) != "scaffolding";
        self.blocks.changed(self.state, &[("distance", &far.to_string()), ("bottom", if bottom { "true" } else { "false" })])
    }

    /// What the block becomes now that something beside it is another; `None` if it goes.
    fn after(&self) -> Option<u16> {
        let rule = rule(self.state);
        if matches!(rule, Rule::Clings | Rule::Vine) {
            return self.clinging();
        }
        if !self.stands(true) {
            return None;
        }
        let me = self.blocks.name_of(self.state);
        Some(match rule {
            Rule::MossCarpet => self.moss_carpet()?,
            Rule::Moss => self.blocks.changed(self.state, &[("tip", if self.name(DOWN) == me { "false" } else { "true" })]),
            Rule::Scaffolding => self.scaffolding(),
            Rule::Snowy => self.snowy(),
            Rule::Joins => crate::connect::desired(self.blocks, self.state, crate::connect::AROUND.map(|(x, z)| Some(self.at((x, 0, z)))), Some(self.at(UP))),
            Rule::Dripleaf if self.name(UP) == me => {
                let stem = self.blocks.state_of("big_dripleaf_stem").unwrap_or(self.state);
                self.blocks.changed(stem, &[("facing", self.is("facing")), ("waterlogged", self.is("waterlogged"))])
            }
            Rule::Grows => {
                let Some((tip, stem, on)) = growth(me) else { return Some(self.state) };
                let more = [tip, stem].contains(&self.name(on));
                let berries = |s: u16| self.blocks.changed(s, &[("berries", self.is("berries"))]);
                match (me == tip, more) {
                    (true, true) => berries(self.blocks.state_of(stem).unwrap_or(self.state)),
                    (false, false) => berries(self.blocks.state_of(tip).map_or(self.state, |s| self.blocks.changed(s, &[("age", &crate::enchant::chance(25).to_string())]))),
                    _ => self.state,
                }
            }
            Rule::Bell => {
                let f = self.facing();
                match self.is("attachment") {
                    // One between two walls that loses one hangs on the other.
                    "double_wall" => match [f, back(f)].into_iter().find(|d| !self.held(*d)) {
                        Some(lost) => {
                            let on = SIDES.iter().find(|s| s.1 == back(lost)).map_or("north", |s| s.0);
                            self.blocks.changed(self.state, &[("attachment", "single_wall"), ("facing", on)])
                        }
                        None => self.state,
                    },
                    "single_wall" if self.held(back(f)) => self.blocks.changed(self.state, &[("attachment", "double_wall")]),
                    _ => self.state,
                }
            }
            _ => self.state,
        })
    }
}

/// Whether a block may be put at `pos`, as far as what is round it goes.
pub fn may_stand(shared: &Shared, pos: Pos, state: u16) -> bool {
    Spot { shared, blocks: shared.world.blocks(), pos, state }.stands(false)
}

/// A block put at `pos` as what is on it has it: grass snowy, a path or farmland under
/// something solid dirt, pale moss climbing the walls beside it.
pub fn under_what_is(shared: &Shared, pos: Pos, state: u16) -> u16 {
    let spot = Spot { shared, blocks: shared.world.blocks(), pos, state };
    match rule(state) {
        Rule::Snowy => spot.snowy(),
        Rule::Trodden if spot.smothered() => spot.blocks.state_of("dirt").unwrap_or(state),
        Rule::MossCarpet => spot.moss_carpet().unwrap_or(state),
        _ => state,
    }
}

/// Pale moss climbs on from the carpet at `pos` up the walls round the place over it, each side
/// as `takes` says (`MossyCarpetBlock.createTopperWithSideChance`). Whether any did.
pub fn moss_climbs(shared: &Shared, pos: Pos, takes: impl Fn() -> bool) -> bool {
    let blocks = shared.world.blocks();
    let over = add(pos, UP);
    let Some((there, moss)) = shared.world.block_at(over.0, over.1, over.2).zip(blocks.state_of("pale_moss_carpet")) else { return false };
    let mossy = blocks.name_of(there) == "pale_moss_carpet";
    if mossy && blocks.property(there, "bottom") != Some("false") || !mossy && !blocks.is_air(there) && !crate::building::replaceable(blocks.name_of(there)) {
        return false;
    }
    let state = blocks.changed(moss, &[("bottom", "false"), ("north", "low"), ("south", "low"), ("west", "low"), ("east", "low")]);
    let Some(grown) = (Spot { shared, blocks, pos: over, state }).moss_carpet() else { return false };
    let bare: Vec<(&str, &str)> = SIDES.iter().filter(|s| blocks.property(grown, s.0) == Some("none") || !takes()).map(|s| (s.0, "none")).collect();
    let grown = blocks.changed(grown, &bare);
    bare.len() < 4 && grown != there && shared.edit_block(over, grown).is_ok()
}

/// Scaffolding put at `pos`, knowing how far out it is.
pub fn scaffolding(shared: &Shared, pos: Pos, state: u16) -> u16 {
    Spot { shared, blocks: shared.world.blocks(), pos, state }.scaffolding()
}

/// Whether a plant may be planted on a block; true for what is no such plant.
pub fn ground_suits(plant: &str, ground: &str) -> bool {
    matches!(plant, "sugar_cane" | "cactus") && plant == ground || ground_tag(plant).is_none_or(|tag| crate::script::packs::in_tag("block", tag, ground))
}

/// The places to look at again.
#[derive(Default)]
pub struct Loose(Mutex<Vec<Pos>>);

impl Loose {
    fn list(&self) -> std::sync::MutexGuard<'_, Vec<Pos>> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }
}

thread_local! {
    /// Whether this thread changes blocks just as it says, with no thought for those beside them.
    static STRICT: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Changes blocks, and nothing beside them if `strict` (as `/setblock ... strict` has it).
pub fn strictly<T>(strict: bool, work: impl FnOnce() -> T) -> T {
    STRICT.set(strict);
    let done = work();
    STRICT.set(false);
    done
}

/// The piston that put out the head `state` at `pos`, if it is there: where, and as what.
pub fn piston_of(shared: &Shared, pos: Pos, state: u16) -> Option<(Pos, u16)> {
    let blocks = shared.world.blocks();
    let facing = blocks.property(state, "facing").filter(|_| matches!(blocks.name_of(state), "piston_head" | "moving_piston"))?;
    let base = add(pos, back(way(facing)));
    let there = shared.world.block_at_resident(base.0, base.1, base.2)?;
    let kind = if blocks.property(state, "type") == Some("sticky") { "sticky_piston" } else { "piston" };
    let fits = blocks.name_of(there) == kind && blocks.property(there, "extended") == Some("true") && blocks.property(there, "facing") == Some(facing);
    fits.then_some((base, there))
}

/// The block at `pos` is another than it was: those round it that lean on something are looked
/// at soon.
pub fn changed(shared: &Shared, pos: Pos, old: u16, state: u16) {
    if STRICT.get() {
        return;
    }
    let blocks = shared.world.blocks();
    let mut found = [None; 7];
    let own = rule(state);
    // A piston's head that is broken takes the piston with it (one it draws in itself does not).
    if rule(old) == Rule::Head && own != Rule::Head && !crate::redstone::drawing_in()
        && let Some((base, was)) = piston_of(shared, pos, old)
    {
        crate::building::come_loose(shared, base, was);
    }
    if blocks.name_of(old) != blocks.name_of(state) {
        if own == Rule::Rail {
            crate::fitting::rail_laid(shared, pos);
        } else if matches!(blocks.name_of(state), "fire" | "soul_fire") {
            crate::fire::lit(shared, pos, state);
        }
    }
    // (A fence somebody has turned with a debug stick stays as they have it.)
    if matches!(own, Rule::Scaffolding | Rule::Head) || matches!(own, Rule::Snowy | Rule::Trodden | Rule::Joins | Rule::MossCarpet) && blocks.name_of(old) != blocks.name_of(state) {
        found[6] = Some(pos);
    }
    for (slot, d) in found.iter_mut().zip(ROUND) {
        let p = add(pos, d);
        *slot = shared
            .world
            .block_at_resident(p.0, p.1, p.2)
            .filter(|s| {
                *s != 0
                    && match rule(*s) {
                        Rule::Free => false,
                        // (These ask only about what is on them.)
                        Rule::Snowy | Rule::Trodden => d == DOWN,
                        Rule::Joins => d != UP,
                        _ => true,
                    }
            })
            .map(|_| p);
    }
    if found.iter().any(Option::is_some) {
        shared.loose.list().extend(found.into_iter().flatten());
    }
}

/// Looks at every block something changed beside, and at those that changes in turn.
pub fn settle(shared: &Shared) {
    let blocks = shared.world.blocks();
    // Those with something beside them that is not in memory, which are looked at when it is.
    let mut later = Vec::new();
    for _ in 0..MOST {
        let mut now = std::mem::take(&mut *shared.loose.list());
        if now.is_empty() {
            break;
        }
        now.sort_unstable();
        now.dedup();
        for pos in now {
            let Some(state) = shared.world.block_at_resident(pos.0, pos.1, pos.2) else { continue };
            if rule(state) == Rule::Free {
                continue;
            }
            if !shared.land_round(pos, 1) {
                later.push(pos);
                continue;
            }
            let spot = Spot { shared, blocks, pos, state };
            if spot.smothered() {
                crate::farming::back_to_dirt(shared, pos);
                continue;
            }
            match spot.after() {
                // (One hanging from the ceiling falls in one piece: see the gravity.)
                None if crate::gravity::hangs(blocks, state) => crate::gravity::check(shared, pos),
                None => crate::building::come_loose(shared, pos, state),
                Some(new) if rule(state) == Rule::Scaffolding && spot.reach() == REACH => {
                    if spot.is("distance") == "7" {
                        crate::gravity::let_go(shared, pos, new);
                    } else {
                        crate::building::come_loose(shared, pos, state);
                    }
                }
                Some(new) if new != state => {
                    let _ = shared.edit_block(pos, new);
                }
                Some(_) => {}
            }
        }
    }
    if !later.is_empty() {
        shared.loose.list().extend(later);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn put(shared: &Shared, pos: Pos, text: &str) {
        shared.edit_block(pos, shared.world.blocks().parse_state(text).unwrap()).unwrap();
    }

    fn there(shared: &Shared, pos: Pos) -> (&str, u16) {
        let state = shared.world.block_at(pos.0, pos.1, pos.2).unwrap();
        (shared.world.blocks().name_of(state), state)
    }

    #[test]
    fn blocks_fall_off_whatever_took_what_held_them() {
        let shared = crate::mobs::tests::flat_with_a_player();
        let blocks = shared.world.blocks();
        for (x, floor, held, with) in [(0, "stone", "torch", "glass"), (2, "stone", "red_carpet", "oak_leaves"), (4, "farmland", "wheat", "dirt"), (6, "stone", "rail", "oak_slab[type=top]"), (8, "stone", "oak_pressure_plate", "oak_fence")] {
            put(&shared, (x, -40, 0), floor);
            put(&shared, (x, -39, 0), held);
            settle(&shared);
            assert_eq!(there(&shared, (x, -39, 0)).0, held);
            if held != "wheat" {
                put(&shared, (x, -40, 0), with);
                settle(&shared);
                assert_eq!(there(&shared, (x, -39, 0)).0, held, "{held} on {with}");
            }
            put(&shared, (x, -40, 0), "air");
            settle(&shared);
            assert_eq!(there(&shared, (x, -39, 0)).0, "air", "{held}");
        }
        // A torch does not stand on leaves or a bottom slab's middle, and a jack o'lantern anywhere.
        let may = |floor: &str, held: &str| {
            put(&shared, (0, -45, 0), floor);
            may_stand(&shared, (0, -44, 0), blocks.parse_state(held).unwrap())
        };
        assert!(!may("oak_leaves", "torch") && may("stone", "torch") && may("oak_fence", "torch") && !may("oak_slab", "rail"));
        assert!(may("air", "jack_o_lantern") && may("air", "sea_lantern") && may("air", "flower_pot") && !may("air", "lantern"));
        assert!(may("hopper", "redstone_wire") && !may("glass_pane", "redstone_wire"));
        // A door goes whole, whichever half loses its hold.
        put(&shared, (0, -45, 3), "stone");
        put(&shared, (0, -44, 3), "oak_door[half=lower]");
        put(&shared, (0, -43, 3), "oak_door[half=upper]");
        settle(&shared);
        assert_eq!(there(&shared, (0, -43, 3)).0, "oak_door");
        put(&shared, (0, -45, 3), "air");
        settle(&shared);
        assert_eq!((there(&shared, (0, -44, 3)).0, there(&shared, (0, -43, 3)).0), ("air", "air"));
    }

    #[test]
    fn what_hangs_and_climbs_lets_go_side_by_side() {
        let shared = crate::mobs::tests::flat_with_a_player();
        let blocks = shared.world.blocks();
        // A vine on two walls keeps to the one left; the vine under it hangs from it.
        put(&shared, (0, -40, -1), "stone");
        put(&shared, (1, -40, 0), "stone");
        put(&shared, (0, -40, 0), "vine[north=true,east=true]");
        put(&shared, (0, -41, 0), "vine[north=true]");
        settle(&shared);
        put(&shared, (1, -40, 0), "air");
        settle(&shared);
        let vine = there(&shared, (0, -40, 0)).1;
        assert_eq!((blocks.property(vine, "north"), blocks.property(vine, "east")), (Some("true"), Some("false")));
        assert_eq!(there(&shared, (0, -41, 0)).0, "vine");
        put(&shared, (0, -40, -1), "air");
        settle(&shared);
        assert_eq!((there(&shared, (0, -40, 0)).0, there(&shared, (0, -41, 0)).0), ("air", "air"));
        // Pale moss knows its tip, and all of it falls with the leaves... or whatever it hangs from.
        put(&shared, (4, -40, 0), "pale_oak_log");
        for y in [-41, -42] {
            put(&shared, (4, y, 0), "pale_hanging_moss");
        }
        settle(&shared);
        assert_eq!([-41, -42].map(|y| blocks.property(there(&shared, (4, y, 0)).1, "tip").unwrap()), ["false", "true"]);
        put(&shared, (4, -40, 0), "air");
        settle(&shared);
        assert_eq!(there(&shared, (4, -42, 0)).0, "air");
        // The end of a cut vine is its new tip.
        put(&shared, (8, -40, 0), "stone");
        put(&shared, (8, -41, 0), "cave_vines[berries=true]");
        put(&shared, (8, -42, 0), "cave_vines");
        settle(&shared);
        let stem = there(&shared, (8, -41, 0));
        assert_eq!((stem.0, blocks.property(stem.1, "berries")), ("cave_vines_plant", Some("true")));
        put(&shared, (8, -42, 0), "air");
        settle(&shared);
        assert_eq!(there(&shared, (8, -41, 0)).0, "cave_vines");
        // A bell between two walls hangs on the one that stays.
        put(&shared, (12, -40, -1), "stone");
        put(&shared, (12, -40, 1), "stone");
        put(&shared, (12, -40, 0), "bell[attachment=double_wall,facing=north]");
        put(&shared, (12, -40, -1), "air");
        settle(&shared);
        let bell = there(&shared, (12, -40, 0)).1;
        assert_eq!((blocks.property(bell, "attachment"), blocks.property(bell, "facing")), (Some("single_wall"), Some("south")));
        put(&shared, (12, -40, 1), "air");
        settle(&shared);
        assert_eq!(there(&shared, (12, -40, 0)).0, "air");
    }

    #[test]
    fn scaffolding_knows_how_far_it_reaches() {
        let shared = crate::mobs::tests::flat_with_a_player();
        let blocks = shared.world.blocks();
        put(&shared, (0, -40, 0), "stone");
        for x in 0..7 {
            put(&shared, (x, -39, 0), "scaffolding");
            settle(&shared);
        }
        for x in 0..7 {
            let (name, state) = there(&shared, (x, -39, 0));
            assert_eq!((name, blocks.property(state, "distance")), ("scaffolding", Some(x.to_string().as_str())), "{x}");
            assert_eq!(blocks.property(state, "bottom"), Some(if x == 0 { "false" } else { "true" }));
        }
        put(&shared, (0, -40, 0), "air");
        settle(&shared);
        for x in 0..7 {
            assert_eq!(there(&shared, (x, -39, 0)).0, "air", "{x}");
        }
    }

    #[test]
    fn blocks_look_to_what_is_on_and_beside_them_however_it_came() {
        let shared = crate::mobs::tests::flat_with_a_player();
        let blocks = shared.world.blocks();
        let is = |pos: Pos, key: &str| blocks.property(there(&shared, pos).1, key).unwrap_or("").to_owned();
        put(&shared, (0, -40, 0), "grass_block[snowy=false]");
        put(&shared, (0, -39, 0), "snow[layers=1]");
        settle(&shared);
        assert_eq!(is((0, -40, 0), "snowy"), "true");
        put(&shared, (0, -39, 0), "air");
        settle(&shared);
        assert_eq!(is((0, -40, 0), "snowy"), "false");
        // A path under a gate stays; under stone it is dirt. Farmland stays under a melon's stem.
        for (x, ground, over, becomes) in [(2, "dirt_path", "oak_fence_gate", "dirt_path"), (4, "dirt_path", "stone", "dirt"), (6, "farmland", "stone", "dirt"), (8, "farmland", "wheat", "farmland")] {
            put(&shared, (x, -40, 0), ground);
            put(&shared, (x, -39, 0), over);
            settle(&shared);
            assert_eq!(there(&shared, (x, -40, 0)).0, becomes, "{ground} under {over}");
        }
        // Fences join what is put beside them, but not leaves nor gates running along.
        put(&shared, (0, -40, 5), "oak_fence");
        for (at, what) in [((1, -40, 5), "stone"), ((-1, -40, 5), "oak_leaves"), ((0, -40, 6), "oak_fence_gate[facing=north]"), ((0, -40, 4), "oak_fence_gate[facing=east]")] {
            put(&shared, at, what);
        }
        settle(&shared);
        assert_eq!(["east", "west", "south", "north"].map(|s| is((0, -40, 5), s)), ["true", "false", "false", "true"]);
        // What is put strictly is left as it is, and so is what stands beside it.
        strictly(true, || put(&shared, (1, -40, 5), "air"));
        settle(&shared);
        assert_eq!(is((0, -40, 5), "east"), "true");
        // Pale moss climbs the walls round it.
        put(&shared, (0, -40, 9), "stone");
        put(&shared, (0, -39, 9), "pale_moss_carpet");
        for y in [-39, -38] {
            put(&shared, (1, y, 9), "stone");
        }
        settle(&shared);
        assert_eq!(is((0, -39, 9), "east"), "low");
        assert!(moss_climbs(&shared, (0, -39, 9), || true));
        settle(&shared);
        assert_eq!((is((0, -39, 9), "east"), is((0, -38, 9), "east"), is((0, -38, 9), "bottom")), ("tall".to_owned(), "low".to_owned(), "false".to_owned()));
        assert!(!moss_climbs(&shared, (0, -39, 9), || true), "it has");
    }
}
