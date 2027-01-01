//! Bone meal on what does not grow by itself: grass, moss, nylium, mushrooms, flowers, moss
//! that hangs, dripleaf and the sea floor.

use super::growing::{Here, add, down, up};
use super::{Pos, ROUND, raise};
use crate::enchant::chance;
use crate::placement::ground_suits;

fn one_of(from: &[&'static str]) -> &'static str {
    from[chance(from.len() as u32) as usize]
}

/// A spot some steps from `from`, wandering; `None` when it comes to one that will not do.
fn wander(from: Pos, steps: u32, stop: impl Fn(Pos) -> bool) -> Option<Pos> {
    let side = || chance(3) as i32 - 1;
    let mut at = from;
    for _ in 0..steps {
        at = add(at, (side(), side() * chance(3) as i32 / 2, side()));
        if stop(at) {
            return None;
        }
    }
    Some(at)
}

/// The flower that comes up in the grass of a biome (its `can_spawn_from_bone_meal` features).
fn flower(biome: &str, at: Pos) -> Option<&'static str> {
    // Kinds keep together: the same one over a patch some blocks across.
    let patch = |across: i32, from: &[&'static str]| {
        let (x, z) = (at.0.div_euclid(across) as u32, at.2.div_euclid(across) as u32);
        from[(x.wrapping_mul(0x9E37_79B1) ^ z.wrapping_mul(0x85EB_CA77)).rotate_left(13) as usize % from.len()]
    };
    Some(match biome {
        "plains" | "sunflower_plains" | "deep_dark" | "dripstone_caves" => {
            if chance(3) == 0 {
                one_of(&["poppy", "azure_bluet", "oxeye_daisy", "cornflower"])
            } else {
                "dandelion"
            }
        }
        "flower_forest" => patch(24, &["dandelion", "poppy", "allium", "azure_bluet", "red_tulip", "orange_tulip", "white_tulip", "pink_tulip", "oxeye_daisy", "cornflower", "lily_of_the_valley"]),
        "meadow" if chance(2) == 0 => patch(8, &["allium", "poppy", "azure_bluet", "dandelion", "cornflower", "oxeye_daisy", "short_grass"]),
        "meadow" => "wildflowers",
        "birch_forest" | "old_growth_birch_forest" if chance(2) == 0 => "wildflowers",
        "cherry_grove" => "pink_petals",
        "pale_garden" => "closed_eyeblossom",
        "swamp" => "blue_orchid",
        "badlands" | "basalt_deltas" | "crimson_forest" | "dappled_forest" | "end_barrens" | "end_highlands" | "end_midlands" | "eroded_badlands" | "frozen_peaks" | "grove" | "ice_caves" | "jagged_peaks" | "lush_caves" | "mangrove_swamp"
        | "mushroom_fields" | "nether_wastes" | "small_end_islands" | "snowy_slopes" | "soul_sand_valley" | "stony_peaks" | "sulfur_caves" | "the_end" | "the_void" | "warped_forest" | "wooded_badlands" => return None,
        _ if chance(3) == 0 => "dandelion",
        _ => "poppy",
    })
}

impl Here<'_> {
    fn whole(&self, p: Pos) -> bool {
        self.state(p).is_some_and(|s| [(0, 1, 0), (0, -1, 0), (0, 0, -1), (1, 0, 0)].into_iter().all(|d| crate::physics::face_full(s, d)))
    }

    fn still_water(&self, p: Pos) -> bool {
        self.state(p).is_some_and(|s| self.shared.world.blocks().name_of(s) == "water" && self.number(s, "level") == 0)
    }

    /// Grass with a tall one in place of it, if there is room.
    fn taller(&self, p: Pos, tall: &str) -> bool {
        if !self.empty(up(p)) || !ground_suits(tall, self.name(down(p, 1))) {
            return false;
        }
        self.set(p, self.with(self.plain(tall), &[("half", "lower")]));
        self.set(up(p), self.with(self.plain(tall), &[("half", "upper")]));
        true
    }

    fn grass(&self, pos: Pos) {
        let ground = self.name(pos);
        for n in 0..128 {
            let Some(at) = wander(up(pos), n / 16, |p| self.name(down(p, 1)) != ground || self.whole(p)) else { continue };
            if self.name(at) == "short_grass" && chance(10) == 0 {
                self.taller(at, "tall_grass");
            }
            if !self.empty(at) {
                continue;
            }
            if chance(8) > 0 {
                self.set(at, self.plain("short_grass"));
            } else if let Some(what) = flower(&self.shared.world.biome_at(at.0, at.1, at.2), at) {
                let mut state = self.plain(what);
                if matches!(what, "wildflowers" | "pink_petals") {
                    state = self.with(state, &[("facing", ROUND[chance(4) as usize].1), ("flower_amount", &(1 + chance(4)).to_string())]);
                }
                self.set(at, state);
            }
        }
    }

    /// Seagrass over the sea floor, and corals where it is warm.
    fn under_water(&self, from: Pos, face: u8) {
        for n in 0..128 {
            let Some(at) = wander(from, n / 16, |p| self.whole(p)) else { continue };
            if self.name(at) == "seagrass" && chance(10) == 0 {
                self.tall_seagrass(at);
            }
            if !self.still_water(at) {
                continue;
            }
            let kinds = ["tube", "brain", "bubble", "fire", "horn"];
            let floor = self.whole(down(at, 1));
            let warm = self.shared.world.biome_at(at.0, at.1, at.2) == "warm_ocean";
            let fan = |facing: &str| self.with(self.plain(&format!("{}_coral_wall_fan", one_of(&kinds))), &[("facing", facing), ("waterlogged", "true")]);
            let wall = |facing: &str| ROUND.iter().any(|r| r.1 == facing && self.whole((at.0 - r.0.0, at.1, at.2 - r.0.2)));
            if warm && n == 0 && face >= 2 {
                let facing = ["north", "south", "west", "east"][usize::from(face).min(5) - 2];
                if wall(facing) {
                    self.set(at, fan(facing));
                    continue;
                }
            }
            match if warm && chance(4) == 0 { chance(16) } else { 0 } {
                0 if floor && self.name(down(at, 1)) != "magma_block" => self.set(at, self.plain("seagrass")),
                k @ 1..=10 if floor => {
                    let kind = one_of(&kinds);
                    let name = if k <= 5 { format!("{kind}_coral") } else { format!("{kind}_coral_fan") };
                    self.set(at, self.with(self.plain(&name), &[("waterlogged", "true")]));
                }
                11.. => {
                    let facing = ROUND[chance(4) as usize].1;
                    if wall(facing) {
                        self.set(at, fan(facing));
                    }
                }
                _ => {}
            }
        }
    }

    fn tall_seagrass(&self, at: Pos) -> bool {
        if !self.still_water(up(at)) {
            return false;
        }
        self.set(at, self.with(self.plain("tall_seagrass"), &[("half", "lower")]));
        self.set(up(at), self.with(self.plain("tall_seagrass"), &[("half", "upper")]));
        true
    }

    /// One like it beside it, on any side where it can stand.
    fn beside(&self, pos: Pos, name: &str) -> bool {
        let first = chance(4) as usize;
        let free = (0..4).map(|n| add(pos, ROUND[(first + n) % 4].0)).find(|p| self.empty(*p) && ground_suits(name, self.name(down(*p, 1))) && !self.empty(down(*p, 1)));
        free.map(|p| self.set(p, self.plain(name))).is_some()
    }

    fn falls(&self, pos: Pos, item: &str) {
        if let Some(item) = crate::drops::item_named(item) {
            let at = (f64::from(pos.0) + 0.5, f64::from(pos.1) + 0.5, f64::from(pos.2) + 0.5);
            self.shared.drops.spawn(&self.shared.players, self.shared.next_entity_id(), at, crate::drops::stack_of(item, 1));
        }
    }

    /// Glow lichen spreads from one of its faces, one way: onto another face of its own block,
    /// along the wall to the block beside it, or round a corner, whichever comes first that it
    /// can (`MultifaceSpreader.spreadFromRandomFaceTowardRandomDirection`).
    fn creep(&self, pos: Pos, name: &str, state: u16) -> bool {
        let blocks = self.shared.world.blocks();
        const SIDES: [((i32, i32, i32), &str); 6] = [((0, -1, 0), "down"), ((0, 1, 0), "up"), ((0, 0, -1), "north"), ((0, 0, 1), "south"), ((-1, 0, 0), "west"), ((1, 0, 0), "east")];
        let shuffled = || {
            let mut order = [0usize, 1, 2, 3, 4, 5];
            for i in (1..6).rev() {
                order.swap(i, chance(i as u32 + 1) as usize);
            }
            order
        };
        // Whether it can grow on the `face` of the block at `q`: room for it there (air, more
        // of itself without that face, or still water) and something whole to cling to.
        let can = |q: Pos, face: usize| -> Option<u16> {
            let existing = self.state(q)?;
            let (d, side) = SIDES[face];
            let own = blocks.name_of(existing) == name;
            let water = blocks.name_of(existing) == "water" && blocks.property(existing, "level") == Some("0");
            if !(blocks.is_air(existing) || own || water) || (own && blocks.property(existing, side) == Some("true")) {
                return None;
            }
            if !self.state(add(q, d)).is_some_and(|s| crate::support::sturdy(s, (-d.0, -d.1, -d.2))) {
                return None;
            }
            Some(if own {
                blocks.changed(existing, &[(side, "true")])
            } else {
                let fresh = blocks.changed(blocks.state_of(name)?, &SIDES.map(|(_, s)| (s, if s == side { "true" } else { "false" })));
                if water { blocks.changed(fresh, &[("waterlogged", "true")]) } else { fresh }
            })
        };
        for from in shuffled() {
            let (f, from_side) = SIDES[from];
            if blocks.property(state, from_side) != Some("true") {
                continue;
            }
            for toward in shuffled() {
                let (t, toward_side) = SIDES[toward];
                // Not along the face's own axis, nor where it has a face already.
                if toward / 2 == from / 2 || blocks.property(state, toward_side) == Some("true") {
                    continue;
                }
                let back = toward ^ 1;
                let spots = [(pos, toward), (add(pos, t), from), (add(add(pos, t), f), back)];
                if let Some((q, grown)) = spots.into_iter().find_map(|(q, face)| Some((q, can(q, face)?))) {
                    self.set(q, grown);
                    return true;
                }
            }
        }
        false
    }
}

