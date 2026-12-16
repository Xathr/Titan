//! Structure templates: ready-made shapes of blocks the game keeps in files
//! and stamps into the world, turned one of four ways. Sulfur springs, the
//! desert well and fossils are made of them.

use std::collections::{HashMap, HashSet};
use std::sync::OnceLock;

use serde_json::Value;

use super::{Ctx, Heightmap, MAX_GEN_Y, MIN_Y, Region, Wg, bare, state_spec, tag_members};
use crate::density::Data;
use crate::surface::{AIR, Palette};

type Pos = (i32, i32, i32);

/// A template as it is stored: its size, the states it uses and its blocks.
struct Raw {
    size: Pos,
    palette: Vec<String>,
    /// Position, state, and whether the block carries extra data.
    blocks: Vec<(Pos, usize, bool)>,
}

fn raw_templates() -> &'static HashMap<String, Raw> {
    static ALL: OnceLock<HashMap<String, Raw>> = OnceLock::new();
    ALL.get_or_init(|| {
        let mut all = HashMap::new();
        let mut current: Option<(String, Raw)> = None;
        for line in include_str!("../../data/templates.txt").lines() {
            let mut parts = line.split(' ');
            let kind = parts.next().unwrap_or("");
            let mut int = || parts.next().and_then(|p| p.parse::<i32>().ok()).unwrap_or(0);
            match kind {
                "T" => {
                    if let Some((name, raw)) = current.take() {
                        all.insert(name, raw);
                    }
                    let name = line.split(' ').nth(1).unwrap_or("").to_owned();
                    let _ = int();
                    current = Some((name, Raw { size: (int(), int(), int()), palette: Vec::new(), blocks: Vec::new() }));
                }
                "P" => {
                    if let Some((_, raw)) = &mut current {
                        raw.palette.push(line[2..].to_owned());
                    }
                }
                "B" => {
                    let pos = (int(), int(), int());
                    let state = int() as usize;
                    if let Some((_, raw)) = &mut current {
                        raw.blocks.push((pos, state, line.ends_with(" n")));
                    }
                }
                _ => {}
            }
        }
        if let Some((name, raw)) = current {
            all.insert(name, raw);
        }
        all
    })
}

/// A block state turned a quarter, a half or three quarters round (clockwise).
fn rotated(spec: &str, rotation: usize) -> String {
    if rotation % 2 == 1 {
        if spec.contains("axis=x") {
            return spec.replace("axis=x", "axis=z");
        }
        if spec.contains("axis=z") {
            return spec.replace("axis=z", "axis=x");
        }
    }
    const ROUND: [&str; 4] = ["north", "east", "south", "west"];
    for (i, side) in ROUND.iter().enumerate() {
        let from = format!("facing={side}");
        if spec.contains(&from) {
            return spec.replace(&from, &format!("facing={}", ROUND[(i + rotation) % 4]));
        }
    }
    spec.to_owned()
}

/// Whether the game sorts a block among the full ones (they are placed first).
fn full_block(name: &str) -> bool {
    !(matches!(name, "air" | "water" | "lava") || name.ends_with("_slab") || name.ends_with("_stairs") || name.ends_with("_spike"))
}

struct Block {
    pos: Pos,
    /// The state for each of the four turns.
    states: [u16; 4],
    /// The same with water in it, for blocks that can hold water.
    wet: Option<[u16; 4]>,
}

pub(super) struct Template {
    size: Pos,
    blocks: Vec<Block>,
}

