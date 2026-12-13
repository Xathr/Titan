//! Amethyst geodes: shells of rock round a hollow lined with crystals.

use std::collections::HashSet;
use std::sync::OnceLock;

use serde_json::Value;

use super::{Ctx, IntProvider, Region, Wg, bare, state_spec, tag_members};
use crate::density::Data;
use crate::noise::{NoiseParameters, NoiseStack, NormalNoise};
use crate::random::LegacyRandom;
use crate::surface::{AIR, Palette};

pub(super) struct Geode {
    filling: u16,
    inner: u16,
    alternate_inner: u16,
    middle: u16,
    outer: u16,
    invalid: HashSet<String>,
    cannot_replace: HashSet<String>,
    /// The four crystal growths: for each, the block by facing (down, up, north, south, west, east) and waterlogged.
    buds: Vec<[[u16; 2]; 6]>,
    layers: [f64; 4],
    crack_chance: f64,
    base_crack_size: f64,
    crack_point_offset: i32,
    potential_chance: f64,
    alternate_chance: f64,
    requires_alternate: bool,
    outer_wall: IntProvider,
    outer_wall_max: i32,
    points: IntProvider,
    point_offset: IntProvider,
    min_gen: i32,
    max_gen: i32,
    noise_multiplier: f64,
    invalid_threshold: i32,
    noise: OnceLock<NoiseStack>,
}

pub(super) fn parse_geode(data: &Data, config: &Value, palette: &mut Palette) -> Option<Geode> {
    let blocks = &config["blocks"];
    let tag_or_list = |v: &Value| -> HashSet<String> {
        let mut set = HashSet::new();
        match v {
            Value::String(s) => match s.strip_prefix('#') {
                Some(tag) => tag_members(data, tag, &mut set),
                None => {
                    set.insert(bare(s).to_owned());
                }
            },
            Value::Array(list) => {
                for s in list.iter().filter_map(Value::as_str) {
                    set.insert(bare(s).to_owned());
                }
            }
            _ => {}
        }
        set
    };
    let num = |v: &Value, key: &str, default: f64| v.get(key).and_then(Value::as_f64).unwrap_or(default);
    let layers = &config["layers"];
    let crack = &config["crack"];
    let facings = ["down", "up", "north", "south", "west", "east"];
    let buds = blocks["inner_placements"]
        .as_array()?
        .iter()
        .map(|b| {
            let name = bare(b.as_str().or_else(|| b["Name"].as_str())?).to_owned();
            let mut out = [[0u16; 2]; 6];
            for (i, facing) in facings.iter().enumerate() {
                for (w, waterlogged) in [false, true].iter().enumerate() {
                    out[i][w] = palette.id(&format!("{name}[facing={facing},waterlogged={waterlogged}]"));
                }
            }
            Some(out)
        })
        .collect::<Option<Vec<_>>>()?;
    let outer_wall = config.get("outer_wall_distance").map_or(Some(IntProvider::Uniform(4, 5)), IntProvider::parse)?;
    let (_, outer_wall_max) = outer_wall.bounds()?;
    Some(Geode {
        filling: palette.id(&state_spec(&blocks["filling_provider"])?),
        inner: palette.id(&state_spec(&blocks["inner_layer_provider"])?),
        alternate_inner: palette.id(&state_spec(&blocks["alternate_inner_layer_provider"])?),
        middle: palette.id(&state_spec(&blocks["middle_layer_provider"])?),
        outer: palette.id(&state_spec(&blocks["outer_layer_provider"])?),
        invalid: tag_or_list(&blocks["invalid_blocks"]),
        cannot_replace: tag_or_list(&blocks["cannot_replace"]),
        buds,
        layers: [num(layers, "filling", 1.7), num(layers, "inner_layer", 2.2), num(layers, "middle_layer", 3.2), num(layers, "outer_layer", 4.2)],
        crack_chance: num(crack, "generate_crack_chance", 1.0),
        base_crack_size: num(crack, "base_crack_size", 2.0),
        crack_point_offset: num(crack, "crack_point_offset", 2.0) as i32,
        potential_chance: num(config, "use_potential_placements_chance", 0.35),
        alternate_chance: num(config, "use_alternate_layer0_chance", 0.0),
        requires_alternate: config.get("placements_require_layer0_alternate").and_then(Value::as_bool).unwrap_or(true),
        outer_wall,
        outer_wall_max,
        points: config.get("distribution_points").map_or(Some(IntProvider::Uniform(3, 4)), IntProvider::parse)?,
        point_offset: config.get("point_offset").map_or(Some(IntProvider::Uniform(1, 2)), IntProvider::parse)?,
        min_gen: config.get("min_gen_offset").and_then(Value::as_i64).unwrap_or(-16) as i32,
        max_gen: config.get("max_gen_offset").and_then(Value::as_i64).unwrap_or(16) as i32,
        noise_multiplier: num(config, "noise_multiplier", 0.05),
        invalid_threshold: config["invalid_blocks_threshold"].as_i64()? as i32,
        noise: OnceLock::new(),
    })
}

fn dist_sq(a: (i32, i32, i32), b: (i32, i32, i32)) -> f64 {
    let (dx, dy, dz) = (f64::from(a.0 - b.0), f64::from(a.1 - b.1), f64::from(a.2 - b.2));
    dx * dx + dy * dy + dz * dz
}