/// Bone meal on the side of a block with water before it. Whether it did anything.
pub fn feed_water(shared: &crate::state::Shared, pos: Pos, face: u8) -> bool {
    let here = Here { shared };
    let way = [(0, -1, 0), (0, 1, 0), (0, 0, -1), (0, 0, 1), (-1, 0, 0), (1, 0, 0)][usize::from(face).min(5)];
    let from = add(pos, way);
    let does = here.still_water(from) && here.state(pos).is_some_and(|s| crate::physics::face_full(s, way));
    if does {
        here.under_water(from, face);
    }
    does
}

/// Bone meal on one of these. `None` if it takes none; else whether it did anything.
pub(super) fn feed(here: &Here<'_>, pos: Pos, state: u16) -> Option<bool> {
    let shared = here.shared;
    let blocks = shared.world.blocks();
    let name = blocks.name_of(state);
    let above = up(pos);
    let below = down(pos, 1);
    Some(match name {
        "grass_block" if here.empty(above) => {
            here.grass(pos);
            true
        }
        "moss_block" if here.empty(above) => raise(shared, "moss_patch_bonemeal", above, Vec::new()),
        "pale_moss_carpet" if blocks.property(state, "bottom") != Some("false") => return crate::support::moss_climbs(shared, pos, || true).then_some(true),
        "pale_moss_block" if here.empty(above) => raise(shared, "pale_moss_patch_bonemeal", above, Vec::new()),
        "crimson_nylium" | "warped_nylium" if here.empty(above) => raise(shared, "nylium_bonemeal", above, Vec::new()),
        "netherrack" if here.state(above).is_some_and(|s| blocks.dampening(s) == 0) => {
            let round = |nylium: &str| (-1..=1).any(|x| (-1..=1).any(|y| (-1..=1).any(|z| here.name(add(pos, (x, y, z))) == nylium)));
            let becomes = match (round("crimson_nylium"), round("warped_nylium")) {
                (false, false) => return Some(false),
                (true, true) => one_of(&["crimson_nylium", "warped_nylium"]),
                (true, false) => "crimson_nylium",
                (false, true) => "warped_nylium",
            };
            here.set(pos, here.plain(becomes));
            true
        }
        "brown_mushroom" | "red_mushroom" | "crimson_fungus" | "warped_fungus" => {
            let (what, on) = match name {
                "brown_mushroom" => ("huge_brown_mushroom", ""),
                "red_mushroom" => ("huge_red_mushroom", ""),
                "crimson_fungus" => ("crimson_fungus_planted", "crimson_nylium"),
                _ => ("warped_fungus_planted", "warped_nylium"),
            };
            if !on.is_empty() && here.name(below) != on || !shared.world.grows_trees() {
                return Some(false);
            }
            // Two times in five it takes.
            chance(5) >= 2 || raise(shared, what, pos, vec![(pos, state)])
        }
        "short_grass" => here.taller(pos, "tall_grass"),
        "fern" => here.taller(pos, "large_fern"),
        "short_dry_grass" => {
            here.set(pos, here.plain("tall_dry_grass"));
            true
        }
        "tall_dry_grass" => here.beside(pos, "short_dry_grass"),
        "shelf_mushroom" if here.number(state, "age") == 0 => {
            here.set(pos, here.with(state, &[("age", "1")]));
            true
        }
        "bush" | "firefly_bush" | "red_shrub" => here.beside(pos, name),
        // Glow lichen and sculk vein creep onto a nearby face when fed bone meal.
        // (Sculk veins take no bone meal: only a catalyst spreads them.)
        "glow_lichen" => here.creep(pos, name, state),
        "sunflower" | "lilac" | "rose_bush" | "peony" => {
            here.falls(pos, name);
            true
        }
        "pink_petals" | "wildflowers" => {
            match here.number(state, "flower_amount") {
                4.. => here.falls(pos, name),
                n => here.set(pos, here.with(state, &[("flower_amount", &(n + 1).to_string())])),
            }
            true
        }
        "rooted_dirt" if here.empty(below) => {
            here.set(below, here.plain("hanging_roots"));
            true
        }
        "pale_hanging_moss" => {
            let tip = (0..400).map(|n| down(pos, n)).take_while(|p| here.name(*p) == name).last()?;
            if !here.empty(down(tip, 1)) {
                return Some(false);
            }
            here.set(tip, here.with(state, &[("tip", "false")]));
            here.set(down(tip, 1), here.with(state, &[("tip", "true")]));
            true
        }
        "seagrass" => here.tall_seagrass(pos),
        "sea_pickle" if blocks.property(state, "waterlogged") == Some("true") && here.tagged(below, "coral_blocks") => {
            for x in -2i32..=2 {
                let wide = 2 - x.abs();
                for (z, y) in (-wide..=wide).flat_map(|z| [(z, -1), (z, 0)]) {
                    let at = add(pos, (x, y, z));
                    if at != pos && chance(6) == 0 && here.still_water(at) && here.tagged(down(at, 1), "coral_blocks") {
                        here.set(at, here.with(here.plain("sea_pickle"), &[("pickles", &(1 + chance(4)).to_string()), ("waterlogged", "true")]));
                    }
                }
            }
            here.set(pos, here.with(state, &[("pickles", "4")]));
            true
        }
        "big_dripleaf" | "big_dripleaf_stem" => {
            let top = (0..400).map(|n| (pos.0, pos.1 + n, pos.2)).take_while(|p| here.name(*p).starts_with("big_dripleaf")).last()?;
            let leaf = here.state(top)?;
            grow_dripleaf(here, top, blocks.property(leaf, "facing").unwrap_or("north"), 1)
        }
        "small_dripleaf" => {
            let foot = if blocks.property(state, "half") == Some("upper") { below } else { pos };
            let facing = blocks.property(state, "facing").unwrap_or("north");
            let wet = |p: Pos| here.state(p).is_some_and(|s| blocks.property(s, "waterlogged") == Some("true"));
            for p in [up(foot), foot] {
                here.set(p, if wet(p) { here.plain("water") } else { 0 });
            }
            grow_dripleaf(here, foot, facing, 1 + chance(4) as i32)
        }
        _ => return None,
    })
}

