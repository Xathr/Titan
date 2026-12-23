//! Game tests, run from a test instance block (`TestInstanceBlockEntity`, `GameTestInfo`): the
//! test's structure is set down beside the block, its start gives power, and it has passed once
//! an accept block gets power, failed once a fail block does or its time is up.
//!
//! The game has one test of its own, `always_pass`; data packs bring theirs (`test_instance`).

use std::collections::BTreeSet;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Instant;

use serde_json::Value;
use titan_protocol::packets::play::{SystemChat, TestInstanceBlockAction, TestInstanceBlockStatus};

use crate::mapmaker::{identifier, tell};
use crate::nbt::{Tag, compound};
use crate::players::{PlayerSlot, frame};
use crate::script::select::Who;
use crate::script::{Cell, Source, bare, land, template};
use crate::state::Shared;

mod command;

pub use command::test;
use command::{Planned, Session};

const BLOCK: &str = "test_instance_block";
const TURNS: [&str; 4] = ["none", "clockwise_90", "180", "counterclockwise_90"];
const STATUSES: [&str; 3] = ["cleared", "running", "finished"];
/// The longest side of a structure one may be set to.
const LONGEST: i32 = 128;

/// What a test instance block holds.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Instance {
    test: Option<String>,
    size: Cell,
    turns: usize,
    ignore_entities: bool,
    status: usize,
    error: Option<Tag>,
    /// The places marked with what went wrong there, as they were given.
    marks: Option<Tag>,
}

impl Instance {
    pub fn read(t: &Tag) -> Self {
        let marks = t.get("errors").cloned();
        let Some(t) = t.get("data") else { return Self { marks, ..Self::default() } };
        let among = |all: &[&str], k: &str| t.get(k).and_then(Tag::as_str).and_then(|n| all.iter().position(|a| *a == n)).unwrap_or(0);
        let size: Vec<i32> = t.get("size").map(crate::script::snbt::entries).unwrap_or_default().iter().filter_map(Tag::as_int).collect();
        Self {
            test: t.get("test").and_then(Tag::as_str).and_then(identifier),
            size: if let [x, y, z] = size[..] { limited((x, y, z)) } else { (0, 0, 0) },
            turns: among(&TURNS, "rotation"),
            ignore_entities: t.get("ignore_entities").and_then(crate::script::snbt::number).is_some_and(|n| n != 0.0),
            status: among(&STATUSES, "status"),
            error: t.get("error_message").cloned(),
            marks,
        }
    }

    pub fn write(&self) -> Vec<(String, Tag)> {
        let mut data = Vec::new();
        let mut put = |k: &str, v: Tag| data.push((k.to_owned(), v));
        if let Some(test) = &self.test {
            put("test", Tag::String(test.clone()));
        }
        put("size", Tag::IntArray(vec![self.size.0, self.size.1, self.size.2]));
        put("rotation", Tag::String(TURNS[self.turns].to_owned()));
        put("ignore_entities", Tag::Byte(i8::from(self.ignore_entities)));
        put("status", Tag::String(STATUSES[self.status].to_owned()));
        if let Some(error) = &self.error {
            put("error_message", error.clone());
        }
        let mut out = vec![("data".to_owned(), Tag::Compound(data))];
        if let Some(marks) = &self.marks {
            out.push(("errors".to_owned(), marks.clone()));
        }
        out
    }

    fn at(shared: &Shared, at: Cell) -> Option<Self> {
        crate::mapmaker::data(shared, at, BLOCK).map(|t| Self::read(&t))
    }

    fn keep(&self, shared: &Shared, at: Cell) {
        crate::mapmaker::keep(shared, at, BLOCK, self.write());
    }

    fn end(shared: &Shared, at: Cell, status: usize, error: Option<Tag>) {
        if let Some(mut this) = Self::at(shared, at) {
            (this.status, this.error) = (status, error);
            this.keep(shared, at);
        }
    }

    fn test(&self) -> Option<Test> {
        Test::find(self.test.as_deref()?)
    }

