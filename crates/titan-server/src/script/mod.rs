//! Commands that work with one another: `/execute`, `/data`, functions, command
//! blocks, and the target selectors every command takes.
//!
//! A command runs for a [`Source`]: who runs it, where, facing which way, in
//! which dimension. It gives an [`Out`]: what to say, and whether it worked and
//! with what number, which `/execute store`, `/return` and comparators beside
//! command blocks go by.

pub mod blocks;
pub mod data;
pub mod deeds;
pub mod execute;
pub mod function;
pub mod land;
pub mod loot;
pub mod packs;
pub mod rich;
pub mod select;
mod sequences;
pub mod slots;
pub mod snbt;
mod state;
pub mod template;

use std::sync::Arc;
use std::sync::atomic::{AtomicI32, Ordering};

pub use select::{Being, Who};
pub use snbt::Reader;
pub use function::{reload, run_for, tick as run_functions};
pub use packs::{from_json, game_block_tag, game_item_tag};
pub use state::{Script, keep_forced, ticks};

use crate::state::Shared;

pub type V3 = (f64, f64, f64);
pub type Res<T> = Result<T, String>;

/// Who runs a command, and from where.
#[derive(Clone)]
pub struct Source {
    pub shared: Arc<Shared>,
    /// What answers to `@s`, if anything does.
    pub being: Option<Being>,
    pub name: String,
    pub pos: V3,
    /// Yaw and pitch.
    pub rot: (f32, f32),
    /// Whether `^` counts from the eyes (`/execute anchored eyes`).
    pub eyes: bool,
    /// 4 the console and operators, 2 functions and command blocks (as the game has it),
    /// 0 players who are not operators.
    pub level: u8,
    /// The player who typed it, who may use within `/execute` only what they may use without.
    /// (`None` for the console, functions and command blocks.)
    pub typed_by: Option<String>,
    /// How many more commands may run before the whole is stopped.
    left: Arc<AtomicI32>,
    /// How deep in functions this is.
    depth: u32,
    /// Where all that is run is written down (`/debug function`).
    trace: Option<Arc<std::sync::Mutex<function::Trace>>>,
}

/// What came of a command.
#[derive(Default, Debug)]
pub struct Out {
    /// Lines to show whoever ran it, `! ` before those that say it failed.
    pub lines: Vec<String>,
    /// Whether it worked, and its number, for each time it was run.
    pub runs: Vec<(bool, i32)>,
    /// What `/return` ended the function with (`None` within: it goes on).
    pub ret: Option<(bool, i32)>,
}

impl Out {
    fn of(done: Res<(i32, String)>) -> Self {
        match done {
            Ok((value, line)) => Self { lines: Some(line).filter(|l| !l.is_empty()).into_iter().collect(), runs: vec![(true, value)], ret: None },
            Err(line) => Self::failed(line),
        }
    }

    fn failed(line: String) -> Self {
        Self { lines: if line.is_empty() { Vec::new() } else { vec![if line.starts_with("! ") { line } else { format!("! {line}") }] }, runs: vec![(false, 0)], ret: None }
    }

    /// How many times it worked.
    pub fn successes(&self) -> i32 {
        self.runs.iter().filter(|r| r.0).count() as i32
    }

    fn take(&mut self, other: Out) {
        // A command run for thousands says only the first of it.
        let room = 64usize.saturating_sub(self.lines.len());
        self.lines.extend(other.lines.into_iter().take(room));
        self.runs.extend(other.runs);
        self.ret = self.ret.or(other.ret);
    }
}

impl Source {
    /// Whoever ran a command typed in chat or the console.
    pub fn of(ctx: &crate::commands::Context<'_>) -> Option<Self> {
        if let Some(source) = ctx.source {
            return Some(source.clone());
        }
        let shared = ctx.server?.arc()?;
        let mut source = Self::server(&shared, ctx.name);
        source.pos = ctx.position;
        source.level = crate::commands::level(ctx);
        if let Some((uuid, _)) = ctx.players.uuid_of(ctx.name) {
            source.typed_by = (ctx.name != crate::commands::CONSOLE).then(|| ctx.name.to_owned());
            if let Some(being) = select::everyone(&shared).into_iter().find(|b| b.uuid == uuid) {
                source.rot = being.rot;
                source.being = Some(being);
            }
        }
        Some(source)
    }

