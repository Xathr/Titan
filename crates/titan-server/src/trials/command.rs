//! `/test`, and tests run together (`TestCommand`, `GameTestRunner`, `StructureGridSpawner`):
//! they go batch by batch, each batch in the surroundings its tests ask for, and whoever
//! started them hears how it went at the end.

use std::collections::{BTreeSet, HashMap, VecDeque};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

use serde_json::Value;
use titan_protocol::packets::play::SystemChat;

use super::{BLOCK, Ground, Instance, Retry, Run, Test, barriers, clear_beings, launch, wider};
use crate::blockentity::TEST_INSTANCE_TYPE;
use crate::mapmaker::identifier;
use crate::players::frame;
use crate::script::{Cell, Reader, Res, Source, bare, done, full, land, number, template, word};
use crate::state::Shared;

/// The most tests in one batch.
const BATCH: usize = 50;
/// How far "these" tests may be, and how near the closest one has to be.
const FAR: i32 = 250;
const NEAR: i32 = 15;

/// One test to run: at a block that is there, or wherever there is room.
#[derive(Clone)]
pub(super) struct Planned {
    pub test: Test,
    pub dim: u8,
    pub at: Option<Cell>,
    pub turns: usize,
}

/// What a run of tests is started with.
pub(super) struct Start {
    pub plans: Vec<Planned>,
    /// Who hears how it went; the server's log if nobody.
    pub by: Option<String>,
    pub retry: Retry,
    pub per_row: i32,
    /// Where whoever started it stood.
    pub origin: Cell,
    pub origin_dim: u8,
    /// Each test a hundred times each way round, stopping at the first that fails.
    pub verify: bool,
}

impl Default for Start {
    fn default() -> Self {
        Self { plans: Vec::new(), by: None, retry: Retry::NONE, per_row: 8, origin: (0, 0, 0), origin_dim: 0, verify: false }
    }
}

struct Batch {
    /// Its surroundings: their name, or what they are if they have none.
    name: String,
    inline: Option<Value>,
    dimension: String,
    index: usize,
    plans: Vec<Planned>,
}

/// Where the next test without a place of its own goes.
struct Grid {
    first: Cell,
    next: Cell,
    /// How deep the row is so far.
    depth: i32,
    count: i32,
}

impl Grid {
    fn new(first: Cell) -> Self {
        Self { first, next: first, depth: 1, count: 0 }
    }

    /// Moves on past a test: five blocks between columns, six between rows.
    fn step(&mut self, ground: &Ground, per_row: i32) {
        let (long, wide) = (ground.hi.0 - ground.lo.0 + 1 + 2 * ground.pad, ground.hi.2 - ground.lo.2 + 1 + 2 * ground.pad);
        self.depth = self.depth.max(wide + 1);
        self.next.0 += long + 5;
        self.count += 1;
        if self.count >= per_row {
            self.next = (self.first.0, self.next.1, self.next.2 + self.depth + 6);
            (self.depth, self.count) = (1, 0);
        }
    }
}

#[derive(Default)]
struct State {
    batches: VecDeque<Batch>,
    /// How many tests of the batch under way are not over yet.
    left: usize,
    /// How to put back what the batch's surroundings changed, and in which dimension.
    undo: Option<(u8, Undo)>,
    grids: HashMap<u8, Grid>,
    /// The tests the last batch was given room for.
    last: Vec<(u8, Cell)>,
    total: usize,
    failed_required: usize,
    failed_optional: usize,
    dims: BTreeSet<u8>,
}

/// Tests started together.
pub struct Session {
    by: Option<String>,
    retry: Retry,
    per_row: i32,
    origin: Cell,
    origin_dim: u8,
    verify: bool,
    pub(super) stopped: AtomicBool,
    state: Mutex<State>,
}

impl Session {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn note(&self, shared: &Shared, line: String) {
        tell(shared, self.by.as_deref(), line);
    }

    pub(super) fn start(shared: &Arc<Shared>, start: Start) {
        let batches = if start.verify { every_way(start.plans) } else { batched(start.plans) };
        let state = State { batches, ..State::default() };
        let session = Arc::new(Self { by: start.by, retry: start.retry, per_row: start.per_row, origin: start.origin, origin_dim: start.origin_dim, verify: start.verify, stopped: AtomicBool::new(false), state: Mutex::new(state) });
        *shared.dimension(0).trials.session() = Some(session.clone());
        session.next(shared);
    }

    /// Ends it where it is; the surroundings go back to what they were.
    pub(super) fn stop(&self, shared: &Arc<Shared>) {
        self.stopped.store(true, Ordering::Relaxed);
        let undo = self.state().undo.take();
        if let Some((dim, undo)) = undo {
            tear_down(&shared.dimension(dim), undo);
        }
    }

    /// One try of a test is over.
    pub(super) fn counted(&self, shared: &Arc<Shared>, test: &Test, passed: bool) {
        {
            let mut state = self.state();
            state.total += 1;
            state.dims.insert(crate::land::number_of(&test.dimension).unwrap_or(0));
            match (passed, test.required) {
                (true, _) => return,
                (false, true) => state.failed_required += 1,
                (false, false) => state.failed_optional += 1,
            }
        }
        let home = shared.dimension(0);
        let mut failed = home.trials.failed();
        if !failed.contains(&test.id) {
            failed.push(test.id.clone());
        }
    }