    /// The box its structure fills, with the spot its own corner goes to.
    fn ground(&self, at: Cell, test: Option<&Test>) -> Ground {
        let pad = test.map_or(0, |t| t.padding);
        let turns = (self.turns + test.map_or(0, |t| t.turns)) % 4;
        let lo = (at.0 + pad, at.1 + pad + 1, at.2 + pad + 1);
        let (long, wide) = if turns % 2 == 1 { (self.size.2, self.size.0) } else { (self.size.0, self.size.2) };
        let hi = (lo.0 + long - 1, lo.1 + self.size.1 - 1, lo.2 + wide - 1);
        let corner = match turns {
            1 => (hi.0, lo.1, lo.2),
            2 => (hi.0, lo.1, hi.2),
            3 => (lo.0, lo.1, hi.2),
            _ => lo,
        };
        Ground { lo, hi, corner, turns: turns as u8, pad }
    }
}

fn limited(size: Cell) -> Cell {
    (size.0.clamp(0, LONGEST), size.1.clamp(0, LONGEST), size.2.clamp(0, LONGEST))
}

struct Ground {
    lo: Cell,
    hi: Cell,
    corner: Cell,
    turns: u8,
    pad: i32,
}

/// A box made larger all round.
fn wider(lo: Cell, hi: Cell, by: i32) -> (Cell, Cell) {
    ((lo.0 - by, lo.1 - by, lo.2 - by), (hi.0 + by, hi.1 + by, hi.2 + by))
}

/// A test as the game or a pack has it.
#[derive(Clone, Debug)]
struct Test {
    id: String,
    /// The game's own piece of code that runs it; `None` for one made of blocks.
    function: Option<String>,
    structure: String,
    environment: String,
    /// Its surroundings, if it describes them itself and names none.
    inline: Option<Value>,
    dimension: String,
    manual: bool,
    most_ticks: i32,
    setup: i32,
    turns: usize,
    required: bool,
    sky: bool,
    padding: i32,
    tries: i32,
    passes: i32,
}

impl Test {
    fn find(id: &str) -> Option<Self> {
        let id = identifier(id)?;
        if let Some((_, json)) = crate::extras::of("test_instance").find(|(n, _)| *n == bare(&id)) {
            return Self::read(&id, json);
        }
        (id == "minecraft:always_pass").then(|| Self::read(&id, &serde_json::json!({ "type": "function", "function": "always_pass", "environment": "default", "structure": "empty", "max_ticks": 1, "setup_ticks": 1, "required": false })))?
    }

    fn read(id: &str, json: &Value) -> Option<Self> {
        let named = |k: &str| json[k].as_str().and_then(identifier);
        let number = |k: &str, usual: i64| json[k].as_i64().unwrap_or(usual).clamp(0, i64::from(i32::MAX)) as i32;
        Some(Self {
            id: id.to_owned(),
            function: if bare(json["type"].as_str()?) == "function" { Some(named("function")?) } else { None },
            structure: named("structure")?,
            environment: named("environment").unwrap_or_else(|| "[unregistered]".to_owned()),
            inline: json["environment"].is_object().then(|| json["environment"].clone()),
            manual: json["manual_only"].as_bool().unwrap_or(false),
            dimension: named("dimension").unwrap_or_else(|| "minecraft:overworld".to_owned()),
            most_ticks: number("max_ticks", 1),
            setup: number("setup_ticks", 0),
            turns: json["rotation"].as_str().and_then(|r| TURNS.iter().position(|t| *t == r)).unwrap_or(0),
            required: json["required"].as_bool().unwrap_or(true),
            sky: json["sky_access"].as_bool().unwrap_or(false),
            padding: number("padding", 0).min(128),
            tries: number("max_attempts", 1).max(1),
            passes: number("required_successes", 1).max(1),
        })
    }

    /// What the block's screen says of it.
    fn described(&self) -> Tag {
        let row = |key: &str, mut value: Tag| {
            if let Tag::Compound(f) = &mut value {
                f.push(("color".to_owned(), Tag::String("blue".to_owned())));
            }
            compound([("translate", Tag::String(format!("test_instance.description.{key}"))), ("with", Tag::List(vec![value])), ("extra", Tag::List(vec![text("\n")]))])
        };
        let mut rows = vec![row("type", translated(if self.function.is_some() { "test_instance.type.function" } else { "test_instance.type.block_based" }, Vec::new()))];
        if let Some(function) = &self.function {
            rows.push(row("function", text(function)));
        }
        rows.extend([row("structure", text(&self.structure)), row("batch", text(&self.environment)), row("dimension", text(&self.dimension))]);
        compound([("text", Tag::String(String::new())), ("extra", Tag::List(rows))])
    }
}

