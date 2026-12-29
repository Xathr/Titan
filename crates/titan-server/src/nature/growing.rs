//! What each block does when a random look falls on it: the `randomTick` of the game's blocks,
//! and what bone meal does to those that take it.

use std::sync::OnceLock;

use super::{Pos, ROUND, advance_sapling, vine_grows};
use crate::anvil::States;
use crate::enchant::chance;
use crate::state::Shared;

/// How weathered a block of copper is: 1 new, 4 oxidized; 0 for what does not weather.
fn weathered(name: &str) -> u8 {
    let copper = |n: &str| n.contains("copper") || n.ends_with("lightning_rod");
    if name.starts_with("waxed_") || !copper(name) {
        return 0;
    }
    match name {
        n if n.starts_with("exposed_") => 2,
        n if n.starts_with("weathered_") => 3,
        n if n.starts_with("oxidized_") => 4,
        "copper_block" => 1,
        n => u8::from(States::get().default_of(&format!("exposed_{n}")).is_some()),
    }
}

/// The next stage of a weathering block.
fn next_stage(name: &str) -> Option<String> {
    match weathered(name) {
        1 if name == "copper_block" => Some("exposed_copper".to_owned()),
        1 => Some(format!("exposed_{name}")),
        2 => Some(name.replacen("exposed_", "weathered_", 1)),
        3 => Some(name.replacen("weathered_", "oxidized_", 1)),
        _ => None,
    }
}

/// The oldest a plant gets, if it is one that ages.
pub fn oldest(name: &str) -> Option<u32> {
    Some(match name {
        "wheat" | "carrots" | "potatoes" | "pumpkin_stem" | "melon_stem" => 7,
        "beetroots" | "nether_wart" | "sweet_berry_bush" => 3,
        "torchflower_crop" | "cocoa" => 2,
        "pitcher_crop" => 4,
        _ => return None,
    })
}

fn grows_on(name: &str) -> Option<(Pos, &'static str, u32)> {
    // Which way the tip of a long plant grows, what it is further back, and its chance in a hundred.
    Some(match name {
        "kelp" => ((0, 1, 0), "kelp_plant", 14),
        "twisting_vines" => ((0, 1, 0), "twisting_vines_plant", 10),
        "weeping_vines" => ((0, -1, 0), "weeping_vines_plant", 10),
        "cave_vines" => ((0, -1, 0), "cave_vines_plant", 10),
        _ => return None,
    })
}

/// Whether a random look at a block in this state can come to anything.
fn lives(states: &States, state: u16) -> bool {
    let name = states.name(state);
    let is = |key: &str, value: &str| states.property(state, key) == Some(value);
    let age = || states.property(state, "age").and_then(|a| a.parse::<u32>().ok()).unwrap_or(0);
    match name {
        "grass_block" | "mycelium" | "crimson_nylium" | "warped_nylium" | "farmland" | "vine" | "lava" | "snow" | "ice" | "brittle_ice" | "icicle" => true,
        "sugar_cane" | "cactus" | "budding_amethyst" | "nether_portal" | "turtle_egg" | "brown_mushroom" | "red_mushroom" | "bamboo_sapling" | "mangrove_propagule" => true,
        "open_eyeblossom" | "closed_eyeblossom" | "potted_open_eyeblossom" | "potted_closed_eyeblossom" => true,
        "bamboo" => is("stage", "0"),
        "chorus_flower" => age() < 5,
        "pitcher_crop" => is("half", "lower") && age() < 4,
        // (It changes once more at its full age: into fruit, or a flower.)
        "pumpkin_stem" | "melon_stem" | "torchflower_crop" => true,
        "redstone_ore" | "deepslate_redstone_ore" => is("lit", "true"),
        "pointed_dripstone" | "sulfur_spike" => is("vertical_direction", "down"),
        "dried_ghast" => is("waterlogged", "true") || !is("hydration", "0"),
        n if n.ends_with("_sapling") => true,
        n if grows_on(n).is_some() => age() < 25,
        n if oldest(n).is_some() => oldest(n).is_some_and(|most| age() < most),
        n => (1..4).contains(&weathered(n)) && !is("half", "upper"),
    }
}

/// A bit for every block state: whether random looks matter to it.
pub fn living_states() -> &'static [u64] {
    static LIVING: OnceLock<Vec<u64>> = OnceLock::new();
    LIVING.get_or_init(|| {
        let states = States::get();
        let mut bits = vec![0u64; usize::from(u16::MAX) / 64 + 1];
        for state in (0..states.count()).filter(|s| lives(states, *s)) {
            bits[usize::from(state) / 64] |= 1 << (state % 64);
        }
        bits
    })
}

/// The land round one block, as the game's code asks about it.
pub(super) struct Here<'a> {
    pub(super) shared: &'a Shared,
}

impl Here<'_> {
    pub(super) fn state(&self, p: Pos) -> Option<u16> {
        self.shared.world.block_at_resident(p.0, p.1, p.2)
    }

    pub(super) fn name(&self, p: Pos) -> &str {
        self.state(p).map_or("", |s| self.shared.world.blocks().name_of(s))
    }

    pub(super) fn empty(&self, p: Pos) -> bool {
        self.state(p).is_some_and(|s| self.shared.world.blocks().is_air(s))
    }

    pub(super) fn tagged(&self, p: Pos, tag: &str) -> bool {
        crate::script::packs::in_tag("block", tag, self.name(p))
    }

    pub(super) fn number(&self, state: u16, key: &str) -> u32 {
        self.shared.world.blocks().property(state, key).and_then(|v| v.parse().ok()).unwrap_or(0)
    }

    pub(super) fn with(&self, state: u16, changes: &[(&str, &str)]) -> u16 {
        self.shared.world.blocks().changed(state, changes)
    }

    pub(super) fn set(&self, p: Pos, state: u16) {
        let _ = self.shared.edit_block(p, state);
    }

    fn age(&self, p: Pos, state: u16, age: u32) {
        self.set(p, self.with(state, &[("age", &age.to_string())]));
    }

    pub(super) fn plain(&self, name: &str) -> u16 {
        self.shared.world.blocks().state_of(name).unwrap_or(0)
    }

    /// The light of the sky and of blocks, once it has been worked out (it is asked for here).
    fn light(&self, p: Pos) -> Option<(u8, u8)> {
        self.shared.mobs.light_ready(self.shared, (p.0 >> 4, p.2 >> 4)).then(|| self.shared.world.light_kept(p.0, p.1, p.2)).flatten()
    }

    /// Whether blocks light a place by more than `least` (10 or more). What could is looked for
    /// first: snow and ice are asked all the time, and next to none of it is by a torch.
    fn lit_by_blocks(&self, p: Pos, least: u8) -> bool {
        let far = 15 - i32::from(least) - 1;
        let blocks = self.shared.world.blocks();
        let near = |d: Pos| d.0.abs() + d.1.abs() + d.2.abs();
        let bright = (-far..=far).flat_map(|x| (-far..=far).flat_map(move |y| (-far..=far).map(move |z| (x, y, z)))).filter(|d| near(*d) <= far).any(|d| self.state(add(p, d)).is_some_and(|s| i32::from(blocks.emission(s)) - near(d) > i32::from(least)));
        bright && self.light(p).is_some_and(|l| l.1 > least)
    }

    /// `getRawBrightness` with nothing taken off for the night.
    fn bright(&self, p: Pos) -> Option<u8> {
        self.light(p).map(|(sky, block)| sky.max(block))
    }

    /// `getMaxLocalRawBrightness`: the sky as dark as it is now.
    fn bright_now(&self, p: Pos) -> Option<u8> {
        let darker = crate::environment::sky_darken(self.shared);
        self.light(p).map(|(sky, block)| sky.saturating_sub(darker).max(block))
    }

    fn event(&self, event: i32, pos: Pos, data: i32) {
        self.shared.players.broadcast_near(crate::players::frame(&titan_protocol::packets::play::LevelEvent { event, pos, data }), pos.0, pos.2);
    }

    /// Whether a block's top is dark however bright it is above it (`getLightDampeningInto`).
    fn smothered(&self, p: Pos) -> bool {
        self.state(up(p)).is_some_and(|s| crate::light::closed_above(self.state(p).unwrap_or(0), s, self.shared.world.blocks().dampening(s)))
    }

    /// Whether grass can stay (`SpreadingSnowyBlock.canStayAlive`).
    fn grass_stays(&self, p: Pos) -> bool {
        let blocks = self.shared.world.blocks();
        let Some(above) = self.state(up(p)) else { return true };
        if blocks.name_of(above) == "snow" && blocks.property(above, "layers") == Some("1") {
            return true;
        }
        let full = blocks.fluid_of(above).is_some_and(|_| blocks.liquid_of(above).is_none() || blocks.property(above, "level") == Some("0"));
        !full && !self.smothered(p)
    }

    /// How well a crop grows where it is (`CropBlock.getGrowthSpeed`).
    fn growth_speed(&self, p: Pos, name: &str) -> f32 {
        let mut speed = 1.0f32;
        for x in -1..=1 {
            for z in -1..=1 {
                let Some(under) = self.state((p.0 + x, p.1 - 1, p.2 + z)) else { continue };
                let good = match self.shared.world.blocks().name_of(under) {
                    "farmland" if self.number(under, "moisture") > 0 => 3.0,
                    "farmland" => 1.0,
                    _ => 0.0,
                };
                speed += if (x, z) == (0, 0) { good } else { good / 4.0 };
            }
        }
        let same = |x: i32, z: i32| self.name((p.0 + x, p.1, p.2 + z)) == name;
        let (across, along) = (same(-1, 0) || same(1, 0), same(0, -1) || same(0, 1));
        if across && along || !(across && along) && [(-1, -1), (1, -1), (1, 1), (-1, 1)].iter().any(|d| same(d.0, d.1)) {
            speed /= 2.0;
        }
        speed
    }

    /// Whether its turn to grow has come, by how well it grows there.
    fn ripens(&self, p: Pos, name: &str) -> bool {
        chance((25.0 / self.growth_speed(p, name)) as u32 + 1) == 0
    }
}

