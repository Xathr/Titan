//! The blocks map makers work with, which only operators in creative may touch: structure
//! blocks (`StructureBlockEntity`), jigsaws (`JigsawBlockEntity`) and the two blocks of
//! game tests (`TestBlockEntity`; the tests themselves run in [`crate::trials`]).

use std::sync::Arc;

use titan_protocol::packets::play::{JigsawGenerate, SetJigsawBlock, SetStructureBlock, SetTestBlock, SystemChatTranslated};
use titan_protocol::text::TextPart;

use crate::blockentity::Shown;
use crate::nbt::Tag;
use crate::players::{PlayerSlot, frame};
use crate::script::blocks::{is_command_block, may, show};
use crate::script::template;
use crate::script::{Cell, Source};
use crate::state::Shared;

type Fields = Vec<(String, Tag)>;

/// Whether a block is one only operators in creative may place, open and break.
pub fn is_masters(name: &str) -> bool {
    is_command_block(name) || is_ours(name)
}

/// Whether it is one of those looked after here.
pub fn is_ours(name: &str) -> bool {
    matches!(name, "structure_block" | "jigsaw" | "test_block" | "test_instance_block")
}

fn text(t: &Tag, k: &str) -> String {
    t.get(k).and_then(Tag::as_str).unwrap_or_default().to_owned()
}

fn int(t: &Tag, k: &str, usual: i32) -> i32 {
    t.get(k).and_then(Tag::as_int).unwrap_or(usual)
}

fn yes(t: &Tag, k: &str, usual: bool) -> bool {
    t.get(k).and_then(crate::script::snbt::number).map_or(usual, |n| n != 0.0)
}

fn byte(on: bool) -> Tag {
    Tag::Byte(i8::from(on))
}

fn fields<const N: usize>(all: [(&str, Tag); N]) -> Fields {
    all.into_iter().map(|(k, v)| (k.to_owned(), v)).collect()
}

/// A name as the game writes it, `space:path`, if it is one.
pub fn identifier(name: &str) -> Option<String> {
    let (space, path) = name.split_once(':').unwrap_or(("minecraft", name));
    let space = if space.is_empty() { "minecraft" } else { space };
    let fine = |s: &str, more: &[u8]| s.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"_-.".contains(&b) || more.contains(&b));
    (!path.is_empty() && fine(space, b"") && fine(path, b"/")).then(|| format!("{space}:{path}"))
}

// ---- what they hold ----

const MODES: [&str; 4] = ["SAVE", "LOAD", "CORNER", "DATA"];
const TURNS: [&str; 4] = ["NONE", "CLOCKWISE_90", "CLOCKWISE_180", "COUNTERCLOCKWISE_90"];
const MIRRORS: [&str; 3] = ["NONE", "LEFT_RIGHT", "FRONT_BACK"];
const TEST_MODES: [&str; 4] = ["start", "log", "fail", "accept"];

const SAVE: usize = 0;
const LOAD: usize = 1;
const CORNER: usize = 2;

/// The place of a name among those there are, or of the usual one.
fn among(all: &[&str], name: Option<&str>, usual: usize) -> usize {
    name.and_then(|n| all.iter().position(|a| *a == n)).unwrap_or(usual)
}

#[derive(Clone, Debug, PartialEq)]
struct Structure {
    /// Empty when it has none.
    name: String,
    author: String,
    metadata: String,
    pos: Cell,
    size: Cell,
    rotation: usize,
    mirror: usize,
    mode: usize,
    ignore_entities: bool,
    strict: bool,
    powered: bool,
    show_air: bool,
    show_box: bool,
    integrity: f32,
    seed: i64,
}

impl Structure {
    fn read(t: &Tag) -> Self {
        let spot = |k: &str, usual: i32| int(t, k, usual).clamp(-48, 48);
        let long = |k: &str| int(t, k, 0).clamp(0, 48);
        let named = |k: &str| t.get(k).and_then(Tag::as_str);
        Self {
            name: identifier(&text(t, "name")).unwrap_or_default(),
            author: text(t, "author"),
            metadata: text(t, "metadata"),
            pos: (spot("posX", 0), spot("posY", 1), spot("posZ", 0)),
            size: (long("sizeX"), long("sizeY"), long("sizeZ")),
            rotation: among(&TURNS, named("rotation"), 0),
            mirror: among(&MIRRORS, named("mirror"), 0),
            mode: among(&MODES, named("mode"), 3),
            ignore_entities: yes(t, "ignoreEntities", true),
            strict: yes(t, "strict", false),
            powered: yes(t, "powered", false),
            show_air: yes(t, "showair", false),
            show_box: yes(t, "showboundingbox", true),
            integrity: t.get("integrity").and_then(crate::script::snbt::number).map_or(1.0, |n| n as f32),
            seed: match t.get("seed") {
                Some(Tag::Long(n)) => *n,
                other => other.and_then(Tag::as_int).map_or(0, i64::from),
            },
        }
    }