fn text(s: &str) -> Tag {
    compound([("text", Tag::String(s.to_owned()))])
}

fn translated(key: &str, with: Vec<Tag>) -> Tag {
    let mut all = vec![("translate".to_owned(), Tag::String(key.to_owned()))];
    if !with.is_empty() {
        all.push(("with".to_owned(), Tag::List(with)));
    }
    Tag::Compound(all)
}

/// A test under way.
struct Run {
    at: Cell,
    test: Test,
    lo: Cell,
    hi: Cell,
    /// Below nought while it is being set up.
    tick: i32,
    since: Instant,
    tries: i32,
    passes: i32,
    /// The tests it was started with, which go on when it is over.
    session: Option<Arc<Session>>,
    retry: Retry,
}

/// How often a test is run again whatever its own tries (`RetryOptions`).
#[derive(Clone, Copy, Debug, PartialEq)]
struct Retry {
    /// Below 1 for no end.
    times: i32,
    /// Whether one failure ends it.
    halt: bool,
}

impl Retry {
    const NONE: Self = Self { times: 1, halt: true };

    fn any(self) -> bool {
        self.times != 1
    }

    fn left(self, tries: i32, passes: i32) -> bool {
        (self.times < 1 || tries < self.times) && (tries == passes || !self.halt)
    }
}

/// Why a test could not be started.
enum Fault {
    NoTest,
    NoStructure,
}

/// How a run ended: what went wrong, for the block and in words.
type End = Result<(), (Tag, String)>;

/// The tests under way in a world, and the test blocks that were set off.
#[derive(Default)]
pub struct Trials {
    running: Mutex<Vec<Run>>,
    triggered: Mutex<BTreeSet<Cell>>,
    /// The tests started together that are under way (kept with the overworld).
    session: Mutex<Option<Arc<Session>>>,
    /// The tests that failed when tests were last run (kept with the overworld).
    failed: Mutex<Vec<String>>,
}

impl Trials {
    fn running(&self) -> MutexGuard<'_, Vec<Run>> {
        self.running.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn set_off(&self) -> MutexGuard<'_, BTreeSet<Cell>> {
        self.triggered.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn session(&self) -> MutexGuard<'_, Option<Arc<Session>>> {
        self.session.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn failed(&self) -> MutexGuard<'_, Vec<String>> {
        self.failed.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// A test block got power.
    pub fn trigger(&self, at: Cell) {
        // Only a test under way ever asks; without one this stays small.
        let mut all = self.set_off();
        if all.len() < 4096 {
            all.insert(at);
        }
    }

    #[cfg(test)]
    pub fn triggered(&self, at: Cell) -> bool {
        self.set_off().contains(&at)
    }

    pub fn tick(&self, shared: &Arc<Shared>) {
        let mut runs = std::mem::take(&mut *self.running());
        if runs.is_empty() {
            return;
        }
        runs.retain_mut(|run| !run.session.as_ref().is_some_and(|s| s.stopped.load(Ordering::Relaxed)) && self.step(shared, run));
        self.running().extend(runs);
    }

    /// One tick of a test. False once it is over.
    fn step(&self, shared: &Arc<Shared>, run: &mut Run) -> bool {
        run.tick += 1;
        if run.tick < 0 {
            return true;
        }
        let ended = if run.tick == 0 {
            run.since = Instant::now();
            Instance::end(shared, run.at, 1, None);
            self.begin(shared, run).err().map(Err)
        } else {
            None
        };
        let Some(end) = ended.or_else(|| self.look(shared, run)) else { return true };
        self.over(shared, run, end)
    }