    /// The server itself, at the world's spawn.
    pub fn server(shared: &Arc<Shared>, name: &str) -> Self {
        let left = shared.rules.number(crate::gamerules::rule::MAX_COMMAND_SEQUENCE_LENGTH).max(1);
        Self { shared: shared.clone(), being: None, name: name.to_owned(), pos: shared.players.spawn(), rot: (0.0, 0.0), eyes: false, level: 4, typed_by: None, left: Arc::new(AtomicI32::new(left)), depth: 0, trace: None }
    }

    fn with(&self, being: Being) -> Self {
        Self { name: being.name.clone(), being: Some(being), ..self.clone() }
    }

    /// Where `^` and `facing` count from.
    fn anchor(&self) -> V3 {
        match (&self.being, self.eyes) {
            (Some(b), true) => (self.pos.0, self.pos.1 + b.eye, self.pos.2),
            _ => self.pos,
        }
    }

    fn me(&self) -> Res<&Being> {
        self.being.as_ref().ok_or_else(|| "! A player or a creature is needed to run this here".to_owned())
    }
}

/// One word that must be there.
pub fn word<'a>(r: &mut Reader<'a>, what: &str) -> Res<&'a str> {
    r.space();
    let from = r.at;
    while r.peek().is_some_and(|c| !c.is_whitespace()) {
        r.next();
    }
    let word = &r.text[from..r.at];
    if word.is_empty() { Err(format!("! {what} is missing")) } else { Ok(word) }
}

/// The next word, if it is this one.
pub fn take(r: &mut Reader<'_>, wanted: &str) -> bool {
    let from = r.at;
    if word(r, "").is_ok_and(|w| w == wanted) {
        return true;
    }
    r.at = from;
    false
}

pub fn done(r: &mut Reader<'_>) -> bool {
    r.space();
    r.rest().is_empty()
}

/// Nothing may follow.
fn end(r: &mut Reader<'_>) -> Res<()> {
    if done(r) { Ok(()) } else { Err(format!("! Not expected here: {}", r.rest())) }
}

pub fn number<T: std::str::FromStr>(r: &mut Reader<'_>, what: &str) -> Res<T> {
    let w = word(r, what)?;
    w.parse().map_err(|_| format!("! {what}: {w} is not a number that fits"))
}

/// The next word as a number, if there is one.
fn maybe<T: std::str::FromStr>(r: &mut Reader<'_>, what: &str, otherwise: T) -> Res<T> {
    if done(r) { Ok(otherwise) } else { number(r, what) }
}

/// A name without `minecraft:`.
pub fn bare(name: &str) -> &str {
    name.strip_prefix("minecraft:").unwrap_or(name)
}

/// A name with its namespace, `minecraft:` where none is given.
pub fn full(name: &str) -> String {
    if name.contains(':') { name.to_owned() } else { format!("minecraft:{name}") }
}

/// Three coordinates: numbers, `~` from where the source is, or `^` left, up and ahead of it.
/// A whole number for x or z means the middle of the block, as the game takes it.
pub fn position(src: &Source, r: &mut Reader<'_>) -> Res<V3> {
    r.space();
    let words = [word(r, "x")?, word(r, "y")?, word(r, "z")?];
    let bad = |w: &str| format!("! Not a coordinate: {w}");
    let num = |w: &str| -> Res<f64> { if w.is_empty() { Ok(0.0) } else { w.parse::<f64>().ok().filter(|n| n.is_finite()).ok_or_else(|| bad(w)) } };
    if words.iter().any(|w| w.starts_with('^')) {
        let mut by = [0.0; 3];
        for (i, w) in words.iter().enumerate() {
            by[i] = num(w.strip_prefix('^').ok_or("! Use ^ for all three coordinates or none")?)?;
        }
        return Ok(ahead(src.anchor(), src.rot, by));
    }
    let mut out = [0.0; 3];
    for (i, (w, here)) in words.iter().zip([src.pos.0, src.pos.1, src.pos.2]).enumerate() {
        out[i] = match w.strip_prefix('~') {
            Some(by) => here + num(by)?,
            None => num(w)? + if i != 1 && !w.contains('.') { 0.5 } else { 0.0 },
        };
    }
    Ok((out[0], out[1], out[2]))
}