    fn write(&self) -> Fields {
        let string = |s: &str| Tag::String(s.to_owned());
        fields([
            ("name", string(&self.name)),
            ("author", string(&self.author)),
            ("metadata", string(&self.metadata)),
            ("posX", Tag::Int(self.pos.0)),
            ("posY", Tag::Int(self.pos.1)),
            ("posZ", Tag::Int(self.pos.2)),
            ("sizeX", Tag::Int(self.size.0)),
            ("sizeY", Tag::Int(self.size.1)),
            ("sizeZ", Tag::Int(self.size.2)),
            ("rotation", string(TURNS[self.rotation])),
            ("mirror", string(MIRRORS[self.mirror])),
            ("mode", string(MODES[self.mode])),
            ("ignoreEntities", byte(self.ignore_entities)),
            ("strict", byte(self.strict)),
            ("powered", byte(self.powered)),
            ("showair", byte(self.show_air)),
            ("showboundingbox", byte(self.show_box)),
            ("integrity", Tag::Float(self.integrity)),
            ("seed", Tag::Long(self.seed)),
        ])
    }

    /// The corner of what it saves or loads.
    fn corner(&self, at: Cell) -> Cell {
        (at.0 + self.pos.0, at.1 + self.pos.1, at.2 + self.pos.2)
    }

    fn save(&self, src: &Source, at: Cell, disk: bool) -> bool {
        !self.name.is_empty() && template::save(src, &self.name, &template::Part { at: self.corner(at), size: self.size, entities: !self.ignore_entities, air: true, disk })
    }

    /// Takes on how large what it is to load is; `None` if there is no such thing.
    fn look_up(&mut self, src: &Source) -> Option<()> {
        self.size = if self.name.is_empty() { None } else { template::size_of(src, &self.name) }?;
        self.author.clear();
        Some(())
    }

    fn load(&self, src: &Source, at: Cell) {
        let how = template::How { rotation: self.rotation as u8, mirror: self.mirror as u8, whole: self.integrity.clamp(0.0, 1.0), seed: self.seed, alone: self.ignore_entities };
        let _ = template::place(src, &self.name, self.corner(at), &how);
    }

    /// Finds how large it is from the corners of the same name round it (`detectSize`).
    fn measure(&mut self, shared: &Shared, at: Cell) -> bool {
        if self.mode != SAVE {
            return false;
        }
        let kind = crate::blockentity::STRUCTURE_TYPE;
        let mut corners: Vec<Cell> = shared
            .world
            .entities()
            .shown_of(kind)
            .into_iter()
            .filter(|(p, s)| (p.0 - at.0).abs() <= 80 && (p.2 - at.2).abs() <= 80 && holds(shared, *p, "structure_block") && {
                let there = Self::read(&Tag::Compound(s.data.clone()));
                there.mode == CORNER && there.name == self.name
            })
            .map(|(p, _)| p)
            .collect();
        match corners.len() {
            0 => return false,
            1 => corners.push(at),
            _ => {}
        }
        let (lo, hi) = corners.iter().fold((corners[0], corners[0]), |(lo, hi), c| (crate::script::land::corners(lo, *c).0, crate::script::land::corners(hi, *c).1));
        let long = (hi.0 - lo.0, hi.1 - lo.1, hi.2 - lo.2);
        if long.0 <= 1 || long.1 <= 1 || long.2 <= 1 {
            return false;
        }
        self.pos = (lo.0 - at.0 + 1, lo.1 - at.1 + 1, lo.2 - at.2 + 1);
        self.size = (long.0 - 1, long.1 - 1, long.2 - 1);
        true
    }
}

