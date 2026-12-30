//! `/execute`: a command run as, at, or if something else.

use super::data::Place;
use super::select::Range;
use super::snbt::{Path, Reader};
use super::{Being, Cell, Out, Res, Source, Who, beings, block_pos, facing, loaded_pos, number, position, rotation, take, word};
use crate::nbt::Tag;

/// Where `/execute store` puts what came of the command.
#[derive(Clone)]
enum Store {
    Score(Vec<String>, String),
    Bar(String, bool),
    Data(Place, Path, String, f64),
}

/// One of the ways a command is about to be run.
struct Way {
    src: Source,
    /// Where to put it, and whether its number rather than its success.
    stores: Vec<(Store, bool)>,
}

pub fn run(src: &Source, r: &mut Reader<'_>) -> Out {
    match ways(src, r) {
        Ok(out) => out,
        Err(line) => Out::failed(line),
    }
}

fn ways(first: &Source, r: &mut Reader<'_>) -> Res<Out> {
    let most = first.shared.rules.number(crate::gamerules::rule::MAX_COMMAND_FORKS).max(1) as usize;
    let mut all = vec![Way { src: first.clone(), stores: Vec::new() }];
    loop {
        let from = r.at;
        let step = word(r, "What to do (run, as, at, if...)")?;
        // Nobody left to run it: that is no mistake, only nothing done.
        if all.is_empty() {
            return Ok(Out::default());
        }
        if step == "run" {
            r.space();
            let line = r.rest();
            let mut out = Out::default();
            for way in &all {
                let one = super::run(&way.src, line);
                for (ok, value) in &one.runs {
                    keep(&way.src, &way.stores, *ok, *value);
                }
                let back = one.ret.is_some();
                out.take(one);
                if back {
                    break;
                }
            }
            return Ok(out);
        }
        let mut next: Vec<Way> = Vec::new();
        let mut last = Vec::new();
        // Each reads the same words for itself.
        let words = r.at;
        for way in all {
            let mut here = Reader { text: r.text, at: words };
            let src = &way.src;
            let and = |src: Source| Way { src, stores: way.stores.clone() };
            match step {
                "as" => next.extend(super::select::read(src, &mut here)?.into_iter().map(|b| and(src.with(b)))),
                "at" => next.extend(super::select::read(src, &mut here)?.into_iter().map(|b| and(Source { shared: b.home(src), pos: b.pos, rot: b.rot, ..src.clone() }))),
                "positioned" => {
                    if take(&mut here, "as") {
                        next.extend(super::select::read(src, &mut here)?.into_iter().map(|b| and(Source { pos: b.pos, ..src.clone() })));
                    } else if take(&mut here, "over") {
                        let kind = word(&mut here, "The height map")?;
                        let (x, z) = (src.pos.0.floor() as i32, src.pos.2.floor() as i32);
                        if !src.shared.world.is_resident(x >> 4, z >> 4) {
                            return Err("! That position is not loaded".to_owned());
                        }
                        let y = surface(&src.shared, x, z, kind)?;
                        next.push(and(Source { pos: (src.pos.0, f64::from(y), src.pos.2), ..src.clone() }));
                    } else {
                        let pos = position(src, &mut here)?;
                        next.push(and(Source { pos, eyes: false, ..src.clone() }));
                    }
                }
                "rotated" => {
                    if take(&mut here, "as") {
                        next.extend(super::select::read(src, &mut here)?.into_iter().map(|b| and(Source { rot: b.rot, ..src.clone() })));
                    } else {
                        let rot = rotation(src, &mut here)?;
                        next.push(and(Source { rot, ..src.clone() }));
                    }
                }
                "facing" => {
                    if take(&mut here, "entity") {
                        let found = super::select::read(src, &mut here)?;
                        let eyes = anchor(&mut here)?;
                        next.extend(found.into_iter().map(|b| and(Source { rot: facing(src.anchor(), (b.pos.0, b.pos.1 + if eyes { b.eye } else { 0.0 }, b.pos.2)), ..src.clone() })));
                    } else {
                        let to = position(src, &mut here)?;
                        next.push(and(Source { rot: facing(src.anchor(), to), ..src.clone() }));
                    }
                }
                "align" => {
                    let axes = word(&mut here, "The axes (such as xyz)")?;
                    if axes.chars().any(|c| !matches!(c, 'x' | 'y' | 'z')) {
                        return Err(format!("! Not axes: {axes} (such as xz or xyz)"));
                    }
                    let to = |c, v: f64| if axes.contains(c) { v.floor() } else { v };
                    next.push(and(Source { pos: (to('x', src.pos.0), to('y', src.pos.1), to('z', src.pos.2)), ..src.clone() }));
                }
                "anchored" => next.push(and(Source { eyes: anchor(&mut here)?, ..src.clone() })),
                "in" => {
                    let dim = super::state::dimension(src, word(&mut here, "The dimension")?)?;
                    // A step in the nether is eight in the others.
                    let scale = match (src.shared.dim, dim) {
                        (1, d) if d != 1 => 8.0,
                        (s, 1) if s != 1 => 0.125,
                        _ => 1.0,
                    };
                    next.push(and(Source { shared: src.shared.dimension(dim), pos: (src.pos.0 * scale, src.pos.1, src.pos.2 * scale), ..src.clone() }));
                }
                "on" => {
                    let how = word(&mut here, "owner, vehicle, passengers...")?;
                    next.extend(related(src, how)?.into_iter().map(|b| and(src.with(b))));
                }
                "summon" => {
                    let kind = word(&mut here, "What to summon")?;
                    let b = super::deeds::make(src, kind, src.pos, None)?;
                    next.push(and(src.with(b)));
                }
                "store" => {
                    let number = match word(&mut here, "result or success")? {
                        "result" => true,
                        "success" => false,
                        other => return Err(format!("! {other}? Use result or success")),
                    };
                    let store = store(src, &mut here)?;
                    let mut stores = way.stores.clone();
                    stores.push((store, number));
                    next.push(Way { src: src.clone(), stores });
                }
                "if" | "unless" => {
                    let wanted = step == "if";
                    let found = test(src, &mut here)?;
                    if super::done(&mut here) {
                        // The test is the command itself.
                        let pass = (found > 0) == wanted;
                        let value = if !pass { 0 } else if wanted { found } else { 1 };
                        keep(src, &way.stores, pass, value);
                        last.push((pass, value));
                    } else if (found > 0) == wanted {
                        next.push(and(src.clone()));
                    }
                }
                other => return Err(format!("! {other}? Use run, as, at, if, unless, in, positioned, rotated, facing, align, anchored, on, store or summon")),
            }
            r.at = here.at;
            if next.len() > most {
                return Err(format!("! That is too many at once: at most {most} (max_command_forks)"));
            }
        }
        if !last.is_empty() {
            let passed: Vec<i32> = last.iter().filter(|l| l.0).map(|l| l.1).collect();
            let line = match passed[..] {
                [] => "! Test failed".to_owned(),
                [1, ..] => "Test passed".to_owned(),
                [n, ..] => format!("Test passed, count: {n}"),
            };
            return Ok(Out { lines: vec![line], runs: last, ret: None });
        }
        if r.at == from {
            return Err("! That command is not finished".to_owned());
        }
        all = next;
        // Whoever is left when the words run out has no command to run.
        if super::done(r) {
            return if all.is_empty() { Ok(Out::default()) } else { Err("! That command is not finished: it needs run and a command".to_owned()) };
        }
    }
}