/// So far left, up and ahead of a spot, looking that way (`LocalCoordinates`).
fn ahead(at: V3, (yaw, pitch): (f32, f32), [left, up, front]: [f64; 3]) -> V3 {
    let rad = |a: f64| a.to_radians();
    let (yaw, pitch) = (f64::from(yaw), f64::from(pitch));
    let (yc, ys) = (rad(yaw + 90.0).cos(), rad(yaw + 90.0).sin());
    let (pc, ps) = (rad(-pitch).cos(), rad(-pitch).sin());
    let (uc, us) = (rad(-pitch + 90.0).cos(), rad(-pitch + 90.0).sin());
    let f = (yc * pc, ps, ys * pc);
    let u = (yc * uc, us, ys * uc);
    let l = (-(f.1 * u.2 - f.2 * u.1), -(f.2 * u.0 - f.0 * u.2), -(f.0 * u.1 - f.1 * u.0));
    (at.0 + f.0 * front + u.0 * up + l.0 * left, at.1 + f.1 * front + u.1 * up + l.1 * left, at.2 + f.2 * front + u.2 * up + l.2 * left)
}

/// A uuid from NBT: four whole numbers.
pub fn uuid_of(tag: &crate::nbt::Tag) -> Option<uuid::Uuid> {
    let v: Vec<i32> = match tag {
        crate::nbt::Tag::IntArray(v) => v.clone(),
        crate::nbt::Tag::List(l) => l.iter().filter_map(crate::nbt::Tag::as_int).collect(),
        _ => return None,
    };
    let [a, b, c, d] = v[..] else { return None };
    Some(uuid::Uuid::from_u128([a, b, c, d].iter().fold(0, |n, v| n << 32 | u128::from(*v as u32))))
}

pub fn uuid_tag(uuid: uuid::Uuid) -> crate::nbt::Tag {
    let v = uuid.as_u128();
    crate::nbt::Tag::IntArray(vec![(v >> 96) as i32, (v >> 64) as i32, (v >> 32) as i32, v as i32])
}

pub type Cell = (i32, i32, i32);

/// A block's coordinates.
pub fn block_pos(src: &Source, r: &mut Reader<'_>) -> Res<Cell> {
    let p = position(src, r)?;
    Ok((p.0.floor() as i32, p.1.floor() as i32, p.2.floor() as i32))
}

/// A block's coordinates, where the world has it in memory.
fn loaded_pos(src: &Source, r: &mut Reader<'_>) -> Res<Cell> {
    let p = block_pos(src, r)?;
    if !src.shared.in_world(p) {
        return Err("! That position is out of this world".to_owned());
    }
    if !src.shared.world.is_resident(p.0 >> 4, p.2 >> 4) {
        return Err("! That position is not loaded".to_owned());
    }
    Ok(p)
}

/// Which way to face: yaw and pitch, `~` from the source's own.
fn rotation(src: &Source, r: &mut Reader<'_>) -> Res<(f32, f32)> {
    let mut one = |here: f32| -> Res<f32> {
        let w = word(r, "The rotation")?;
        let (base, n) = w.strip_prefix('~').map_or((0.0, w), |n| (here, n));
        if n.is_empty() { Ok(base) } else { n.parse::<f32>().ok().filter(|n| n.is_finite()).map(|n| base + n).ok_or_else(|| format!("! Not an angle: {w}")) }
    };
    Ok((wrap(one(src.rot.0)?), one(src.rot.1)?.clamp(-90.0, 90.0)))
}

/// An angle from -180 to 180.
pub fn wrap(a: f32) -> f32 {
    (a + 180.0).rem_euclid(360.0) - 180.0
}

/// The way from one spot to another.
fn facing(from: V3, to: V3) -> (f32, f32) {
    let (dx, dy, dz) = (to.0 - from.0, to.1 - from.1, to.2 - from.2);
    (wrap((dz.atan2(dx).to_degrees() - 90.0) as f32), (-dy.atan2(dx.hypot(dz)).to_degrees()) as f32)
}