/// What one of these blocks keeps of the data it is given, with what is missing filled in.
pub fn kept(id: &str, t: &Tag) -> Fields {
    match id {
        "structure_block" => Structure::read(t).write(),
        "jigsaw" => {
            let named = |k: &str| Tag::String(t.get(k).and_then(Tag::as_str).and_then(identifier).unwrap_or_else(|| "minecraft:empty".to_owned()));
            let mut out = fields([
                ("name", named("name")),
                ("target", named("target")),
                ("pool", named("pool")),
                ("final_state", Tag::String(t.get("final_state").and_then(Tag::as_str).unwrap_or("minecraft:air").to_owned())),
                ("placement_priority", Tag::Int(int(t, "placement_priority", 0))),
                ("selection_priority", Tag::Int(int(t, "selection_priority", 0))),
            ]);
            // Without one it goes by the way the block points, which the game works out by itself.
            if let Some(joint @ ("rollable" | "aligned")) = t.get("joint").and_then(Tag::as_str) {
                out.push(("joint".to_owned(), Tag::String(joint.to_owned())));
            }
            out
        }
        "test_block" => fields([
            ("mode", Tag::String(TEST_MODES[among(&TEST_MODES, t.get("mode").and_then(Tag::as_str), 2)].to_owned())),
            ("message", Tag::String(text(t, "message"))),
            ("powered", byte(yes(t, "powered", false))),
        ]),
        _ => crate::trials::Instance::read(t).write(),
    }
}

/// What one that was just put down holds, as its block looks. `None` for any other block.
pub fn fresh(shared: &Shared, state: u16) -> Option<Fields> {
    let blocks = shared.world.blocks();
    let name = blocks.name_of(state);
    let mode = blocks.property(state, "mode").unwrap_or("");
    let mode = if name == "structure_block" { mode.to_ascii_uppercase() } else { mode.to_owned() };
    is_ours(name).then(|| kept(name, &crate::nbt::compound([("mode", Tag::String(mode))])))
}

fn holds(shared: &Shared, at: Cell, name: &str) -> bool {
    shared.world.block_at(at.0, at.1, at.2).is_some_and(|s| shared.world.blocks().name_of(s) == name)
}

/// What the block at `at` holds, if it is `name`; one that had nothing yet gets what is usual.
pub fn data(shared: &Shared, at: Cell, name: &str) -> Option<Tag> {
    let state = shared.world.block_at(at.0, at.1, at.2).filter(|s| shared.world.blocks().name_of(*s) == name)?;
    let there = shared.world.entities().shown(at).map(|s| s.data);
    Some(Tag::Compound(there.or_else(|| fresh(shared, state))?))
}

/// Gives the block at `at` what it is to hold and shows everyone; its looks go by its mode.
pub fn keep(shared: &Shared, at: Cell, name: &str, data: Fields) {
    if !holds(shared, at, name) {
        return;
    }
    let Some(kind) = crate::blockentity::kind_of(name) else { return };
    shared.world.entities().set_shown(at, Shown { kind, data });
    follow(shared, at);
    show(shared, at);
}

/// Makes the block look as its mode has it (`updateBlockState`).
pub fn follow(shared: &Shared, at: Cell) {
    let Some(shown) = shared.world.entities().shown(at) else { return };
    let Some(state) = shared.world.block_at(at.0, at.1, at.2) else { return };
    let blocks = shared.world.blocks();
    if !matches!(blocks.name_of(state), "structure_block" | "test_block") {
        return;
    }
    let mode = shown.data.iter().find(|(k, _)| k == "mode").and_then(|(_, v)| v.as_str()).unwrap_or("").to_ascii_lowercase();
    let next = blocks.changed(state, &[("mode", &mode)]);
    if next != state {
        let _ = shared.edit_block(at, next);
    }
}

// ---- what operators set ----

/// Says something of the game's own to one player.
pub fn tell(shared: &Shared, slot: &PlayerSlot<'_>, key: &str, args: Vec<String>) {
    shared.players.send_to(slot.entity_id(), frame(&SystemChatTranslated { key: key.to_owned(), args: args.into_iter().map(TextPart::Plain).collect() }));
}