pub(super) fn up(p: Pos) -> Pos {
    (p.0, p.1 + 1, p.2)
}

pub(super) fn down(p: Pos, n: i32) -> Pos {
    (p.0, p.1 - n, p.2)
}

pub(super) fn add(p: Pos, d: Pos) -> Pos {
    (p.0 + d.0, p.1 + d.1, p.2 + d.2)
}

fn near(p: Pos) -> Pos {
    (p.0 + chance(3) as i32 - 1, p.1 + chance(2) as i32 - chance(2) as i32, p.2 + chance(3) as i32 - 1)
}

/// What one look at the block at `pos` does.
pub fn visit(shared: &Shared, pos: Pos, state: u16) {
    let blocks = shared.world.blocks();
    let name = blocks.name_of(state);
    let here = Here { shared };
    let above = up(pos);
    match name {
        "grass_block" | "mycelium" => {
            if !here.grass_stays(pos) {
                return here.set(pos, here.plain("dirt"));
            }
            let spots: Vec<Pos> = (0..4).map(|_| (pos.0 + chance(3) as i32 - 1, pos.1 + chance(5) as i32 - 3, pos.2 + chance(3) as i32 - 1)).filter(|p| here.name(*p) == "dirt" && here.grass_stays(*p)).collect();
            if spots.is_empty() || here.bright_now(above).is_none_or(|l| l < 9) {
                return;
            }
            for p in spots {
                let over = here.state(up(p));
                if here.name(p) == "dirt" && here.grass_stays(p) && !over.is_some_and(|s| crate::fluid::holds_water(blocks, s)) {
                    let snowy = matches!(here.name(up(p)), "snow" | "snow_block" | "powder_snow");
                    here.set(p, here.with(here.plain(name), &[("snowy", if snowy { "true" } else { "false" })]));
                }
            }
        }
        "crimson_nylium" | "warped_nylium" if here.smothered(pos) => here.set(pos, here.plain("netherrack")),
        "farmland" => {
            let moisture = here.number(state, "moisture");
            if crate::farming::water_near(shared, pos) || crate::weather::rain_on(shared, above) {
                if moisture < 7 && !dampens(&here, pos, 7) {
                    here.set(pos, here.with(state, &[("moisture", "7")]));
                }
            } else if moisture > 0 {
                if dampens(&here, pos, moisture - 1) {
                    return;
                }
                here.set(pos, here.with(state, &[("moisture", &(moisture - 1).to_string())]));
            } else if !here.tagged(above, "maintains_farmland") {
                // Dry and with nothing growing on it: back to dirt.
                crate::farming::back_to_dirt(shared, pos);
            }
        }
        "wheat" | "carrots" | "potatoes" | "beetroots" | "torchflower_crop" => {
            if matches!(name, "beetroots" | "torchflower_crop") && chance(3) == 0 {
                return;
            }
            if here.ripens(pos, name) && here.bright(pos).is_some_and(|l| l >= 9) {
                grow_crop(&here, pos, state, 1);
            }
        }
        "pumpkin_stem" | "melon_stem" => {
            if here.ripens(pos, name) && here.bright(pos).is_some_and(|l| l >= 9) {
                grow_stem(&here, pos, state);
            }
        }
        "pitcher_crop" if here.ripens(pos, name) => grow_pitcher(&here, pos, state),
        "nether_wart" if chance(10) == 0 => here.age(pos, state, here.number(state, "age") + 1),
        "cocoa" if chance(5) == 0 => here.age(pos, state, here.number(state, "age") + 1),
        "sweet_berry_bush" if chance(5) == 0 && here.bright(above).is_some_and(|l| l >= 9) => here.age(pos, state, here.number(state, "age") + 1),
        "sugar_cane" => {
            let height = 1 + (1..3).take_while(|n| here.name(down(pos, *n)) == name).count();
            if here.empty(above) && height < 3 {
                let age = here.number(state, "age");
                if age == 15 {
                    here.set(above, here.plain(name));
                }
                here.age(pos, state, (age + 1) % 16);
            }
        }
        "cactus" => grow_cactus(&here, pos, state),
        "bamboo_sapling" if chance(3) == 0 && here.empty(above) && here.bright(above).is_some_and(|l| l >= 9) => {
            here.set(above, here.with(here.plain("bamboo"), &[("leaves", "small")]));
            // (Under a stalk a shoot is bamboo itself.)
            here.set(pos, here.plain("bamboo"));
        }
        "bamboo" if chance(3) == 0 && here.empty(above) && here.bright(above).is_some_and(|l| l >= 9) => {
            grow_bamboo(&here, pos, state);
        }
        "vine" if chance(4) == 0 && shared.rules.on(crate::gamerules::rule::SPREAD_VINES) => vine_grows(shared, pos, state),
        "kelp" | "twisting_vines" | "weeping_vines" | "cave_vines" => {
            if grows_on(name).is_some_and(|g| chance(100) < g.2) {
                lengthen(&here, pos, state);
            }
        }
        "brown_mushroom" | "red_mushroom" if chance(25) == 0 => spread_mushroom(&here, pos, state),
        "budding_amethyst" if chance(5) == 0 => {
            let (way, face) = [((0, -1, 0), "down"), ((0, 1, 0), "up"), ((0, 0, -1), "north"), ((0, 0, 1), "south"), ((-1, 0, 0), "west"), ((1, 0, 0), "east")][chance(6) as usize];
            let at = add(pos, way);
            let Some(there) = here.state(at) else { return };
            let water = blocks.name_of(there) == "water" && blocks.property(there, "level") == Some("0");
            let next = match blocks.name_of(there) {
                _ if blocks.is_air(there) || water => "small_amethyst_bud",
                _ if blocks.property(there, "facing") != Some(face) => return,
                "small_amethyst_bud" => "medium_amethyst_bud",
                "medium_amethyst_bud" => "large_amethyst_bud",
                "large_amethyst_bud" => "amethyst_cluster",
                _ => return,
            };
            let wet = water || blocks.property(there, "waterlogged") == Some("true");
            here.set(at, here.with(here.plain(next), &[("facing", face), ("waterlogged", if wet { "true" } else { "false" })]));
        }
        "chorus_flower" => grow_chorus(&here, pos, state),
        // (Twice, as the game asks both the block and the fluid in it.)
        "lava" => {
            crate::fire::lava_spits(shared, pos);
            crate::fire::lava_spits(shared, pos);
        }
        // Snow and ice melt by a torch or in other bright light of blocks.
        "snow" if here.lit_by_blocks(pos, 11) => {
            here.set(pos, 0);
            crate::building::let_fall(shared, pos, state);
        }
        "ice" if here.lit_by_blocks(pos, 11 - blocks.dampening(state).min(11)) => here.set(pos, if crate::environment::flag_at(shared, "gameplay/water_evaporates", pos) { 0 } else { here.plain("water") }),
        "brittle_ice" if here.lit_by_blocks(pos, 11 - blocks.dampening(state).min(11)) => super::changing::shatter(shared, pos, state),
        // It soaks, or dries, a little every four minutes or so.
        "dried_ghast" if !shared.awaits(pos) => shared.schedule(5000, pos),
        "redstone_ore" | "deepslate_redstone_ore" => here.set(pos, here.with(state, &[("lit", "false")])),
        "mangrove_propagule" if blocks.property(state, "hanging") == Some("true") => {
            let age = here.number(state, "age");
            if age < 4 {
                here.age(pos, state, age + 1);
            }
        }
        "mangrove_propagule" => {
            if chance(7) == 0 {
                advance_sapling(shared, pos);
            }
        }
        "open_eyeblossom" | "closed_eyeblossom" | "potted_open_eyeblossom" | "potted_closed_eyeblossom" => {
            // It opens at night, in the overworld (elsewhere nothing says, and it stays as it is).
            if let Some(night) = crate::environment::whether_at(shared, "gameplay/eyeblossom_open", pos).filter(|night| *night != name.contains("open_")) {
                let to = if night { name.replace("closed_", "open_") } else { name.replace("open_", "closed_") };
                here.set(pos, here.plain(&to));
                let sound = if night { "block.eyeblossom.open_long" } else { "block.eyeblossom.close_long" };
                crate::redstone::sound(shared, sound, pos, 1.0, 1.0);
            }
        }
        "turtle_egg" if here.tagged(down(pos, 1), "sand") => hatch(&here, pos, state),
        "nether_portal" => {
            let level = u32::from(shared.rules.difficulty());
            if shared.rules.on(crate::gamerules::rule::SPAWN_MONSTERS) && chance(2000) < level && crate::environment::flag_at(shared, "gameplay/nether_portal_spawns_piglin", pos) {
                let floor = (0..32).map(|n| down(pos, n)).find(|p| here.name(*p) != name);
                if let Some(p) = floor.filter(|p| here.state(*p).is_some_and(|s| crate::physics::face_full(s, (0, 1, 0)))) {
                    // (It does not go back in at once.)
                    if let Some(id) = shared.mobs.summon_with(shared, "zombified_piglin", (f64::from(p.0) + 0.5, f64::from(p.1) + 1.0, f64::from(p.2) + 0.5), None) {
                        shared.crossings.rest(id, shared.world_ticks() + 300);
                    }
                }
            }
        }
        "pointed_dripstone" => dripstone(&here, pos, state),
        "icicle" | "sulfur_spike" => spike(&here, pos, state),
        // One look in seven moves a sapling on.
        n if n.ends_with("_sapling") && n != "bamboo_sapling" && chance(7) == 0 && here.bright_now(above).is_some_and(|l| l >= 9) => {
            advance_sapling(shared, pos);
        }
        n if (1..4).contains(&weathered(n)) => weather(&here, pos, state),
        _ => {}
    }
}