fn anchor(r: &mut Reader<'_>) -> Res<bool> {
    match word(r, "eyes or feet")? {
        "eyes" => Ok(true),
        "feet" => Ok(false),
        other => Err(format!("! {other}? Use eyes or feet")),
    }
}

/// The game's height maps: one above the highest block of a column that counts.
pub fn surface(shared: &crate::state::Shared, x: i32, z: i32, kind: &str) -> Res<i32> {
    let world = &shared.world;
    let blocks = world.blocks();
    let solid = |s: u16| !crate::physics::boxes_of(s).is_empty();
    let counts = |s: u16| -> bool {
        let name = blocks.name_of(s);
        match kind {
            "world_surface" => !blocks.is_air(s),
            "ocean_floor" => solid(s),
            "motion_blocking" => solid(s) || blocks.liquid_of(s).is_some(),
            _ => (solid(s) || blocks.liquid_of(s).is_some()) && !name.ends_with("_leaves"),
        }
    };
    if !matches!(kind, "world_surface" | "ocean_floor" | "motion_blocking" | "motion_blocking_no_leaves") {
        return Err(format!("! There is no height map {kind} (world_surface, ocean_floor, motion_blocking, motion_blocking_no_leaves)"));
    }
    let top = world.top_block(x, z).map_or(crate::world::low_y() - 1, |t| t.0);
    Ok((crate::world::low_y()..=top).rev().find(|y| world.block_at(x, *y, z).is_some_and(counts)).map_or(crate::world::low_y(), |y| y + 1))
}