/// The structure block's screen was closed, or one of its buttons pressed.
pub fn set_structure(shared: &Arc<Shared>, slot: &PlayerSlot<'_>, p: &SetStructureBlock) {
    if !may(slot) {
        return;
    }
    let Some(old) = data(shared, p.pos, "structure_block") else { return };
    let old = Structure::read(&old);
    let place = |n: i32, most: usize| usize::try_from(n).ok().filter(|n| *n < most).unwrap_or(0);
    let mut now = Structure {
        name: identifier(&p.name).unwrap_or_default(),
        author: old.author,
        metadata: p.metadata.clone(),
        pos: p.offset,
        size: p.size,
        rotation: p.rotation.rem_euclid(4) as usize,
        mirror: place(p.mirror, MIRRORS.len()),
        mode: place(p.mode, MODES.len()),
        ignore_entities: p.ignore_entities,
        strict: p.strict,
        powered: old.powered,
        show_air: p.show_air,
        show_box: p.show_box,
        integrity: p.integrity,
        seed: p.seed,
    };
    let src = Source::server(shared, slot.name());
    if now.name.is_empty() {
        tell(shared, slot, "structure_block.invalid_structure_name", vec![p.name.clone()]);
        keep(shared, p.pos, "structure_block", now.write());
        return;
    }
    // It is as it was set before anything is done with it: one that saves itself goes in so.
    keep(shared, p.pos, "structure_block", now.write());
    let said = match p.deed {
        1 if now.mode == SAVE && now.save(&src, p.pos, true) => "save_success",
        1 => "save_failure",
        2 => {
            let size = now.size;
            if now.mode != LOAD || now.look_up(&src).is_none() {
                "load_not_found"
            } else if now.size == size {
                now.load(&src, p.pos);
                "load_success"
            } else {
                "load_prepare"
            }
        }
        3 if now.measure(shared, p.pos) => "size_success",
        3 => {
            tell(shared, slot, "structure_block.size_failure", Vec::new());
            return;
        }
        _ => return,
    };
    tell(shared, slot, &format!("structure_block.{said}"), vec![now.name.clone()]);
    if p.deed != 1 {
        keep(shared, p.pos, "structure_block", now.write());
    }
}

/// The jigsaw block's screen was closed.
pub fn set_jigsaw(shared: &Shared, slot: &PlayerSlot<'_>, p: &SetJigsawBlock) {
    if !may(slot) || !holds(shared, p.pos, "jigsaw") {
        return;
    }
    let string = |s: &str| Tag::String(s.to_owned());
    let said = crate::nbt::compound([
        ("name", string(&p.name)),
        ("target", string(&p.target)),
        ("pool", string(&p.pool)),
        ("final_state", string(&p.final_state)),
        ("joint", string(if p.joint == "rollable" { "rollable" } else { "aligned" })),
        ("placement_priority", Tag::Int(p.placement_priority)),
        ("selection_priority", Tag::Int(p.selection_priority)),
    ]);
    keep(shared, p.pos, "jigsaw", kept("jigsaw", &said));
}

/// The button of a jigsaw block that builds what its pool has on to it.
pub fn generate(shared: &Arc<Shared>, slot: &PlayerSlot<'_>, p: &JigsawGenerate) {
    if !may(slot) {
        return;
    }
    let Some(data) = data(shared, p.pos, "jigsaw") else { return };
    let blocks = shared.world.blocks();
    let points = shared.world.block_at(p.pos.0, p.pos.1, p.pos.2).and_then(|s| blocks.property(s, "orientation")).unwrap_or("north_up");
    let way = match points.split('_').next() {
        Some("down") => (0, -1, 0),
        Some("up") => (0, 1, 0),
        Some("south") => (0, 0, 1),
        Some("west") => (-1, 0, 0),
        Some("east") => (1, 0, 0),
        _ => (0, 0, -1),
    };
    let at = (p.pos.0 + way.0, p.pos.1 + way.1, p.pos.2 + way.2);
    let (pool, target) = (text(&data, "pool"), text(&data, "target"));
    let seed = i64::from(crate::enchant::chance(u32::MAX));
    let request = crate::terrain::Request::Jigsaw { pool: &pool, target: &target, depth: p.levels.clamp(0, 20) };
    match shared.world.placed(&request, at, seed) {
        Ok(made) => crate::script::land::set_down_with(&Source::server(shared, slot.name()), &made, seed, p.keep_jigsaws),
        Err(crate::terrain::Unplaced::Unknown) => tracing::error!("Unable to generate jigsaw with missing target pool {pool}"),
        Err(_) => {}
    }
}

/// The test block's screen was closed.
pub fn set_test(shared: &Shared, slot: &PlayerSlot<'_>, p: &SetTestBlock) {
    if !may(slot) {
        return;
    }
    let Some(old) = data(shared, p.pos, "test_block") else { return };
    let mode = usize::try_from(p.mode).ok().and_then(|m| TEST_MODES.get(m)).copied().unwrap_or("start");
    let said = crate::nbt::compound([("mode", Tag::String(mode.to_owned())), ("message", Tag::String(p.message.clone())), ("powered", byte(yes(&old, "powered", false)))]);
    keep(shared, p.pos, "test_block", kept("test_block", &said));
    shared.redstone.changed(p.pos);
}