/// A crop grows by `by` stages; a torchflower comes out at the end.
fn grow_crop(here: &Here<'_>, pos: Pos, state: u16, by: u32) {
    let name = here.shared.world.blocks().name_of(state);
    let most = oldest(name).unwrap_or(0);
    let age = (here.number(state, "age") + by).min(most);
    if name == "torchflower_crop" && age == most {
        return here.set(pos, here.plain("torchflower"));
    }
    here.age(pos, state, age);
}

/// A stem grows, and when it is full grown sets its fruit beside it.
fn grow_stem(here: &Here<'_>, pos: Pos, state: u16) {
    let age = here.number(state, "age");
    if age < 7 {
        return here.age(pos, state, age + 1);
    }
    let fruit = if here.shared.world.blocks().name_of(state) == "melon_stem" { "melon" } else { "pumpkin" };
    let (way, facing) = ROUND[chance(4) as usize];
    let beside = add(pos, way);
    if here.empty(beside) && here.tagged(down(beside, 1), if fruit == "melon" { "supports_melon_stem_fruit" } else { "supports_pumpkin_stem_fruit" }) {
        here.set(beside, here.plain(fruit));
        here.set(pos, here.with(here.plain(&format!("attached_{fruit}_stem")), &[("facing", facing)]));
    }
}

/// A pitcher plant grows, from its third stage two blocks high.
fn grow_pitcher(here: &Here<'_>, pos: Pos, state: u16) {
    let age = (here.number(state, "age") + 1).min(4);
    let above = up(pos);
    if age >= 3 && !(here.empty(above) || here.name(above) == "pitcher_crop") || here.bright(pos).is_none_or(|l| l < 8) {
        return;
    }
    here.age(pos, state, age);
    if age >= 3 {
        here.set(above, here.with(state, &[("age", &age.to_string()), ("half", "upper")]));
    }
}

fn grow_cactus(here: &Here<'_>, pos: Pos, state: u16) {
    let above = up(pos);
    let age = here.number(state, "age");
    let height = 1 + (1..3).take_while(|n| here.name(down(pos, *n)) == "cactus").count();
    if !here.empty(above) || height >= 3 && age == 15 {
        return;
    }
    // Nothing solid, nor lava, may stand beside it.
    let free = |p: Pos| {
        ROUND.iter().all(|(d, _)| {
            here.state(add(p, *d)).is_some_and(|s| here.name(add(p, *d)) != "lava" && (here.shared.world.blocks().is_air(s) || crate::physics::boxes_of(s).is_empty()))
        }) && here.shared.world.blocks().liquid_of(here.state(up(p)).unwrap_or(0)).is_none()
    };
    if age == 8 && free(above) {
        if here.shared.drops.roll() <= if height >= 3 { 0.25 } else { 0.1 } {
            here.set(above, here.plain("cactus_flower"));
        }
    } else if age == 15 {
        here.set(above, here.plain("cactus"));
        here.age(pos, state, 0);
        if !free(above) {
            // No room for it there after all: it breaks off.
            crate::building::break_by_world(here.shared, above, here.plain("cactus"));
        }
        return;
    }
    if age < 15 {
        here.age(pos, state, age + 1);
    }
}