    /// The test blocks of its structure, by their mode.
    fn blocks(shared: &Shared, run: &Run, mode: &str) -> Vec<Cell> {
        let blocks = shared.world.blocks();
        let there = shared.world.entities().shown_of(crate::blockentity::TEST_TYPE).into_iter().map(|(p, _)| p);
        there
            .filter(|p| (run.lo.0..=run.hi.0).contains(&p.0) && (run.lo.1..=run.hi.1).contains(&p.1) && (run.lo.2..=run.hi.2).contains(&p.2))
            .filter(|p| shared.world.block_at(p.0, p.1, p.2).is_some_and(|s| blocks.name_of(s) == "test_block" && blocks.property(s, "mode") == Some(mode)))
            .collect()
    }

    fn begin(&self, shared: &Shared, run: &Run) -> End {
        if let Some(function) = &run.test.function {
            return if function == "minecraft:always_pass" { Ok(()) } else { Err((text("Trying to access missing test function"), format!("Trying to access missing test function: {function}"))) };
        }
        let starts = Self::blocks(shared, run, "start");
        let named = |key: &str| translated(key, vec![translated("test_block.mode.start", Vec::new())]);
        match starts[..] {
            [] => Err((named("test_block.error.missing"), "Test structure missing Start block".to_owned())),
            [one] => {
                self.set_off().clear();
                crate::mapmaker::start(shared, one);
                Ok(())
            }
            _ => Err((named("test_block.error.too_many"), "Too many Start blocks".to_owned())),
        }
    }

    /// How it stands: `None` while it goes on.
    fn look(&self, shared: &Shared, run: &Run) -> Option<End> {
        if run.test.function.is_some() {
            return Some(Ok(()));
        }
        if run.tick > run.test.most_ticks {
            let most = run.test.most_ticks;
            return Some(Err((translated("test.error.timeout.no_result", vec![text(&most.to_string())]), format!("Didn't succeed or fail within {most} ticks"))));
        }
        let accept = Self::blocks(shared, run, "accept");
        if accept.is_empty() {
            return Some(Err((translated("test_block.error.missing", vec![translated("test_block.mode.accept", Vec::new())]), "Test structure missing Accept block".to_owned())));
        }
        let mut off = self.set_off();
        if accept.iter().any(|p| off.contains(p)) {
            return Some(Ok(()));
        }
        let failed = Self::blocks(shared, run, "fail").into_iter().find(|p| off.remove(p));
        for p in Self::blocks(shared, run, "log") {
            off.remove(&p);
        }
        drop(off);
        failed.map(|p| {
            let message = crate::mapmaker::data(shared, p, "test_block").and_then(|t| t.get("message").and_then(Tag::as_str).map(str::to_owned)).unwrap_or_default();
            Err((text(&message), message))
        })
    }

    /// Tells how it went, and starts it over if it may have another try. False once it is over.
    fn over(&self, shared: &Arc<Shared>, run: &mut Run, end: End) -> bool {
        let say = |code: char, line: String| shared.players.broadcast_everywhere(frame(&SystemChat::styled(format!("§{code}{line}"))));
        let (id, flaky, test) = (run.test.id.clone(), run.test.tries > 1, run.test.clone());
        let passed = end.is_ok();
        run.tries += 1;
        run.passes += i32::from(passed);
        if let Some(session) = &run.session {
            session.counted(shared, &test, passed);
        }
        // Run again and again because whoever started it said so (`ReportGameListener.handleRetry`).
        let retried = |run: &Run| {
            let mut counts = format!("[Run: {:4}, Ok: {:4}, Fail: {:4}", run.tries, run.passes, run.tries - run.passes);
            if run.retry.times >= 1 {
                counts += &format!(", Left: {:4}", run.retry.times - run.tries);
            }
            let line = format!("{:<53}{id} {}! {}ms", counts + "]", if passed { "passed" } else { "failed" }, run.since.elapsed().as_millis());
            say(if passed { 'a' } else { 'c' }, line);
            run.retry.left(run.tries, run.passes)
        };
        let failed = |error: Tag, words: String| {
            Instance::end(shared, run.at, 2, Some(error));
            say(if test.required { 'c' } else { 'e' }, format!("{}{id} failed! {words}", if test.required { "" } else { "(optional) " }));
        };
        let again = match end {
            Ok(()) => {
                // What the test left lying about goes, and its walls with it.
                clear_beings(shared, wider(run.lo, run.hi, 1));
                barriers(shared, run.at, false);
                Instance::end(shared, run.at, 2, None);
                if run.retry.any() {
                    retried(run)
                } else if !flaky {
                    say('a', format!("{id} passed! ({}ms / {}gameticks)", run.since.elapsed().as_millis(), run.tick));
                    false
                } else if run.passes >= test.passes {
                    say('a', format!("{id} passed {} times of {} attempts.", run.passes, run.tries));
                    false
                } else {
                    say('a', format!("Flaky test {id} succeeded, attempt: {} successes: {}", run.tries, run.passes));
                    true
                }
            }
            Err((error, words)) if !flaky => {
                failed(error, words);
                run.retry.any() && retried(run)
            }
            Err((error, _)) => {
                let mut line = format!("Flaky test {id} failed, attempt: {}/{}", run.tries, test.tries);
                if test.passes > 1 {
                    line += &format!(", successes: {} ({} required)", run.passes, test.passes);
                }
                say('e', line);
                let more = test.tries - run.tries + run.passes >= test.passes;
                if !more {
                    failed(error, format!("Not enough successes: {} out of {} attempts. Required successes: {}. max attempts: {}.", run.passes, run.tries, test.passes, test.tries));
                }
                more
            }
        };
        if again && set_down(shared, run.at).is_ok() {
            barriers(shared, run.at, true);
            run.tick = -(test.setup + 2);
            return true;
        }
        if let Some(session) = run.session.take() {
            session.finished(shared, passed);
        }
        false
    }
}