// ---- redstone ----

/// Notes whether a block has power, among what it holds.
fn note_power(shared: &Shared, at: Cell, data: &Tag, on: bool) {
    let Some(mut shown) = shared.world.entities().shown(at) else { return };
    if let Tag::Compound(f) = data {
        shown.data.clone_from(f);
    }
    crate::script::snbt::put(&mut shown.data, "powered", byte(on));
    shared.world.entities().set_shown(at, shown);
    shared.world.forget_encoding((at.0 >> 4, at.2 >> 4));
}

/// The redstone round one of these changed.
pub fn power(shared: &Shared, at: Cell, on: bool) {
    let Some(state) = shared.world.block_at_resident(at.0, at.1, at.2) else { return };
    let name = shared.world.blocks().name_of(state);
    if !matches!(name, "structure_block" | "test_block") {
        return;
    }
    let Some(data) = data(shared, at, name) else { return };
    let mode = text(&data, "mode");
    // A test's start gives power; it does not take it.
    if mode == "start" || yes(&data, "powered", false) == on {
        return;
    }
    if shared.world.entities().shown(at).is_none() {
        keep(shared, at, name, fresh(shared, state).unwrap_or_default());
    }
    note_power(shared, at, &data, on);
    if !on {
        return;
    }
    if name == "structure_block" {
        // What it does changes blocks: not in the middle of the redstone's own work.
        shared.schedule(1, at);
        return;
    }
    if mode == "log" {
        log(at, &data);
    }
    shared.trials.trigger(at);
}

/// Writes a test block's message in the server's log.
pub fn log(at: Cell, data: &Tag) {
    let message = text(data, "message");
    if !message.trim().is_empty() {
        tracing::info!("Test {} (at {}, {}, {}): {message}", text(data, "mode"), at.0, at.1, at.2);
    }
}

/// Whether a test's start gives power now.
pub fn gives_power(shared: &Shared, at: Cell) -> bool {
    shared.world.entities().shown(at).is_some_and(|s| {
        let data = Tag::Compound(s.data);
        s.kind == crate::blockentity::TEST_TYPE && text(&data, "mode") == "start" && yes(&data, "powered", false)
    })
}

/// Starts a test at its start block: it gives power from now on.
pub fn start(shared: &Shared, at: Cell) {
    let Some(data) = data(shared, at, "test_block") else { return };
    note_power(shared, at, &data, true);
    shared.redstone.changed(at);
    log(at, &data);
}