/// A stalk of bamboo grows a block taller, its leaves moving up. Whether it did.
fn grow_bamboo(here: &Here<'_>, pos: Pos, state: u16) -> bool {
    let blocks = here.shared.world.blocks();
    let height = 1 + (1..=16).take_while(|n| here.name(down(pos, *n)) == "bamboo").count();
    if height >= 16 || blocks.property(state, "stage") == Some("1") {
        return false;
    }
    let (one, two) = (here.state(down(pos, 1)).unwrap_or(0), here.state(down(pos, 2)).unwrap_or(0));
    let bamboo = |s: u16| blocks.name_of(s) == "bamboo";
    let leaves = if !bamboo(one) || blocks.property(one, "leaves") == Some("none") {
        "small"
    } else {
        if bamboo(two) {
            here.set(down(pos, 1), here.with(one, &[("leaves", "small")]));
            here.set(down(pos, 2), here.with(two, &[("leaves", "none")]));
        }
        "large"
    };
    let thick = blocks.property(state, "age") == Some("1") || bamboo(two);
    let done = height >= 11 && chance(4) == 0 || height == 15;
    here.set(up(pos), here.with(here.plain("bamboo"), &[("age", if thick { "1" } else { "0" }), ("leaves", leaves), ("stage", if done { "1" } else { "0" })]));
    true
}

/// Kelp and the long vines grow at their tip by one. Whether it did.
fn lengthen(here: &Here<'_>, pos: Pos, state: u16) -> bool {
    let blocks = here.shared.world.blocks();
    let name = blocks.name_of(state);
    let Some((way, body, _)) = grows_on(name) else { return false };
    let to = add(pos, way);
    let free = if name == "kelp" { here.name(to) == "water" } else { here.empty(to) };
    if !free {
        return false;
    }
    let age = (here.number(state, "age") + 1) % 26;
    let mut tip = here.with(here.plain(name), &[("age", &age.to_string())]);
    let mut rest = here.plain(body);
    if name == "cave_vines" {
        tip = here.with(tip, &[("berries", if chance(100) < 11 { "true" } else { "false" })]);
        rest = here.with(rest, &[("berries", blocks.property(state, "berries").unwrap_or("false"))]);
    }
    here.set(to, tip);
    here.set(pos, rest);
    true
}

fn spread_mushroom(here: &Here<'_>, mut pos: Pos, state: u16) {
    let name = here.shared.world.blocks().name_of(state);
    let many = (-4..=4).flat_map(|x| (-1..=1).flat_map(move |y| (-4..=4).map(move |z| (x, y, z)))).filter(|d| here.name(add(pos, *d)) == name).count();
    if many > 4 {
        return;
    }
    let grows = |p: Pos| {
        here.empty(p) && (here.tagged(down(p, 1), "overrides_mushroom_light_requirement") || here.bright(p).is_some_and(|l| l < 13) && here.state(down(p, 1)).is_some_and(|s| crate::physics::face_full(s, (0, 1, 0))))
    };
    let mut to = near(pos);
    for _ in 0..4 {
        if grows(to) {
            pos = to;
        }
        to = near(pos);
    }
    if grows(to) {
        here.set(to, state);
    }
}

fn grow_chorus(here: &Here<'_>, pos: Pos, state: u16) {
    let above = up(pos);
    if !here.empty(above) || above.1 > here.shared.limits().1 {
        return;
    }
    let age = here.number(state, "age");
    let flower = |p: Pos, age: u32, event: i32| {
        here.age(p, here.plain("chorus_flower"), age);
        here.event(event, p, 0);
    };
    let plant = |p: Pos| {
        here.set(p, here.plain("chorus_plant"));
        crate::connect::refresh(here.shared, p);
    };
    let open_round = |p: Pos, but: Option<Pos>| ROUND.iter().all(|(d, _)| Some(*d) == but || here.empty(add(p, *d)));
    let (mut upwards, mut rooted) = (false, false);
    let below = down(pos, 1);
    if here.tagged(below, "supports_chorus_flower") || here.empty(below) {
        upwards = true;
    } else if here.name(below) == "chorus_plant" {
        let height = 1 + (2..=5).take_while(|n| here.name(down(pos, *n)) == "chorus_plant").count();
        rooted = height < 5 && here.tagged(down(pos, height as i32 + 1), "supports_chorus_flower");
        upwards = height < 2 || height as u32 <= chance(if rooted { 5 } else { 4 });
    }
    if upwards && open_round(above, None) && here.empty((pos.0, pos.1 + 2, pos.2)) {
        flower(above, age, 1033);
        return plant(pos);
    }
    if age < 4 {
        let mut branched = false;
        for _ in 0..chance(4) + u32::from(rooted) {
            let (d, _) = ROUND[chance(4) as usize];
            let to = add(pos, d);
            if here.empty(to) && here.empty(down(to, 1)) && open_round(to, Some((-d.0, 0, -d.2))) {
                flower(to, age + 1, 1033);
                branched = true;
            }
        }
        if branched {
            return plant(pos);
        }
    }
    flower(pos, 5, 1034);
}

/// Turtle eggs crack, mostly late at night, and at the third time hatch.
fn hatch(here: &Here<'_>, pos: Pos, state: u16) {
    let shared = here.shared;
    // (Almost surely in the small hours, one time in five hundred otherwise: the game's `day` timeline.)
    let likely = crate::environment::number(shared, "gameplay/turtle_egg_hatch_chance", Some(pos));
    if f64::from(chance(1_000_000)) / 1_000_000.0 >= likely {
        return;
    }
    let cracks = here.number(state, "hatch");
    let sound = if cracks < 2 { "entity.turtle.egg_crack" } else { "entity.turtle.egg_hatch" };
    crate::redstone::sound(shared, sound, pos, 0.7, 0.9 + shared.drops.roll() as f32 * 0.2);
    if cracks < 2 {
        return here.set(pos, here.with(state, &[("hatch", &(cracks + 1).to_string())]));
    }
    here.set(pos, 0);
    for i in 0..here.number(state, "eggs") {
        here.event(titan_protocol::packets::play::LevelEvent::BLOCK_BROKEN, pos, i32::from(state));
        shared.mobs.summon_baby(shared, "turtle", (f64::from(pos.0) + 0.3 + f64::from(i) * 0.2, f64::from(pos.1), f64::from(pos.2) + 0.3), None);
    }
}

/// Copper weathers, slower among fresher copper and not at all beside some (`ChangeOverTimeBlock`).
fn weather(here: &Here<'_>, pos: Pos, state: u16) {
    if here.shared.drops.roll() >= 0.056_888_89 {
        return;
    }
    let blocks = here.shared.world.blocks();
    let name = blocks.name_of(state);
    // The right half of a double chest follows the left; one somebody has open waits.
    if blocks.property(state, "type") == Some("right") && name.ends_with("chest") {
        return;
    }
    let own = weathered(name);
    let (mut same, mut older) = (0u32, 0u32);
    for x in -4i32..=4 {
        for y in -4i32..=4 {
            for z in -4i32..=4 {
                if x.abs() + y.abs() + z.abs() > 4 || (x, y, z) == (0, 0, 0) {
                    continue;
                }
                match weathered(here.name(add(pos, (x, y, z)))) {
                    0 => {}
                    w if w < own => return,
                    w if w > own => older += 1,
                    _ => same += 1,
                }
            }
        }
    }
    let share = f64::from(older + 1) / f64::from(older + same + 1);
    if here.shared.drops.roll() >= share * share * if own == 1 { 0.75 } else { 1.0 } {
        return;
    }
    let Some(next) = next_stage(name) else { return };
    let turn = |p: Pos| {
        if let Some(to) = here.state(p).filter(|s| blocks.name_of(*s) == name).and_then(|s| States::get().same_with_name(s, &next)) {
            here.set(p, to);
        }
    };
    turn(pos);
    // The other half of a door or a double chest with it.
    if blocks.property(state, "half") == Some("lower") {
        turn(up(pos));
    }
    if blocks.property(state, "type") == Some("left") && name.ends_with("chest") {
        if let Some(i) = ROUND.iter().position(|r| Some(r.1) == blocks.property(state, "facing")) {
            turn(add(pos, ROUND[(i + 1) % 4].0));
        }
    }
}