/// Those a being has to do with (`/execute on`).
fn related(src: &Source, how: &str) -> Res<Vec<Being>> {
    let Some(me) = &src.being else { return Ok(Vec::new()) };
    let Some(me) = super::select::again(src, me.uuid) else { return Ok(Vec::new()) };
    let id = |id: i32| super::select::by_id(src, me.dim, id);
    let ridden = || me.mount.and_then(id).or_else(|| if me.who == Who::Player { me.home(src).mobs.seen().into_iter().find(|m| m.riders.contains(&me.id)).and_then(|m| id(m.id)).or_else(|| me.home(src).props.seen(None).into_iter().find(|p| p.riders.contains(&me.id)).and_then(|p| id(p.id))) } else { None });
    Ok(match how {
        "owner" => me.owner.filter(|_| me.who == Who::Creature).and_then(|o| super::select::again(src, o)).into_iter().collect(),
        "vehicle" => ridden().into_iter().collect(),
        "passengers" => me.riders.iter().filter_map(|i| id(*i)).collect(),
        "controller" => me.riders.first().and_then(|i| id(*i)).into_iter().collect(),
        "target" => me.prey.or(me.touched.1).and_then(|p| super::select::again(src, p)).into_iter().collect(),
        // Who hit it within the last five seconds.
        "attacker" if me.who == Who::Prop => me.touched.0.and_then(|p| super::select::again(src, p)).into_iter().collect(),
        "attacker" => src.shared.script.attacker_of(me.id, src.shared.world_ticks()).and_then(id).into_iter().collect(),
        "origin" => me.owner.filter(|_| me.who == Who::Thing).and_then(|o| super::select::again(src, o)).into_iter().collect(),
        "leasher" => me.home(src).mobs.leasher(&me.home(src), me.id).and_then(id).into_iter().collect(),
        other => return Err(format!("! {other}? Use attacker, controller, leasher, origin, owner, passengers, target or vehicle")),
    })
}

/// Those whose scores a command is about: a selector's, `*`, or any name.
pub fn holders(src: &Source, r: &mut Reader<'_>) -> Res<Vec<String>> {
    r.space();
    if r.peek() == Some('@') {
        return Ok(beings(src, r)?.iter().map(Being::holder).collect());
    }
    let name = word(r, "Whose score")?;
    if name == "*" {
        return Ok(src.shared.scoreboard.holders());
    }
    Ok(vec![src.shared.players.uuid_of(name).map_or_else(|| name.to_owned(), |t| t.1)])
}

fn objective(src: &Source, r: &mut Reader<'_>) -> Res<String> {
    let name = word(r, "The objective")?;
    if src.shared.scoreboard.has_objective(name) { Ok(name.to_owned()) } else { Err(format!("! There is no objective called {name}")) }
}

fn store(src: &Source, r: &mut Reader<'_>) -> Res<Store> {
    if let Some(at) = super::data::next_place(src, r)? {
        let path = Path::read(r)?;
        let kind = word(r, "The kind of number (int, byte...)")?.to_owned();
        if !matches!(kind.as_str(), "byte" | "short" | "int" | "long" | "float" | "double") {
            return Err(format!("! {kind}? Use byte, short, int, long, float or double"));
        }
        return Ok(Store::Data(at, path, kind, number(r, "The scale")?));
    }
    match word(r, "score, bossbar, block, entity or storage")? {
        "score" => {
            let who = holders(src, r)?;
            let what = objective(src, r)?;
            src.shared.scoreboard.may_set(&what)?;
            Ok(Store::Score(who, what))
        }
        "bossbar" => {
            let id = super::full(word(r, "The boss bar")?);
            let id = [id.clone(), super::bare(&id).to_owned()].into_iter().find(|i| src.shared.bossbars.get(i).is_some()).ok_or_else(|| format!("! There is no boss bar {id}"))?;
            match word(r, "value or max")? {
                "value" => Ok(Store::Bar(id, true)),
                "max" => Ok(Store::Bar(id, false)),
                other => Err(format!("! {other}? Use value or max")),
            }
        }
        other => Err(format!("! {other}? Use score, bossbar, block, entity or storage")),
    }
}

