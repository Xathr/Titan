//! What commands do to the land: `/setblock`, `/fill`, `/clone`, `/fillbiome` and `/place`.

use super::execute::Wanted;
use super::snbt::Reader;
use super::{Cell, Res, Source, bare, block_pos, done, end, loaded_pos, maybe, number, take, word};
use crate::nbt::Tag;

type Deed = Res<(i32, String)>;

/// The lowest and highest corner of the box between two blocks.
pub fn corners(a: Cell, b: Cell) -> (Cell, Cell) {
    ((a.0.min(b.0), a.1.min(b.1), a.2.min(b.2)), (a.0.max(b.0), a.1.max(b.1), a.2.max(b.2)))
}

pub fn volume(lo: Cell, hi: Cell) -> i64 {
    [(lo.0, hi.0), (lo.1, hi.1), (lo.2, hi.2)].iter().map(|(a, b)| i64::from(*b) - i64::from(*a) + 1).product()
}

pub fn cells(lo: Cell, hi: Cell) -> impl Iterator<Item = Cell> {
    (lo.0..=hi.0).flat_map(move |x| (lo.2..=hi.2).flat_map(move |z| (lo.1..=hi.1).map(move |y| (x, y, z))))
}

/// A block to put down: `chest[facing=east]{Items:[...]}`.
struct New {
    state: u16,
    nbt: Option<Tag>,
}

fn new_block(src: &Source, r: &mut Reader<'_>) -> Res<New> {
    r.space();
    let from = r.at;
    if r.id().is_empty() {
        return Err("! The block is missing".to_owned());
    }
    if r.peek() == Some('[') {
        while r.next().is_some_and(|c| c != ']') {}
    }
    let state = src.shared.world.blocks().parse_state(&r.text[from..r.at]).map_err(|e| format!("! {e}"))?;
    let nbt = if r.peek() == Some('{') { Some(r.tag()?) } else { None };
    Ok(New { state, nbt })
}

fn too_many(src: &Source, lo: Cell, hi: Cell) -> Res<()> {
    let (n, most) = (volume(lo, hi), i64::from(src.shared.rules.number(crate::gamerules::rule::MAX_BLOCK_MODIFICATIONS)));
    if n > most { Err(format!("! That is {n} blocks; the limit is {most} (the max_block_modifications rule).")) } else { Ok(()) }
}

/// Whether every chunk of a box is in memory.
pub fn all_loaded(src: &Source, lo: Cell, hi: Cell) -> Res<()> {
    let there = (lo.0 >> 4..=hi.0 >> 4).all(|x| (lo.2 >> 4..=hi.2 >> 4).all(|z| src.shared.world.is_resident(x, z)));
    if there { Ok(()) } else { Err("! That position is not loaded".to_owned()) }
}

/// Puts blocks down, with what they hold: what was held there before is gone. Returns how many changed.
pub fn put(src: &Source, blocks: &[(Cell, u16)], nbt: &dyn Fn(Cell) -> Option<Tag>) -> usize {
    let shared = &src.shared;
    let world = &shared.world;
    let edits: Vec<(Cell, u16)> = blocks.iter().copied().filter(|(c, s)| world.block_at(c.0, c.1, c.2).is_some_and(|have| have != *s)).collect();
    for (c, _) in &edits {
        world.entities().remove(*c);
    }
    let changed = if let [(at, state)] = edits[..] { usize::from(shared.edit_block(at, state) == Ok(true)) } else { shared.edit_many(&edits) };
    let mut told = 0;
    for (c, state) in blocks {
        crate::building::furnish(shared, *c, *state);
        if let Some(tag) = nbt(*c) {
            super::data::set_block_nbt(shared, *c, &tag);
            told += usize::from(!edits.iter().any(|e| e.0 == *c));
        }
    }
    changed + told
}

/// Breaks a block as if by hand: its pieces fly and it drops what it would.
fn smash(src: &Source, at: Cell) {
    let shared = &src.shared;
    let Some(state) = shared.world.block_at(at.0, at.1, at.2).filter(|s| !shared.world.blocks().is_air(*s)) else { return };
    crate::building::smash(shared, at, state);
}