/// Starts the test of the block at `at`: its structure is set down and walled in.
fn launch(shared: &Arc<Shared>, at: Cell) -> Result<Run, Fault> {
    let mut this = Instance::at(shared, at).ok_or(Fault::NoTest)?;
    let test = this.test().ok_or(Fault::NoTest)?;
    set_down(shared, at).map_err(|()| Fault::NoStructure)?;
    this.marks = None;
    this.keep(shared, at);
    barriers(shared, at, true);
    let ground = this.ground(at, Some(&test));
    Ok(Run { at, tick: -(test.setup + 2), test, lo: ground.lo, hi: ground.hi, since: Instant::now(), tries: 0, passes: 0, session: None, retry: Retry::NONE })
}

/// Puts up the barrier round the test of the block at `at`, or takes it away.
fn barriers(shared: &Arc<Shared>, at: Cell, up: bool) {
    let Some(this) = Instance::at(shared, at) else { return };
    let test = this.test();
    let ground = this.ground(at, test.as_ref());
    let src = Source::server(shared, "Test");
    if land::volume(ground.lo, ground.hi) == 0 || land::all_loaded(&src, ground.lo, ground.hi).is_err() {
        return;
    }
    let cells = boundary(&ground, test.is_some_and(|t| t.sky));
    if up { wall(&src, cells, "barrier", |n| n != BLOCK) } else { wall(&src, cells, "air", |n| n == "barrier") }
}

/// Sets the structure of the block at `at` down afresh (`resetTest`). The test's name if that worked.
fn reset(shared: &Arc<Shared>, at: Cell) -> Option<String> {
    let mut this = Instance::at(shared, at)?;
    barriers(shared, at, false);
    this.marks = None;
    this.keep(shared, at);
    let placed = set_down(shared, at).is_ok();
    Instance::end(shared, at, 0, None);
    placed.then(|| this.test.unwrap_or_else(|| "[invalid]".to_owned()))
}

/// Ends every test under way, in every dimension.
pub fn stop(shared: &Arc<Shared>) {
    let home = shared.dimension(0);
    let held = home.trials.session().take();
    if let Some(session) = held {
        session.stop(shared);
    }
    for world in shared.dimensions() {
        world.trials.running().clear();
    }
}

/// Takes away every creature and thing in a box, but no players.
fn clear_beings(shared: &Arc<Shared>, (lo, hi): (Cell, Cell)) {
    for b in crate::script::select::within(shared, lo, hi) {
        match b.who {
            Who::Creature => {
                shared.mobs.despawn(shared, b.id);
            }
            Who::Prop => {
                shared.props.remove(shared, b.id);
            }
            Who::Thing => {
                crate::things::remove(shared, b.id);
            }
            Who::Marker => {
                shared.script.drop_marker(b.uuid);
            }
            Who::Player => {}
        }
    }
}

