//! Creatures built from blocks (`CarvedPumpkinBlock`, `WitherSkullBlock`):
//! a T of soul sand or soul soil with three wither skeleton skulls on top
//! calls up the wither, and a T of iron blocks with a carved pumpkin on top
//! an iron golem. The blocks go and the creature stands in their place.

use crate::state::Shared;

type Pos = (i32, i32, i32);

/// A block was placed at `pos`: if it finishes a wither or an iron golem, that comes to life.
pub fn built(shared: &Shared, pos: Pos) {
    let blocks = shared.world.blocks();
    let name = shared.world.block_at(pos.0, pos.1, pos.2).map_or("", |s| blocks.name_of(s));
    match name {
        "wither_skeleton_skull" | "wither_skeleton_wall_skull" | "carved_pumpkin" | "jack_o_lantern" => {
            try_build(shared, pos);
        }
        // The body may be finished last too, under a head already there.
        "soul_sand" | "soul_soil" | "iron_block" | "snow_block" => {
            for dy in 1..=2 {
                for dx in -2..=2 {
                    for dz in -2..=2 {
                        let at = (pos.0 + dx, pos.1 + dy, pos.2 + dz);
                        let n = shared.world.block_at(at.0, at.1, at.2).map_or("", |s| blocks.name_of(s));
                        if matches!(n, "wither_skeleton_skull" | "wither_skeleton_wall_skull" | "carved_pumpkin" | "jack_o_lantern") && try_build(shared, at) {
                            return;
                        }
                    }
                }
            }
        }
        _ => {}
    }
}

/// Tries every way the creature whose head is at `head_pos` could be built round it.
fn try_build(shared: &Shared, head_pos: Pos) -> bool {
    let blocks = shared.world.blocks();
    let name_at = |p: Pos| shared.world.block_at(p.0, p.1, p.2).map_or("", |s| blocks.name_of(s));
    let empty = |p: Pos| shared.world.block_at(p.0, p.1, p.2).is_some_and(|s| blocks.is_air(s));
    let wither = matches!(name_at(head_pos), "wither_skeleton_skull" | "wither_skeleton_wall_skull");
    if !wither && small_golem(shared, head_pos) {
        return true;
    }
    let is_head = |n: &str| if wither { matches!(n, "wither_skeleton_skull" | "wither_skeleton_wall_skull") } else { matches!(n, "carved_pumpkin" | "jack_o_lantern") };
    let is_body = |n: &str| if wither { matches!(n, "soul_sand" | "soul_soil") } else { n == "iron_block" };
    for axis in [(1, 0), (0, 1)] {
        // The head is one of the three along the top (the wither) or the middle one (the golem).
        let offsets: &[i32] = if wither { &[-2, -1, 0] } else { &[-1] };
        for &start in offsets {
            let col = |i: i32, dy: i32| (head_pos.0 + axis.0 * (start + i), head_pos.1 + dy, head_pos.2 + axis.1 * (start + i));
            let top_ok = (0..3).all(|i| if wither || i == 1 { is_head(name_at(col(i, 0))) } else { empty(col(i, 0)) });
            let arms_ok = (0..3).all(|i| is_body(name_at(col(i, -1))));
            let foot_ok = is_body(name_at(col(1, -2))) && empty(col(0, -2)) && empty(col(2, -2));
            if !(top_ok && arms_ok && foot_ok) {
                continue;
            }
            // The blocks go, with their breaking dust, and the creature stands where the foot was.
            let mut parts: Vec<Pos> = (0..3).map(|i| col(i, -1)).collect();
            parts.push(col(1, -2));
            if wither {
                parts.extend((0..3).map(|i| col(i, 0)));
            } else {
                parts.push(col(1, 0));
            }
            for p in parts {
                if let Some(state) = shared.world.block_at(p.0, p.1, p.2) {
                    shared.players.broadcast_near(crate::players::frame(&titan_protocol::packets::play::LevelEvent { event: 2001, pos: p, data: i32::from(state) }), p.0, p.2);
                }
                let _ = shared.edit_block(p, 0);
            }
            let foot = col(1, -2);
            let at = (f64::from(foot.0) + 0.5, f64::from(foot.1) + 0.05, f64::from(foot.2) + 0.5);
            let name = if wither { "wither" } else { "iron_golem" };
            shared.mobs.summon(shared, name, at);
            // Players close by when it was called up earn its advancement.
            for (uuid, p) in shared.players.targets_all() {
                if (p.0 - at.0).powi(2) + (p.1 - at.1).powi(2) + (p.2 - at.2).powi(2) < 25.0 {
                    crate::advancements::award(shared, uuid, "summoned_entity", &crate::advancements::Event { entity: Some(name), ..Default::default() });
                }
            }
            return true;
        }
    }
    false
}