pub(super) fn place_geode(g: &Geode, region: &mut Region, random: &mut Wg, origin: (i32, i32, i32), ctx: &Ctx) -> bool {
    let noise = g.noise.get_or_init(|| {
        NormalNoise::from_parameters(&NoiseParameters { first_octave: -4, amplitudes: vec![1.0] }).create_legacy(&mut LegacyRandom::new(ctx.seed))
    });
    let mut points: Vec<((i32, i32, i32), i32)> = Vec::new();
    let num_points = g.points.sample(random);
    let mut crack_points: Vec<(i32, i32, i32)> = Vec::new();
    let crack_size_adjustment = f64::from(num_points) / f64::from(g.outer_wall_max);
    let inner_air = 1.0 / g.layers[0].sqrt();
    let innermost = 1.0 / (g.layers[1] + crack_size_adjustment).sqrt();
    let inner_crust = 1.0 / (g.layers[2] + crack_size_adjustment).sqrt();
    let outer_crust = 1.0 / (g.layers[3] + crack_size_adjustment).sqrt();
    let crack_size = 1.0 / (g.base_crack_size + random.next_double() / 2.0 + if num_points > 3 { crack_size_adjustment } else { 0.0 }).sqrt();
    let should_crack = f64::from(random.next_float()) < g.crack_chance;
    let mut invalid_points = 0;
    for _ in 0..num_points {
        let x = g.outer_wall.sample(random);
        let y = g.outer_wall.sample(random);
        let z = g.outer_wall.sample(random);
        let pos = (origin.0 + x, origin.1 + y, origin.2 + z);
        let id = region.get(pos.0, pos.1, pos.2);
        if id == AIR || g.invalid.contains(ctx.name(id)) {
            invalid_points += 1;
            if invalid_points > g.invalid_threshold {
                return false;
            }
        }
        points.push((pos, g.point_offset.sample(random)));
    }
    if should_crack {
        let offset_index = random.next_int_bounded(4);
        let crack_offset = num_points * 2 + 1;
        let (dx, dz) = match offset_index {
            0 => (crack_offset, 0),
            1 => (0, crack_offset),
            2 => (crack_offset, crack_offset),
            _ => (0, 0),
        };
        for dy in [7, 5, 1] {
            crack_points.push((origin.0 + dx, origin.1 + dy, origin.2 + dz));
        }
    }
    let mut potential: Vec<(i32, i32, i32)> = Vec::new();
    let can_replace = |ctx: &Ctx, id: u16| !g.cannot_replace.contains(ctx.name(id));
    let safe_set = |region: &mut Region, ctx: &Ctx, pos: (i32, i32, i32), block: u16| {
        if can_replace(ctx, region.get(pos.0, pos.1, pos.2)) {
            region.set(pos.0, pos.1, pos.2, block);
        }
    };
    for z in origin.2 + g.min_gen..=origin.2 + g.max_gen {
        for y in origin.1 + g.min_gen..=origin.1 + g.max_gen {
            for x in origin.0 + g.min_gen..=origin.0 + g.max_gen {
                let pos = (x, y, z);
                let noise_offset = f64::from(noise.get(f64::from(x), f64::from(y), f64::from(z))) * g.noise_multiplier;
                let mut shell = 0.0;
                for (point, offset) in &points {
                    shell += 1.0 / (dist_sq(pos, *point) + f64::from(*offset)).sqrt() + noise_offset;
                }
                if shell < outer_crust {
                    continue;
                }
                if shell >= inner_air {
                    safe_set(region, ctx, pos, g.filling);
                    continue;
                }
                let mut crack_sum = 0.0;
                for point in &crack_points {
                    crack_sum += 1.0 / (dist_sq(pos, *point) + f64::from(g.crack_point_offset)).sqrt() + noise_offset;
                }
                if should_crack && crack_sum >= crack_size {
                    safe_set(region, ctx, pos, AIR);
                    continue;
                }
                if shell >= innermost {
                    let alternate = f64::from(random.next_float()) < g.alternate_chance;
                    safe_set(region, ctx, pos, if alternate { g.alternate_inner } else { g.inner });
                    if (g.requires_alternate && !alternate) || !(f64::from(random.next_float()) < g.potential_chance) {
                        continue;
                    }
                    potential.push(pos);
                    continue;
                }
                if shell >= inner_crust {
                    safe_set(region, ctx, pos, g.middle);
                    continue;
                }
                safe_set(region, ctx, pos, g.outer);
            }
        }
    }
    const DIRS: [(i32, i32, i32); 6] = [(0, -1, 0), (0, 1, 0), (0, 0, -1), (0, 0, 1), (-1, 0, 0), (1, 0, 0)];
    'crystals: for crystal in potential {
        let bud = &g.buds[random.next_int_bounded(g.buds.len() as i32) as usize];
        for (facing, d) in DIRS.iter().enumerate() {
            let place = (crystal.0 + d.0, crystal.1 + d.1, crystal.2 + d.2);
            let state = region.get(place.0, place.1, place.2);
            let waterlogged = ctx.is_source_water(state);
            if !(state == AIR || ctx.is_source_water(state)) {
                continue;
            }
            safe_set(region, ctx, place, bud[facing][usize::from(waterlogged)]);
            continue 'crystals;
        }
    }
    true
}