/// Puts what came of a command where it was asked to go.
fn keep(src: &Source, stores: &[(Store, bool)], ok: bool, value: i32) {
    for (store, number) in stores {
        let n = if *number { if ok { value } else { 0 } } else { i32::from(ok) };
        match store {
            Store::Score(who, objective) => {
                for name in who {
                    let _ = src.shared.scoreboard.update(&src.shared.players, name, objective, |_| n);
                }
            }
            Store::Bar(id, value) => src.shared.bossbars.put(&src.shared.players, id, |bar| if *value { bar.value = n.max(0) } else { bar.max = n.max(1) }),
            Store::Data(at, path, kind, scale) => {
                let v = f64::from(n) * scale;
                let tag = match kind.as_str() {
                    "byte" => Tag::Byte(v as i32 as i8),
                    "short" => Tag::Short(v as i32 as i16),
                    "int" => Tag::Int(v as i32),
                    "long" => Tag::Long(v as i64),
                    "float" => Tag::Float(v as f32),
                    _ => Tag::Double(v),
                };
                let _ = at.alter(src, |data| Ok(path.set(data, &tag)));
            }
        }
    }
}

/// A block as a command asks for one: `stone`, `#logs`, `chest[facing=north]{Items:[...]}`.
pub struct Wanted {
    names: Vec<String>,
    with: Vec<(String, String)>,
    nbt: Option<Tag>,
}

impl Wanted {
    pub fn read(src: &Source, r: &mut Reader<'_>) -> Res<Self> {
        r.space();
        let id = r.id().to_owned();
        let names = match id.strip_prefix('#') {
            Some(tag) => src.shared.script.packs().tag("block", tag).ok_or_else(|| format!("! There is no block tag {id}"))?,
            None => vec![super::bare(&id).to_owned()],
        };
        let mut with = Vec::new();
        if r.eat('[') {
            loop {
                r.space();
                if r.eat(']') {
                    break;
                }
                let key = r.string()?;
                r.space();
                r.expect('=')?;
                r.space();
                with.push((key, r.string()?));
                r.space();
                if !r.eat(',') {
                    r.expect(']')?;
                    break;
                }
            }
        }
        let nbt = if r.peek() == Some('{') { Some(r.tag()?) } else { None };
        Ok(Self { names, with, nbt })
    }

    /// Whether the name is of a block there is.
    pub fn known(self, src: &Source) -> Res<Self> {
        if let [name] = &self.names[..] {
            src.shared.world.blocks().parse_state(name).map_err(|e| format!("! {e}"))?;
        }
        Ok(self)
    }

    pub fn is(&self, src: &Source, at: Cell) -> bool {
        let blocks = src.shared.world.blocks();
        let Some(state) = src.shared.world.block_at(at.0, at.1, at.2) else { return false };
        let name = blocks.name_of(state);
        self.names.iter().any(|n| n == name)
            && self.with.iter().all(|(k, v)| blocks.property(state, k) == Some(v))
            && self.nbt.as_ref().is_none_or(|n| super::data::block_nbt(&src.shared, at).is_some_and(|have| super::snbt::covers(n, &have)))
    }
}

/// Whether a stack is what is asked for.
pub type ItemTest = Box<dyn Fn(&[u8]) -> bool>;

/// An item as a command asks for one: `stone`, `#logs`, `*`, with or without `[...]` after it.
pub fn item_test(shared: &crate::state::Shared, r: &mut Reader<'_>) -> Res<ItemTest> {
    r.space();
    let any = r.eat('*');
    let id = if any { String::new() } else { r.id().to_owned() };
    let items: Vec<i32> = match id.strip_prefix('#') {
        _ if any => Vec::new(),
        Some(tag) => super::packs::item_tag(shared, tag).ok_or_else(|| format!("! There is no item tag {id}"))?,
        None => vec![crate::drops::item_named(super::bare(&id)).ok_or_else(|| format!("! There is no item called {id}"))?],
    };
    // `[a=1,!b,c~{...}|d]`: all of the parts between commas hold, each where any of those
    // between its bars does.
    let mut all: Vec<Vec<Part>> = Vec::new();
    if r.eat('[') {
        r.space();
        while !r.eat(']') {
            let mut any = vec![part(r)?];
            r.space();
            while r.eat('|') {
                any.push(part(r)?);
                r.space();
            }
            all.push(any);
            if !r.eat(',') {
                r.expect(']')?;
                break;
            }
            r.space();
        }
    }
    let packs = shared.script.packs();
    Ok(Box::new(move |stack| {
        crate::container::item_of(stack).is_some_and(|i| any || items.contains(&i)) && all.iter().all(|parts| parts.iter().any(|p| p.off != p.holds(stack, &packs)))
    }))
}