/// A dripstone spike that hangs from the ceiling: what is above it drips into a cauldron
/// below or dries mud into clay, and under water in a dripstone block it slowly grows.
fn dripstone(here: &Here<'_>, pos: Pos, state: u16) {
    let blocks = here.shared.world.blocks();
    let root = up(pos);
    if here.name(root) == "pointed_dripstone" {
        return;
    }
    let source = up(root);
    let fluid = here.state(source).map_or("", |s| match blocks.name_of(s) {
        "mud" if !crate::environment::flag_at(here.shared, "gameplay/water_evaporates", source) => "water",
        _ => match blocks.fluid_of(s) {
            Some((crate::fluid::Fluid::Water, ..)) => "water",
            Some((crate::fluid::Fluid::Lava, ..)) => "lava",
            None => "",
        },
    });
    let length = |from: Pos, way: i32, most: i32| (0..most).map(|n| (from.0, from.1 + way * n, from.2)).take_while(|p| here.name(*p) == "pointed_dripstone").count() as i32;
    let tip = down(pos, length(pos, -1, 12) - 1);
    let roll = here.shared.drops.roll();
    let drips = roll < match fluid { "water" => 0.175_781_25, "lava" => 0.058_593_75, _ => 0.0 };
    if drips && pos.1 - tip.1 < 11 {
        if here.name(source) == "mud" {
            here.set(source, here.plain("clay"));
            here.event(1504, tip, 0);
        } else {
            fill_cauldron(here, tip, fluid);
        }
    }
    // Growing: about once in five days, from a block of dripstone with still water on it.
    if here.shared.drops.roll() >= 0.011_377_778 || here.name(root) != "dripstone_block" {
        return;
    }
    if here.state(source).is_none_or(|s| blocks.name_of(s) != "water" || blocks.property(s, "level") != Some("0")) || pos.1 - tip.1 >= 7 {
        return;
    }
    let tip_state = here.state(tip).unwrap_or(state);
    let grows = |p: Pos, way: i32| here.empty((p.0, p.1 + way, p.2)) || lone_tip(here, (p.0, p.1 + way, p.2), if way < 0 { "up" } else { "down" });
    if blocks.property(tip_state, "thickness") != Some("tip") || blocks.property(tip_state, "waterlogged") == Some("true") || !grows(tip, -1) {
        return;
    }
    if chance(2) == 0 {
        return grow_spike(here, tip, -1);
    }
    grow_below(here, tip);
}

/// An icicle or a spike of sulfur: icicles melt by light and heat (all but the piece at the root),
/// and both grow about once in five days from the block they come from, packed ice or sulfur.
fn spike(here: &Here<'_>, pos: Pos, state: u16) {
    let blocks = here.shared.world.blocks();
    let name = blocks.name_of(state);
    let icicle = name == "icicle";
    let hangs = blocks.property(state, "vertical_direction") == Some("down");
    let root = if hangs { up(pos) } else { down(pos, 1) };
    let start = here.name(root) != name;
    let tip_of = |s: u16| blocks.property(s, "thickness").is_some_and(|t| t.starts_with("tip"));
    let melts = |p: Pos| {
        let hot = |p: Pos| here.tagged(p, "melts_icicle_above");
        crate::environment::flag_at(here.shared, "gameplay/water_evaporates", p) || hot(down(p, 1)) || hot(down(p, 2)) || here.lit_by_blocks(p, 4)
    };
    if icicle && !start && melts(pos) {
        if !hangs || tip_of(state) && !here.empty(down(pos, 1)) {
            crate::building::smash(here.shared, pos, state);
        } else {
            crate::gravity::hanging_falls(here.shared, pos);
        }
        return;
    }
    if here.shared.drops.roll() >= 0.011_377_778 || !hangs || !start || here.name(root) != if icicle { "packed_ice" } else { "sulfur" } || icicle && melts(pos) {
        return;
    }
    let most = if icicle { 4 } else { 2 };
    let Some(tip) = (0..most).map(|n| down(pos, n)).take_while(|p| here.name(*p) == name).find(|p| here.state(*p).is_some_and(tip_of)) else { return };
    let under = down(tip, 1);
    if !lone_tip(here, tip, "down") || here.state(tip).is_some_and(|s| blocks.property(s, "waterlogged") == Some("true")) || !(here.empty(under) || lone_tip(here, under, "up")) {
        return;
    }
    if icicle {
        // (Icicles only grow down, and do not join.)
        if here.empty(under) {
            grow_spike(here, tip, -1);
        }
    } else if chance(2) == 0 {
        grow_spike(here, tip, -1);
    } else {
        grow_below(here, tip);
    }
}

/// What drips from a spike makes another grow up from the floor under it.
fn grow_below(here: &Here<'_>, tip: Pos) {
    let blocks = here.shared.world.blocks();
    let grows = |p: Pos| here.empty(up(p)) || lone_tip(here, up(p), "down");
    let dripstone = here.name(tip) == "pointed_dripstone";
    for n in 1..=10 {
        let p = down(tip, n);
        let Some(s) = here.state(p) else { return };
        if blocks.fluid_of(s).is_some() {
            return;
        }
        if here.name(p) == here.name(tip) && lone_tip(here, p, "up") && grows(p) {
            return grow_spike(here, p, 1);
        }
        let floor = down(p, 1);
        if here.empty(p) && here.state(floor).is_some_and(|s| crate::physics::face_full(s, (0, 1, 0))) && here.name(floor) != "water" {
            return grow_on(here, floor, 1, here.name(tip));
        }
        if dripstone && !here.empty(p) && !crate::physics::boxes_of(s).is_empty() {
            return;
        }
    }
}

fn lone_tip(here: &Here<'_>, p: Pos, way: &str) -> bool {
    let blocks = here.shared.world.blocks();
    here.state(p).is_some_and(|s| matches!(blocks.name_of(s), "pointed_dripstone" | "sulfur_spike" | "icicle") && blocks.property(s, "thickness") == Some("tip") && blocks.property(s, "vertical_direction") == Some(way))
}

/// Adds a tip after `from`, upwards or downwards; two that meet join.
fn grow_spike(here: &Here<'_>, from: Pos, way: i32) {
    grow_on(here, from, way, here.name(from));
}

/// As [`grow_spike`], of the kind of spike `kind`, which `from` need not be itself.
fn grow_on(here: &Here<'_>, from: Pos, way: i32, kind: &str) {
    let blocks = here.shared.world.blocks();
    let (own, other) = if way < 0 { ("down", "up") } else { ("up", "down") };
    let to = (from.0, from.1 + way, from.2);
    let piece = |way: &str, thickness: &str| here.with(here.plain(kind), &[("vertical_direction", way), ("thickness", thickness)]);
    if here.name(to) == kind && lone_tip(here, to, other) {
        here.set(to, piece(other, "tip_merge"));
        here.set(from, piece(own, "tip_merge"));
        return;
    }
    if !here.empty(to) {
        return;
    }
    here.set(to, piece(own, "tip"));
    // Those behind it thicken: a frustum next to the tip, a base at the root, middles between.
    let same = |p: Pos| here.state(p).filter(|s| blocks.name_of(*s) == kind && blocks.property(*s, "vertical_direction") == Some(own));
    for n in 0..4 {
        let p = (from.0, from.1 - way * n, from.2);
        let Some(s) = same(p) else { break };
        let last = same((p.0, p.1 - way, p.2)).is_none();
        let thickness = if n == 0 { "frustum" } else if last { "base" } else { "middle" };
        here.set(p, here.with(s, &[("thickness", thickness)]));
    }
}

