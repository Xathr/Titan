//! `/function`, `/schedule` and `/return`, and the functions packs have run
//! as they load and every tick.

use std::sync::Arc;

use super::data::Place;
use super::snbt::{Path, Reader, bare as plain};
use super::{Out, Res, Source, done, end, full, state, word};
use crate::nbt::Tag;
use crate::state::Shared;

/// Functions may call others this deep.
const DEEPEST: u32 = 4096;

/// The functions a name means: one, or those of a `#tag`.
fn named(shared: &Shared, name: &str) -> Res<Vec<(String, Arc<Vec<String>>)>> {
    let packs = shared.script.packs();
    let one = |id: &str| packs.functions.get(id).map(|f| (id.to_owned(), f.clone()));
    match name.strip_prefix('#') {
        Some(tag) => Ok(packs.tag("function", tag).ok_or_else(|| format!("! There is no function tag {name}"))?.iter().filter_map(|id| one(id)).collect()),
        None => one(&full(name)).map(|f| vec![f]).ok_or_else(|| format!("! There is no function {}", full(name))),
    }
}

/// A line starting `$`, its `$(name)`s filled in.
fn fill(line: &str, with: Option<&Tag>) -> Res<String> {
    let Some(line) = line.strip_prefix('$') else { return Ok(line.to_owned()) };
    let mut out = String::new();
    let mut rest = line;
    while let Some(at) = rest.find("$(") {
        let close = rest[at..].find(')').ok_or("! A $( is never closed")? + at;
        let key = &rest[at + 2..close];
        out.push_str(&rest[..at]);
        out.push_str(&plain(with.and_then(|w| w.get(key)).ok_or_else(|| format!("! Missing argument {key}"))?));
        rest = &rest[close + 1..];
    }
    out.push_str(rest);
    Ok(out)
}

/// Runs a function (or a tag's) for a source. `ret` of what comes back is what it returned, if it did.
pub fn call(src: &Source, name: &str, with: Option<&Tag>) -> Res<Out> {
    let list = named(&src.shared, name)?;
    if src.depth == 0 {
        // The first of them, on a stack with room for as deep as they may go.
        let inner = Source { depth: 1, ..src.clone() };
        return super::deep(|| all(&inner, &list, with)).unwrap_or_else(|| Err("! The functions could not be run".to_owned()));
    }
    if src.depth >= DEEPEST {
        return Err("! Functions call one another too deep".to_owned());
    }
    all(&Source { depth: src.depth + 1, ..src.clone() }, &list, with)
}

fn all(src: &Source, list: &[(String, Arc<Vec<String>>)], with: Option<&Tag>) -> Res<Out> {
    // As the game has it, a function runs with an operator's leave but no more.
    let src = Source { level: src.level.min(2), ..src.clone() };
    let mut sum = Out::default();
    let mut returned: Option<(bool, i32)> = None;
    for (id, lines) in list {
        // Every line is filled in before any is run: a missing argument stops it all.
        let lines: Vec<String> = lines.iter().map(|l| fill(l, with)).collect::<Res<_>>().map_err(|e| format!("! Failed to run function {id}: {}", e.trim_start_matches("! ")))?;
        for line in &lines {
            let out = super::run(&src, line);
            if let Some(ret) = out.ret {
                returned = Some(match returned {
                    Some((ok, n)) => (ok || ret.0, n.wrapping_add(ret.1)),
                    None => ret,
                });
                break;
            }
            sum.runs.extend(out.runs);
        }
    }
    sum.ret = returned;
    Ok(sum)
}

/// `/function <name> [{arguments} | with <block|entity|storage> ... [path]]`.
pub fn command(src: &Source, r: &mut Reader<'_>) -> Out {
    let work = |r: &mut Reader<'_>| -> Res<Out> {
        let name = word(r, "The function")?;
        let with = if done(r) { None } else if r.peek() == Some('{') {
            let tag = r.tag()?;
            end(r)?;
            Some(tag)
        } else if super::take(r, "with") {
            let kind = word(r, "block, entity or storage")?;
            let from = Place::read(src, kind, r)?;
            let found: Vec<Tag> = if done(r) { vec![from.get(src)?] } else {
                let path = Path::read(r)?;
                from.look(src, |tag| path.get(tag))?
            };
            match &found[..] {
                [tag @ Tag::Compound(_)] => Some(tag.clone()),
                [] => return Err("! No elements were found at that path".to_owned()),
                _ => return Err("! The arguments must be one compound".to_owned()),
            }
        } else {
            return Err(format!("! Not expected here: {}", r.rest()));
        };
        let out = call(src, name, with.as_ref())?;
        let count = out.runs.len();
        // What it returned is what came of this command; without a return there is nothing to tell.
        Ok(match out.ret {
            Some((ok, value)) => Out { lines: vec![format!("Function {name} returned {value}")], runs: vec![(ok, value)], ret: None },
            None => Out { lines: vec![format!("Executed {count} command(s) from function {name}")], runs: Vec::new(), ret: None },
        })
    };
    work(r).unwrap_or_else(Out::failed)
}