/// `/setblock <pos> <block> [replace|keep|destroy|strict]`.
pub fn set_block(src: &Source, r: &mut Reader<'_>) -> Deed {
    let at = loaded_pos(src, r)?;
    let new = new_block(src, r)?;
    let how = if done(r) { "replace" } else { word(r, "How")? };
    end(r)?;
    let blocks = src.shared.world.blocks();
    match how {
        "replace" | "strict" => {}
        "keep" if src.shared.world.block_at(at.0, at.1, at.2).is_some_and(|s| !blocks.is_air(s)) => return Err("! Could not set the block".to_owned()),
        "keep" => {}
        "destroy" => smash(src, at),
        other => return Err(format!("! {other}? Use replace, keep, destroy or strict")),
    }
    let changed = crate::support::strictly(how == "strict", || put(src, &[(at, new.state)], &|_| new.nbt.clone()));
    if changed == 0 && !(how == "destroy" && blocks.is_air(new.state)) {
        return Err("! Could not set the block: it is that already".to_owned());
    }
    Ok((1, format!("Changed the block at {}, {}, {}", at.0, at.1, at.2)))
}

/// `/fill <from> <to> <block> [replace [filter] [mode] | destroy | hollow | keep | outline | strict]`.
pub fn fill(src: &Source, r: &mut Reader<'_>) -> Deed {
    let (lo, hi) = corners(block_pos(src, r)?, block_pos(src, r)?);
    let new = new_block(src, r)?;
    let mut how = if done(r) { "replace" } else { word(r, "How")? };
    let mut only = None;
    if how == "replace" && !done(r) {
        only = Some(Wanted::read(src, r)?.known(src)?);
        if !done(r) {
            how = word(r, "How")?;
        }
    }
    end(r)?;
    too_many(src, lo, hi)?;
    if !src.shared.in_world(lo) || !src.shared.in_world(hi) {
        return Err("! That position is out of this world".to_owned());
    }
    all_loaded(src, lo, hi)?;
    if !matches!(how, "replace" | "destroy" | "hollow" | "keep" | "outline" | "strict") {
        return Err(format!("! {how}? Use replace, destroy, hollow, keep, outline or strict"));
    }
    let world = &src.shared.world;
    let mut edits = Vec::new();
    for c in cells(lo, hi) {
        let edge = c.0 == lo.0 || c.0 == hi.0 || c.1 == lo.1 || c.1 == hi.1 || c.2 == lo.2 || c.2 == hi.2;
        if only.as_ref().is_some_and(|w| !w.is(src, c)) {
            continue;
        }
        match how {
            "outline" if !edge => continue,
            "hollow" if !edge => {
                edits.push((c, 0));
                continue;
            }
            "keep" if world.block_at(c.0, c.1, c.2).is_some_and(|s| !world.blocks().is_air(s)) => continue,
            "destroy" => smash(src, c),
            _ => {}
        }
        edits.push((c, new.state));
    }
    let filled: std::collections::HashSet<Cell> = edits.iter().filter(|e| e.1 == new.state).map(|e| e.0).collect();
    let n = crate::support::strictly(how == "strict", || put(src, &edits, &|c| new.nbt.clone().filter(|_| filled.contains(&c))));
    if n == 0 { Err("! No blocks were filled: those blocks already match".to_owned()) } else { Ok((n as i32, format!("§aChanged §f{n}§a blocks."))) }
}

/// `/clone [from <dimension>] <begin> <end> [to <dimension>] <destination> [strict] [replace|masked|filtered <block>] [force|move|normal]`.
pub fn clone(src: &Source, r: &mut Reader<'_>) -> Deed {
    let mut from = src.clone();
    if take(r, "from") {
        let d = super::state::dimension(src, word(r, "The dimension")?)?;
        from.shared = src.shared.dimension(d);
    }
    let (lo, hi) = corners(loaded_pos(&from, r)?, loaded_pos(&from, r)?);
    let mut to = src.clone();
    if take(r, "to") {
        let d = super::state::dimension(src, word(r, "The dimension")?)?;
        to.shared = src.shared.dimension(d);
    }
    let at = loaded_pos(&to, r)?;
    take(r, "strict");
    let mut only: Option<Wanted> = None;
    let mut masked = false;
    if !done(r) {
        match word(r, "replace, masked or filtered")? {
            "replace" => {}
            "masked" => masked = true,
            "filtered" => only = Some(Wanted::read(src, r)?.known(src)?),
            other => return Err(format!("! {other}? Use replace, masked or filtered")),
        }
    }
    let how = if done(r) { "normal" } else { word(r, "force, move or normal")? };
    end(r)?;
    if !matches!(how, "force" | "move" | "normal") {
        return Err(format!("! {how}? Use force, move or normal"));
    }
    let by = (at.0 - lo.0, at.1 - lo.1, at.2 - lo.2);
    let end_at = (hi.0 + by.0, hi.1 + by.1, hi.2 + by.2);
    let same = from.shared.dim == to.shared.dim;
    if how == "normal" && same && by.0.abs() <= hi.0 - lo.0 && by.1.abs() <= hi.1 - lo.1 && by.2.abs() <= hi.2 - lo.2 {
        return Err("! The source and destination areas cannot overlap".to_owned());
    }
    too_many(src, lo, hi)?;
    if !src.shared.in_world(end_at) {
        return Err("! That position is out of this world".to_owned());
    }
    all_loaded(&from, lo, hi)?;
    all_loaded(&to, at, end_at)?;
    // All of it is read before any is put down, so the two may overlap.
    let world = &from.shared.world;
    let mut held: std::collections::HashMap<Cell, Tag> = std::collections::HashMap::new();
    let mut taken = Vec::new();
    for c in cells(lo, hi) {
        let Some(state) = world.block_at(c.0, c.1, c.2) else { continue };
        if (masked && world.blocks().is_air(state)) || only.as_ref().is_some_and(|w| !w.is(&from, c)) {
            continue;
        }
        let there = (c.0 + by.0, c.1 + by.1, c.2 + by.2);
        if let Some(tag) = super::data::block_nbt(&from.shared, c) {
            held.insert(there, tag);
        }
        taken.push((c, there, state));
    }
    if how == "move" {
        put(&from, &taken.iter().map(|t| (t.0, 0)).collect::<Vec<_>>(), &|_| None);
    }
    let edits: Vec<(Cell, u16)> = taken.iter().map(|t| (t.1, t.2)).collect();
    let n = put(&to, &edits, &|c| held.get(&c).cloned());
    if n == 0 { Err("! No blocks were cloned".to_owned()) } else { Ok((n as i32, format!("Successfully cloned {n} block(s)"))) }
}