/// The blocks of the barrier round a test: its floor and sides, and its top unless it is to see the sky.
fn boundary(ground: &Ground, sky: bool) -> Vec<Cell> {
    let (lo, hi) = wider(ground.lo, ground.hi, 1);
    land::cells(lo, hi).filter(|c| c.0 == lo.0 || c.0 == hi.0 || c.2 == lo.2 || c.2 == hi.2 || c.1 == lo.1 || c.1 == hi.1 && !sky).collect()
}

/// Changes the blocks of the barrier round a test that `which` picks by name.
fn wall(src: &Source, cells: Vec<Cell>, to: &str, which: impl Fn(&str) -> bool) {
    let blocks = src.shared.world.blocks();
    let state = if to == "air" { Some(0) } else { blocks.state_of(to) };
    let edits: Vec<(Cell, u16)> = cells.into_iter().filter(|c| src.shared.world.block_at(c.0, c.1, c.2).is_some_and(|s| which(blocks.name_of(s)))).filter_map(|c| Some((c, state?))).collect();
    land::put(src, &edits, &|_| None);
}

/// Clears the ground of a test and sets its structure down.
fn set_down(shared: &Arc<Shared>, at: Cell) -> Result<(), ()> {
    let src = Source::server(shared, "Test");
    let this = Instance::at(shared, at).ok_or(())?;
    let test = this.test().ok_or(())?;
    template::size_of(&src, &test.structure).ok_or(())?;
    let ground = this.ground(at, Some(&test));
    let (lo, hi) = wider(ground.lo, ground.hi, ground.pad);
    if ground.hi.0 >= ground.lo.0 && ground.hi.1 >= ground.lo.1 && ground.hi.2 >= ground.lo.2 {
        // (The most the game lets anybody lay out is far less than this.)
        if land::volume(lo, hi) > 4_000_000 || land::all_loaded(&src, lo, hi).is_err() {
            return Err(());
        }
        let air: Vec<(Cell, u16)> = land::cells(lo, hi).filter(|c| shared.in_world(*c)).map(|c| (c, 0)).collect();
        land::put(&src, &air, &|_| None);
        clear_beings(shared, (lo, hi));
    }
    let how = template::How { rotation: ground.turns, mirror: 0, whole: 1.0, seed: 0, alone: this.ignore_entities };
    // (One with nothing in it comes to nothing, which is fine.)
    let _ = template::place(&src, &test.structure, ground.corner, &how);
    Ok(())
}