/// Puts a head where one is all that a golem or a wither still wants, and brings it to life
/// (a dispenser does this). False, and nothing put down, where it wants more than that.
pub fn finish(shared: &Shared, at: Pos, head: &str) -> bool {
    let blocks = shared.world.blocks();
    let name_at = |p: Pos| shared.world.block_at(p.0, p.1, p.2).map_or("", |s| blocks.name_of(s));
    let below = name_at((at.0, at.1 - 1, at.2));
    let could = if head == "carved_pumpkin" { matches!(below, "snow_block" | "iron_block") || copper_chest_of(below).is_some_and(|c| blocks.state_of(&c).is_some()) } else { matches!(below, "soul_sand" | "soul_soil") };
    let Some(state) = blocks.state_of(head).filter(|_| could) else { return false };
    if shared.edit_block(at, state).is_err() {
        return false;
    }
    if head == "carved_pumpkin" {
        built(shared, at);
        if name_at(at) != head {
            return true;
        }
        let _ = shared.edit_block(at, 0);
        return false;
    }
    // A skull goes down wherever it stands on a body with room for it, the last or not.
    built(shared, at);
    if name_at(at) != head {
        return true;
    }
    let _ = shared.edit_block(at, 0);
    false
}

/// The chest a block of copper becomes, as weathered and as waxed as the block was.
fn copper_chest_of(block: &str) -> Option<String> {
    let plain = block.strip_suffix("_block").unwrap_or(block);
    plain.ends_with("copper").then(|| format!("{plain}_chest"))
}

