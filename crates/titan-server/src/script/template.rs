//! `/place template`: the game's own structure templates, ones from data
//! packs (`data/<pack>/structure/<name>.nbt`) and ones saved in the world's
//! `generated` folder, turned, flipped or with only part of their blocks.

use std::collections::{HashMap, HashSet};

use titan_worldgen::random::{LegacyRandom, position_seed};

use super::{Cell, Res, Source, full};
use crate::nbt::Tag;

/// How a template is put down.
pub struct How {
    /// Quarter turns clockwise.
    pub rotation: u8,
    /// 0 none, 1 north for south, 2 east for west.
    pub mirror: u8,
    /// The share of its blocks that are placed.
    pub whole: f32,
    /// What picks them (0: something else each time).
    pub seed: i64,
    /// Without the entities it comes with.
    pub alone: bool,
}

/// A part of the world to make a template of.
pub struct Part {
    /// Its lowest corner.
    pub at: Cell,
    pub size: Cell,
    /// Whether the creatures and things in it go in.
    pub entities: bool,
    /// Whether air does.
    pub air: bool,
    /// Whether it is written down, or only known until the server stops.
    pub disk: bool,
}

/// A block of a template: where, which of the palette's states, and what it holds.
type Block = (Cell, usize, Option<Tag>);

/// A template, read.
struct Template {
    size: Cell,
    palettes: Vec<Vec<u16>>,
    blocks: Vec<Block>,
    /// The loot tables of its containers.
    loot: HashMap<Cell, String>,
    entities: Vec<((f64, f64, f64), Cell, Tag)>,
}

fn cell(tag: Option<&Tag>) -> Option<Cell> {
    let l = tag?.as_list()?;
    Some((l.first()?.as_int()?, l.get(1)?.as_int()?, l.get(2)?.as_int()?))
}

fn number(tag: &Tag) -> f64 {
    match tag {
        Tag::Double(v) => *v,
        Tag::Float(v) => f64::from(*v),
        other => f64::from(other.as_int().unwrap_or(0)),
    }
}

impl Template {
    /// One of the game's own.
    fn own(name: &str) -> Option<Self> {
        if name == "empty" {
            // One block of air: the game's own test has nothing to build.
            return Some(Self { size: (1, 1, 1), palettes: vec![vec![0]], blocks: vec![((0, 0, 0), 0, None)], loot: HashMap::new(), entities: Vec::new() });
        }
        let raw = titan_worldgen::templates::raw(name)?;
        let states = |specs: &[String]| specs.iter().map(|s| state(s).unwrap_or(0)).collect::<Vec<u16>>();
        // (With more than one list, the first is one of those picked from.)
        let mut palettes: Vec<Vec<u16>> = std::iter::once(&raw.palette).chain(&raw.other_palettes).map(|p| states(p)).collect();
        let nothing = Tag::Compound(Vec::new());
        // Its connectors and notes are blocks like any other when it is put down by itself.
        let marker = state("structure_block[mode=data]").unwrap_or(0);
        let note = |text: &str| crate::nbt::compound([("mode", Tag::String("DATA".to_owned())), ("metadata", Tag::String(text.to_owned()))]);
        let own = raw.jigsaws.iter().map(|j| (j.pos, jigsaw_state(j), jigsaw_data(j))).chain(raw.markers.iter().map(|(pos, text)| (*pos, marker, note(text))));
        let mut more = Vec::new();
        for (pos, state, data) in own {
            more.push((pos, palettes[0].len(), Some(data)));
            palettes.iter_mut().for_each(|p| p.push(state));
        }
        Some(Self {
            size: raw.size,
            palettes,
            blocks: raw.blocks.iter().map(|(pos, state, data)| (*pos, *state, data.then(|| nothing.clone()))).chain(more).collect(),
            loot: raw.loot.clone(),
            entities: raw.creatures.iter().map(|(pos, kind)| ((f64::from(pos.0) + 0.5, f64::from(pos.1), f64::from(pos.2) + 0.5), *pos, crate::nbt::compound([("id", Tag::String(full(kind)))]))).collect(),
        })
    }