    /// A test is over for good: the next batch starts once they all are.
    pub(super) fn finished(self: &Arc<Self>, shared: &Arc<Shared>, passed: bool) {
        if !passed && self.verify {
            super::stop(shared);
            return;
        }
        let none_left = {
            let mut state = self.state();
            state.left = state.left.saturating_sub(1);
            state.left == 0
        };
        if none_left {
            self.next(shared);
        }
    }

    /// The first spot for tests without a place of their own: on the ground, three blocks south
    /// of whoever started them.
    fn corner(&self, world: &Shared) -> Cell {
        (self.origin.0, surface(world, self.origin), self.origin.2 + 3)
    }

    /// Starts the next batch, or says how it all went if there is none.
    fn next(self: &Arc<Self>, shared: &Arc<Shared>) {
        loop {
            if self.stopped.load(Ordering::Relaxed) {
                return;
            }
            // (Nothing of this is held while blocks are put down or functions run.)
            let (batch, mut grids, mut last, undo) = {
                let mut state = self.state();
                (state.batches.pop_front(), std::mem::take(&mut state.grids), std::mem::take(&mut state.last), state.undo.take())
            };
            let Some(batch) = batch else {
                if let Some((dim, undo)) = undo {
                    tear_down(&shared.dimension(dim), undo);
                }
                self.summary(shared);
                let home = shared.dimension(0);
                let mut held = home.trials.session();
                if held.as_ref().is_some_and(|h| Arc::ptr_eq(h, self)) {
                    *held = None;
                }
                return;
            };
            if self.verify {
                // The last batch makes room for this one.
                for (dim, at) in last.drain(..) {
                    clear(&shared.dimension(dim), at);
                }
                grids.clear();
            }
            let mut runs = Vec::new();
            for plan in &batch.plans {
                let world = shared.dimension(plan.dim);
                let grid = grids.entry(plan.dim).or_insert_with(|| Grid::new(self.corner(&world)));
                if let Some(run) = self.spawn(&world, plan, grid) {
                    if plan.at.is_none() {
                        last.push((plan.dim, run.at));
                    }
                    runs.push((plan.dim, run));
                }
            }
            tracing::info!("Running test environment '{}' batch {} ({} tests)...", batch.name, batch.index, runs.len());
            if let Some((dim, undo)) = undo {
                tear_down(&shared.dimension(dim), undo);
            }
            let dim = crate::land::number_of(&batch.dimension).unwrap_or(shared.dim);
            let surroundings = batch.inline.clone().or_else(|| defined(&Value::String(batch.name.clone())));
            let undo = surroundings.map_or(Undo::Nothing, |s| set_up(&shared.dimension(dim), &s, 0));
            self.note(shared, format!("Starting environment {} batch {}", batch.name, batch.index));
            {
                let mut state = self.state();
                (state.grids, state.last, state.undo, state.left) = (grids, last, Some((dim, undo)), runs.len());
            }
            let any = !runs.is_empty();
            for (dim, mut run) in runs {
                (run.session, run.retry) = (Some(self.clone()), self.retry);
                shared.dimension(dim).trials.running().push(run);
            }
            if any {
                return;
            }
        }
    }

    /// Gives a test its block and its structure (`prepareTestStructure`).
    fn spawn(&self, world: &Arc<Shared>, plan: &Planned, grid: &mut Grid) -> Option<Run> {
        let at = plan.at.unwrap_or(grid.next);
        let src = Source::server(world, "Test");
        let state = world.world.blocks().state_of(BLOCK)?;
        land::put(&src, &[(at, state)], &|_| None);
        let size = template::size_of(&src, &plan.test.structure).unwrap_or((1, 1, 1));
        let this = Instance { test: Some(plan.test.id.clone()), size, turns: plan.turns, ..Instance::default() };
        this.keep(world, at);
        let Ok(run) = launch(world, at) else {
            self.note(world, format!("§cFailed to place test structure for {}", plan.test.id));
            return None;
        };
        if plan.at.is_none() {
            grid.step(&this.ground(at, Some(&plan.test)), self.per_row);
        }
        Some(run)
    }

    fn summary(&self, shared: &Arc<Shared>) {
        let (total, required, optional, dims) = {
            let state = self.state();
            (state.total, state.failed_required, state.failed_optional, state.dims.clone())
        };
        self.note(shared, format!("Game Test complete! {total} test(s) were run"));
        self.note(shared, if required > 0 { format!("§c{required} required test(s) failed :(") } else { "§aAll required tests passed :)".to_owned() });
        if optional > 0 {
            self.note(shared, format!("{optional} optional test(s) failed"));
        }
        for line in whereabouts(shared, self.by.as_deref(), self.origin, self.origin_dim, &dims, true) {
            self.note(shared, line);
        }
    }
}