/// A pumpkin on two blocks of snow is a snow golem; on a block of copper, a
/// copper golem, and the copper is the chest it keeps.
fn small_golem(shared: &Shared, head: Pos) -> bool {
    let blocks = shared.world.blocks();
    let name_at = |p: Pos| shared.world.block_at(p.0, p.1, p.2).map_or("", |s| blocks.name_of(s));
    let (below, foot) = ((head.0, head.1 - 1, head.2), (head.0, head.1 - 2, head.2));
    let dust = |p: Pos| {
        if let Some(state) = shared.world.block_at(p.0, p.1, p.2) {
            shared.players.broadcast_near(crate::players::frame(&titan_protocol::packets::play::LevelEvent { event: 2001, pos: p, data: i32::from(state) }), p.0, p.2);
        }
    };
    let copper = name_at(below).to_owned();
    let (name, stands) = if name_at(below) == "snow_block" && name_at(foot) == "snow_block" {
        for p in [head, below, foot] {
            dust(p);
            let _ = shared.edit_block(p, 0);
        }
        ("snow_golem", foot)
    } else if let Some(chest) = copper_chest_of(name_at(below)).and_then(|chest| blocks.parse_state(&chest).ok()) {
        dust(head);
        let _ = shared.edit_block(head, 0);
        let _ = shared.edit_block(below, chest);
        ("copper_golem", head)
    } else {
        return false;
    };
    let at = (f64::from(stands.0) + 0.5, f64::from(stands.1) + 0.05, f64::from(stands.2) + 0.5);
    shared.mobs.summon(shared, name, at);
    if name == "copper_golem" {
        shared.mobs.golem_of_copper(shared, at, &copper);
    }
    for (uuid, p) in shared.players.targets_all() {
        if (p.0 - at.0).powi(2) + (p.1 - at.1).powi(2) + (p.2 - at.2).powi(2) < 25.0 {
            crate::advancements::award(shared, uuid, "summoned_entity", &crate::advancements::Event { entity: Some(name), ..Default::default() });
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    fn flat() -> std::sync::Arc<Shared> {
        let config = crate::config::Config { world_dir: std::path::PathBuf::new(), world_type: "flat".to_owned(), online_mode: false, ..Default::default() };
        std::sync::Arc::new(Shared::new(config, Default::default()).unwrap())
    }

    fn put(shared: &Shared, pos: Pos, name: &str) {
        shared.edit_block(pos, shared.world.blocks().parse_state(name).unwrap()).unwrap();
    }

    #[test]
    fn a_pumpkin_on_snow_or_copper_is_a_small_golem() {
        let shared = flat();
        put(&shared, (5, -60, 5), "snow_block");
        put(&shared, (5, -59, 5), "snow_block");
        built(&shared, (5, -59, 5));
        put(&shared, (5, -58, 5), "carved_pumpkin[facing=north]");
        built(&shared, (5, -58, 5));
        let air = |p: Pos| shared.world.blocks().is_air(shared.world.block_at(p.0, p.1, p.2).unwrap());
        assert!(air((5, -60, 5)) && air((5, -59, 5)) && air((5, -58, 5)));
        put(&shared, (9, -60, 9), "exposed_copper");
        put(&shared, (9, -59, 9), "carved_pumpkin[facing=north]");
        built(&shared, (9, -59, 9));
        assert!(air((9, -59, 9)));
        assert_eq!(shared.world.blocks().name_of(shared.world.block_at(9, -60, 9).unwrap()), "exposed_copper_chest");
        let types: Vec<i32> = shared.mobs.bodies().iter().filter_map(|b| shared.mobs.type_of(b.0)).collect();
        assert!(types.contains(&126) && types.contains(&28), "{types:?}");
    }

    #[test]
    fn a_t_of_soul_sand_and_three_skulls_calls_up_the_wither() {
        let shared = flat();
        for x in 0..3 {
            put(&shared, (x, -59, 0), "soul_sand");
        }
        put(&shared, (1, -60, 0), "soul_soil");
        put(&shared, (0, -58, 0), "wither_skeleton_skull");
        put(&shared, (2, -58, 0), "wither_skeleton_skull");
        built(&shared, (2, -58, 0));
        assert!(!shared.world.blocks().is_air(shared.world.block_at(1, -60, 0).unwrap()), "not finished yet");
        put(&shared, (1, -58, 0), "wither_skeleton_skull");
        built(&shared, (1, -58, 0));
        for p in [(0, -59, 0), (1, -60, 0), (1, -58, 0)] {
            assert!(shared.world.blocks().is_air(shared.world.block_at(p.0, p.1, p.2).unwrap()));
        }
        assert!(shared.mobs.bodies().iter().any(|b| (b.1 .0 - 1.5).abs() < 0.01 && b.2 > 3.0), "the wither is there");
    }

    #[test]
    fn iron_blocks_and_a_pumpkin_make_an_iron_golem() {
        let shared = flat();
        put(&shared, (5, -60, 5), "iron_block");
        put(&shared, (5, -59, 4), "iron_block");
        put(&shared, (5, -59, 5), "iron_block");
        put(&shared, (5, -59, 6), "iron_block");
        put(&shared, (5, -58, 5), "carved_pumpkin[facing=north]");
        built(&shared, (5, -58, 5));
        assert!(shared.world.blocks().is_air(shared.world.block_at(5, -59, 5).unwrap()));
        assert_eq!(shared.mobs.bodies().len(), 1);
    }
}