    /// One written by the game (a structure block's, or a pack's).
    fn read(raw: &[u8]) -> Option<Self> {
        let raw = if raw.starts_with(&[0x1F, 0x8B]) { crate::nbt::ungzip(raw).ok()? } else { raw.to_vec() };
        let root = crate::nbt::read_root(&raw).ok()?;
        let version = root.get("DataVersion").and_then(Tag::as_int).unwrap_or(crate::upgrade::UNKNOWN);
        let states = |list: &Tag| list.as_list().unwrap_or(&[]).iter().map(|e| crate::upgrade::state(e, version)).collect::<Vec<u16>>();
        let palettes = match root.get("palettes").and_then(Tag::as_list) {
            Some(all) if !all.is_empty() => all.iter().map(states).collect(),
            _ => vec![states(root.get("palette")?)],
        };
        let blocks = root.get("blocks")?.as_list()?.iter().filter_map(|b| Some((cell(b.get("pos"))?, usize::try_from(b.get("state")?.as_int()?).ok()?, b.get("nbt").cloned().map(|mut d| { crate::upgrade::held(&mut d, version); d })))).collect();
        let entities = root.get("entities").and_then(Tag::as_list).unwrap_or(&[]).iter().filter_map(|e| {
            let at = e.get("pos")?.as_list()?;
            Some(((number(at.first()?), number(at.get(1)?), number(at.get(2)?)), cell(e.get("blockPos"))?, e.get("nbt")?.clone()))
        });
        Some(Self { size: cell(root.get("size"))?, palettes, blocks, loot: HashMap::new(), entities: entities.collect() })
    }

    /// The one of that name: the world's own first, then a pack's, then the game's.
    fn find(src: &Source, name: &str) -> Option<Self> {
        let id = full(name);
        let (space, path) = id.split_once(':')?;
        let fine = |s: &str| !s.is_empty() && !s.contains("..") && s.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"_-./".contains(&b));
        if !fine(space) || !fine(path) || path.starts_with('/') || space.contains('/') {
            return None;
        }
        let script = &src.shared.script;
        if let Some(raw) = script.template(&id) {
            return Self::read(&raw);
        }
        let saved = script.world().and_then(|dir| ["structure", "structures"].iter().find_map(|k| std::fs::read(dir.join("generated").join(space).join(k).join(format!("{path}.nbt"))).ok()));
        if let Some(raw) = saved {
            return Self::read(&raw);
        }
        if let Some(raw) = script.packs().templates.get(&id) {
            return Self::read(raw);
        }
        if space == "minecraft" { Self::own(path) } else { None }
    }
}

/// The block a connector of a template is.
pub fn jigsaw_state(j: &titan_worldgen::templates::Jigsaw) -> u16 {
    const SIDES: [&str; 6] = ["down", "up", "north", "south", "west", "east"];
    let side = |d: u8| SIDES[usize::from(d).min(5)];
    state(&format!("jigsaw[orientation={}_{}]", side(j.front), side(j.top))).unwrap_or(0)
}

/// What that block holds.
pub fn jigsaw_data(j: &titan_worldgen::templates::Jigsaw) -> Tag {
    let named = |s: &str| Tag::String(if s.is_empty() { "minecraft:empty".to_owned() } else { full(s) });
    crate::nbt::compound([
        ("name", named(&j.name)),
        ("target", named(&j.target)),
        ("pool", named(&j.pool)),
        ("final_state", Tag::String(full(&j.final_state))),
        ("joint", Tag::String(if j.rollable { "rollable" } else { "aligned" }.to_owned())),
        ("placement_priority", Tag::Int(j.placement_priority)),
        ("selection_priority", Tag::Int(j.selection_priority)),
    ])
}

/// How large the template of that name is, if there is one.
pub fn size_of(src: &Source, name: &str) -> Option<Cell> {
    Template::find(src, name).map(|t| t.size)
}

/// Forgets a template that was made but never written down.
pub fn forget(src: &Source, name: &str) {
    src.shared.script.keep_template(&full(name), None);
}