impl Template {
    fn load(name: &str, palette: &mut Palette) -> Option<Self> {
        let raw = raw_templates().get(bare(name))?;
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
        Some(Self { size: raw.size, blocks: order.into_iter().map(|&(pos, state, _)| Block { pos, states: states[state].0, wet: states[state].1 }).collect() })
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

/// What the game does to each block of a template before placing it.
enum Processor {
    /// Leaves blocks out at random.
    Rot(f32),
    /// Leaves alone what is already there, if it is one of these.
    Protected(HashSet<String>),
    /// Swaps one block for another.
    Rule(Vec<(String, u16)>),
}

fn parse_processors(data: &Data, value: &Value, palette: &mut Palette) -> Option<Vec<Processor>> {
    let list = match value {
        Value::String(name) => data.processor_list(name)?,
        inline => inline,
    };
    list["processors"]
        .as_array()?
        .iter()
        .map(|p| {
            Some(match bare(p["processor_type"].as_str()?) {
                "block_rot" if p.get("rottable_blocks").is_none() => Processor::Rot(p["integrity"].as_f64()? as f32),
                "protected_blocks" => {
                    let mut set = HashSet::new();
                    tag_members(data, bare(p["value"].as_str()?.trim_start_matches('#')), &mut set);
                    Processor::Protected(set)
                }
                "rule" => Processor::Rule(
                    p["rules"]
                        .as_array()?
                        .iter()
                        .map(|rule| {
                            let always = bare(rule["location_predicate"]["predicate_type"].as_str()?) == "always_true";
                            let block = bare(rule["input_predicate"]["predicate_type"].as_str()?) == "block_match";
                            let output = match &rule["output_state"] {
                                Value::String(name) => bare(name).to_owned(),
                                state => state_spec(state)?,
                            };
                            (always && block && rule.get("position_predicate").is_none()).then(|| Some((bare(rule["input_predicate"]["block"].as_str()?).to_owned(), palette.id(&output))))?
                        })
                        .collect::<Option<_>>()?,
                ),
                _ => return None,
            })
        })
        .collect()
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
fn stamp(template: &Template, region: &mut Region, ctx: &Ctx, position: Pos, rotation: usize, bounds: Option<[i32; 4]>, processors: &[Processor], random: &mut Wg) -> bool {
    // The game picks one of the template's palettes; there is only ever one, but the pick is still rolled.
    random.next_int_bounded(1);
    if template.blocks.is_empty() {
        return false;
    }
    // First decide every block, then place them: the choices do not see the blocks placed.
    let mut chosen: Vec<(Pos, u16, Option<u16>)> = Vec::with_capacity(template.blocks.len());
    'blocks: for block in &template.blocks {
        let turned = turn(block.pos, rotation);
        let pos = (turned.0 + position.0, turned.1 + position.1, turned.2 + position.2);
        if bounds.is_some_and(|b| pos.0 < b[0] || pos.2 < b[1] || pos.0 > b[2] || pos.2 > b[3]) {
            continue;
        }
        let (mut state, mut wet) = (block.states[rotation], block.wet.map(|w| w[rotation]));
        for processor in processors {
            match processor {
                Processor::Rot(integrity) => {
                    if random.next_float() > *integrity {
                        continue 'blocks;
                    }
                }
                Processor::Protected(set) => {
                    if set.contains(ctx.name(region.get(pos.0, pos.1, pos.2))) {
                        continue 'blocks;
                    }
                }
                Processor::Rule(rules) => {
                    if let Some((_, output)) = rules.iter().find(|(input, _)| input == ctx.name(state)) {
                        (state, wet) = (*output, None);
                    }
                }
            }
        }
        chosen.push((pos, state, wet));
    }
    let mut placed: Vec<Pos> = Vec::with_capacity(chosen.len());
    let mut to_fill: Vec<(Pos, u16)> = Vec::new();
    let mut locked: HashSet<Pos> = HashSet::new();
    for (pos, state, wet) in chosen {
        if !(MIN_Y..=MAX_GEN_Y).contains(&pos.1) {
            continue;
        }
        let previous = region.get(pos.0, pos.1, pos.2);
        if !region.set(pos.0, pos.1, pos.2, state) {
            continue;
        }
        placed.push(pos);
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
    // Last, each new block settles against its neighbours: spikes standing on
    // one another take the shape of their place in the stack.
    for pos in placed {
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
    stamp(template, region, ctx, (origin.0 + dx, origin.1, origin.2 + dz), rotation, None, &feature.processors, random)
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
    stamp(bones, region, ctx, target, rotation, Some(bounds), &fossil.bone_processors, random);
    stamp(overlay, region, ctx, target, rotation, Some(bounds), &fossil.overlay_processors, random);
    true
}