/// `/fillbiome <from> <to> <biome> [replace <filter>]`: by cells four blocks across.
pub fn fill_biome(src: &Source, r: &mut Reader<'_>) -> Deed {
    let (lo, hi) = corners(loaded_pos(src, r)?, loaded_pos(src, r)?);
    let name = word(r, "The biome")?;
    let id = crate::config_data::registry_entry_id("worldgen/biome", bare(name)).ok_or_else(|| format!("! There is no biome {name}"))?;
    let filter = if take(r, "replace") { Some(word(r, "The biome to replace")?) } else { None };
    end(r)?;
    let only: Option<Vec<i32>> = match filter {
        None => None,
        Some(f) => Some(match f.strip_prefix('#') {
            Some(tag) => src.shared.script.packs().tag("worldgen/biome", tag).ok_or_else(|| format!("! There is no biome tag {f}"))?.iter().filter_map(|n| crate::config_data::registry_entry_id("worldgen/biome", n)).collect(),
            None => vec![crate::config_data::registry_entry_id("worldgen/biome", bare(f)).ok_or_else(|| format!("! There is no biome {f}"))?],
        }),
    };
    too_many(src, lo, hi)?;
    all_loaded(src, lo, hi)?;
    let n = src.shared.world.fill_biome(lo, hi, id, only.as_deref());
    if n == 0 {
        return Err("! No biomes were changed".to_owned());
    }
    for x in lo.0 >> 4..=hi.0 >> 4 {
        for z in lo.2 >> 4..=hi.2 >> 4 {
            src.shared.players.broadcast_near(crate::players::frame(&src.shared.world.biome_packet((x, z))), x * 16, z * 16);
        }
    }
    Ok((n as i32, format!("{n} biome entry/entries set between {}, {}, {} and {}, {}, {}", lo.0, lo.1, lo.2, hi.0, hi.1, hi.2)))
}