/// Makes a template of a part of the world (`StructureTemplate.fillFromWorld`). False if it could not be kept.
pub fn save(src: &Source, name: &str, part: &Part) -> bool {
    let shared = &src.shared;
    let known = crate::anvil::States::get();
    let ints = |c: Cell| Tag::List(vec![Tag::Int(c.0), Tag::Int(c.1), Tag::Int(c.2)]);
    let (lo, size) = (part.at, part.size);
    let from = |c: Cell| (c.0 - lo.0, c.1 - lo.1, c.2 - lo.2);
    let (mut palette, mut numbers) = (Vec::new(), HashMap::new());
    let (mut blocks, mut entities) = (Vec::new(), Vec::new());
    if size.0 > 0 && size.1 > 0 && size.2 > 0 {
        let hi = (lo.0 + size.0 - 1, lo.1 + size.1 - 1, lo.2 + size.2 - 1);
        if super::land::all_loaded(src, lo, hi).is_err() {
            return false;
        }
        let mut held = super::data::blocks_nbt(shared, lo, hi);
        for c in super::land::cells(lo, hi) {
            let state = shared.world.block_at(c.0, c.1, c.2).unwrap_or(0);
            let name = known.name(state);
            if name == "structure_void" || name == "air" && !part.air {
                continue;
            }
            blocks.push((c, state, held.remove(&c)));
        }
        let first = |b: &(Cell, u16, Option<Tag>)| if b.2.is_some() { 2 } else { u8::from(!whole(b.1)) };
        blocks.sort_by_key(|b| (first(b), b.0.1, b.0.0, b.0.2));
        if part.entities {
            for b in super::select::within(shared, lo, hi).iter().filter(|b| b.mount.is_none()) {
                let Some(nbt) = super::data::being_nbt(src, b) else { continue };
                let spot = (b.pos.0 - f64::from(lo.0), b.pos.1 - f64::from(lo.1), b.pos.2 - f64::from(lo.2));
                let hung = nbt.get("block_pos").map(super::snbt::entries).filter(|_| b.kind == "painting").and_then(|p| Some(from((p.first()?.as_int()?, p.get(1)?.as_int()?, p.get(2)?.as_int()?))));
                let block = hung.unwrap_or((spot.0.floor() as i32, spot.1.floor() as i32, spot.2.floor() as i32));
                entities.push(crate::nbt::compound([("pos", Tag::List(vec![Tag::Double(spot.0), Tag::Double(spot.1), Tag::Double(spot.2)])), ("blockPos", ints(block)), ("nbt", nbt)]));
            }
        }
    }
    let blocks: Vec<Tag> = blocks
        .into_iter()
        .map(|(c, state, nbt)| {
            let number = *numbers.entry(state).or_insert_with(|| {
                palette.push(known.entry(state));
                palette.len() as i32 - 1
            });
            let mut tag = vec![("pos".to_owned(), ints(from(c))), ("state".to_owned(), Tag::Int(number))];
            if let Some(Tag::Compound(mut f)) = nbt {
                f.retain(|(k, _)| !matches!(k.as_str(), "x" | "y" | "z"));
                tag.push(("nbt".to_owned(), Tag::Compound(f)));
            }
            Tag::Compound(tag)
        })
        .collect();
    let root = crate::nbt::compound([
        ("DataVersion", Tag::Int(crate::anvil::DATA_VERSION)),
        ("size", ints(size)),
        ("palette", Tag::List(palette)),
        ("blocks", Tag::List(blocks)),
        ("entities", Tag::List(entities)),
    ]);
    let raw = crate::nbt::gzip(&crate::nbt::write_root(&root));
    let id = full(name);
    let folder = src.shared.script.world().filter(|_| part.disk);
    let (Some(folder), Some((space, path))) = (folder, id.split_once(':')) else {
        shared.script.keep_template(&id, Some(raw));
        return true;
    };
    // (A name of dots would lead out of the folder.)
    if id.contains("..") || path.starts_with('/') || path.ends_with('/') {
        return false;
    }
    let file = folder.join("generated").join(space).join("structure").join(format!("{path}.nbt"));
    let done = file.parent().is_some_and(|dir| std::fs::create_dir_all(dir).is_ok()) && std::fs::write(&file, &raw).is_ok();
    if done {
        shared.script.keep_template(&id, None);
    }
    done
}

/// The state written as `name[key=value,...]`.
fn state(spec: &str) -> Option<u16> {
    let known = crate::anvil::States::get();
    let (name, rest) = spec.split_once('[').map_or((spec, ""), |(n, r)| (n, r.trim_end_matches(']')));
    let set: Vec<(&str, &str)> = rest.split(',').filter_map(|p| p.split_once('=')).collect();
    Some(known.with(known.default_of(name)?, &set))
}