/// Tells a player by name, or the server's log if there is none of that name.
fn tell(shared: &Shared, by: Option<&str>, line: String) {
    match by.and_then(|name| shared.players.entity_of(name)) {
        Some((id, _)) => shared.players.send_to(id, frame(&SystemChat::styled(line))),
        None => tracing::info!("{line}"),
    }
}

/// Where the player and the tests are, said when they are not in the same place in the overworld.
fn whereabouts(shared: &Arc<Shared>, by: Option<&str>, origin: Cell, origin_dim: u8, dims: &BTreeSet<u8>, tests: bool) -> Vec<String> {
    let player = by.is_some_and(|name| shared.players.entity_of(name).is_some());
    if player && dims.len() <= 1 && dims.contains(&origin_dim) && dims.contains(&0) {
        return Vec::new();
    }
    let path = |dim: u8| crate::land::name_of(dim).split_once(':').map_or("", |(_, path)| path);
    let mut lines = Vec::new();
    if player {
        lines.push(format!("§6[Player coordinates: {}, {}, {} in {}]", origin.0, origin.1, origin.2, path(origin_dim)));
    }
    if tests {
        lines.extend(dims.iter().map(|dim| format!("§e[Test coordinates: {}, {}, {} in {}]", origin.0, surface(&shared.dimension(*dim), origin), origin.2, path(*dim))));
    }
    lines
}

/// The first air above the ground in a column.
fn surface(world: &Shared, at: Cell) -> i32 {
    world.world.top_block(at.0, at.2).map_or(world.limits().0, |(y, _)| y + 1)
}

/// Tests by their surroundings and dimension, fifty to a batch.
fn batched(plans: Vec<Planned>) -> VecDeque<Batch> {
    type Key = (String, Option<Value>, String);
    let mut groups: Vec<(Key, Vec<Planned>)> = Vec::new();
    for plan in plans {
        let key = (plan.test.environment.clone(), plan.test.inline.clone(), plan.test.dimension.clone());
        match groups.iter_mut().find(|g| g.0 == key) {
            Some(group) => group.1.push(plan),
            None => groups.push((key, vec![plan])),
        }
    }
    let mut out = VecDeque::new();
    for ((name, inline, dimension), plans) in groups {
        for (index, plans) in plans.chunks(BATCH).enumerate() {
            out.push_back(Batch { name: name.clone(), inline: inline.clone(), dimension: dimension.clone(), index, plans: plans.to_vec() });
        }
    }
    out
}

/// Each test a hundred times, turned each of the four ways.
fn every_way(plans: Vec<Planned>) -> VecDeque<Batch> {
    let mut out = VecDeque::new();
    for plan in plans {
        for turns in 0..4 {
            let copies = vec![Planned { turns, ..plan.clone() }; 100];
            out.push_back(Batch { name: plan.test.environment.clone(), inline: plan.test.inline.clone(), dimension: plan.test.dimension.clone(), index: turns, plans: copies });
        }
    }
    out
}