/// `/place <feature|jigsaw|structure|template> ...`.
pub fn place(src: &Source, r: &mut Reader<'_>) -> Deed {
    let what = word(r, "feature, jigsaw, structure or template")?;
    let name = bare(word(r, "The name")?).to_owned();
    let world = &src.shared.world;
    let here = |r: &mut Reader<'_>| -> Res<Cell> { if done(r) { Ok((src.pos.0.floor() as i32, src.pos.1.floor() as i32, src.pos.2.floor() as i32)) } else { loaded_pos(src, r) } };
    let seed = i64::from(crate::enchant::chance(u32::MAX));
    let unknown = |r: crate::terrain::Unplaced| match r {
        crate::terrain::Unplaced::Unknown => format!("! There is no {what} called {name} in this dimension"),
        crate::terrain::Unplaced::NoRoom => format!("! Failed to place the {what}"),
        crate::terrain::Unplaced::NotLoaded => "! That position is not loaded".to_owned(),
    };
    use crate::terrain::Request;
    let (at, request) = match what {
        "feature" => {
            let at = here(r)?;
            (at, Request::Feature(&name))
        }
        "structure" => {
            let at = here(r)?;
            (at, Request::Structure(&name))
        }
        "jigsaw" => {
            let target = super::full(word(r, "The target")?);
            let depth: i32 = number(r, "The depth")?;
            if !(1..=20).contains(&depth) {
                return Err("! The depth must be from 1 to 20".to_owned());
            }
            let at = here(r)?;
            (at, Request::Jigsaw { pool: &name, target: target.leak(), depth })
        }
        "template" => {
            let at = here(r)?;
            let turn = if done(r) { "none" } else { word(r, "The rotation")? };
            let rotation = match turn {
                "none" => 0,
                "clockwise_90" => 1,
                "180" => 2,
                "counterclockwise_90" => 3,
                other => return Err(format!("! {other}? Use none, clockwise_90, 180 or counterclockwise_90")),
            };
            let mirror = match if done(r) { "none" } else { word(r, "The mirror")? } {
                "none" => 0,
                "left_right" => 1,
                "front_back" => 2,
                other => return Err(format!("! {other}? Use none, left_right or front_back")),
            };
            let whole: f32 = maybe(r, "The integrity", 1.0)?;
            if !(0.0..=1.0).contains(&whole) {
                return Err("! The integrity must be from 0 to 1".to_owned());
            }
            let seed: i32 = maybe(r, "The seed", 0)?;
            take(r, "strict");
            end(r)?;
            super::template::place(src, &name, at, &super::template::How { rotation, mirror, whole, seed: i64::from(seed), alone: false })?;
            return Ok((1, format!("Loaded template \"{name}\" at {}, {}, {}", at.0, at.1, at.2)));
        }
        other => return Err(format!("! {other}? Use feature, jigsaw, structure or template")),
    };
    // Those that the generator never makes: the server puts them there itself.
    let own = match (what, name.as_str()) {
        ("feature", "bonus_chest") => Some(crate::building::place_bonus_chest(&src.shared, (at.0, at.2)).is_some()),
        ("feature", "end_podium_active" | "end_podium_inactive") => {
            crate::portal::podium(&src.shared, at, name == "end_podium_active");
            Some(true)
        }
        _ => None,
    };
    if let Some(done) = own {
        return if done { Ok((1, format!("Placed {what} \"{name}\" at {}, {}, {}", at.0, at.1, at.2))) } else { Err(format!("! Failed to place the {what}")) };
    }
    let made = world.placed(&request, at, seed).map_err(unknown)?;
    if made.blocks.is_empty() {
        return Err(format!("! Failed to place the {what}"));
    }
    set_down(src, &made, seed);
    Ok((1, format!("Placed {what} \"{name}\" at {}, {}, {}", at.0, at.1, at.2)))
}

/// The same, with the pieces' connectors left standing as jigsaw blocks if they are to be.
pub fn set_down_with(src: &Source, made: &crate::terrain::Made, seed: i64, jigsaws: bool) {
    set_down(src, made, seed);
    if jigsaws {
        let blocks: Vec<(Cell, u16)> = made.jigsaws.iter().map(|j| (j.pos, super::template::jigsaw_state(j))).collect();
        put(src, &blocks, &|c| made.jigsaws.iter().find(|j| j.pos == c).map(super::template::jigsaw_data));
    }
}

/// Puts what the generator made for a spot into the world: blocks, loot and creatures.
pub fn set_down(src: &Source, made: &crate::terrain::Made, seed: i64) {
    let world = &src.shared.world;
    put(src, &made.blocks, &|_| None);
    // The nest on a tree has its bees.
    for (pos, _) in made.blocks.iter().filter(|(_, s)| world.blocks().name_of(*s) == "bee_nest") {
        crate::mobs::hive::fill(&src.shared, *pos, &mut || (src.shared.drops.roll() * f64::from(u32::MAX)) as u32);
    }
    for (pos, table) in &made.loot {
        if let Some(items) = world.entities().chest(*pos) {
            world.entities().set_chest(*pos, super::loot::chest(&src.shared, table, seed as u64, *pos, items.len()));
        }
    }
    for (pos, kind) in &made.creatures {
        if kind.starts_with(['=', '+']) {
            super::template::left(src, *pos, kind);
        } else if let Some(kind) = kind.strip_suffix("_spawner") {
            if world.block_at(pos.0, pos.1, pos.2).is_some_and(|s| world.blocks().name_of(s) == "trial_spawner") {
                world.entities().set_cage(*pos, true, crate::mobs::trial::fields_of(kind), true);
            } else {
                world.entities().set_spawner(*pos, kind);
            }
            super::blocks::show(&src.shared, *pos);
        } else {
            src.shared.mobs.summon(&src.shared, kind, super::state::middle(*pos));
        }
    }
}