/// A block state flipped, then turned.
pub fn turned(old: u16, mirror: u8, rotation: u8) -> u16 {
    if mirror == 0 && rotation == 0 {
        return old;
    }
    let entry = crate::anvil::States::get().entry(old);
    let Some(Tag::Compound(props)) = entry.get("properties") else { return old };
    let props: Vec<String> = props.iter().map(|(k, v)| format!("{k}={}", v.as_str().unwrap_or(""))).collect();
    let spec = format!("{}[{}]", crate::anvil::States::get().name(old), props.join(","));
    state(&titan_worldgen::feature::turned_state(&spec, mirror, usize::from(rotation))).unwrap_or(old)
}

/// A block of the template, flipped and turned about its corner.
fn moved(at: Cell, how: &How) -> Cell {
    let x = if how.mirror == 2 { -at.0 } else { at.0 };
    let z = if how.mirror == 1 { -at.2 } else { at.2 };
    titan_worldgen::structure::turn_about((x, at.1, z), how.rotation, (0, 0))
}

/// The same for a spot within a block.
fn moved_spot(at: (f64, f64, f64), how: &How) -> (f64, f64, f64) {
    let x = if how.mirror == 2 { 1.0 - at.0 } else { at.0 };
    let z = if how.mirror == 1 { 1.0 - at.2 } else { at.2 };
    match how.rotation {
        1 => (1.0 - z, at.1, x),
        2 => (1.0 - x, at.1, 1.0 - z),
        3 => (z, at.1, 1.0 - x),
        _ => (x, at.1, z),
    }
}

/// The way something faces, as its turn (0 south, 1 west, 2 north, 3 east), flipped and turned.
fn moved_side(side: i32, how: &How) -> i32 {
    let flipped = match how.mirror {
        1 if side % 2 == 0 => side + 2,
        2 if side % 2 == 1 => side + 2,
        _ => side,
    };
    (flipped + i32::from(how.rotation)).rem_euclid(4)
}

/// Whether a block is one of the whole ones, which are placed first.
fn whole(state: u16) -> bool {
    matches!(crate::physics::boxes_of(state), [[0, 0, 0, x, y, z]] if *x == 16 && *y == 16 && *z == 16)
}

/// Where water gets into the blocks placed, as `StructureTemplate.placeInWorld`:
/// those put in water keep it, and those beside a spring among them fill too.
fn waterlog(src: &Source, placed: &mut [(Cell, u16)]) {
    let world = &src.shared.world;
    let known = crate::anvil::States::get();
    let spring = |s: u16| known.name(s) == "water" && known.property(s, "level") == Some("0") || known.property(s, "waterlogged") == Some("true");
    let mut at: HashMap<Cell, usize> = HashMap::new();
    let (mut locked, mut dry) = (HashSet::new(), Vec::new());
    for (i, (c, state)) in placed.iter_mut().enumerate() {
        let was = world.block_at(c.0, c.1, c.2).unwrap_or(0);
        if spring(*state) {
            locked.insert(*c);
        } else if known.property(*state, "waterlogged").is_some() {
            if spring(was) {
                *state = known.with(*state, &[("waterlogged", "true")]);
            } else if matches!(known.name(was), "water") {
                dry.push(i);
            }
        }
        at.insert(*c, i);
    }
    loop {
        let before = dry.len();
        dry.retain(|&i| {
            let (x, y, z) = placed[i].0;
            let wet = [(0, 1, 0), (0, 0, -1), (1, 0, 0), (0, 0, 1), (-1, 0, 0)].iter().any(|d| {
                let n = (x + d.0, y + d.1, z + d.2);
                !locked.contains(&n) && spring(at.get(&n).map_or_else(|| world.block_at(n.0, n.1, n.2).unwrap_or(0), |j| placed[*j].1))
            });
            if wet {
                placed[i].1 = known.with(placed[i].1, &[("waterlogged", "true")]);
            }
            !wet
        });
        if dry.len() == before {
            return;
        }
    }
}