/// Everything a selector or a name means; an error where it means nothing.
pub fn beings(src: &Source, r: &mut Reader<'_>) -> Res<Vec<Being>> {
    let found = select::read(src, r)?;
    if found.is_empty() { Err("! No entity was found".to_owned()) } else { Ok(found) }
}

pub fn players(src: &Source, r: &mut Reader<'_>) -> Res<Vec<Being>> {
    let found: Vec<Being> = select::read(src, r)?.into_iter().filter(|b| b.who == Who::Player).collect();
    if found.is_empty() { Err("! No player was found".to_owned()) } else { Ok(found) }
}

fn one(src: &Source, r: &mut Reader<'_>) -> Res<Being> {
    let mut found = beings(src, r)?;
    if found.len() > 1 { Err("! Only one entity is allowed here, but that means several".to_owned()) } else { Ok(found.remove(0)) }
}

/// "Amy", or "3 players".
fn whom(list: &[Being]) -> String {
    match list {
        [one] => format!("§f{}§r", one.name),
        _ if list.iter().all(|b| b.who == Who::Player) => format!("{} players", list.len()),
        _ => format!("{} entities", list.len()),
    }
}

/// Words the way a command is cut up: a selector's brackets, NBT and quotes are kept whole.
pub fn words(command: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let (mut from, mut deep, mut quote, mut escaped) = (None, 0i32, None, false);
    for (i, c) in command.char_indices() {
        if let Some(q) = quote {
            if !escaped && c == q {
                quote = None;
            }
            escaped = c == '\\' && !escaped;
            continue;
        }
        if c.is_whitespace() && deep <= 0 {
            out.extend(from.take().map(|f| &command[f..i]));
            continue;
        }
        from.get_or_insert(i);
        match c {
            '[' | '{' => deep += 1,
            ']' | '}' => deep -= 1,
            '"' | '\'' if deep > 0 => quote = Some(c),
            _ => {}
        }
    }
    out.extend(from.map(|f| &command[f..]));
    out
}

/// The commands run here rather than in `commands.rs`.
pub const NAMES: [&str; 55] = [
    "posteffect", "compute", "waypoint", "execute", "data", "function", "schedule", "return", "tag", "damage", "tick", "random", "ride", "rotate", "clone", "playsound", "stopsound", "forceload", "loot", "trigger", "attribute", "advancement", "recipe", "spectate", "fillbiome", "place", "test", "dialog", "swing", "stopwatch", "spreadplayers", "item", "datapack",
    // These were there before, and take every selector and tell their number from here.
    "tp", "teleport", "kill", "give", "xp", "experience", "effect", "gamemode", "gm", "gmc", "gms", "gmsp", "gma", "summon", "setblock", "fill", "say", "me", "seed", "time", "tellraw", "title",
];

/// Runs a command.
pub fn run(src: &Source, line: &str) -> Out {
    match &src.trace {
        Some(trace) => function::traced(trace, src, line, || run_it(src, line)),
        None => run_it(src, line),
    }
}