/// A big dripleaf `by` blocks higher than it was, from its leaf (or foot) at `from`.
fn grow_dripleaf(here: &Here<'_>, from: Pos, facing: &str, by: i32) -> bool {
    let wet = |p: Pos| here.state(p).is_some_and(|s| here.shared.world.blocks().fluid_of(s).is_some());
    let high = (1..=by).take_while(|n| here.empty((from.0, from.1 + n, from.2)) || here.still_water((from.0, from.1 + n, from.2))).count() as i32;
    let started = here.name(from) == "big_dripleaf";
    if high == 0 && started {
        return false;
    }
    for n in 0..=high {
        let p = (from.0, from.1 + n, from.2);
        let what = if n == high { "big_dripleaf" } else { "big_dripleaf_stem" };
        here.set(p, here.with(here.plain(what), &[("facing", facing), ("waterlogged", if wet(p) { "true" } else { "false" })]));
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::nature::feed as meal;
    use crate::script::tests::flat;
    use crate::state::Shared;

    fn put(shared: &Shared, p: Pos, block: &str) {
        shared.edit_block(p, shared.world.blocks().parse_state(block).unwrap()).unwrap();
    }

    #[test]
    fn bone_meal_brings_grass_and_flowers() {
        let shared = flat(None);
        let here = Here { shared: &shared };
        assert_eq!(meal(&shared, (0, -61, 0)), Some(true));
        let near = || (-9..=9).flat_map(|x| (-9..=9).map(move |z| (x, -60, z)));
        let green = near().filter(|p| !here.empty(*p)).count();
        assert!((15..=120).contains(&green), "{green}");
        assert!(near().any(|p| here.name(p) == "short_grass"));
        assert!(near().all(|p| matches!(here.name(p), "air" | "short_grass" | "tall_grass" | "dandelion" | "poppy" | "azure_bluet" | "oxeye_daisy" | "cornflower")), "what grows on the plains");
        for (block, becomes) in [("short_grass", "tall_grass"), ("fern", "large_fern"), ("short_dry_grass", "tall_dry_grass")] {
            put(&shared, (20, -59, 20), "air");
            put(&shared, (20, -60, 20), block);
            assert_eq!(meal(&shared, (20, -60, 20)), Some(true), "{block}");
            assert_eq!(here.name((20, -60, 20)), becomes);
        }
        assert_eq!(meal(&shared, (20, -62, 20)), None, "dirt takes none");
        put(&shared, (30, -60, 30), "bush");
        assert_eq!(meal(&shared, (30, -60, 30)), Some(true));
        assert_eq!(ROUND.iter().filter(|r| here.name(add((30, -60, 30), r.0)) == "bush").count(), 1);
    }

    #[test]
    fn glow_lichen_spreads_along_walls_and_round_corners() {
        let shared = flat(None);
        let here = Here { shared: &shared };
        let blocks = shared.world.blocks();
        // On the floor in the open: it can only go along the floor.
        put(&shared, (40, -60, 40), "glow_lichen[down=true]");
        let lichen = |p: Pos| blocks.name_of(here.state(p).unwrap()) == "glow_lichen";
        let around = || [(41, -60, 40), (39, -60, 40), (40, -60, 41), (40, -60, 39)].into_iter().filter(|p| lichen(*p)).count();
        for n in 1..=4 {
            assert_eq!(meal(&shared, (40, -60, 40)), Some(true));
            assert_eq!(around(), n, "one more beside it each time");
        }
        assert!([(41, -60, 40), (39, -60, 40)].into_iter().all(|p| blocks.property(here.state(p).unwrap(), "down") == Some("true")));
        assert_eq!(meal(&shared, (40, -60, 40)), Some(false), "nowhere left to go");
        // Beside a wall it may take the wall's face in its own block.
        put(&shared, (50, -60, 51), "stone");
        put(&shared, (50, -60, 50), "glow_lichen[down=true]");
        for _ in 0..4 {
            meal(&shared, (50, -60, 50));
        }
        assert_eq!(blocks.property(here.state((50, -60, 50)).unwrap(), "south"), Some("true"));
        // On top of a lone block, it goes round the corner and down a side.
        put(&shared, (60, -58, 60), "stone");
        put(&shared, (60, -57, 60), "glow_lichen[down=true]");
        assert_eq!(meal(&shared, (60, -57, 60)), Some(true));
        let sides = [((61, -58, 60), "west"), ((59, -58, 60), "east"), ((60, -58, 61), "north"), ((60, -58, 59), "south")];
        assert_eq!(sides.iter().filter(|(p, face)| lichen(*p) && blocks.property(here.state(*p).unwrap(), face) == Some("true")).count(), 1);
        // A sculk vein takes no bone meal.
        put(&shared, (70, -60, 70), "sculk_vein[down=true]");
        assert_ne!(meal(&shared, (70, -60, 70)), Some(true));
    }

    #[test]
    fn a_mushroom_cap_keeps_its_skin_when_a_neighbour_goes() {
        let shared = flat(None);
        let here = Here { shared: &shared };
        let blocks = shared.world.blocks();
        let all = "down=true,east=true,north=true,south=true,up=true,west=true";
        put(&shared, (40, -58, 40), &format!("red_mushroom_block[{all}]"));
        let face = |p: Pos, side: &str| blocks.property(here.state(p).unwrap(), side) == Some("true");
        // Another cap beside it: the sides that meet lose their skin.
        put(&shared, (41, -58, 40), &format!("red_mushroom_block[{all}]"));
        assert!(!face((40, -58, 40), "east") && !face((41, -58, 40), "west"));
        assert!(face((40, -58, 40), "west") && face((40, -58, 40), "down"));
        // A stem, a brown cap or stone beside it changes nothing.
        put(&shared, (40, -59, 40), "mushroom_stem");
        put(&shared, (39, -58, 40), &format!("brown_mushroom_block[{all}]"));
        put(&shared, (40, -58, 41), "stone");
        assert!(face((40, -58, 40), "down") && face((40, -58, 40), "west") && face((40, -58, 40), "south"));
        // The neighbour gone, the bare side stays bare.
        shared.edit_block((41, -58, 40), 0).unwrap();
        assert!(!face((40, -58, 40), "east"));
    }

    #[test]
    fn bone_meal_works_under_water_and_on_dripleaf() {
        let shared = flat(None);
        let here = Here { shared: &shared };
        let edits: Vec<_> = (-6..=6).flat_map(|x| (-60..-56).flat_map(move |y| (-6..=6).map(move |z| (x, y, z)))).map(|p| (p, here.plain("water"))).collect();
        shared.edit_many(&edits);
        assert!(feed_water(&shared, (0, -61, 0), 1));
        assert!((-6..=6).flat_map(|x| (-6..=6).map(move |z| (x, -60, z))).filter(|p| here.name(*p).ends_with("seagrass")).count() > 10);
        assert!(!feed_water(&shared, (20, -61, 20), 1), "no water there");
        put(&shared, (30, -61, 30), "clay");
        put(&shared, (30, -60, 30), "small_dripleaf[half=lower,facing=east]");
        put(&shared, (30, -59, 30), "small_dripleaf[half=upper,facing=east]");
        assert_eq!(meal(&shared, (30, -60, 30)), Some(true));
        let top = (-60..-50).rev().find(|y| !here.empty((30, *y, 30))).unwrap();
        assert_eq!(here.name((30, top, 30)), "big_dripleaf");
        assert!((-60..top).all(|y| here.name((30, y, 30)) == "big_dripleaf_stem"));
        assert_eq!(meal(&shared, (30, -60, 30)), Some(true));
        assert_eq!(here.name((30, top + 1, 30)), "big_dripleaf");
    }

    #[test]
    fn bone_meal_spreads_red_shrubs() {
        let shared = flat(None);
        let here = Here { shared: &shared };
        let at = (30, -60, 30);
        put(&shared, at, "red_shrub");
        assert_eq!(meal(&shared, at), Some(true));
        assert_eq!(here.name(at), "red_shrub");
        assert_eq!(ROUND.iter().filter(|r| here.name(add(at, r.0)) == "red_shrub").count(), 1);
        // No suitable ground beside it: nothing spreads.
        for r in ROUND {
            let side = add(at, r.0);
            put(&shared, side, "air");
            put(&shared, down(side, 1), "stone");
        }
        assert_eq!(meal(&shared, at), Some(false));
        assert_eq!(ROUND.iter().filter(|r| here.name(add(at, r.0)) == "red_shrub").count(), 0);
    }
}