/// Makes an entity a template comes with, turned as it is.
fn come(src: &Source, tag: &Tag, block: Cell, pos: (f64, f64, f64), how: &How) {
    let Tag::Compound(mut fields) = tag.clone() else { return };
    let Some(kind) = tag.get("id").and_then(Tag::as_str) else { return };
    fields.retain(|(k, _)| k != "UUID" && k != "Pos");
    for (key, value) in &mut fields {
        match (key.as_str(), &value) {
            ("block_pos", _) => *value = Tag::IntArray(vec![block.0, block.1, block.2]),
            ("Rotation", Tag::List(r)) if !r.is_empty() => {
                let yaw = number(&r[0]);
                let flipped = match how.mirror { 1 => 180.0 - yaw, 2 => -yaw, _ => yaw };
                let mut r = r.clone();
                r[0] = Tag::Float((flipped + 90.0 * f64::from(how.rotation)) as f32);
                *value = Tag::List(r);
            }
            // A painting's way is a turn; an item frame's a side (2 north, 3 south, 4 west, 5 east).
            ("facing", v) => *value = Tag::Byte(moved_side(v.as_int().unwrap_or(0), how) as i8),
            ("Facing", v) => {
                const SIDES: [i32; 4] = [3, 4, 2, 5];
                if let Some(i) = v.as_int().and_then(|f| SIDES.iter().position(|s| *s == f)) {
                    *value = Tag::Byte(SIDES[moved_side(i as i32, how) as usize] as i8);
                }
            }
            _ => {}
        }
    }
    // One that cannot be made there is left out, as in the game.
    let _ = super::deeds::make(src, kind, pos, Some(&Tag::Compound(fields)));
}

/// What a structure of a pack left word of as its chunk was made (see `titan_worldgen::feature::Region::note_creature`):
/// `=<nbt>` what the block there holds, `+<turns> <x> <y> <z> <nbt>` an entity at a spot within the block.
pub fn left(src: &Source, at: Cell, note: &str) {
    if let Some(held) = note.strip_prefix('=') {
        let Ok(tag) = super::snbt::parse(held) else { return };
        // Only what is still as it was made: a sign written on since keeps its words.
        let kind = tag.get("id").and_then(Tag::as_str).map(super::bare).unwrap_or_default();
        let there = src.shared.world.block_at(at.0, at.1, at.2).map_or("", |s| src.shared.world.blocks().name_of(s));
        let fits = match kind {
            "sign" => there.ends_with("_sign"),
            "hanging_sign" => there.ends_with("_hanging_sign"),
            "command_block" => super::blocks::is_command_block(there),
            "shulker_box" => there.ends_with("shulker_box"),
            "mob_spawner" => there == "spawner",
            kind => there == kind,
        };
        if fits && !src.shared.world.entities().knows(at) {
            super::data::set_block_nbt(&src.shared, at, &tag);
        }
        return;
    }
    let mut parts = note.trim_start_matches('+').splitn(5, ' ');
    let mut number = || parts.next().and_then(|n| n.parse::<f64>().ok()).unwrap_or(0.0);
    let (turns, spot) = (number(), (number(), number(), number()));
    let Some(Ok(tag)) = parts.next().map(super::snbt::parse) else { return };
    let how = How { rotation: turns as u8 % 4, mirror: 0, whole: 1.0, seed: 0, alone: false };
    let spot = moved_spot(spot, &how);
    come(src, &tag, at, (f64::from(at.0) + spot.0, f64::from(at.1) + spot.1, f64::from(at.2) + spot.2), &how);
}