/// One thing asked of an item.
struct Part {
    /// With a `!` before it: it must not hold.
    off: bool,
    name: String,
    ask: Ask,
}

enum Ask {
    /// The component is there.
    Is,
    /// It is just this (`=`).
    Equal(Tag),
    /// It passes this test (`~`).
    Like(serde_json::Value),
}

fn part(r: &mut Reader<'_>) -> Res<Part> {
    r.space();
    let off = r.eat('!');
    r.space();
    let name = super::bare(r.id()).to_owned();
    r.space();
    let known = name == "count" || crate::components::number_of(&name).is_some();
    let ask = match r.peek() {
        _ if name.is_empty() || !known => return Err(format!("! There is no item component {name}")),
        Some('=') => {
            r.eat('=');
            Ask::Equal(r.tag()?)
        }
        Some('~') => {
            r.eat('~');
            Ask::Like(super::packs::to_json(&r.tag()?))
        }
        _ => Ask::Is,
    };
    Ok(Part { off, name, ask })
}

impl Part {
    fn holds(&self, stack: &[u8], packs: &super::packs::Packs) -> bool {
        use serde_json::json;
        let whole = crate::menu::Stack::from_raw(stack);
        match &self.ask {
            Ask::Is => self.name == "count" || crate::iteminfo::has(&whole, &self.name),
            Ask::Equal(want) if self.name == "count" => super::loot::item(&json!({ "count": super::packs::to_json(want) }), stack, packs),
            Ask::Equal(want) => crate::iteminfo::component(&whole, &self.name).is_some_and(|have| super::loot::same_component(&self.name, want, &have)),
            Ask::Like(want) if self.name == "count" => super::loot::item(&json!({ "count": want }), stack, packs),
            Ask::Like(want) => super::loot::item(&json!({ "predicates": { &*self.name: want } }), stack, packs),
        }
    }
}