/// The test instance block's screen opened, or one of its buttons was pressed.
pub fn act(shared: &Arc<Shared>, slot: &PlayerSlot<'_>, p: &TestInstanceBlockAction) {
    if !crate::script::blocks::may(slot) {
        return;
    }
    let Some(old) = Instance::at(shared, p.pos) else { return };
    let src = Source::server(shared, slot.name());
    let name = p.test.as_deref().and_then(identifier);
    let test = name.as_deref().and_then(Test::find);
    if p.action < 2 {
        let status = test.as_ref().map_or_else(
            || compound([("translate", Tag::String("test_instance.description.no_test".to_owned())), ("color", Tag::String("red".to_owned()))]),
            Test::described,
        );
        let size = test.filter(|_| p.action == 1).and_then(|t| template::size_of(&src, &t.structure));
        shared.players.send_to(slot.entity_id(), frame(&TestInstanceBlockStatus { status: crate::nbt::write_network(&status), size }));
        return;
    }
    let status = usize::try_from(p.status).ok().filter(|s| *s < STATUSES.len()).unwrap_or(0);
    let now = Instance { test: name.clone(), size: limited(p.size), turns: p.rotation.rem_euclid(4) as usize, ignore_entities: p.ignore_entities, status, error: old.error.filter(|_| status == old.status), marks: old.marks };
    now.keep(shared, p.pos);
    let ground = now.ground(p.pos, test.as_ref());
    let here = || vec![p.pos.0.to_string(), p.pos.1.to_string(), p.pos.2.to_string()];
    match p.action {
        3 => {
            if let Some(name) = reset(shared, p.pos) {
                shared.players.send_to(slot.entity_id(), frame(&SystemChat::styled(format!("§aReset succeeded for test: {name}"))));
            }
        }
        4 | 5 => {
            let Some(structure) = test.map(|t| t.structure).or(name) else {
                tell(shared, slot, "test_instance_block.error.unable_to_save", here());
                return;
            };
            template::save(&src, &structure, &template::Part { at: ground.lo, size: now.size, entities: !now.ignore_entities, air: false, disk: true });
            if p.action == 5 {
                shared.players.send_to(slot.entity_id(), frame(&SystemChat::styled("§cTest structure exporting is disabled".to_owned())));
            }
        }
        6 => {
            let Some(test) = test else {
                tell(shared, slot, "test_instance_block.error.no_test", here());
                return;
            };
            if set_down(shared, p.pos).is_err() {
                tell(shared, slot, "test_instance_block.error.no_test_structure", here());
                return;
            }
            stop(shared);
            shared.dimension(0).trials.failed().clear();
            tell(shared, slot, "test_instance_block.starting", vec![test.id.clone()]);
            // (What comes of it is the server's to hear, as in the game.)
            let plan = Planned { test, dim: shared.dim, at: Some(p.pos), turns: now.turns };
            Session::start(shared, command::Start { plans: vec![plan], ..command::Start::default() });
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::script::tests::{flat, say};

    #[test]
    fn a_test_of_blocks_passes_fails_and_runs_out_of_time() {
        let shared = flat(None);
        let test = Test::read("me:t", &serde_json::json!({ "type": "block_based", "structure": "me:t", "environment": "minecraft:default", "max_ticks": 8 })).unwrap();
        let run = |second: &str| {
            say(&shared, "fill 0 99 0 6 101 2 air").ok();
            say(&shared, "setblock 0 98 0 test_instance_block{data:{test:\"me:t\",size:[I;5,1,1],rotation:\"none\",ignore_entities:0b,status:\"cleared\"}}").ok();
            say(&shared, "fill 0 98 1 4 98 1 stone").ok();
            say(&shared, "setblock 0 99 1 test_block[mode=start]{mode:\"start\"}").unwrap();
            say(&shared, "setblock 1 99 1 redstone_wire[east=side,west=side]").unwrap();
            say(&shared, &format!("setblock 2 99 1 test_block[mode={second}]{{mode:\"{second}\",message:\"no good\"}}")).unwrap();
            say(&shared, "setblock 4 99 1 test_block[mode=accept]{mode:\"accept\"}").unwrap();
            let ground = Instance::at(&shared, (0, 98, 0)).unwrap().ground((0, 98, 0), Some(&test));
            assert_eq!((ground.lo, ground.hi, ground.corner), ((0, 99, 1), (4, 99, 1), (0, 99, 1)));
            shared.trials.running().push(Run { at: (0, 98, 0), test: test.clone(), lo: ground.lo, hi: ground.hi, tick: -1, since: Instant::now(), tries: 0, passes: 0, session: None, retry: Retry::NONE });
            for _ in 0..12 {
                let now = shared.advance_world();
                shared.run_scheduled(now);
                crate::redstone::tick(&shared, now);
                shared.trials.tick(&shared);
            }
            assert!(shared.trials.running().is_empty());
            let this = Instance::at(&shared, (0, 98, 0)).unwrap();
            assert_eq!(this.status, 2);
            this.error
        };
        assert_eq!(run("accept"), None);
        assert_eq!(run("fail"), Some(text("no good")));
        assert!(run("log").is_some_and(|e| e.get("translate").and_then(Tag::as_str) == Some("test.error.timeout.no_result")));
    }

    #[test]
    fn what_a_test_instance_holds_is_kept() {
        let held = Instance { test: Some("minecraft:always_pass".to_owned()), size: (3, 4, 5), turns: 1, ignore_entities: true, status: 2, error: Some(text("x")), marks: None };
        assert_eq!(Instance::read(&Tag::Compound(held.write())), held);
        let ground = held.ground((0, 0, 0), None);
        assert_eq!((ground.lo, ground.hi, ground.corner), ((0, 1, 1), (4, 4, 3), (4, 1, 1)));
        assert!(Test::find("always_pass").is_some_and(|t| t.function.is_some() && t.setup == 1));
        assert!(Test::find("nothing").is_none());
    }
}