/// A structure block that got power does its work (`StructureBlock.trigger`).
pub fn tick(shared: &Arc<Shared>, at: Cell) {
    let Some(data) = data(shared, at, "structure_block") else { return };
    let mut now = Structure::read(&data);
    let src = Source::server(shared, "Structure Block");
    match now.mode {
        SAVE => {
            now.save(&src, at, false);
        }
        LOAD => {
            if now.look_up(&src).is_some() {
                keep(shared, at, "structure_block", now.write());
                now.load(&src, at);
            }
        }
        CORNER => template::forget(&src, &now.name),
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::script::tests::{flat, say};

    fn name(shared: &Shared, c: Cell) -> &'static str {
        shared.world.block_at(c.0, c.1, c.2).map_or("", |s| shared.world.blocks().name_of(s))
    }

    #[test]
    fn a_structure_block_measures_saves_and_loads() {
        let shared = flat(None);
        let src = Source::server(&shared, "t");
        let at = (0, 100, 0);
        for (pos, what) in [
            ("0 100 0", "structure_block[mode=save]{name:\"me:hut\",mode:\"SAVE\"}"),
            ("10 100 0", "structure_block[mode=corner]{name:\"me:hut\",mode:\"CORNER\"}"),
            ("14 104 5", "structure_block[mode=corner]{name:\"me:hut\",mode:\"CORNER\"}"),
            ("11 101 1", "stone"),
            ("13 103 4", "chest{Items:[{Slot:3b,id:\"minecraft:apple\",count:5}]}"),
        ] {
            say(&shared, &format!("setblock {pos} {what}")).unwrap();
        }
        let mut block = Structure::read(&data(&shared, at, "structure_block").unwrap());
        assert!(block.measure(&shared, at));
        assert_eq!((block.pos, block.size), ((11, 1, 1), (3, 3, 4)));
        assert!(block.save(&src, at, false));
        assert_eq!(template::size_of(&src, "me:hut"), Some((3, 3, 4)));
        // Set down a quarter turn round, somewhere else.
        block.mode = LOAD;
        block.pos = (0, 20, 0);
        block.rotation = 1;
        block.load(&src, at);
        assert_eq!((name(&shared, (0, 120, 0)), name(&shared, (-3, 122, 2))), ("stone", "chest"));
        assert!(shared.world.entities().chest((-3, 122, 2)).is_some_and(|c| crate::drops::count_of(&c[3]) == 5));
        // A corner with power forgets one that was never written down.
        template::forget(&src, "me:hut");
        assert_eq!(template::size_of(&src, "me:hut"), None);
    }

    #[test]
    fn a_jigsaw_builds_in_any_world_and_may_leave_its_connectors() {
        let shared = flat(None);
        let request = crate::terrain::Request::Jigsaw { pool: "minecraft:village/plains/houses", target: "minecraft:building_entrance", depth: 1 };
        // (Which piece comes, and whether the ground takes it, goes by the seed.)
        let made = (0..20).find_map(|seed| shared.world.placed(&request, (8, -60, 8), seed).ok().filter(|m| !m.jigsaws.is_empty())).unwrap();
        // (The game sinks the first piece by one block.)
        let at = made.jigsaws.iter().find(|j| j.name.ends_with("building_entrance")).unwrap().pos;
        assert_eq!(at, (8, -61, 8));
        let src = Source::server(&shared, "t");
        crate::script::land::set_down_with(&src, &made, 1, false);
        assert_ne!(name(&shared, at), "jigsaw");
        crate::script::land::set_down_with(&src, &made, 1, true);
        assert_eq!(name(&shared, at), "jigsaw");
        assert_eq!(text(&data(&shared, at, "jigsaw").unwrap(), "name"), "minecraft:building_entrance");
        // A template put down by itself has them too.
        assert_eq!(say(&shared, "place template village/plains/houses/plains_small_house_1 100 100 100"), Ok(1));
        assert!(!shared.world.entities().shown_of(31).iter().any(|(p, _)| p.0 < 50 && p.1 > 0));
        assert!(shared.world.entities().shown_of(31).iter().any(|(p, _)| p.1 >= 100));
    }

    #[test]
    fn the_mode_shows_on_the_block_and_the_data_is_whole() {
        let shared = flat(None);
        say(&shared, "setblock 0 100 0 structure_block").unwrap();
        say(&shared, "data merge block 0 100 0 {mode:\"CORNER\",name:\"Not A Name\"}").unwrap();
        let state = shared.world.block_at(0, 100, 0).unwrap();
        assert_eq!(shared.world.blocks().property(state, "mode"), Some("corner"));
        let held = Structure::read(&data(&shared, (0, 100, 0), "structure_block").unwrap());
        assert_eq!((held.name.as_str(), held.mode, held.show_box, held.pos), ("", CORNER, true, (0, 1, 0)));
        assert_eq!((identifier("hut").as_deref(), identifier("a:b/c").as_deref(), identifier("a b"), identifier("")), (Some("minecraft:hut"), Some("a:b/c"), None, None));
    }

    #[test]
    fn power_saves_and_loads_and_sets_off_test_blocks() {
        let shared = flat(None);
        say(&shared, "setblock 0 100 0 structure_block[mode=save]{name:\"me:one\",mode:\"SAVE\",posX:3,posY:0,sizeX:1,sizeY:1,sizeZ:1}").unwrap();
        say(&shared, "setblock 3 100 0 gold_block").unwrap();
        say(&shared, "setblock 0 110 0 structure_block[mode=load]{name:\"me:one\",mode:\"LOAD\",posX:3,posY:0}").unwrap();
        say(&shared, "setblock 6 100 0 test_block[mode=accept]{mode:\"accept\"}").unwrap();
        let run = |ticks: i64| {
            for _ in 0..ticks {
                let now = shared.advance_world();
                shared.run_scheduled(now);
                crate::redstone::tick(&shared, now);
            }
        };
        run(2);
        say(&shared, "setblock 0 101 0 redstone_block").unwrap();
        run(4);
        say(&shared, "setblock 0 111 0 redstone_block").unwrap();
        say(&shared, "setblock 6 101 0 redstone_block").unwrap();
        run(4);
        assert_eq!(name(&shared, (3, 110, 0)), "gold_block");
        assert!(shared.trials.triggered((6, 100, 0)));
    }
}