/// Whether plugins keep farmland from becoming as wet, or as dry, as this.
fn dampens(here: &Here<'_>, pos: Pos, to: u32) -> bool {
    crate::happen::tell(crate::happen::Of::Moisture, || about![here.shared.dim, pos.0, pos.1, pos.2, to]).no()
}

/// A drop falls from a dripstone's tip into a cauldron up to eleven blocks below.
fn fill_cauldron(here: &Here<'_>, tip: Pos, fluid: &str) {
    for n in 1..=11 {
        let p = down(tip, n);
        let Some(s) = here.state(p) else { return };
        let to = match (here.name(p), fluid) {
            ("cauldron", "water") => here.with(here.plain("water_cauldron"), &[("level", "1")]),
            ("cauldron", "lava") => here.plain("lava_cauldron"),
            ("water_cauldron", "water") if here.number(s, "level") < 3 => here.with(s, &[("level", &(here.number(s, "level") + 1).to_string())]),
            _ if crate::physics::boxes_of(s).is_empty() && here.shared.world.blocks().fluid_of(s).is_none() => continue,
            _ => return,
        };
        here.event(1504, tip, 0);
        here.set(p, to);
        return here.event(if fluid == "lava" { 1046 } else { 1047 }, p, 0);
    }
}

/// One of the long plants or a stalk of bamboo was put on another: what was the tip there is
/// stalk now.
pub fn joined(shared: &Shared, pos: Pos, state: u16) {
    let here = Here { shared };
    let name = shared.world.blocks().name_of(state);
    let (behind, body) = match (grows_on(name), name) {
        (Some((way, body, _)), _) => ((pos.0, pos.1 - way.1, pos.2), body),
        (None, "bamboo") => (down(pos, 1), "bamboo"),
        _ => return,
    };
    if here.name(behind) == if name == "bamboo" { "bamboo_sapling" } else { name } {
        let berries = here.state(behind).and_then(|s| shared.world.blocks().property(s, "berries")).unwrap_or("false");
        here.set(behind, here.with(here.plain(body), &[("berries", berries)]));
    }
}