/// Puts a template down with its corner at a spot.
pub fn place(src: &Source, name: &str, at: Cell, how: &How) -> Res<()> {
    let shared = &src.shared;
    let template = Template::find(src, name).ok_or_else(|| format!("! There is no template with id \"{}\"", full(name)))?;
    let failed = || Err("! Failed to place template".to_owned());
    if template.size.0 < 1 || template.size.1 < 1 || template.size.2 < 1 || template.blocks.is_empty() && template.entities.is_empty() {
        return failed();
    }
    let there = |c: Cell| { let m = moved(c, how); (at.0 + m.0, at.1 + m.1, at.2 + m.2) };
    let far = there((template.size.0 - 1, template.size.1 - 1, template.size.2 - 1));
    super::land::all_loaded(src, (at.0.min(far.0), at.1, at.2.min(far.2)), (at.0.max(far.0), at.1, at.2.max(far.2)))?;
    // Placed in part, one run of numbers picks the palette and every block; else the palette goes by the place.
    let millis = || std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(1, |d| d.as_millis() as i64);
    let mut random = LegacyRandom::new(if how.whole >= 1.0 { position_seed(at.0, at.1, at.2) } else if how.seed == 0 { millis() } else { how.seed });
    let palette = &template.palettes[random.next_int_bounded(template.palettes.len().max(1) as i32) as usize];
    let mut blocks: Vec<&Block> = template.blocks.iter().collect();
    // The game's order: whole blocks, then others, then those that hold something.
    let first = |b: &Block| if b.2.is_some() { 2 } else { u8::from(!whole(palette.get(b.1).copied().unwrap_or(0))) };
    blocks.sort_by_key(|b| (first(b), b.0.1, b.0.0, b.0.2));
    if how.whole < 1.0 {
        blocks.retain(|_| random.next_float() <= how.whole);
    }
    let turned: Vec<u16> = palette.iter().map(|s| turned(*s, how.mirror, how.rotation)).collect();
    let mut placed: Vec<(Cell, u16)> = Vec::with_capacity(blocks.len());
    let mut held: HashMap<Cell, Tag> = HashMap::new();
    let mut loot = Vec::new();
    for (pos, state, data) in blocks {
        let c = there(*pos);
        let Some(state) = turned.get(*state).copied().filter(|_| shared.in_world(c)) else { continue };
        placed.push((c, state));
        if let Some(Tag::Compound(fields)) = data {
            if !fields.is_empty() {
                held.insert(c, Tag::Compound(fields.clone()));
            }
        }
        if let Some(table) = template.loot.get(pos) {
            loot.push((c, table));
        }
    }
    waterlog(src, &mut placed);
    super::land::put(src, &placed, &|c| held.get(&c).cloned());
    let seed = if how.seed == 0 { millis() } else { how.seed };
    let entities = shared.world.entities();
    for (pos, table) in loot {
        if let Some(items) = entities.chest(pos) {
            entities.set_chest(pos, super::loot::chest(shared, table, seed as u64, pos, items.len()));
        }
    }
    for (spot, block, tag) in template.entities.iter().filter(|_| !how.alone) {
        let (spot, block) = (moved_spot(*spot, how), there(*block));
        let pos = (f64::from(at.0) + spot.0, f64::from(at.1) + spot.1, f64::from(at.2) + spot.2);
        come(src, tag, block, pos, how);
    }
    if placed.is_empty() && template.entities.is_empty() { failed() } else { Ok(()) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::script::tests::{flat, say};

    #[test]
    fn templates_are_flipped_turned_thinned_and_read_from_the_world() {
        let shared = flat(None);
        let world = &shared.world;
        let name = |c: Cell| world.blocks().name_of(world.block_at(c.0, c.1, c.2).unwrap()).to_owned();
        let count = |lo: Cell, hi: Cell| (lo.0..=hi.0).flat_map(|x| (lo.1..=hi.1).flat_map(move |y| (lo.2..=hi.2).map(move |z| (x, y, z)))).filter(|c| name(*c) == "stone" || name(*c) == "oak_stairs").count();
        // A template of a pack: stone in a corner, stairs beside it, and a chest that holds something.
        let entry = |id: &str, props: Vec<(&str, &str)>| crate::nbt::compound([("Name", Tag::String(full(id))), ("Properties", Tag::Compound(props.into_iter().map(|(k, v)| (k.to_owned(), Tag::String(v.to_owned()))).collect()))]);
        let at = |x: i32, y: i32, z: i32| Tag::List(vec![Tag::Int(x), Tag::Int(y), Tag::Int(z)]);
        let mut blocks = vec![
            crate::nbt::compound([("pos", at(0, 0, 0)), ("state", Tag::Int(0))]),
            crate::nbt::compound([("pos", at(1, 0, 0)), ("state", Tag::Int(1))]),
            crate::nbt::compound([("pos", at(2, 0, 0)), ("state", Tag::Int(2)), ("nbt", crate::nbt::compound([("id", Tag::String(full("chest"))), ("Items", Tag::List(vec![crate::nbt::compound([("Slot", Tag::Byte(3)), ("id", Tag::String(full("stick"))), ("count", Tag::Int(5))])]))]))]),
        ];
        let write = |blocks: &[Tag], size: Tag| crate::nbt::gzip(&crate::nbt::write_root(&crate::nbt::compound([
            ("size", size),
            ("palette", Tag::List(vec![entry("stone", vec![]), entry("oak_stairs", vec![("facing", "east")]), entry("chest", vec![("facing", "north")])])),
            ("blocks", Tag::List(blocks.to_vec())),
            ("entities", Tag::List(Vec::new())),
        ])));
        let small = Template::read(&write(&blocks, at(3, 1, 1))).unwrap();
        assert_eq!((small.size, small.blocks.len(), small.palettes.len()), ((3, 1, 1), 3, 1));
        let dir = std::env::temp_dir().join(format!("titan-template-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("datapacks/p/data/me/structure")).unwrap();
        std::fs::write(dir.join("datapacks/p/pack.mcmeta"), "{}").unwrap();
        std::fs::write(dir.join("datapacks/p/data/me/structure/small.nbt"), write(&blocks, at(3, 1, 1))).unwrap();
        blocks.clear();
        for i in 0..1000 {
            blocks.push(crate::nbt::compound([("pos", at(i % 10, i / 100, i / 10 % 10)), ("state", Tag::Int(0))]));
        }
        std::fs::write(dir.join("datapacks/p/data/me/structure/cube.nbt"), write(&blocks, at(10, 10, 10))).unwrap();
        shared.script.set_packs(super::super::packs::Packs::load(&dir));
        assert_eq!(say(&shared, "place template me:small 10 100 10"), Ok(1));
        assert_eq!((name((10, 100, 10)), name((11, 100, 10)), name((12, 100, 10))), ("stone".into(), "oak_stairs".into(), "chest".into()));
        assert!(world.entities().chest((12, 100, 10)).is_some_and(|items| crate::drops::count_of(&items[3]) == 5));
        // East for west: it goes the other way and the stairs face about. Then a quarter turn.
        assert_eq!(say(&shared, "place template me:small 10 102 10 none front_back"), Ok(1));
        let facing = |c: Cell| world.blocks().property(world.block_at(c.0, c.1, c.2).unwrap(), "facing").unwrap_or("").to_owned();
        assert_eq!((name((9, 102, 10)), facing((9, 102, 10))), ("oak_stairs".into(), "west".into()));
        assert_eq!(say(&shared, "place template me:small 10 104 10 clockwise_90 front_back"), Ok(1));
        assert_eq!((name((10, 104, 9)), facing((10, 104, 9))), ("oak_stairs".into(), "north".into()));
        // Part of one: the same part for the same seed.
        assert_eq!(say(&shared, "place template me:cube 0 120 0 none none 0.5 7"), Ok(1));
        assert_eq!(say(&shared, "place template me:cube 0 140 0 none none 0.5 7"), Ok(1));
        let half = count((0, 120, 0), (9, 129, 9));
        assert!((420..580).contains(&half), "{half}");
        assert!((0..1000).all(|i| name((i % 10, 120 + i / 100, i / 10 % 10)) == name((i % 10, 140 + i / 100, i / 10 % 10))));
        assert!(say(&shared, "place template me:cube 0 160 0 none none 1.5").is_err() && say(&shared, "place template me:none 0 160 0").is_err());
        // The game's own go down in any world.
        assert_eq!(say(&shared, "place template igloo/top 20 100 20 180 left_right"), Ok(1));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// `TITAN_MIRRORS=<file>` holds, for each state, it flipped both ways and turned three times by the game.
    #[test]
    #[ignore = "needs the game's answers"]
    fn every_state_flips_and_turns_as_in_the_game() {
        let text = std::fs::read_to_string(std::env::var("TITAN_MIRRORS").unwrap()).unwrap();
        let known = crate::anvil::States::get();
        let mut wrong: std::collections::BTreeMap<(String, usize), usize> = std::collections::BTreeMap::new();
        for line in text.lines() {
            let n: Vec<u16> = line.split(' ').map(|n| n.parse().unwrap()).collect();
            for (i, (m, r)) in [(1, 0), (2, 0), (0, 1), (0, 2), (0, 3)].into_iter().enumerate() {
                if turned(n[0], m, r) != n[i + 1] {
                    *wrong.entry((known.name(n[0]).to_owned(), i)).or_default() += 1;
                }
            }
        }
        assert!(wrong.is_empty(), "{} {wrong:?}", wrong.len());
    }
}