/// What `if` asks: how many there are of it (0 where it does not hold).
fn test(src: &Source, r: &mut Reader<'_>) -> Res<i32> {
    let yes = |b: bool| Ok(i32::from(b));
    if take(r, "data") {
        let kind = word(r, "block, entity or storage")?;
        // Nothing to look into is no match, rather than a mistake.
        let at = match kind {
            "block" => Place::Block(src.shared.dim, block_pos(src, r)?),
            kind => Place::read(src, kind, r)?,
        };
        let path = Path::read(r)?;
        return Ok(at.look(src, |d| path.get(d).len() as i32).unwrap_or(0));
    }
    match word(r, "What to test")? {
        "entity" => Ok(super::select::read(src, r)?.len() as i32),
        "block" => {
            let at = block_pos(src, r)?;
            let want = Wanted::read(src, r)?.known(src)?;
            yes(src.shared.world.is_resident(at.0 >> 4, at.2 >> 4) && want.is(src, at))
        }
        "blocks" => {
            let (a, b, to) = (loaded_pos(src, r)?, loaded_pos(src, r)?, loaded_pos(src, r)?);
            let masked = match word(r, "all or masked")? {
                "all" => false,
                "masked" => true,
                other => return Err(format!("! {other}? Use all or masked")),
            };
            same(src, a, b, to, masked)
        }
        "biome" => {
            let at = block_pos(src, r)?;
            let want = word(r, "The biome")?;
            if !src.shared.world.is_resident(at.0 >> 4, at.2 >> 4) {
                return Ok(0);
            }
            let here = src.shared.world.biome_at(at.0, at.1, at.2);
            match want.strip_prefix('#') {
                Some(tag) => yes(src.shared.script.packs().tag("worldgen/biome", tag).ok_or_else(|| format!("! There is no biome tag {want}"))?.contains(&here)),
                None => yes(super::bare(want) == here),
            }
        }
        "dimension" => {
            let dim = super::state::dimension(src, word(r, "The dimension")?)?;
            yes(dim == src.shared.dim)
        }
        "loaded" => {
            let at = block_pos(src, r)?;
            yes(src.shared.world.is_resident(at.0 >> 4, at.2 >> 4))
        }
        "score" => {
            let who = holders(src, r)?;
            let what = objective(src, r)?;
            let score = |who: &[String], what: &str| who.first().and_then(|w| src.shared.scoreboard.get(w, what));
            let have = score(&who, &what);
            let how = word(r, "matches or a comparison")?;
            if how == "matches" {
                let range = Range::parse(word(r, "The range")?)?;
                return yes(have.is_some_and(|s| range.holds(f64::from(s))));
            }
            let other = holders(src, r)?;
            let than = score(&other, &objective(src, r)?);
            let hold: fn(i32, i32) -> bool = match how {
                "=" => |a, b| a == b,
                "<" => |a, b| a < b,
                "<=" => |a, b| a <= b,
                ">" => |a, b| a > b,
                ">=" => |a, b| a >= b,
                other => return Err(format!("! {other}? Use matches, =, <, <=, > or >=")),
            };
            yes(have.zip(than).is_some_and(|(a, b)| hold(a, b)))
        }
        "items" => {
            let kind = word(r, "block or entity")?;
            let stacks = super::deeds::item_slots(src, kind, r)?;
            let fits = item_test(&src.shared, r)?;
            Ok(stacks.iter().filter(|s| crate::drops::count_of(s) > 0 && fits(s)).map(|s| crate::drops::count_of(s) as i32).sum())
        }
        // `if slots <block <pos>|entity <who>> <slots>`: how many slots there are of those named
        // (`ExecuteCommand.countSlots`), whether or not anything is in them.
        "slots" => {
            let kind = word(r, "block or entity")?;
            Ok(super::deeds::item_slots(src, kind, r)?.len() as i32)
        }
        "predicate" => {
            // A predicate written out there and then, or a data pack's by name.
            r.space();
            if r.peek() == Some('{') || r.peek() == Some('[') {
                let test = super::packs::to_json(&r.tag()?);
                return yes(super::packs::holds(&test, src));
            }
            let id = super::full(word(r, "The predicate")?);
            let test = super::packs::predicate(&src.shared, &id).ok_or_else(|| format!("! There is no predicate {id}"))?;
            yes(super::packs::holds(&test, src))
        }
        "function" => {
            let id = word(r, "The function")?;
            let out = super::function::call(src, id, None)?;
            yes(out.ret.is_some_and(|(ok, n)| ok && n != 0))
        }
        "stopwatch" => {
            let id = super::full(word(r, "The stopwatch")?);
            let range = Range::parse(word(r, "The range")?)?;
            let seconds = src.shared.script.stopwatch(&id).ok_or_else(|| format!("! There is no stopwatch {id}"))?;
            yes(range.holds(seconds))
        }
        other => Err(format!("! {other}? Use block, blocks, biome, data, dimension, entity, function, items, loaded, predicate, score, slots or stopwatch")),
    }
}

/// How many blocks of a box are just as in another, 0 if any is not (or, `masked`, if none but air is asked for).
fn same(src: &Source, a: Cell, b: Cell, to: Cell, masked: bool) -> Res<i32> {
    let (lo, hi) = super::land::corners(a, b);
    let volume = super::land::volume(lo, hi);
    if volume > 32_768 {
        return Err(format!("! Too many blocks in that area (at most 32768, and it has {volume})"));
    }
    let world = &src.shared.world;
    let mut count = 0;
    for (x, y, z) in super::land::cells(lo, hi) {
        let there = (to.0 + x - lo.0, to.1 + y - lo.1, to.2 + z - lo.2);
        let state = world.block_at(x, y, z);
        if masked && state.is_some_and(|s| world.blocks().is_air(s)) {
            continue;
        }
        if state != world.block_at(there.0, there.1, there.2) {
            return Ok(0);
        }
        let own = |c: Cell| super::data::block_nbt(&src.shared, c).map(|mut t| {
            if let Tag::Compound(f) = &mut t {
                f.retain(|(k, _)| !matches!(k.as_str(), "x" | "y" | "z"));
            }
            t
        });
        if own((x, y, z)) != own(there) {
            return Ok(0);
        }
        count += 1;
    }
    Ok(count)
}