/// Bone meal on one of these. `None` if it takes none; else whether it did anything.
pub fn feed(shared: &Shared, pos: Pos) -> Option<bool> {
    let here = Here { shared };
    let state = here.state(pos)?;
    let blocks = shared.world.blocks();
    let name = blocks.name_of(state);
    let age = here.number(state, "age");
    let some = || 2 + chance(4);
    match name {
        "wheat" | "carrots" | "potatoes" if age < 7 => grow_crop(&here, pos, state, some()),
        // (A third as much as the others: once in four it does nothing.)
        "beetroots" if age < 3 => grow_crop(&here, pos, state, some() / 3),
        "torchflower_crop" => grow_crop(&here, pos, state, 1),
        "pumpkin_stem" | "melon_stem" if age < 7 => {
            let to = (age + some()).min(7);
            here.age(pos, state, to);
            if let (7, Some(grown)) = (to, here.state(pos)) {
                visit(shared, pos, grown);
            }
        }
        "pitcher_crop" => {
            let lower = if blocks.property(state, "half") == Some("upper") { down(pos, 1) } else { pos };
            let Some(s) = here.state(lower).filter(|s| here.number(*s, "age") < 4) else { return Some(false) };
            grow_pitcher(&here, lower, s);
            if here.state(lower) == Some(s) {
                return Some(false);
            }
        }
        "cocoa" if age < 2 => here.age(pos, state, age + 1),
        "sweet_berry_bush" if age < 3 => here.age(pos, state, age + 1),
        "kelp" | "twisting_vines" | "weeping_vines" => return Some(lengthen(&here, pos, state)),
        "cave_vines" | "cave_vines_plant" if blocks.property(state, "berries") != Some("true") => here.set(pos, here.with(state, &[("berries", "true")])),
        "bamboo_sapling" if here.empty(up(pos)) => {
            here.set(up(pos), here.with(here.plain("bamboo"), &[("leaves", "small")]));
            here.set(pos, here.plain("bamboo"));
        }
        "bamboo" => {
            let mut top = (0..16).map(|n| (pos.0, pos.1 + n, pos.2)).take_while(|p| here.name(*p) == "bamboo").last()?;
            let mut grew = false;
            for _ in 0..1 + chance(2) {
                let Some(s) = here.state(top).filter(|_| here.empty(up(top))) else { break };
                if !grow_bamboo(&here, top, s) {
                    break;
                }
                (top, grew) = (up(top), true);
            }
            return Some(grew);
        }
        // A propagule hangs from the leaves.
        "mangrove_leaves" if here.empty(down(pos, 1)) => here.set(down(pos, 1), here.with(here.plain("mangrove_propagule"), &[("hanging", "true"), ("age", "0")])),
        "mangrove_propagule" if blocks.property(state, "hanging") == Some("true") => {
            if age >= 4 {
                return Some(false);
            }
            here.age(pos, state, age + 1);
        }
        n if n.ends_with("_sapling") && n != "bamboo_sapling" || matches!(n, "azalea" | "flowering_azalea" | "mangrove_propagule") => {
            if chance(100) < 45 {
                advance_sapling(shared, pos);
            }
        }
        _ => return super::meal::feed(&here, pos, state),
    }
    Some(true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::script::tests::{flat, player};

    fn put(shared: &Shared, p: Pos, block: &str) {
        shared.edit_block(p, shared.world.blocks().parse_state(block).unwrap()).unwrap();
    }

    fn name(shared: &Shared, p: Pos) -> String {
        let blocks = shared.world.blocks();
        blocks.name_of(shared.world.block_at(p.0, p.1, p.2).unwrap()).to_owned()
    }

    fn prop(shared: &Shared, p: Pos, key: &str) -> String {
        shared.world.blocks().property(shared.world.block_at(p.0, p.1, p.2).unwrap(), key).unwrap_or("").to_owned()
    }

    /// Looks at a block over and over, until it is as it should be. How often it took.
    fn until(shared: &Shared, p: Pos, done: impl Fn() -> bool) -> u32 {
        for n in 0..60_000 {
            if done() {
                return n;
            }
            visit(shared, p, shared.world.block_at(p.0, p.1, p.2).unwrap());
        }
        panic!("{} stayed as it was", name(shared, p));
    }

    #[test]
    fn only_what_grows_is_looked_at() {
        let blocks = crate::world::WorldBlocks::load();
        let lives = |s: &str| {
            let state = usize::from(blocks.parse_state(s).unwrap());
            living_states()[state / 64] & (1 << (state % 64)) != 0
        };
        for s in ["wheat[age=3]", "oak_sapling", "grass_block", "sugar_cane", "copper_block", "exposed_cut_copper_stairs", "weathered_copper_door[half=lower]", "lightning_rod", "kelp[age=3]", "pumpkin_stem[age=7]", "bamboo[stage=0]"] {
            assert!(lives(s), "{s}");
        }
        for s in ["wheat[age=7]", "stone", "waxed_copper_block", "oxidized_copper", "weathered_copper_door[half=upper]", "kelp[age=25]", "air", "bamboo[stage=1]", "copper_ore", "raw_copper_block"] {
            assert!(!lives(s), "{s}");
        }
        assert_eq!(["copper_block", "cut_copper_slab", "weathered_copper_bulb", "oxidized_copper"].map(|n| next_stage(n).unwrap_or_default()), ["exposed_copper", "exposed_cut_copper_slab", "oxidized_copper_bulb", ""]);
    }

    #[test]
    fn crops_grow_by_the_ground_they_have() {
        let shared = flat(None);
        for x in -1..=1 {
            for z in -1..=1 {
                put(&shared, (x, -61, z), "farmland[moisture=7]");
            }
        }
        put(&shared, (0, -60, 0), "wheat");
        let here = Here { shared: &shared };
        assert_eq!(here.growth_speed((0, -60, 0), "wheat"), 10.0);
        put(&shared, (1, -60, 0), "wheat");
        put(&shared, (0, -60, 1), "wheat");
        assert_eq!(here.growth_speed((0, -60, 0), "wheat"), 5.0, "slower with its like on both sides");
        until(&shared, (0, -60, 0), || prop(&shared, (0, -60, 0), "age") == "7");
        // A pumpkin comes beside its stem.
        put(&shared, (0, -60, 0), "pumpkin_stem");
        until(&shared, (0, -60, 0), || name(&shared, (0, -60, 0)) == "attached_pumpkin_stem");
        assert!(ROUND.iter().any(|(d, face)| name(&shared, add((0, -60, 0), *d)) == "pumpkin" && prop(&shared, (0, -60, 0), "facing") == *face));
        assert_eq!(feed(&shared, (1, -60, 0)), Some(true));
        assert_ne!(prop(&shared, (1, -60, 0), "age"), "0");
        assert_eq!(feed(&shared, (0, -61, 0)), None);
        put(&shared, (0, -60, 0), "torchflower_crop");
        until(&shared, (0, -60, 0), || name(&shared, (0, -60, 0)) == "torchflower");
        put(&shared, (0, -60, 0), "pitcher_crop[half=lower]");
        until(&shared, (0, -60, 0), || prop(&shared, (0, -60, 0), "age") == "4");
        assert_eq!(prop(&shared, (0, -59, 0), "half"), "upper");
    }

    #[test]
    fn bone_meal_moves_beetroots_on_by_one_mostly() {
        let shared = flat(None);
        let mut moved = 0;
        for n in 0..200 {
            let p = (10 + n % 20, -60, 10 + n / 20);
            put(&shared, p, "beetroots[age=0]");
            assert_eq!(feed(&shared, p), Some(true), "it is used up either way");
            let age = prop(&shared, p, "age");
            assert!(matches!(age.as_str(), "0" | "1"), "bone meal brought beetroots to {age}");
            moved += usize::from(age == "1");
        }
        assert!((120..180).contains(&moved), "three times in four: {moved} of 200");
    }

    #[test]
    fn grass_dies_where_no_light_comes_in_from_above() {
        let shared = flat(None);
        for (over, stays) in [("stone_slab[type=bottom]", false), ("stone_slab[type=top]", true), ("oak_stairs[half=bottom]", false), ("dirt_path", false), ("glass", true), ("oak_leaves", true), ("snow[layers=1]", true)] {
            put(&shared, (0, -61, 0), "grass_block");
            put(&shared, (0, -60, 0), over);
            visit(&shared, (0, -61, 0), shared.world.block_at(0, -61, 0).unwrap());
            assert_eq!(name(&shared, (0, -61, 0)) == "grass_block", stays, "under {over}");
        }
    }

    #[test]
    fn tall_things_grow_to_their_height() {
        let shared = flat(None);
        put(&shared, (4, -61, 4), "sand");
        put(&shared, (5, -61, 4), "water");
        put(&shared, (4, -60, 4), "sugar_cane");
        assert_eq!(until(&shared, (4, -60, 4), || name(&shared, (4, -59, 4)) == "sugar_cane"), 16);
        until(&shared, (4, -59, 4), || name(&shared, (4, -58, 4)) == "sugar_cane");
        for _ in 0..100 {
            visit(&shared, (4, -58, 4), shared.world.block_at(4, -58, 4).unwrap());
        }
        assert_eq!(name(&shared, (4, -57, 4)), "air", "three high at most");
        put(&shared, (0, -61, 0), "sand");
        put(&shared, (0, -60, 0), "cactus");
        for _ in 0..16 {
            visit(&shared, (0, -60, 0), shared.world.block_at(0, -60, 0).unwrap());
        }
        assert!(matches!(name(&shared, (0, -59, 0)).as_str(), "cactus" | "cactus_flower"));
        // Bamboo, its leaves moving up; it stops by sixteen blocks.
        put(&shared, (8, -60, 8), "bamboo_sapling");
        until(&shared, (8, -60, 8), || name(&shared, (8, -60, 8)) == "bamboo");
        for y in -59..-46 {
            if prop(&shared, (8, y, 8), "stage") == "1" {
                break;
            }
            until(&shared, (8, y, 8), || name(&shared, (8, y + 1, 8)) == "bamboo");
        }
        let top = (-60..-40).take_while(|y| name(&shared, (8, *y, 8)) == "bamboo").last().unwrap();
        assert!((-49..=-45).contains(&top), "{top}");
        assert_eq!([0, 2, 5].map(|n| prop(&shared, (8, top - n, 8), "leaves")), ["large", "small", "none"]);
        // Kelp in water leaves its stalk behind it.
        for y in -60..-56 {
            put(&shared, (0, y, 8), "water");
        }
        put(&shared, (0, -60, 8), "kelp");
        until(&shared, (0, -60, 8), || name(&shared, (0, -60, 8)) == "kelp_plant");
        assert_eq!((name(&shared, (0, -59, 8)).as_str(), prop(&shared, (0, -59, 8), "age").as_str()), ("kelp", "1"));
    }

    #[test]
    fn copper_weathers_and_amethyst_grows() {
        let shared = flat(None);
        put(&shared, (0, -50, 0), "copper_block");
        until(&shared, (0, -50, 0), || name(&shared, (0, -50, 0)) == "exposed_copper");
        // Fresher copper beside it holds it back.
        put(&shared, (2, -50, 0), "cut_copper");
        for _ in 0..2000 {
            visit(&shared, (0, -50, 0), shared.world.block_at(0, -50, 0).unwrap());
        }
        assert_eq!(name(&shared, (0, -50, 0)), "exposed_copper");
        put(&shared, (20, -50, 0), "copper_door[half=lower]");
        put(&shared, (20, -49, 0), "copper_door[half=upper]");
        until(&shared, (20, -50, 0), || name(&shared, (20, -50, 0)) == "exposed_copper_door");
        assert_eq!(prop(&shared, (20, -49, 0), "half"), "upper");
        assert_eq!(name(&shared, (20, -49, 0)), "exposed_copper_door");
        put(&shared, (30, -50, 0), "budding_amethyst");
        until(&shared, (30, -50, 0), || name(&shared, (30, -49, 0)) == "amethyst_cluster" && prop(&shared, (30, -49, 0), "facing") == "up");
    }

    #[test]
    fn dripstone_grows_and_fills_cauldrons() {
        let shared = flat(None);
        put(&shared, (0, -40, 0), "water");
        put(&shared, (0, -41, 0), "dripstone_block");
        put(&shared, (0, -42, 0), "pointed_dripstone[vertical_direction=down,thickness=tip]");
        put(&shared, (0, -48, 0), "cauldron");
        until(&shared, (0, -42, 0), || prop(&shared, (0, -48, 0), "level") == "3");
        until(&shared, (0, -42, 0), || name(&shared, (0, -44, 0)) == "pointed_dripstone");
        assert_eq!([-42, -43, -44].map(|y| prop(&shared, (0, y, 0), "thickness")), ["base", "frustum", "tip"]);
        // Mud above dries to clay.
        put(&shared, (0, -40, 0), "mud");
        until(&shared, (0, -42, 0), || name(&shared, (0, -40, 0)) == "clay");
    }

    #[test]
    fn each_chunk_is_looked_at_once_however_many_are_near() {
        let shared = flat(None);
        for i in 0..5 {
            player(&shared, &"x".repeat(i + 3), (0.5, -60.0, 0.5));
        }
        let mut found = Vec::new();
        let chunks = super::super::living(&shared);
        assert_eq!(chunks.len(), 17 * 17);
        for _ in 0..20 {
            shared.world.random_blocks(&chunks, 3, &mut found);
        }
        // Three looks in each chunk's lowest section, a sixteenth of them at the grass.
        let expected = 17.0 * 17.0 * 20.0 * 3.0 / 16.0;
        assert!((found.len() as f64 / expected - 1.0).abs() < 0.15, "{} for {expected}", found.len());
        // An edited chunk counts what it has from then on.
        let state = |s: &str| shared.world.blocks().parse_state(s).unwrap();
        put(&shared, (3, 100, 3), "stone");
        let mut again = Vec::new();
        shared.world.random_blocks(&[(0, 0)], 4096, &mut again);
        put(&shared, (4, 100, 3), "oak_sapling");
        again.clear();
        shared.world.random_blocks(&[(0, 0)], 4096 * 8, &mut again);
        assert!(again.iter().filter(|a| a.0 == (4, 100, 3) && a.1 == state("oak_sapling")).count() > 0);
        put(&shared, (4, 100, 3), "stone");
        again.clear();
        shared.world.random_blocks(&[(0, 0)], 4096 * 8, &mut again);
        assert!(again.iter().all(|a| a.0.1 == -61));
        assert!(found.iter().all(|(p, s)| p.1 == -61 && shared.world.block_at(p.0, p.1, p.2) == Some(*s)));
    }

    #[test]
    fn mushrooms_and_chorus_spread_and_turtles_hatch() {
        let shared = flat(None);
        put(&shared, (8, -61, 8), "end_stone");
        put(&shared, (8, -60, 8), "chorus_flower");
        visit(&shared, (8, -60, 8), shared.world.block_at(8, -60, 8).unwrap());
        assert_eq!(["down", "up", "north"].map(|side| prop(&shared, (8, -60, 8), side)), ["true", "true", "false"], "the stalk joins what is over and under it");
        for x in -4..=4 {
            for z in -4..=4 {
                put(&shared, (x, -61, z), "mycelium");
            }
        }
        put(&shared, (0, -60, 0), "red_mushroom");
        until(&shared, (0, -60, 0), || (-4..=4).flat_map(|x| (-4..=4).map(move |z| (x, z))).filter(|(x, z)| name(&shared, (*x, -60, *z)) == "red_mushroom").count() >= 2);
        put(&shared, (20, -61, 20), "end_stone");
        put(&shared, (20, -60, 20), "chorus_flower");
        until(&shared, (20, -60, 20), || name(&shared, (20, -60, 20)) == "chorus_plant");
        assert_eq!(name(&shared, (20, -59, 20)), "chorus_flower");
        put(&shared, (30, -61, 30), "sand");
        put(&shared, (30, -60, 30), "turtle_egg[eggs=3]");
        until(&shared, (30, -60, 30), || name(&shared, (30, -60, 30)) == "air");
        assert_eq!(shared.mobs.seen().iter().filter(|m| m.kind == "turtle").count(), 3);
    }

    #[test]
    fn seeds_and_shoots_go_where_they_grow() {
        let shared = flat(None);
        let slot = shared.players.reserve(uuid::Uuid::from_u128(9), "Gardener", shared.next_entity_id()).unwrap();
        slot.apply_move(&titan_protocol::packets::play::PlayerMove { position: Some((0.5, -60.0, 0.5)), rotation: Some((90.0, 0.0)), on_ground: true });
        let hotbar = crate::building::Hotbar::default();
        let plant = |item: &str, on: &str, pos: Pos, face: u8| {
            shared.edit_many(&[(up(pos), 0), (add(pos, (0, 0, 1)), 0)]);
            put(&shared, pos, on);
            slot.record_stack(36, &crate::drops::stack_of(crate::drops::item_named(item).unwrap(), 1));
            crate::building::handle_use(&shared, &slot, &hotbar, &titan_protocol::packets::play::UseItemOn { off_hand: false, pos, face, cursor: [0.5; 3], inside: false, sequence: 1 });
            let at = add(pos, [(0, -1, 0), (0, 1, 0), (0, 0, -1), (0, 0, 1), (-1, 0, 0), (1, 0, 0)][usize::from(face)]);
            name(&shared, at)
        };
        let ground = (1, -61, 1);
        for (item, on, becomes) in [
            ("pumpkin_seeds", "farmland", "pumpkin_stem"),
            ("melon_seeds", "farmland", "melon_stem"),
            ("torchflower_seeds", "farmland", "torchflower_crop"),
            ("pitcher_pod", "farmland", "pitcher_crop"),
            ("nether_wart", "soul_sand", "nether_wart"),
            ("nether_wart", "dirt", "air"),
            ("sweet_berries", "grass_block", "sweet_berry_bush"),
            ("sweet_berries", "stone", "air"),
            ("bamboo", "sand", "bamboo_sapling"),
            ("bamboo", "stone", "air"),
            ("cactus", "sand", "cactus"),
            ("cactus", "dirt", "air"),
            ("sugar_cane", "sand", "air"),
            ("twisting_vines", "netherrack", "twisting_vines"),
            ("chorus_flower", "end_stone", "chorus_flower"),
            ("chorus_flower", "stone", "air"),
        ] {
            assert_eq!(plant(item, on, ground, 1), becomes, "{item} on {on}");
        }
        put(&shared, (2, -61, 1), "water");
        assert_eq!(plant("sugar_cane", "sand", ground, 1), "sugar_cane");
        let log = (1, -59, 1);
        assert_eq!(plant("cocoa_beans", "jungle_log", log, 3), "cocoa");
        assert_eq!(prop(&shared, (1, -59, 2), "facing"), "north", "towards the log");
        assert_eq!(plant("cocoa_beans", "oak_log", log, 3), "air");
        put(&shared, (1, -60, 1), "air");
        assert_eq!(plant("glow_berries", "stone", log, 0), "cave_vines");
        // A second one below makes the first stalk.
        put(&shared, (3, -56, 1), "stone");
        put(&shared, (3, -57, 1), "cave_vines[berries=true]");
        put(&shared, (3, -58, 1), "cave_vines");
        joined(&shared, (3, -58, 1), shared.world.block_at(3, -58, 1).unwrap());
        assert_eq!((name(&shared, (3, -57, 1)).as_str(), prop(&shared, (3, -57, 1), "berries").as_str()), ("cave_vines_plant", "true"));
    }

    #[test]
    fn icicles_melt_by_a_torch_and_spikes_grow() {
        let shared = crate::script::tests::flat(None);
        put(&shared, (0, -41, 0), "packed_ice");
        put(&shared, (0, -42, 0), "icicle[vertical_direction=down,thickness=tip]");
        until(&shared, (0, -42, 0), || name(&shared, (0, -43, 0)) == "icicle");
        put(&shared, (1, -43, 0), "torch");
        until(&shared, (0, -43, 0), || name(&shared, (0, -43, 0)) == "air");
        assert_eq!(name(&shared, (0, -42, 0)), "icicle", "the piece at the root stays");
        put(&shared, (8, -41, 0), "sulfur");
        put(&shared, (8, -42, 0), "sulfur_spike[vertical_direction=down,thickness=tip]");
        until(&shared, (8, -42, 0), || name(&shared, (8, -43, 0)) == "sulfur_spike" || name(&shared, (8, -60, 0)) == "sulfur_spike");
    }
}