fn run_it(src: &Source, line: &str) -> Out {
    let line = line.trim().trim_start_matches('/');
    if src.left.fetch_sub(1, Ordering::Relaxed) <= 0 {
        return Out::failed("! Stopped: more commands ran one after another than max_command_sequence_length allows".to_owned());
    }
    let mut r = Reader::new(line);
    let Ok(name) = word(&mut r, "The command") else { return Out::default() };
    let name = name.to_ascii_lowercase();
    let name = bare(&name);
    // What manages players or the server itself is for those of the level it takes.
    if crate::commands::needs(name) > 2 && src.level < crate::commands::needs(name) {
        return Out::failed(format!("! /{name} cannot be run from here"));
    }
    if let Some(who) = src.typed_by.as_deref().filter(|_| crate::commands::NAMES.contains(&name)) {
        if !crate::commands::may(&src.shared, who, src.level, name) {
            return Out::failed(format!("! You may not use /{name}."));
        }
    }
    let r = &mut r;
    match name {
        "execute" => return execute::run(src, r),
        "function" => return function::command(src, r),
        "return" => return function::give_back(src, r),
        _ => {}
    }
    let done = match name {
        "data" => data::command(src, r),
        "schedule" => function::schedule(src, r),
        "datapack" => packs::command(src, r),
        "tag" => deeds::tag(src, r),
        "tp" | "teleport" => deeds::teleport(src, r),
        "kill" => deeds::kill(src, r),
        "give" => deeds::give(src, r),
        "xp" | "experience" => deeds::experience(src, r),
        "effect" => deeds::effect(src, r),
        "gamemode" | "gm" | "gmc" | "gms" | "gmsp" | "gma" => deeds::game_mode(src, name, r),
        "damage" => deeds::damage(src, r),
        "ride" => deeds::ride(src, r),
        "rotate" => deeds::rotate(src, r),
        "random" => deeds::random(src, r),
        "playsound" => deeds::play_sound(src, r),
        "stopsound" => deeds::stop_sound(src, r),
        "dialog" => deeds::dialog(src, r),
        "swing" => deeds::swing(src, r),
        "posteffect" => deeds::post_effect(src, r),
        "compute" => deeds::compute(src, r),
        "spectate" => deeds::spectate(src, r),
        "advancement" => deeds::advancement(src, r),
        "recipe" => deeds::recipe(src, r),
        "attribute" => deeds::attribute(src, r),
        "say" | "me" => deeds::say(src, name, r),
        "trigger" => deeds::trigger(src, r),
        "item" => deeds::item(src, r),
        "loot" => deeds::loot(src, r),
        "spreadplayers" => deeds::spread(src, r),
        "summon" => deeds::summon(src, r),
        "tellraw" => rich::tellraw(src, r),
        "title" if !r.rest().contains(" times ") && !r.rest().ends_with(" clear") && !r.rest().ends_with(" reset") => rich::title(src, r),
        "stopwatch" => state::stopwatch(src, r),
        "waypoint" => crate::locator::command(src, r),
        "tick" => state::tick(src, r),
        "forceload" => state::forceload(src, r),
        "setblock" => land::set_block(src, r),
        "fill" => land::fill(src, r),
        "clone" => land::clone(src, r),
        "fillbiome" => land::fill_biome(src, r),
        "place" => land::place(src, r),
        "test" => crate::trials::test(src, r),
        "seed" => Ok((src.shared.world.seed() as i32, format!("Seed: §a{}§r (§7{} world§r)", src.shared.world.seed() as i64, src.shared.world.kind().name()))),
        // (`/time query day` was the count of days, before the game had clocks.)
        "time" if r.rest().split_whitespace().eq(["query", "day"]) => {
            let days = src.shared.clock_total(crate::clock::OVERWORLD).div_euclid(24_000);
            Ok((days as i32, format!("The time is {days}")))
        }
        "time" => {
            let (value, said) = crate::commands::time_of(&src.shared, line);
            let line = said.into_iter().next().unwrap_or_default();
            if line.starts_with('!') { Err(line) } else { Ok((value as i32, line)) }
        }
        "scoreboard" if r.rest().trim_start().starts_with("players") => deeds::scores(src, r),
        _ => return older(src, line),
    };
    Out::of(done)
}

/// Runs one of the commands of `commands.rs` for a source.
fn older(src: &Source, line: &str) -> Out {
    let ctx = crate::commands::Context {
        players: &src.shared.players,
        name: &src.name,
        world: &src.shared.world,
        position: src.pos,
        stats: Some(&src.shared.stats),
        latency: None,
        server: Some(&src.shared),
        op: src.level >= 2,
        source: Some(src),
    };
    let lines = crate::commands::run(line, &ctx);
    let ok = !lines.iter().any(|l| l.starts_with("! "));
    Out { lines, runs: vec![(ok, i32::from(ok))], ret: None }
}

/// Runs something that may go very deep (functions calling themselves), with room for it.
pub fn deep<R: Send>(f: impl FnOnce() -> R + Send) -> Option<R> {
    std::thread::scope(|s| std::thread::Builder::new().name("functions".to_owned()).stack_size(256 << 20).spawn_scoped(s, f).ok()?.join().ok())
}

#[cfg(test)]
pub mod tests;