/// What a test's surroundings changed, to be put back (`TestEnvironmentDefinition`).
enum Undo {
    Nothing,
    All(Vec<Undo>),
    Clock(i64),
    Difficulty(&'static str),
    Rules(Vec<(String, String)>),
    Weather(u8),
    Function(Option<String>),
}

/// Surroundings by name, or as they are written out.
fn defined(v: &Value) -> Option<Value> {
    match v {
        Value::String(name) => {
            let name = full(name);
            let found = crate::extras::of("test_environment").find(|(n, _)| *n == bare(&name)).map(|(_, json)| json.clone());
            found.or_else(|| (name == "minecraft:default").then(|| serde_json::json!({ "type": "all_of", "definitions": [] })))
        }
        Value::Object(_) => Some(v.clone()),
        _ => None,
    }
}

fn function(world: &Arc<Shared>, name: &str) {
    let mut src = Source::server(world, "Test");
    src.level = 2;
    if crate::script::function::call(&src, name, None).is_err() {
        tracing::error!("Test Batch failed for non-existent function {name}");
    }
}

fn difficulty(world: &Shared, name: &str) {
    if world.rules.set_difficulty(name).is_ok() {
        world.players.broadcast_everywhere(frame(&crate::gamerules::difficulty_packet(&world.rules)));
    }
}

fn set_up(world: &Arc<Shared>, def: &Value, deep: u8) -> Undo {
    match def["type"].as_str().map_or("", bare) {
        "all_of" if deep < 16 => Undo::All(def["definitions"].as_array().into_iter().flatten().filter_map(defined).map(|d| set_up(world, &d, deep + 1)).collect()),
        "clock_time" => {
            let before = world.day_time();
            world.set_day_time(def["time"].as_i64().unwrap_or(0));
            Undo::Clock(before)
        }
        "difficulty" => {
            let before = world.rules.difficulty_name();
            difficulty(world, def["difficulty"].as_str().unwrap_or(before));
            Undo::Difficulty(before)
        }
        "function" => {
            if let Some(name) = def["setup"].as_str() {
                function(world, name);
            }
            Undo::Function(def["teardown"].as_str().map(str::to_owned))
        }
        "game_rules" => {
            let mut before = Vec::new();
            for (rule, value) in def["rules"].as_object().into_iter().flatten() {
                let value = match value {
                    Value::Bool(on) => on.to_string(),
                    Value::Number(n) => n.to_string(),
                    _ => continue,
                };
                let Some(old) = world.rules.get(bare(rule)) else { continue };
                if crate::commands::set_rule(world, rule, &value).is_ok() {
                    before.push((rule.clone(), old));
                }
            }
            Undo::Rules(before)
        }
        "weather" => {
            let before = world.skies.shown();
            let weather = ["clear", "rain", "thunder"].iter().position(|w| def["weather"].as_str() == Some(w)).unwrap_or(0);
            world.skies.set(weather as u8, Some(100_000));
            Undo::Weather(before)
        }
        other => {
            if !other.is_empty() {
                tracing::warn!("Test surroundings of the type {other} are not set up");
            }
            Undo::Nothing
        }
    }
}

fn tear_down(world: &Arc<Shared>, undo: Undo) {
    match undo {
        Undo::Nothing => {}
        Undo::All(all) => all.into_iter().rev().for_each(|u| tear_down(world, u)),
        Undo::Clock(before) => world.set_day_time(before),
        Undo::Difficulty(before) => difficulty(world, before),
        Undo::Rules(before) => {
            for (rule, value) in before {
                let _ = crate::commands::set_rule(world, &rule, &value);
            }
        }
        Undo::Weather(before) => {
            world.skies.reset();
            world.skies.set(before, Some(100_000));
        }
        Undo::Function(name) => {
            if let Some(name) = name {
                function(world, &name);
            }
        }
    }
}

/// Empties a box of blocks, creatures and things (`clearSpaceForStructure`).
fn clear_space(world: &Arc<Shared>, lo: Cell, hi: Cell) {
    let src = Source::server(world, "Test");
    if hi.0 < lo.0 || hi.1 < lo.1 || hi.2 < lo.2 || land::volume(lo, hi) > 4_000_000 || land::all_loaded(&src, lo, hi).is_err() {
        return;
    }
    let air: Vec<(Cell, u16)> = land::cells(lo, hi).filter(|c| world.in_world(*c)).map(|c| (c, 0)).collect();
    land::put(&src, &air, &|_| None);
    clear_beings(world, (lo, hi));
}

/// Takes a test away: what it built, its walls and its block.
fn clear(world: &Arc<Shared>, at: Cell) {
    let Some(this) = Instance::at(world, at) else { return };
    let ground = this.ground(at, this.test().as_ref());
    let (lo, hi) = wider(ground.lo, ground.hi, ground.pad);
    clear_space(world, lo, hi);
    barriers(world, at, false);
    land::put(&Source::server(world, "Test"), &[(at, 0)], &|_| None);
}

/// The test instance blocks within reach of a spot, the nearest first.
fn instances(world: &Shared, near: Cell, reach: i32) -> Vec<Cell> {
    let blocks = world.world.blocks();
    let far = |p: &Cell| (i64::from(p.0 - near.0).pow(2) + i64::from(p.1 - near.1).pow(2) + i64::from(p.2 - near.2).pow(2), *p);
    let mut all: Vec<Cell> = world.world.entities().shown_of(TEST_INSTANCE_TYPE).into_iter().map(|(p, _)| p).collect();
    all.retain(|p| far(p).0 <= i64::from(reach).pow(2) && world.world.block_at(p.0, p.1, p.2).is_some_and(|s| blocks.name_of(s) == BLOCK));
    all.sort_by_key(far);
    all
}

/// The one test whose structure the player looks at.
fn looked_at(src: &Source) -> Res<Vec<Cell>> {
    let being = src.being.as_ref().filter(|b| b.who == crate::script::select::Who::Player).ok_or("! A player is required to run this command here")?;
    let eye = (src.pos.0, src.pos.1 + being.eye, src.pos.2);
    let (yaw, pitch) = (f64::from(src.rot.0).to_radians(), f64::from(src.rot.1).to_radians());
    let way = (-yaw.sin() * pitch.cos(), -pitch.sin(), yaw.cos() * pitch.cos());
    let hit = |at: &Cell| {
        let Some(this) = Instance::at(&src.shared, *at) else { return false };
        let ground = this.ground(*at, this.test().as_ref());
        // Whether the line of sight goes through its box within 250 blocks.
        let (mut from, mut to) = (0.0f64, f64::from(FAR));
        for (eye, way, lo, hi) in [(eye.0, way.0, ground.lo.0, ground.hi.0), (eye.1, way.1, ground.lo.1, ground.hi.1), (eye.2, way.2, ground.lo.2, ground.hi.2)] {
            let (lo, hi) = (f64::from(lo), f64::from(hi) + 1.0);
            if way.abs() < 1e-9 {
                if eye < lo || eye > hi {
                    return false;
                }
                continue;
            }
            let (a, b) = ((lo - eye) / way, (hi - eye) / way);
            (from, to) = (from.max(a.min(b)), to.min(a.max(b)));
        }
        from <= to
    };
    Ok(instances(&src.shared, cell(src.pos), FAR).into_iter().filter(hit).take(1).collect())
}

fn cell(at: crate::script::V3) -> Cell {
    (at.0.floor() as i32, at.1.floor() as i32, at.2.floor() as i32)
}

/// Whether a name fits a pattern with `*` (any run of letters) and `?` (any one).
fn fits(pattern: &str, name: &str) -> bool {
    let (pattern, name): (Vec<char>, Vec<char>) = (pattern.chars().collect(), name.chars().collect());
    let (mut p, mut n, mut star, mut mark) = (0, 0, None, 0);
    while n < name.len() {
        if p < pattern.len() && (pattern[p] == '?' || pattern[p] == name[n]) {
            (p, n) = (p + 1, n + 1);
        } else if p < pattern.len() && pattern[p] == '*' {
            (star, mark, p) = (Some(p), n, p + 1);
        } else if let Some(s) = star {
            (p, mark) = (s + 1, mark + 1);
            n = mark;
        } else {
            return false;
        }
    }
    pattern[p..].iter().all(|c| *c == '*')
}

/// Every test there is, by its full name.
fn every_test() -> Vec<String> {
    let mut all: Vec<String> = crate::extras::of("test_instance").map(|(name, _)| full(name)).collect();
    if !all.iter().any(|n| n == "minecraft:always_pass") {
        all.push("minecraft:always_pass".to_owned());
    }
    all.sort();
    all
}

/// The tests a selector picks (`ResourceSelectorArgument`).
fn selected(r: &mut Reader<'_>) -> Res<Vec<Test>> {
    let typed = word(r, "The tests")?;
    let pattern = full(typed);
    let found: Vec<Test> = every_test().iter().filter(|name| fits(&pattern, name)).filter_map(|name| Test::find(name)).collect();
    if found.is_empty() { Err(format!("! No matches for selector '{typed}' of type 'minecraft:test_instance'")) } else { Ok(found) }
}

fn flag(r: &mut Reader<'_>, what: &str) -> Res<bool> {
    match word(r, what)? {
        "true" => Ok(true),
        "false" => Ok(false),
        other => Err(format!("! {what}: {other} is neither true nor false")),
    }
}

/// How often, whether to stop at a failure, and (for tests without a place) which way round
/// and how many to a row.
fn options(r: &mut Reader<'_>, placed: bool) -> Res<(Retry, usize, i32)> {
    let mut out = (Retry::NONE, 0, 8);
    if done(r) {
        return Ok(out);
    }
    let times: i32 = number(r, "How many times")?;
    if times < 0 {
        return Err("! How many times must not be less than 0".to_owned());
    }
    out.0 = Retry { times, halt: false };
    if !done(r) {
        out.0.halt = flag(r, "Until it fails")?;
    }
    if placed && !done(r) {
        out.1 = number(r, "The turns")?;
        if out.1 > 3 {
            return Err("! The turns must be from 0 to 3".to_owned());
        }
        if !done(r) {
            out.2 = number(r, "How many to a row")?;
        }
    }
    if done(r) { Ok(out) } else { Err(format!("! Too many words: {}", r.rest().trim())) }
}

/// Tests by name, each with the room it will need.
fn by_name(src: &Source, tests: Vec<Test>, turns: usize) -> Vec<Planned> {
    let mut plans = Vec::new();
    for test in tests {
        if template::size_of(src, &test.structure).is_none() {
            tell(&src.shared, Some(&src.name), format!("§cTest structure {} could not be found", test.structure));
            continue;
        }
        let Some(dim) = crate::land::number_of(&test.dimension).filter(|d| src.shared.dimension(*d).dim == *d) else {
            tell(&src.shared, Some(&src.name), format!("§cCould not resolve level for dimension: {}", test.dimension));
            continue;
        };
        plans.push(Planned { test, dim, at: None, turns });
    }
    plans
}

/// The tests of blocks that are there.
fn by_block(src: &Source, blocks: Vec<Cell>) -> Vec<Planned> {
    let say = |line: String| tell(&src.shared, Some(&src.name), format!("§c{line}"));
    let mut plans = Vec::new();
    for at in blocks {
        let Some(this) = Instance::at(&src.shared, at) else {
            say(format!("Test instance block entity could not be found for test at {}, {}, {}", at.0, at.1, at.2));
            continue;
        };
        let Some(test) = this.test() else {
            say(format!("Test {} could not be found", this.test.as_deref().unwrap_or("[invalid]")));
            continue;
        };
        if template::size_of(src, &test.structure).is_none() {
            say(format!("Test structure {} could not be found", test.structure));
            continue;
        }
        plans.push(Planned { test, dim: src.shared.dim, at: Some(at), turns: this.turns });
    }
    plans
}

fn run(src: &Source, plans: Vec<Planned>, (retry, _, per_row): (Retry, usize, i32)) -> Res<(i32, String)> {
    super::stop(&src.shared);
    let (manual, usual): (Vec<Planned>, Vec<Planned>) = plans.into_iter().partition(|p| p.test.manual);
    let plans = if usual.is_empty() { manual } else { usual };
    if plans.is_empty() {
        return Ok((0, "No tests to run".to_owned()));
    }
    src.shared.dimension(0).trials.failed().clear();
    tell(&src.shared, Some(&src.name), format!("Running {} test(s)...", plans.len()));
    Session::start(&src.shared, Start { plans, by: Some(src.name.clone()), retry, per_row, origin: cell(src.pos), origin_dim: src.shared.dim, verify: false });
    Ok((1, String::new()))
}

/// `/test ...`: runs, finds, resets and clears tests, as the game's command does.
pub fn test(src: &Source, r: &mut Reader<'_>) -> Res<(i32, String)> {
    const USAGE: &str = "! Usage: /test <run|runmultiple|runthese|runclosest|runthat|runfailed|verify|locate|resetclosest|resetthese|resetthat|clearthat|clearthese|clearall|stop|pos|create> ...";
    let shared = &src.shared;
    let here = cell(src.pos);
    let over = |r: &mut Reader<'_>| if done(r) { Ok(()) } else { Err(format!("! Too many words: {}", r.rest().trim())) };
    match word(r, "What to do").map_err(|_| USAGE.to_owned())? {
        "run" => {
            let tests = selected(r)?;
            let how = options(r, true)?;
            run(src, by_name(src, tests, how.1), how)
        }
        "runmultiple" => {
            let tests = selected(r)?;
            let amount = if done(r) { 1 } else { number::<i32>(r, "The amount")?.clamp(0, 10_000) as usize };
            over(r)?;
            let plans = by_name(src, tests, 0);
            run(src, (0..amount).flat_map(|_| plans.clone()).collect(), (Retry::NONE, 0, 8))
        }
        "runthese" => {
            let how = options(r, false)?;
            run(src, by_block(src, instances(shared, here, FAR)), how)
        }
        "runclosest" => {
            let how = options(r, false)?;
            let closest = instances(shared, here, NEAR).into_iter().min_by_key(|p| (p.0 - here.0).abs() + (p.1 - here.1).abs() + (p.2 - here.2).abs());
            run(src, by_block(src, closest.into_iter().collect()), how)
        }
        "runthat" => {
            let how = options(r, false)?;
            run(src, by_block(src, looked_at(src)?), how)
        }
        "runfailed" => {
            let from = r.at;
            let required = matches!(word(r, ""), Ok("true" | "false"));
            r.at = from;
            let only = required && flag(r, "Only required tests")?;
            let how = options(r, true)?;
            let names = shared.dimension(0).trials.failed().clone();
            let tests = names.iter().filter_map(|name| Test::find(name)).filter(|t| !only || t.required).collect();
            run(src, by_name(src, tests, how.1), how)
        }
        "verify" => {
            let tests = selected(r)?;
            over(r)?;
            super::stop(shared);
            let plans = by_name(src, tests, 0);
            shared.dimension(0).trials.failed().clear();
            Session::start(shared, Start { plans, by: Some(src.name.clone()), retry: Retry::NONE, per_row: 10, origin: here, origin_dim: shared.dim, verify: true });
            Ok((1, String::new()))
        }
        "locate" => {
            let tests: Vec<String> = selected(r)?.into_iter().map(|t| t.id).collect();
            over(r)?;
            tell(shared, Some(&src.name), "Started locating test structures. This might take a while...".to_owned());
            let (mut found, mut dims) = (0, BTreeSet::new());
            for world in shared.dimensions() {
                for at in instances(&world, here, FAR) {
                    if !Instance::at(&world, at).and_then(|i| i.test).is_some_and(|t| tests.contains(&t)) {
                        continue;
                    }
                    let path = crate::land::name_of(world.dim).split_once(':').map_or("", |(_, path)| path);
                    let far = if world.dim == shared.dim { ((f64::from(here.0 - at.0).powi(2) + f64::from(here.2 - at.2).powi(2)).sqrt().floor() as i32).to_string() } else { "N/A".to_owned() };
                    tell(shared, Some(&src.name), format!("Found structure at: §a[{}, {}, {} ->[{path}]]§r (distance: {far})", at.0, at.1, at.2));
                    dims.insert(world.dim);
                    found += 1;
                }
            }
            if found == 0 {
                return Err("! Found no test instances".to_owned());
            }
            for line in whereabouts(shared, Some(&src.name), here, shared.dim, &dims, false) {
                tell(shared, Some(&src.name), line);
            }
            Ok((found, format!("Finished locating: found {found} structure(s)")))
        }
        what @ ("resetclosest" | "resetthese" | "resetthat") => {
            over(r)?;
            super::stop(shared);
            let blocks = match what {
                "resetclosest" => instances(shared, here, NEAR).into_iter().min_by_key(|p| (p.0 - here.0).abs() + (p.1 - here.1).abs() + (p.2 - here.2).abs()).into_iter().collect(),
                "resetthese" => instances(shared, here, FAR),
                _ => looked_at(src)?,
            };
            let plans = by_block(src, blocks);
            for plan in &plans {
                if let Some(name) = plan.at.and_then(|at| super::reset(shared, at)) {
                    tell(shared, Some(&src.name), format!("§aReset succeeded for test: {name}"));
                }
            }
            // (The game says "clear" here too.)
            if plans.is_empty() { Err("! Could not find any tests to clear".to_owned()) } else { Ok((plans.len() as i32, format!("Reset {} structure(s)", plans.len()))) }
        }
        what @ ("clearthat" | "clearthese" | "clearall") => {
            let reach = if what == "clearall" && !done(r) { number::<i32>(r, "How far")?.clamp(0, 1024) } else { FAR };
            over(r)?;
            super::stop(shared);
            let blocks = if what == "clearthat" { looked_at(src)? } else { instances(shared, here, reach) };
            for at in &blocks {
                clear(shared, *at);
            }
            if blocks.is_empty() { Err("! Could not find any tests to clear".to_owned()) } else { Ok((blocks.len() as i32, format!("Cleared {} structure(s)", blocks.len()))) }
        }
        "stop" => {
            super::stop(shared);
            Ok((1, String::new()))
        }
        "pos" => {
            let being = src.being.as_ref().filter(|b| b.who == crate::script::select::Who::Player).ok_or("! A player is required to run this command here")?;
            // The block looked at, within ten blocks; where the look ends if there is none.
            let (yaw, pitch) = (f64::from(src.rot.0).to_radians(), f64::from(src.rot.1).to_radians());
            let way = (-yaw.sin() * pitch.cos(), -pitch.sin(), yaw.cos() * pitch.cos());
            let along = |far: f64| cell((src.pos.0 + way.0 * far, src.pos.1 + being.eye + way.1 * far, src.pos.2 + way.2 * far));
            let blocks = shared.world.blocks();
            let seen = (0..=200).map(|i| along(f64::from(i) * 0.05)).find(|c| shared.world.block_at(c.0, c.1, c.2).is_some_and(|s| !blocks.is_air(s))).unwrap_or_else(|| along(10.0));
            let holds = |reach: i32| {
                instances(shared, seen, reach).into_iter().find_map(|at| {
                    let this = Instance::at(shared, at)?;
                    let ground = this.ground(at, this.test().as_ref());
                    let within = (ground.lo.0..=ground.hi.0).contains(&seen.0) && (ground.lo.1..=ground.hi.1).contains(&seen.1) && (ground.lo.2..=ground.hi.2).contains(&seen.2);
                    within.then(|| (this.test.unwrap_or_else(|| "[invalid]".to_owned()), ground.lo))
                })
            };
            let (name, lo) = holds(NEAR).or_else(|| holds(FAR)).ok_or_else(|| format!("! Can't find a test instance that contains {}, {}, {}", seen.0, seen.1, seen.2))?;
            let within = (seen.0 - lo.0, seen.1 - lo.1, seen.2 - lo.2);
            shared.players.send_to(being.id, crate::players::frame(&titan_protocol::packets::play::HighlightTestPos { at: seen, within }));
            Ok((1, format!("Position relative to {name}: §a§l{}, {}, {}", within.0, within.1, within.2)))
        }
        "create" => {
            let typed = word(r, "The test's name")?;
            let id = identifier(typed).ok_or_else(|| format!("! {typed} is not a name a test can have"))?;
            let mut size = (5, 5, 5);
            if !done(r) {
                let wide: i32 = number(r, "The width")?;
                size = (wide, wide, wide);
                if !done(r) {
                    size = (wide, number(r, "The height")?, number(r, "The depth")?);
                }
            }
            over(r)?;
            if size.0 > 48 || size.1 > 48 || size.2 > 48 {
                return Err("! The structure size must be less than 48 blocks along each axis".to_owned());
            }
            let at = (here.0, surface(shared, here), here.2 + 3);
            let this = Instance { test: Some(id.clone()), size: (size.0.max(0), size.1.max(0), size.2.max(0)), ..Instance::default() };
            let ground = this.ground(at, None);
            clear_space(shared, ground.lo, ground.hi);
            let blocks = shared.world.blocks();
            let (Some(block), Some(bedrock)) = (blocks.state_of(BLOCK), blocks.state_of("bedrock")) else { return Err("! There is no such block".to_owned()) };
            land::put(src, &[(at, block)], &|_| None);
            this.keep(shared, at);
            if ground.hi.0 >= ground.lo.0 && ground.hi.2 >= ground.lo.2 {
                let floor: Vec<(Cell, u16)> = land::cells(ground.lo, (ground.hi.0, ground.lo.1, ground.hi.2)).map(|c| (c, bedrock)).collect();
                land::put(src, &floor, &|_| None);
            }
            Ok((1, format!("Created test setup for test {id}")))
        }
        _ => Err(USAGE.to_owned()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::script::tests::{flat, say};

    fn name(shared: &Shared, at: Cell) -> &'static str {
        shared.world.block_at(at.0, at.1, at.2).map_or("", |s| shared.world.blocks().name_of(s))
    }

    fn ticks(shared: &Arc<Shared>, n: usize) {
        for _ in 0..n {
            let now = shared.advance_world();
            shared.run_scheduled(now);
            crate::redstone::tick(shared, now);
            shared.trials.tick(shared);
        }
    }

    #[test]
    fn the_games_own_test_is_run_by_name_and_cleared_away() {
        let shared = flat(None);
        assert!(say(&shared, "test run nothing_like_it").unwrap_err().contains("No matches for selector 'nothing_like_it'"));
        assert!(say(&shared, "test dance").is_err());
        assert_eq!(say(&shared, "test run always_*"), Ok(1));
        // Its block stands on the ground three blocks south of where the command was run.
        let at = (0, surface(&shared, (0, -60, 0)), 3);
        assert_eq!(name(&shared, at), BLOCK);
        let held = Instance::at(&shared, at).unwrap();
        assert_eq!((held.test.as_deref(), held.status), (Some("minecraft:always_pass"), 0));
        assert_eq!(shared.trials.running().len(), 1);
        assert!(shared.trials.session().is_some());
        ticks(&shared, 6);
        assert!(shared.trials.running().is_empty() && shared.trials.session().is_none());
        assert_eq!(Instance::at(&shared, at).map(|i| (i.status, i.error)), Some((2, None)));
        assert!(shared.trials.failed().is_empty());
        // Twice over, one after the other in the same spot, then two side by side.
        assert_eq!(say(&shared, "test runclosest 2"), Ok(1));
        ticks(&shared, 12);
        assert!(shared.trials.running().is_empty());
        assert_eq!(say(&shared, "test clearall 20"), Ok(1));
        assert_eq!(name(&shared, at), "air");
        assert_eq!(say(&shared, "test runmultiple always_pass 2"), Ok(1));
        assert_eq!(shared.trials.running().len(), 2);
        say(&shared, "test stop").unwrap();
        assert!(shared.trials.running().is_empty() && shared.trials.session().is_none());
        assert_eq!(say(&shared, "test clearthese"), Ok(2));
        assert!(say(&shared, "test clearthese").unwrap_err().contains("Could not find any tests"));
    }

    #[test]
    fn a_new_test_gets_its_block_and_a_floor() {
        let shared = flat(None);
        assert!(say(&shared, "test create me:mine 49").unwrap_err().contains("less than 48"));
        assert_eq!(say(&shared, "test create me:mine 3 2 4"), Ok(1));
        let at = (0, surface(&shared, (0, -60, 0)), 3);
        assert_eq!(name(&shared, at), BLOCK);
        assert_eq!(Instance::at(&shared, at).map(|i| (i.test, i.size)), Some((Some("me:mine".to_owned()), (3, 2, 4))));
        assert_eq!((name(&shared, (0, at.1 + 1, 4)), name(&shared, (2, at.1 + 1, 7)), name(&shared, (3, at.1 + 1, 4))), ("bedrock", "bedrock", "air"));
        // No pack has such a test, so there is nothing to run or to set down again.
        assert_eq!(say(&shared, "test runthese"), Ok(0));
        assert!(say(&shared, "test resetthese").is_err());
        assert_eq!(say(&shared, "test locate always_pass").unwrap_err(), "! Found no test instances");
    }

    #[test]
    fn selectors_rows_and_surroundings() {
        assert!(fits("minecraft:always_*", "minecraft:always_pass") && fits("*", "a:b") && fits("a:?", "a:b") && fits("*:b*", "a:bcd"));
        assert!(!fits("a:?", "a:bc") && !fits("minecraft:x*", "minecraft:always_pass") && !fits("", "a"));
        let mut grid = Grid::new((10, 70, 20));
        let ground = Instance { size: (3, 2, 4), ..Instance::default() }.ground(grid.next, None);
        grid.step(&ground, 2);
        assert_eq!(grid.next, (18, 70, 20));
        grid.step(&ground, 2);
        assert_eq!(grid.next, (10, 70, 31));
        // Surroundings change the world and put it back, the last change first.
        let shared = flat(None);
        let before = (shared.rules.get("mob_griefing"), shared.rules.difficulty_name(), shared.day_time());
        let def = serde_json::json!({ "type": "minecraft:all_of", "definitions": [
            { "type": "game_rules", "rules": { "minecraft:mob_griefing": false } },
            { "type": "difficulty", "difficulty": "hard" },
            { "type": "weather", "weather": "thunder" },
            { "type": "clock_time", "clock": "minecraft:overworld", "time": 18000 },
            "minecraft:default",
        ] });
        let undo = set_up(&shared, &def, 0);
        assert_eq!((shared.rules.get("mob_griefing").as_deref(), shared.rules.difficulty_name(), shared.day_time()), (Some("false"), "hard", 18000));
        shared.skies.settle();
        assert_eq!(shared.skies.shown(), 2);
        tear_down(&shared, undo);
        shared.skies.settle();
        assert_eq!((shared.rules.get("mob_griefing"), shared.rules.difficulty_name(), shared.day_time(), shared.skies.shown()), (before.0, before.1, before.2, 0));
        assert_eq!(batched(vec![Planned { test: Test::find("always_pass").unwrap(), dim: 0, at: None, turns: 0 }; 120]).iter().map(|b| (b.index, b.plans.len())).collect::<Vec<_>>(), [(0, 50), (1, 50), (2, 20)]);
    }
}