/// `/return <value>`, `/return fail` or `/return run <command>`.
pub fn give_back(src: &Source, r: &mut Reader<'_>) -> Out {
    if super::take(r, "fail") {
        return Out { lines: Vec::new(), runs: vec![(false, 0)], ret: Some((false, 0)) };
    }
    if super::take(r, "run") {
        r.space();
        let out = super::run(src, r.rest());
        let last = out.runs.last().copied().or(out.ret).unwrap_or((false, 0));
        return Out { ret: Some(last), ..out };
    }
    match super::number::<i32>(r, "The value") {
        Ok(value) => Out { lines: Vec::new(), runs: vec![(true, value)], ret: Some((true, value)) },
        Err(line) => Out::failed(line),
    }
}

/// `/schedule function <name> <time> [append|replace]`, `/schedule clear <name>`.
pub fn schedule(src: &Source, r: &mut Reader<'_>) -> Res<(i32, String)> {
    let script = &src.shared.script;
    match word(r, "function or clear")? {
        "function" => {
            let name = word(r, "The function")?;
            named(&src.shared, name)?;
            let id = if let Some(tag) = name.strip_prefix('#') { format!("#{}", full(tag)) } else { full(name) };
            let ticks = state::ticks(r, "The time")?;
            if ticks == 0 {
                return Err("! Can't schedule for current tick".to_owned());
            }
            let instead = match if done(r) { "replace" } else { word(r, "append or replace")? } {
                "replace" => true,
                "append" => false,
                other => return Err(format!("! {other}? Use append or replace")),
            };
            let at = src.shared.world_ticks() + ticks;
            script.plan(at, &id, instead);
            Ok((at.rem_euclid(i64::from(i32::MAX)) as i32, format!("Scheduled function '{id}' in {ticks} ticks at game time {at}")))
        }
        "clear" => {
            let name = word(r, "The function")?;
            let id = if let Some(tag) = name.strip_prefix('#') { format!("#{}", full(tag)) } else { full(name) };
            let n = script.unplan(&id);
            if n == 0 { Err(format!("! No schedules with id {id}")) } else { Ok((n as i32, format!("Removed {n} schedule(s) with id {id}"))) }
        }
        other => Err(format!("! {other}? Use function or clear")),
    }
}

/// Runs a function for the server, or for a player it is a reward of.
pub fn run_for(shared: &Arc<Shared>, name: &str, player: Option<uuid::Uuid>) {
    let mut src = Source::server(shared, crate::commands::CONSOLE);
    if let Some(being) = player.and_then(|p| super::select::again(&src, p)) {
        src = src.at(&being);
    }
    if let Err(line) = call(&src, name, None) {
        tracing::warn!("{}", line.trim_start_matches("! "));
    }
}

/// Each tick: the functions of `#minecraft:tick`, and those scheduled for now.
pub fn tick(shared: &Arc<Shared>, now: i64) {
    let packs = shared.script.packs();
    let first = shared.script.first_tick();
    if packs.functions.is_empty() {
        return;
    }
    let mut work: Vec<String> = Vec::new();
    if first {
        work.push("#minecraft:load".to_owned());
    }
    work.push("#minecraft:tick".to_owned());
    work.extend(shared.script.due(now));
    let work: Vec<&String> = work.iter().filter(|w| !w.starts_with('#') || packs.tag("function", &w[1..]).is_some_and(|t| !t.is_empty())).collect();
    if work.is_empty() {
        return;
    }
    super::deep(|| {
        for name in work {
            let mut src = Source::server(shared, crate::commands::CONSOLE);
            src.depth = 1;
            if let Err(line) = call(&src, name, None) {
                tracing::warn!("{}", line.trim_start_matches("! "));
            }
        }
    });
}

/// Reads the data packs again, and has their `load` functions run.
pub fn reload(shared: &Arc<Shared>) {
    let Some(dir) = shared.script.world() else { return };
    let recipes = crate::crafting::table().version;
    let packs = super::packs::Packs::load(&dir);
    shared.advancements.set_pack(&packs.advancements);
    let (n, functions) = (packs.list.iter().filter(|p| p.1).count(), packs.functions.len());
    if n > 0 {
        tracing::info!("Loaded {n} data pack(s) with {functions} function(s)");
    }
    shared.script.set_packs(packs);
    // What is in which tag, where that has changed.
    if let Some(tags) = crate::config_data::tags_again(&shared.config_data, &dir) {
        shared.players.broadcast_everywhere(tags.into());
    }
    // Everyone's advancement screen and commands go by the new ones.
    for name in shared.players.names() {
        if let Some((uuid, _)) = shared.players.uuid_of(&name) {
            if let Some(id) = shared.players.entity_id_of(uuid) {
                shared.players.send_to(id, shared.advancements.join_packet(uuid).into());
                if crate::crafting::table().version != recipes {
                    for told in crate::recipebook::told(shared, uuid) {
                        shared.players.send_to(id, told);
                    }
                }
            }
        }
    }
}
