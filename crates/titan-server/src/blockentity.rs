//! Blocks that carry extra data: signs (their text), chests (their contents)
//! and furnaces (their contents and how far along they are).
//!
//! The data lives beside the world (a small `blockentities.json`), is sent
//! with each chunk, and is sent again to everyone when a sign is edited.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Mutex;

use serde_json::{Value, json};

use crate::nbt::Tag;

/// The id of `minecraft:sign` in the `minecraft:block_entity_type` registry.
pub const SIGN_TYPE: i32 = 7;
/// The banner in the `minecraft:block_entity_type` registry.
pub const BANNER_TYPE: i32 = 20;
/// The id of `minecraft:mob_spawner`.
pub const SPAWNER_TYPE: i32 = 9;
/// The id of `minecraft:trial_spawner`.
pub const TRIAL_SPAWNER_TYPE: i32 = 43;
/// The id of `minecraft:hanging_sign`.
pub const HANGING_SIGN_TYPE: i32 = 8;
/// Slots in a single chest.
pub const CHEST_SLOTS: usize = 27;
/// An empty slot, as the client writes it.
pub const EMPTY: [u8; 1] = [0];
/// The longest line a sign takes.
pub const MAX_LINE: usize = 384;

type Pos = (i32, i32, i32);

/// A block entity as a chunk packet needs it: where, which kind, its tag.
pub type Entry = (Pos, i32, Vec<u8>);

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Sign {
    pub front: [String; 4],
    pub back: [String; 4],
    pub waxed: bool,
    /// A hanging sign rather than a standing or wall one.
    pub hanging: bool,
    /// The colour of each side's writing (black where it says none), and whether it glows.
    pub dye: [Option<u8>; 2],
    pub glowing: [bool; 2],
}

/// Goes before a line of a sign that is more than plain words (coloured, or run when clicked):
/// the text component then follows as SNBT.
const RICH: char = '\u{1}';

/// A line of a sign from what the game or a command has for it.
fn line_of(tag: &Tag) -> String {
    match tag {
        Tag::String(s) => s.trim_start_matches(RICH).to_owned(),
        // (Plain words said the long way.)
        Tag::Compound(f) if f.len() == 1 && f[0].0 == "text" => f[0].1.as_str().unwrap_or("").trim_start_matches(RICH).to_owned(),
        Tag::Compound(_) | Tag::List(_) => crate::script::rich::sound(tag).map_or_else(String::new, |t| format!("{RICH}{}", crate::script::snbt::print(&t))),
        _ => String::new(),
    }
}

/// The same back again.
fn line_tag(line: &str) -> Tag {
    line.strip_prefix(RICH).and_then(|l| crate::script::snbt::parse(l).ok()).unwrap_or_else(|| Tag::String(line.to_owned()))
}

/// A line written over by hand: new words, in the old line's style.
fn rewritten(old: &str, new: String) -> String {
    match line_tag(old) {
        Tag::Compound(mut f) => {
            f.retain(|(k, _)| !matches!(k.as_str(), "extra" | "translate" | "with" | "fallback" | "keybind" | "score" | "selector" | "nbt" | "text" | "type"));
            f.insert(0, ("text".to_owned(), Tag::String(new)));
            line_of(&Tag::Compound(f))
        }
        _ => new,
    }
}

/// The colour of a side of a sign, by the game's name of it.
fn dye_name(dye: Option<u8>) -> &'static str {
    dye.and_then(|d| crate::components::DYES.get(usize::from(d)).copied()).unwrap_or("black")
}

impl Sign {
    /// The commands run when a side of it is clicked.
    pub fn commands(&self, front: bool) -> Vec<String> {
        let lines = if front { &self.front } else { &self.back };
        lines.iter().filter(|l| l.starts_with(RICH)).filter_map(|l| line_tag(l).get("click_event").filter(|e| e.get("action").and_then(Tag::as_str).is_some_and(|a| a.trim_start_matches("minecraft:") == "run_command"))?.get("command")?.as_str().map(str::to_owned)).collect()
    }

    /// The block entity type the client knows this sign by.
    pub fn kind(&self) -> i32 {
        if self.hanging { HANGING_SIGN_TYPE } else { SIGN_TYPE }
    }

    /// The sign as the network tag the client reads (an unnamed compound).
    pub fn nbt(&self) -> Vec<u8> {
        fn name(out: &mut Vec<u8>, tag: u8, key: &str) {
            out.push(tag);
            out.extend_from_slice(&(key.len() as u16).to_be_bytes());
            out.extend_from_slice(key.as_bytes());
        }
        fn side(out: &mut Vec<u8>, key: &str, lines: &[String; 4], dye: Option<u8>, glowing: bool) {
            name(out, 10, key);
            // (After its number, which `name` has written before the key.)
            let list = crate::nbt::write_network(&Tag::List(lines.iter().map(|l| line_tag(l)).collect()));
            name(out, list[0], "messages");
            out.extend_from_slice(&list[1..]);
            name(out, 8, "color");
            let dye = dye_name(dye);
            out.extend_from_slice(&(dye.len() as u16).to_be_bytes());
            out.extend_from_slice(dye.as_bytes());
            name(out, 1, "has_glowing_text");
            out.push(u8::from(glowing));
            out.push(0); // end of this side
        }
        let mut out = vec![10];
        side(&mut out, "front_text", &self.front, self.dye[0], self.glowing[0]);
        side(&mut out, "back_text", &self.back, self.dye[1], self.glowing[1]);
        name(&mut out, 1, "is_waxed");
        out.push(u8::from(self.waxed));
        out.push(0);
        out
    }
}

/// A spawner's tag: the creature it makes, which the client turns inside it
/// (and it sends up its own flames and smoke while a player is near).
pub fn spawner_nbt(creature: &str) -> Vec<u8> {
    spawn_data_nbt("SpawnData", creature)
}

fn spawn_data_nbt(key: &str, creature: &str) -> Vec<u8> {
    fn name(out: &mut Vec<u8>, tag: u8, key: &str) {
        out.push(tag);
        out.extend_from_slice(&(key.len() as u16).to_be_bytes());
        out.extend_from_slice(key.as_bytes());
    }
    let id = format!("minecraft:{creature}");
    let mut out = vec![10];
    name(&mut out, 10, key);
    name(&mut out, 10, "entity");
    name(&mut out, 8, "id");
    out.extend_from_slice(&(id.len() as u16).to_be_bytes());
    out.extend_from_slice(id.as_bytes());
    out.extend_from_slice(&[0, 0, 0]);
    out
}

fn to_hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn from_hex(text: &str) -> Vec<u8> {
    let bytes: Vec<u8> = (0..text.len() / 2).filter_map(|i| u8::from_str_radix(text.get(i * 2..i * 2 + 2)?, 16).ok()).collect();
    if bytes.is_empty() { EMPTY.to_vec() } else { bytes }
}

/// A furnace: ingredient, fuel and result, and how far along it is.
#[derive(Debug, Clone, PartialEq)]
pub struct Furnace {
    pub items: [Vec<u8>; 3],
    /// Ticks of fuel left, and what the current fuel started with.
    pub burn: u32,
    pub burn_total: u32,
    /// Ticks the current item has cooked, and how many it needs.
    /// 0 a furnace, 1 a blast furnace, 2 a smoker.
    pub kind: u8,
    pub cook: u32,
    pub cook_total: u32,
    /// How often each recipe was cooked since someone last took what came of it.
    pub used: BTreeMap<std::sync::Arc<str>, u32>,
    /// How many times as fast things cook over the fuel in it.
    pub speed: f32,
    /// What was left of the fuel (a bucket) when there was no room for it: it falls out.
    pub spilt: Option<Vec<u8>>,
}

impl Default for Furnace {
    fn default() -> Self {
        Self { items: std::array::from_fn(|_| EMPTY.to_vec()), burn: 0, burn_total: 0, cook: 0, cook_total: 0, kind: 0, used: BTreeMap::new(), speed: 1.0, spilt: None }
    }
}

impl Furnace {
    pub fn lit(&self) -> bool {
        self.burn > 0
    }

    /// One tick of cooking, as the game does it; `fuel` says how long a stack burns and how
    /// fast it cooks. True if anything changed.
    pub fn tick(&mut self, fuel: &dyn Fn(&[u8]) -> (u32, f32)) -> bool {
        use crate::drops::{merged, one_less, stack_of};
        let before = self.clone();
        if self.burn > 0 {
            self.burn -= 1;
        }
        let input = crate::container::item_of(&self.items[0]);
        let table = crate::crafting::table();
        let recipe = input.and_then(|item| table.cook(item, self.kind)).map(|r| (r, r.made.stack().to_raw()));
        // The result has to fit on top of what is already in the output.
        let fits = |out: &[u8], result: &[u8]| match crate::container::item_of(out) {
            None => true,
            Some(_) => merged(out, result).is_some(),
        };
        let lights = crate::container::item_of(&self.items[1]);
        if self.burn == 0 && (input.is_none() || lights.is_none()) {
            // Cold, with nothing to change that: what was done is lost bit by bit.
            self.cook = self.cook.saturating_sub(2);
            return *self != before;
        }
        let takes = |ticks: u32, speed: f32| if speed > 0.0 { (ticks as f32 / speed).ceil() as u32 } else { ticks };
        match recipe {
            Some((recipe, result)) if fits(&self.items[2], &result) => {
                if self.burn == 0 {
                    let (ticks, speed) = fuel(&self.items[1]);
                    (self.burn, self.burn_total, self.speed) = (ticks, ticks, speed);
                    // What was half done is half done still, however fast the new fuel is.
                    if self.cook_total > 0 && self.cook < self.cook_total {
                        let done = self.cook as f32 / self.cook_total as f32;
                        self.cook = (done * takes(recipe.cook_time(), speed) as f32).ceil() as u32;
                    }
                    if ticks > 0 {
                        // A lava bucket leaves its bucket behind.
                        let bucket = lights.and_then(crate::drops::item_name).filter(|n| *n == "lava_bucket").and_then(|_| crate::drops::item_named("bucket")).map(|b| stack_of(b, 1));
                        match one_less(&self.items[1]).flatten() {
                            Some(left) => (self.items[1], self.spilt) = (left, bucket),
                            None => self.items[1] = bucket.unwrap_or_else(|| EMPTY.to_vec()),
                        }
                    }
                }
                if self.burn > 0 {
                    self.cook_total = takes(recipe.cook_time(), self.speed);
                    self.cook += 1;
                    if self.cook >= self.cook_total {
                        self.cook = 0;
                        // A wet sponge dries into a bucket waiting where the fuel goes.
                        let named = |stack: &[u8]| crate::container::item_of(stack).and_then(crate::drops::item_name);
                        if named(&self.items[0]) == Some("wet_sponge") && named(&self.items[1]) == Some("bucket") {
                            self.items[1] = crate::drops::item_named("water_bucket").map_or_else(|| EMPTY.to_vec(), |b| stack_of(b, 1));
                        }
                        self.items[0] = one_less(&self.items[0]).flatten().unwrap_or_else(|| EMPTY.to_vec());
                        self.items[2] = merged(&self.items[2], &result).unwrap_or(result);
                        *self.used.entry(recipe.id.clone()).or_default() += 1;
                    }
                } else {
                    self.cook = 0;
                }
            }
            // Nothing in it, or no room for what it would make.
            None if input.is_some() => {}
            _ => self.cook = 0,
        }
        *self != before
    }
}

/// What a command block keeps.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Command {
    pub command: String,
    /// Whether it runs without redstone ("Always active").
    pub auto: bool,
    pub powered: bool,
    pub condition_met: bool,
    /// Whether it is a conditional block (needs the one behind it to have worked).
    pub conditional: bool,
    /// How many times its last run worked: what a comparator beside it reads.
    pub success: i32,
    pub track: bool,
    pub output: Option<String>,
    pub name: Option<String>,
    /// The tick it last ran in.
    pub last: i64,
}

impl Command {
    fn to_game(&self) -> Vec<(String, Tag)> {
        let flag = |b: bool| Tag::Byte(i8::from(b));
        let mut out = vec![("Command".to_owned(), Tag::String(self.command.clone())), ("SuccessCount".to_owned(), Tag::Int(self.success)), ("TrackOutput".to_owned(), flag(self.track)), ("UpdateLastExecution".to_owned(), flag(true)), ("powered".to_owned(), flag(self.powered)), ("conditionMet".to_owned(), flag(self.condition_met)), ("conditional".to_owned(), flag(self.conditional)), ("auto".to_owned(), flag(self.auto))];
        out.extend(self.name.clone().map(|n| ("CustomName".to_owned(), Tag::String(n))));
        out.extend(self.output.clone().filter(|_| self.track).map(|o| ("LastOutput".to_owned(), Tag::String(o))));
        if self.last > 0 {
            out.push(("LastExecution".to_owned(), Tag::Long(self.last)));
        }
        out
    }

    fn from_game(tag: &Tag) -> Self {
        let text = |k: &str| match tag.get(k) {
            Some(Tag::String(s)) => Some(s.clone()),
            Some(t) => t.get("text").and_then(Tag::as_str).map(str::to_owned),
            None => None,
        };
        let flag = |k: &str, usual: bool| tag.get(k).and_then(Tag::as_int).map_or(usual, |v| v != 0);
        Self { command: text("Command").unwrap_or_default(), auto: flag("auto", false), powered: flag("powered", false), condition_met: flag("conditionMet", false), conditional: flag("conditional", false), success: tag.get("SuccessCount").and_then(Tag::as_int).unwrap_or(0), track: flag("TrackOutput", true), output: text("LastOutput"), name: text("CustomName"), last: if let Some(Tag::Long(l)) = tag.get("LastExecution") { *l } else { 0 } }
    }
}

/// The id of command blocks in the `block_entity_type` registry.
pub const COMMAND_TYPE: i32 = 23;
/// Heads, campfires, decorated pots and jukeboxes there.
pub const SKULL_TYPE: i32 = 16;
pub const CAMPFIRE_TYPE: i32 = 32;
pub const POT_TYPE: i32 = 41;
pub const STATUE_TYPE: i32 = 47;
pub const VAULT_TYPE: i32 = 44;
pub const JUKEBOX_TYPE: i32 = 4;
pub const SHELF_TYPE: i32 = 39;
pub const STRUCTURE_TYPE: i32 = 21;
pub const TEST_TYPE: i32 = 45;
pub const SHRIEKER_TYPE: i32 = 37;
pub const BRUSHABLE_TYPE: i32 = 40;
pub const TEST_INSTANCE_TYPE: i32 = 46;

/// The number of a colour by its name (black by none, as most writing is).
fn dye_of(name: &str) -> Option<u8> {
    crate::components::DYES.iter().position(|d| *d == name && name != "black").map(|d| d as u8)
}

/// The kinds of block that carry data, by their place in the `block_entity_type` registry.
const KINDS: [&str; 49] = [
    "furnace", "chest", "trapped_chest", "ender_chest", "jukebox", "dispenser", "dropper", "sign", "hanging_sign", "mob_spawner", "creaking_heart", "piston",
    "brewing_stand", "enchanting_table", "end_portal", "beacon", "skull", "daylight_detector", "hopper", "comparator", "banner", "structure_block", "end_gateway",
    "command_block", "shulker_box", "conduit", "barrel", "smoker", "blast_furnace", "lectern", "bell", "jigsaw", "campfire", "beehive", "sculk_sensor",
    "calibrated_sculk_sensor", "sculk_catalyst", "sculk_shrieker", "chiseled_bookshelf", "shelf", "brushable_block", "decorated_pot", "crafter", "trial_spawner",
    "vault", "test_block", "test_instance_block", "copper_golem_statue", "potent_sulfur",
];

/// The name of the kind of data a block carries, by the block's name.
pub fn id_of(name: &str) -> Option<&'static str> {
    kind_of(name).map(|k| KINDS[k as usize])
}

/// The name of a kind of block data, by its number, and the other way.
pub fn kind_name(kind: usize) -> Option<&'static str> {
    KINDS.get(kind).copied()
}

pub fn kind_number(name: &str) -> Option<usize> {
    KINDS.iter().position(|k| *k == name)
}

/// What kind of data a block carries, by its name (its number in the `block_entity_type` registry).
pub fn kind_of(name: &str) -> Option<i32> {
    let kind = match name {
        "spawner" => "mob_spawner",
        "moving_piston" => "piston",
        "piston" => return None,
        "bee_nest" => "beehive",
        "suspicious_sand" | "suspicious_gravel" => "brushable_block",
        "chain_command_block" | "repeating_command_block" => "command_block",
        "soul_campfire" => "campfire",
        n if n.ends_with("copper_chest") => "chest",
        n if n.ends_with("_hanging_sign") => "hanging_sign",
        n if n.ends_with("_sign") => "sign",
        n if n.ends_with("_banner") => "banner",
        n if n.ends_with("_shulker_box") => "shulker_box",
        n if n.ends_with("_shelf") => "shelf",
        n if n.ends_with("copper_golem_statue") => "copper_golem_statue",
        n if (n.ends_with("_skull") || n.ends_with("_head")) && n != "piston_head" => "skull",
        n => n,
    };
    KINDS.iter().position(|k| *k == kind).map(|k| k as i32)
}

/// What kind of data each block state carries (one more than its number; 0 for none).
pub fn kinds(blocks: &crate::world::WorldBlocks) -> &'static [u8] {
    static OF: std::sync::OnceLock<Vec<u8>> = std::sync::OnceLock::new();
    OF.get_or_init(|| (0..blocks.states()).map(|s| kind_of(blocks.name_of(s as u16)).map_or(0, |k| k as u8 + 1)).collect())
}

/// What a block shows besides its state: a banner's patterns, a pot's sherds, whose head it is.
#[derive(Clone, Debug, PartialEq)]
pub struct Shown {
    pub kind: i32,
    pub data: Vec<(String, Tag)>,
}

/// Food on a campfire: what lies on it, and how long each has cooked and takes.
#[derive(Clone, Debug, PartialEq)]
pub struct Campfire {
    pub items: [Vec<u8>; 4],
    pub cooked: [i32; 4],
    pub takes: [i32; 4],
}

impl Default for Campfire {
    fn default() -> Self {
        Self { items: std::array::from_fn(|_| EMPTY.to_vec()), cooked: [0; 4], takes: [0; 4] }
    }
}

impl Campfire {
    fn items_tag(&self) -> Tag {
        Tag::List(self.items.iter().enumerate().filter_map(|(i, s)| crate::playerdata::item_tag(i as i8, s)).collect())
    }
}

/// A jukebox (its record is kept with the other stores, one slot long).
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Jukebox {
    /// The ticks its song has played for, while it plays.
    pub since: Option<i64>,
    /// The slot of the chest on top the record came from.
    pub playlist: Option<i32>,
}

/// A stack as the game saves one that is by itself, not in a list of slots.
pub fn lone_item(stack: &[u8]) -> Option<Tag> {
    let mut tag = crate::playerdata::item_tag(0, stack)?;
    if let Tag::Compound(f) = &mut tag {
        f.retain(|(k, _)| k != "Slot");
    }
    Some(tag)
}

/// A spawner or a trial spawner with something of its own, as the game writes it.
#[derive(Debug, Clone, Default)]
pub struct Cage {
    pub trial: bool,
    pub own: Vec<(String, Tag)>,
    /// Whether it was told what it is since whoever runs it last looked.
    fresh: bool,
}

impl Cage {
    pub fn get(&self, key: &str) -> Option<&Tag> {
        self.own.iter().find(|(k, _)| k == key).map(|(_, v)| v)
    }

    /// The creature a spawner makes next.
    #[cfg(test)]
    pub fn creature(&self) -> Option<&str> {
        self.get("SpawnData")?.get("entity")?.get("id")?.as_str().map(|n| n.trim_start_matches("minecraft:"))
    }

    /// What players are told of it: the creature turning inside it, and when the next one is due.
    fn shown(&self) -> Vec<u8> {
        let keys = ["SpawnData", "spawn_data", "next_mob_spawns_at"];
        crate::nbt::write_network(&Tag::Compound(self.own.iter().filter(|(k, _)| keys.contains(&k.as_str())).cloned().collect()))
    }

    fn kind(&self) -> i32 {
        if self.trial { TRIAL_SPAWNER_TYPE } else { SPAWNER_TYPE }
    }
}

/// Every block entity of the world.
/// Stores something is at work on, until this is let go of ([`BlockEntities::hold`]).
pub struct Held<'a> {
    of: &'a BlockEntities,
    stores: Vec<Pos>,
}

impl Drop for Held<'_> {
    fn drop(&mut self) {
        let mut held = self.of.held.lock().unwrap_or_else(|e| e.into_inner());
        for store in &self.stores {
            if let Some(i) = held.iter().position(|h| h == store) {
                held.swap_remove(i);
            }
        }
    }
}

#[derive(Default)]
pub struct BlockEntities {
    commands: Mutex<BTreeMap<Pos, Command>>,
    signs: Mutex<BTreeMap<Pos, Sign>>,
    chests: Mutex<BTreeMap<Pos, Vec<Vec<u8>>>>,
    /// The stores a hopper, dispenser or the like is at work on: see [`hold`](Self::hold).
    held: Mutex<Vec<Pos>>,
    furnaces: Mutex<BTreeMap<Pos, Furnace>>,
    /// Banners, heads and decorated pots.
    shown: Mutex<BTreeMap<Pos, Shown>>,
    campfires: Mutex<BTreeMap<Pos, Campfire>>,
    jukeboxes: Mutex<BTreeMap<Pos, Jukebox>>,
    /// A number some blocks keep: the page a lectern is open at, the place of a chiseled
    /// bookshelf last touched (from one), whether a shelf's things lie at its bottom.
    marks: Mutex<BTreeMap<Pos, i32>>,
    /// Spawners with something of their own (what is as it was generated is known from the world).
    cages: Mutex<BTreeMap<Pos, Cage>>,
    /// Whether any of them was told anew.
    fresh: std::sync::atomic::AtomicBool,
    /// Each player's ender chest, by their id.
    ender: Mutex<BTreeMap<String, Vec<Vec<u8>>>>,
    /// The bees in hives and nests.
    hives: Mutex<BTreeMap<Pos, Vec<Occupant>>>,
    /// What blocks that hold things (and a beacon, an enchanting table) are called, what opens
    /// them, and what else the item they were had, as the game saves it.
    labels: Mutex<BTreeMap<Pos, Vec<(String, Tag)>>>,
    dirty: std::sync::atomic::AtomicBool,
    /// The chunks whose block entities changed since the world last saved them.
    touched: Mutex<std::collections::BTreeSet<(i32, i32)>>,
}

/// A bee in a hive: the creature as the game would save it, how long it has been in, and how
/// long it stays at least.
#[derive(Clone, Debug, PartialEq)]
pub struct Occupant {
    pub bee: Tag,
    pub ticks: i32,
    pub least: i32,
}

impl Occupant {
    /// One of those a nest comes with.
    pub fn new(ticks: i32) -> Self {
        Self { bee: crate::nbt::compound([("id", Tag::String("minecraft:bee".to_owned()))]), ticks, least: 600 }
    }

    /// The bees a hive's data (or a hive item's `bees`) lists, three at most.
    pub fn list(bees: &Tag) -> Vec<Self> {
        let whole = |t: &Tag, k: &str, or: i32| t.get(k).and_then(crate::script::snbt::number).map_or(or, |n| n as i32);
        crate::script::snbt::entries(bees).iter().filter_map(|t| Some(Self { bee: t.get("entity_data")?.clone(), ticks: whole(t, "ticks_in_hive", 0), least: whole(t, "min_ticks_in_hive", 600) })).take(3).collect()
    }

    pub fn tag(all: &[Self]) -> Tag {
        Tag::List(all.iter().map(|o| crate::nbt::compound([("entity_data", o.bee.clone()), ("ticks_in_hive", Tag::Int(o.ticks)), ("min_ticks_in_hive", Tag::Int(o.least))])).collect())
    }
}

impl BlockEntities {
    fn hives(&self) -> std::sync::MutexGuard<'_, BTreeMap<Pos, Vec<Occupant>>> {
        self.hives.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The bees in the hive at `pos`.
    pub fn bees(&self, pos: Pos) -> Vec<Occupant> {
        self.hives().get(&pos).cloned().unwrap_or_default()
    }

    pub fn bees_in(&self, pos: Pos) -> usize {
        self.hives().get(&pos).map_or(0, Vec::len)
    }

    pub fn set_bees(&self, pos: Pos, bees: Vec<Occupant>) {
        if bees.is_empty() {
            self.hives().remove(&pos);
        } else {
            self.hives().insert(pos, bees);
        }
        self.changed(pos);
    }

    /// How many bees are in each of the hives `near` picks.
    pub fn hive_counts(&self, near: impl Fn(Pos) -> bool) -> Vec<(Pos, usize)> {
        self.hives().iter().filter(|(p, _)| near(**p)).map(|(p, bees)| (*p, bees.len())).collect()
    }

    /// Another tick for the bees in every hive `near` says is in memory: where those hives are,
    /// and whether any of its bees has been in long enough.
    pub fn tick_hives(&self, near: impl Fn(Pos) -> bool) -> Vec<(Pos, bool)> {
        let mut out = Vec::new();
        for (pos, bees) in self.hives().iter_mut().filter(|(p, _)| near(**p)) {
            bees.iter_mut().for_each(|b| b.ticks = b.ticks.saturating_add(1));
            out.push((*pos, bees.iter().any(|b| b.ticks > b.least)));
        }
        out
    }

    /// Notes that what is at `pos` changed: the file is written again, and its chunk is
    /// saved with the world.
    fn changed(&self, pos: Pos) {
        self.dirty.store(true, std::sync::atomic::Ordering::Relaxed);
        // (Carts keep their contents far below the world: no chunk holds those.)
        if pos.1 > -4096 {
            self.touched.lock().unwrap_or_else(|e| e.into_inner()).insert((pos.0 >> 4, pos.2 >> 4));
        }
    }

    fn commands(&self) -> std::sync::MutexGuard<'_, BTreeMap<Pos, Command>> {
        self.commands.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Makes what a command block put down keeps, if it has nothing yet.
    pub fn create_command(&self, pos: Pos, auto: bool, track: bool) {
        self.commands().entry(pos).or_insert_with(|| Command { auto, track, ..Command::default() });
        self.changed(pos);
    }

    pub fn command(&self, pos: Pos) -> Option<Command> {
        self.commands().get(&pos).cloned()
    }

    /// Where the command blocks are.
    pub fn commands_at(&self) -> Vec<Pos> {
        self.commands().keys().copied().collect()
    }

    /// Changes what a command block keeps.
    pub fn with_command<R>(&self, pos: Pos, f: impl FnOnce(&mut Command) -> R) -> Option<R> {
        let out = self.commands().get_mut(&pos).map(f);
        if out.is_some() {
            self.changed(pos);
        }
        out
    }

    /// Forgets what a block holds, for it to be told anew ([`take_in_from_game`](Self::take_in_from_game)).
    pub fn forget_data(&self, pos: Pos) {
        self.remove(pos);
    }

    /// Notes that what is at `pos` changed.
    pub fn touch(&self, pos: Pos) {
        self.changed(pos);
    }

    /// The chunks whose block entities changed since this was last asked.
    pub fn take_touched(&self) -> std::collections::BTreeSet<(i32, i32)> {
        std::mem::take(&mut *self.touched.lock().unwrap_or_else(|e| e.into_inner()))
    }

    fn signs(&self) -> std::sync::MutexGuard<'_, BTreeMap<Pos, Sign>> {
        self.signs.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn chests(&self) -> std::sync::MutexGuard<'_, BTreeMap<Pos, Vec<Vec<u8>>>> {
        self.chests.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn furnaces(&self) -> std::sync::MutexGuard<'_, BTreeMap<Pos, Furnace>> {
        self.furnaces.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn shown_all(&self) -> std::sync::MutexGuard<'_, BTreeMap<Pos, Shown>> {
        self.shown.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn campfires(&self) -> std::sync::MutexGuard<'_, BTreeMap<Pos, Campfire>> {
        self.campfires.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn jukeboxes(&self) -> std::sync::MutexGuard<'_, BTreeMap<Pos, Jukebox>> {
        self.jukeboxes.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn marks(&self) -> std::sync::MutexGuard<'_, BTreeMap<Pos, i32>> {
        self.marks.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn labels(&self) -> std::sync::MutexGuard<'_, BTreeMap<Pos, Vec<(String, Tag)>>> {
        self.labels.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// What the block at `pos` is called (`CustomName`), or what opens it (`lock`).
    pub fn label(&self, pos: Pos, key: &str) -> Option<Tag> {
        self.labels().get(&pos)?.iter().find(|(k, _)| k == key).map(|(_, v)| v.clone())
    }

    /// Gives the block at `pos` one thing to keep by name, or takes it away.
    pub fn set_label(&self, pos: Pos, key: &str, value: Option<Tag>) {
        let mut all = self.labels().get(&pos).cloned().unwrap_or_default();
        all.retain(|(k, _)| k != key);
        all.extend(value.map(|v| (key.to_owned(), v)));
        self.set_labels(pos, all);
    }

    /// Where the blocks are that keep something by this name.
    pub fn labelled(&self, key: &str) -> Vec<Pos> {
        self.labels().iter().filter(|(_, all)| all.iter().any(|(k, _)| k == key)).map(|(pos, _)| *pos).collect()
    }

    pub fn set_labels(&self, pos: Pos, all: Vec<(String, Tag)>) {
        if all.is_empty() {
            self.labels().remove(&pos);
        } else {
            self.labels().insert(pos, all);
        }
        self.changed(pos);
    }

    /// The number kept for a lectern, chiseled bookshelf or shelf.
    pub fn mark(&self, pos: Pos) -> Option<i32> {
        self.marks().get(&pos).copied()
    }

    /// The slots switched off in a crafter, by bit: only empty ones can be.
    pub fn switched_off(&self, pos: Pos) -> i32 {
        let off = self.mark(pos).unwrap_or(0);
        if off == 0 {
            return 0;
        }
        let filled = self.chest(pos).unwrap_or_default().iter().enumerate().filter(|(_, s)| crate::container::item_of(s).is_some()).fold(0, |all, (i, _)| all | 1 << i);
        off & !filled
    }

    /// Where the blocks are that keep a number.
    pub fn marked(&self) -> Vec<Pos> {
        self.marks().keys().copied().collect()
    }

    pub fn set_mark(&self, pos: Pos, mark: i32) {
        self.marks().insert(pos, mark);
        self.changed(pos);
    }

    /// Changes the look of a sign's writing, or waxes it: true if that made any difference
    /// (`f` says so).
    pub fn change_sign(&self, pos: Pos, f: impl FnOnce(&mut Sign) -> bool) -> bool {
        let done = self.signs().get_mut(&pos).is_some_and(f);
        if done {
            self.changed(pos);
        }
        done
    }

    /// Whether anything is kept for the block at `pos`.
    pub fn knows(&self, pos: Pos) -> bool {
        fn has<T>(all: std::sync::MutexGuard<'_, BTreeMap<Pos, T>>, pos: Pos) -> bool {
            all.contains_key(&pos)
        }
        has(self.signs(), pos) || has(self.chests(), pos) || has(self.furnaces(), pos) || has(self.commands(), pos) || has(self.shown_all(), pos) || has(self.campfires(), pos) || has(self.jukeboxes(), pos) || has(self.cages(), pos) || has(self.hives(), pos)
    }

    /// Makes what a banner, head, pot, campfire or jukebox put down keeps, from what its
    /// item carries (`data`, as the game would save it with the block). False for other blocks.
    pub fn put(&self, pos: Pos, block: &str, data: Vec<(String, Tag)>) -> bool {
        let Some(kind) = kind_of(block).filter(|k| matches!(*k, BANNER_TYPE | SKULL_TYPE | POT_TYPE | STATUE_TYPE | CAMPFIRE_TYPE | JUKEBOX_TYPE) || crate::mapmaker::is_ours(block)) else { return false };
        self.remove(pos);
        let mut tag = vec![("id".to_owned(), Tag::String(format!("minecraft:{}", KINDS[kind as usize]))), ("x".to_owned(), Tag::Int(pos.0)), ("y".to_owned(), Tag::Int(pos.1)), ("z".to_owned(), Tag::Int(pos.2))];
        tag.extend(data);
        self.take_in_from_game(&[Tag::Compound(tag)]);
        self.changed(pos);
        true
    }

    /// Gives the statue at `pos` the name of the golem it was.
    pub fn name_shown(&self, pos: Pos, name: &str) {
        let named = crate::nbt::compound([("minecraft:custom_name", Tag::String(name.to_owned()))]);
        self.shown_all().insert(pos, Shown { kind: STATUE_TYPE, data: vec![("components".to_owned(), named)] });
        self.changed(pos);
    }

    /// What a banner, head or pot at `pos` shows.
    pub fn shown(&self, pos: Pos) -> Option<Shown> {
        self.shown_all().get(&pos).cloned()
    }

    /// Every block of one of these kinds, with what it shows.
    pub fn shown_of(&self, kind: i32) -> Vec<(Pos, Shown)> {
        self.shown_all().iter().filter(|(_, s)| s.kind == kind).map(|(p, s)| (*p, s.clone())).collect()
    }

    /// Has the block at `pos` show something else.
    pub fn set_shown(&self, pos: Pos, shown: Shown) {
        self.shown_all().insert(pos, shown);
        self.changed(pos);
    }

    /// What kind of these the block at `pos` was when it was put down.
    pub fn shows(&self, pos: Pos) -> Option<i32> {
        self.shown_all().get(&pos).map(|s| s.kind)
    }

    pub fn campfire(&self, pos: Pos) -> Option<Campfire> {
        self.campfires().get(&pos).cloned()
    }

    /// Puts one piece of food on a campfire, to cook for so many ticks. False if it is full.
    pub fn lay_on_campfire(&self, pos: Pos, food: Vec<u8>, ticks: i32) -> bool {
        let mut all = self.campfires();
        let fire = all.entry(pos).or_default();
        let Some(i) = fire.items.iter().position(|s| crate::container::item_of(s).is_none()) else { return false };
        (fire.items[i], fire.cooked[i], fire.takes[i]) = (food, 0, ticks);
        drop(all);
        self.changed(pos);
        true
    }

    /// Cooks on every campfire for one tick: `lit` says whether the one at a place burns
    /// (`None` where the land is not loaded). Returns where something is done, what it was and what it is.
    pub fn tick_campfires(&self, lit: impl Fn(Pos) -> Option<bool>) -> Vec<(Pos, Vec<u8>, Vec<u8>)> {
        let (mut done, mut busy) = (Vec::new(), Vec::new());
        for (pos, fire) in self.campfires().iter_mut() {
            if !(0..4).any(|i| fire.cooked[i] > 0 || crate::container::item_of(&fire.items[i]).is_some()) {
                continue;
            }
            let Some(lit) = lit(*pos) else { continue };
            for i in 0..4 {
                if !lit {
                    fire.cooked[i] = (fire.cooked[i] - 2).clamp(0, fire.takes[i].max(0));
                } else if let Some(item) = crate::container::item_of(&fire.items[i]) {
                    fire.cooked[i] += 1;
                    if fire.cooked[i] >= fire.takes[i] {
                        let raw = std::mem::replace(&mut fire.items[i], EMPTY.to_vec());
                        fire.cooked[i] = 0;
                        let made = crate::crafting::table().cook(item, 3).map_or_else(|| raw.clone(), |r| r.made.stack().to_raw());
                        done.push((*pos, raw, made));
                    }
                }
            }
            busy.push((pos.0 >> 4, pos.2 >> 4));
        }
        if !busy.is_empty() {
            self.dirty.store(true, std::sync::atomic::Ordering::Relaxed);
            self.touched.lock().unwrap_or_else(|e| e.into_inner()).extend(busy);
        }
        done
    }

    /// Every jukebox there is.
    pub fn all_jukeboxes(&self) -> Vec<(Pos, Jukebox)> {
        self.jukeboxes().iter().map(|(p, j)| (*p, *j)).collect()
    }

    pub fn jukebox(&self, pos: Pos) -> Option<Jukebox> {
        self.jukeboxes().get(&pos).copied()
    }

    /// Changes how a jukebox is getting on. `save` for more than its song going on.
    pub fn set_jukebox(&self, pos: Pos, now: Jukebox, save: bool) {
        self.jukeboxes().insert(pos, now);
        if save {
            self.changed(pos);
        }
    }

    /// What lies in a block that holds things: a chest and its like, a furnace, a campfire.
    pub fn contents(&self, pos: Pos) -> Option<Vec<Vec<u8>>> {
        self.chest(pos).or_else(|| self.furnace(pos).map(|f| f.items.to_vec())).or_else(|| self.campfire(pos).map(|f| f.items.to_vec()))
    }

    /// A spawn egg was used on a spawner: it makes `creature` from now on.
    pub fn set_spawner(&self, pos: Pos, creature: &str) {
        {
            let mut cages = self.cages();
            let cage = cages.entry(pos).or_default();
            let mut data = cage.get("SpawnData").cloned().unwrap_or_else(|| Tag::Compound(Vec::new()));
            crate::script::snbt::merge(&mut data, &crate::nbt::compound([("entity", crate::nbt::compound([("id", Tag::String(format!("minecraft:{creature}")))]))]));
            crate::script::snbt::put(&mut cage.own, "SpawnData", data);
        }
        self.changed(pos);
    }

    fn cages(&self) -> std::sync::MutexGuard<'_, BTreeMap<Pos, Cage>> {
        self.cages.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The spawner or trial spawner at `pos`, if it has something of its own.
    pub fn cage(&self, pos: Pos) -> Option<Cage> {
        self.cages().get(&pos).cloned()
    }

    /// What a spawner or trial spawner keeps from now on. `told` if whoever runs it is to take it up.
    pub fn set_cage(&self, pos: Pos, trial: bool, own: Vec<(String, Tag)>, told: bool) {
        self.cages().insert(pos, Cage { trial, own, fresh: told });
        if told {
            self.fresh.store(true, std::sync::atomic::Ordering::Relaxed);
        }
        self.changed(pos);
    }

    /// The spawners that are to make something now, among those `near` says a player is near
    /// enough to. The others wait on.
    pub fn cages_due(&self, near: impl Fn(Pos, f64) -> bool) -> Vec<(Pos, Vec<(String, Tag)>)> {
        let mut due = Vec::new();
        for (pos, cage) in self.cages().iter_mut().filter(|(_, c)| !c.trial) {
            let number = |k: &str, usual: f64| cage.get(k).and_then(crate::script::snbt::number).unwrap_or(usual);
            let (reach, delay) = (number("RequiredPlayerRange", 16.0), number("Delay", 20.0));
            if !near(*pos, reach) {
                continue;
            }
            if delay > 0.0 {
                crate::script::snbt::put(&mut cage.own, "Delay", Tag::Short(delay as i16 - 1));
            } else {
                due.push((*pos, cage.own.clone()));
            }
        }
        due
    }

    /// The trial spawners told anew since this was last asked.
    pub fn fresh_trials(&self) -> Vec<(Pos, Cage)> {
        if !self.fresh.swap(false, std::sync::atomic::Ordering::Relaxed) {
            return Vec::new();
        }
        self.cages().iter_mut().filter_map(|(p, c)| (std::mem::take(&mut c.fresh) && c.trial).then(|| (*p, c.clone()))).collect()
    }

    /// The 27 stacks of a player's ender chest.
    pub fn ender(&self, player: &str) -> Vec<Vec<u8>> {
        self.ender.lock().unwrap_or_else(|e| e.into_inner()).get(player).cloned().unwrap_or_else(|| vec![EMPTY.to_vec(); CHEST_SLOTS])
    }

    pub fn set_ender(&self, player: &str, items: Vec<Vec<u8>>) {
        if items.len() == CHEST_SLOTS {
            self.ender.lock().unwrap_or_else(|e| e.into_inner()).insert(player.to_owned(), items);
            self.dirty.store(true, std::sync::atomic::Ordering::Relaxed);
        }
    }

    /// Where the blocks that hold exactly `slots` stacks are (hoppers hold five).
    pub fn boxes_of(&self, slots: usize) -> Vec<Pos> {
        self.chests().iter().filter(|(_, items)| items.len() == slots).map(|(pos, _)| *pos).collect()
    }

    /// Makes the storage of a block that holds `slots` stacks, if it has none yet.
    pub fn create_box(&self, pos: Pos, slots: usize) {
        self.chests().entry(pos).or_insert_with(|| vec![EMPTY.to_vec(); slots]);
        self.changed(pos);
    }

    /// Makes a furnace (0), blast furnace (1) or smoker (2), if there is none yet.
    pub fn create_furnace_kind(&self, pos: Pos, kind: u8) {
        self.furnaces().entry(pos).or_insert_with(|| Furnace { kind, ..Furnace::default() });
        self.changed(pos);
    }

    pub fn furnace(&self, pos: Pos) -> Option<Furnace> {
        self.furnaces().get(&pos).cloned()
    }

    /// Replaces what lies in a furnace's three slots; progress carries on.
    pub fn set_furnace_items(&self, pos: Pos, items: [Vec<u8>; 3]) {
        self.set_furnace(pos, None, items);
    }

    /// The same, only if there still lies in it what `was` says (if it says anything).
    fn set_furnace(&self, pos: Pos, was: Option<&[Vec<u8>]>, items: [Vec<u8>; 3]) -> bool {
        let mut furnaces = self.furnaces();
        let found = furnaces.get_mut(&pos).filter(|f| was.is_none_or(|was| f.items == *was));
        if let Some(f) = found {
            // Something else to cook starts from nothing.
            let kind = |stack: &[u8]| crate::menu::Stack { count: 1, ..crate::menu::Stack::from_raw(stack) };
            if crate::container::item_of(&items[0]).is_none() || kind(&f.items[0]) != kind(&items[0]) {
                f.cook = 0;
            }
            f.items = items;
            self.changed(pos);
            return true;
        }
        false
    }

    /// The recipes a furnace cooked since this was last asked, and how often each.
    pub fn take_furnace_used(&self, pos: Pos) -> BTreeMap<std::sync::Arc<str>, u32> {
        let used = self.furnaces().get_mut(&pos).map(|f| std::mem::take(&mut f.used)).unwrap_or_default();
        if !used.is_empty() {
            self.changed(pos);
        }
        used
    }

    /// Runs every furnace whose chunk is loaded for one tick; returns those whose
    /// flame went on or off, with whether it is lit now.
    /// (And what fell out of any.) `fuel` says how long what is in one burns, and how fast.
    #[allow(clippy::type_complexity)]
    pub fn tick_furnaces(&self, dim: u8, loaded: impl Fn(Pos) -> bool, fuel: &dyn Fn(Pos, &[u8]) -> (u32, f32)) -> (Vec<(Pos, bool)>, Vec<(Pos, Vec<u8>)>) {
        let mut changed = Vec::new();
        let mut spilt = Vec::new();
        let mut any = false;
        for (pos, f) in self.furnaces().iter_mut() {
            let has = |i: usize| crate::container::item_of(&f.items[i]).is_some();
            let (lit, active) = (f.lit(), f.lit() || f.cook > 0 || has(0) && has(1));
            if !active || !loaded(*pos) {
                continue;
            }
            // (They are held while they burn: plugins hear of it after.)
            let was = (crate::happen::wanted(crate::happen::Of::Smelt) || crate::happen::wanted(crate::happen::Of::FurnaceBurn)).then(|| f.clone());
            if f.tick(&|stack| fuel(*pos, stack)) {
                spilt.extend(f.spilt.take().map(|s| (*pos, s)));
                if let Some(was) = was {
                    use crate::java::looks::item;
                    if was.burn == 0 && f.burn > 0 || f.burn > was.burn {
                        crate::happen::later(crate::happen::Of::FurnaceBurn, || about![dim, pos.0, pos.1, pos.2, f.burn_total, item(&was.items[1])]);
                    }
                    if was.cook + 1 >= f.cook_total && was.items[2] != f.items[2] {
                        crate::happen::later(crate::happen::Of::Smelt, || about![dim, pos.0, pos.1, pos.2, item(&was.items[0]), item(&f.items[2])]);
                    }
                }
                any = true;
                self.touched.lock().unwrap_or_else(|e| e.into_inner()).insert((pos.0 >> 4, pos.2 >> 4));
            }
            if f.lit() != lit {
                changed.push((*pos, f.lit()));
            }
        }
        if any {
            self.dirty.store(true, std::sync::atomic::Ordering::Relaxed);
        }
        (changed, spilt)
    }

    /// An empty chest where one was just placed.
    pub fn create_chest(&self, pos: Pos) {
        self.chests().entry(pos).or_insert_with(|| vec![EMPTY.to_vec(); CHEST_SLOTS]);
        self.changed(pos);
    }

    /// The 27 stacks of a chest, each as the client writes it.
    pub fn chest(&self, pos: Pos) -> Option<Vec<Vec<u8>>> {
        self.chests().get(&pos).cloned()
    }

    /// Marks stores as being worked on until what this gives back is let go of: what is read from
    /// them stays true, as no player's click changes them meanwhile (see
    /// [`exchange`](Self::exchange)). No lock is held for it, so plugins may be asked things.
    pub fn hold(&self, stores: &[Pos]) -> Held<'_> {
        self.held.lock().unwrap_or_else(|e| e.into_inner()).extend(stores);
        Held { of: self, stores: stores.to_vec() }
    }

    /// Puts what a click made of a store (of one block or more, one after the other) in place of
    /// what it was worked out from. False, and nothing changed, if something else was quicker:
    /// the click must then be worked out again, or things would be doubled or lost.
    pub fn exchange(&self, stores: &[Pos], was: &[Vec<u8>], now: &[Vec<u8>]) -> bool {
        let held = self.held.lock().unwrap_or_else(|e| e.into_inner());
        if stores.iter().any(|s| held.contains(s)) || was.len() != now.len() {
            return false;
        }
        if was == now {
            return true;
        }
        let mut chests = self.chests();
        let same = stores.iter().try_fold(0, |from, s| {
            let here = chests.get(s)?;
            (was.get(from..from + here.len())? == here.as_slice()).then_some(from + here.len())
        });
        if same != Some(was.len()) {
            return false;
        }
        let mut from = 0;
        for s in stores {
            if let Some(here) = chests.get_mut(s) {
                let to = from + here.len();
                if *here != now[from..to] {
                    here.clone_from_slice(&now[from..to]);
                    self.changed(*s);
                }
                from = to;
            }
        }
        true
    }

    /// [`exchange`](Self::exchange) for a furnace.
    pub fn exchange_furnace(&self, pos: Pos, was: &[Vec<u8>], now: [Vec<u8>; 3]) -> bool {
        let held = self.held.lock().unwrap_or_else(|e| e.into_inner());
        !held.contains(&pos) && self.set_furnace(pos, Some(was), now)
    }

    /// Changes one place of a store in one go: `f` is given what lies there and gives what is to.
    /// Nothing changes where it gives nothing.
    pub fn change_place(&self, pos: Pos, place: usize, f: impl FnOnce(&[u8]) -> Option<Vec<u8>>) -> bool {
        let mut chests = self.chests();
        let Some(here) = chests.get_mut(&pos).and_then(|s| s.get_mut(place)) else { return false };
        let Some(now) = f(here) else { return false };
        *here = now;
        self.changed(pos);
        true
    }

    pub fn set_chest(&self, pos: Pos, items: Vec<Vec<u8>>) {
        if let Some(slot) = self.chests().get_mut(&pos) {
            if slot.len() == items.len() {
                *slot = items;
                self.changed(pos);
            }
        }
    }

    pub fn get(&self, pos: Pos) -> Option<Sign> {
        self.signs().get(&pos).cloned()
    }

    /// A blank sign where one was just placed.
    pub fn create(&self, pos: Pos, hanging: bool) {
        self.signs().entry(pos).or_insert_with(|| Sign { hanging, ..Sign::default() });
        self.changed(pos);
    }

    pub fn remove(&self, pos: Pos) -> bool {
        // One list at a time: holding one while waiting for another can stop the whole server,
        // with a chunk being sent holding them the other way round.
        fn out_of<T>(mut all: std::sync::MutexGuard<'_, BTreeMap<Pos, T>>, pos: Pos) -> bool {
            all.remove(&pos).is_some()
        }
        let gone = [
            out_of(self.commands(), pos),
            out_of(self.signs(), pos),
            out_of(self.chests(), pos),
            out_of(self.furnaces(), pos),
            out_of(self.shown_all(), pos),
            out_of(self.campfires(), pos),
            out_of(self.jukeboxes(), pos),
            out_of(self.cages(), pos),
            out_of(self.marks(), pos),
            out_of(self.labels(), pos),
            out_of(self.hives(), pos),
        ]
        .contains(&true);
        if gone {
            self.changed(pos);
        }
        gone
    }

    /// Writes one side of a sign; false if there is no sign or it is waxed.
    pub fn edit(&self, pos: Pos, front: bool, lines: [String; 4]) -> bool {
        let mut signs = self.signs();
        let Some(sign) = signs.get_mut(&pos).filter(|s| !s.waxed) else { return false };
        let over = |old: &[String; 4], new: [String; 4]| {
            let mut new = new.into_iter();
            std::array::from_fn(|i| rewritten(&old[i], new.next().unwrap_or_default()))
        };
        if front {
            sign.front = over(&sign.front, lines);
        } else {
            sign.back = over(&sign.back, lines);
        }
        self.changed(pos);
        true
    }

    /// The block entities of a chunk as the game saves them in the chunk (its
    /// `block_entities`): signs, the things that hold items, furnaces, spawners given a
    /// creature, and banners. `block_at` names the block at a place, which decides what a
    /// store of items is to the game (a chest, a barrel, a hopper...).
    pub fn to_game(&self, chunk: (i32, i32), block_at: &dyn Fn(Pos) -> Option<&'static str>) -> Vec<Tag> {
        use crate::nbt::compound;
        let inside = |(x, _, z): &Pos| (x >> 4, z >> 4) == chunk;
        let head = |id: &str, (x, y, z): Pos| vec![("id".to_owned(), Tag::String(format!("minecraft:{id}"))), ("x".to_owned(), Tag::Int(x)), ("y".to_owned(), Tag::Int(y)), ("z".to_owned(), Tag::Int(z)), ("keepPacked".to_owned(), Tag::Byte(0))];
        let items = |stacks: &[Vec<u8>]| Tag::List(stacks.iter().enumerate().filter_map(|(i, s)| crate::playerdata::item_tag(i as i8, s)).collect());
        let mut out = Vec::new();
        for (pos, sign) in self.signs().iter().filter(|(p, _)| inside(p)) {
            let side = |lines: &[String; 4], i: usize| compound([("messages", Tag::List(lines.iter().map(|l| line_tag(l)).collect())), ("color", Tag::String(dye_name(sign.dye[i]).into())), ("has_glowing_text", Tag::Byte(i8::from(sign.glowing[i])))]);
            let mut tag = head(if sign.hanging { "hanging_sign" } else { "sign" }, *pos);
            tag.extend([("front_text".to_owned(), side(&sign.front, 0)), ("back_text".to_owned(), side(&sign.back, 1)), ("is_waxed".to_owned(), Tag::Byte(i8::from(sign.waxed)))]);
            out.push(Tag::Compound(tag));
        }
        for (pos, c) in self.commands().iter().filter(|(p, _)| inside(p)) {
            let mut tag = head("command_block", *pos);
            tag.extend(c.to_game());
            out.push(Tag::Compound(tag));
        }
        for (pos, stacks) in self.chests().iter().filter(|(p, _)| inside(p)) {
            let id = match block_at(*pos) {
                // (With the rest of what they keep, below.)
                Some("decorated_pot" | "jukebox") => continue,
                Some(n) if n.ends_with("copper_chest") => "chest",
                Some(n @ ("chest" | "trapped_chest" | "barrel" | "hopper" | "dispenser" | "dropper" | "crafter" | "brewing_stand")) => n,
                Some(n) if n.ends_with("shulker_box") => "shulker_box",
                Some("lectern") => {
                    let mut tag = head("lectern", *pos);
                    tag.extend(stacks.first().and_then(|s| lone_item(s)).map(|b| ("Book".to_owned(), b)));
                    tag.push(("Page".to_owned(), Tag::Int(self.mark(*pos).unwrap_or(0))));
                    out.push(Tag::Compound(tag));
                    continue;
                }
                Some("chiseled_bookshelf") => {
                    let mut tag = head("chiseled_bookshelf", *pos);
                    tag.extend([("Items".to_owned(), items(stacks)), ("last_interacted_slot".to_owned(), Tag::Int(self.mark(*pos).unwrap_or(0) - 1))]);
                    out.push(Tag::Compound(tag));
                    continue;
                }
                Some(n) if crate::books::is_shelf(n) => {
                    let mut tag = head("shelf", *pos);
                    tag.extend([("Items".to_owned(), items(stacks)), ("align_items_to_bottom".to_owned(), Tag::Byte(i8::from(self.mark(*pos) == Some(1))))]);
                    out.push(Tag::Compound(tag));
                    continue;
                }
                _ => continue,
            };
            let mut tag = head(id, *pos);
            tag.push(("Items".to_owned(), items(stacks)));
            let mark = self.mark(*pos).unwrap_or(0);
            if id == "crafter" {
                let mark = stacks.iter().enumerate().filter(|(_, s)| crate::container::item_of(s).is_some()).fold(mark, |all, (i, _)| all & !(1 << i));
                tag.push(("disabled_slots".to_owned(), Tag::IntArray((0..9).filter(|i| mark & 1 << i != 0).collect())));
            } else if id == "brewing_stand" {
                let stand = crate::brewing::Stand::from_mark(mark);
                tag.extend([("BrewTime".to_owned(), Tag::Int(stand.brew)), ("Fuel".to_owned(), Tag::Int(stand.fuel))]);
            }
            out.push(Tag::Compound(tag));
        }
        for (pos, f) in self.furnaces().iter().filter(|(p, _)| inside(p)) {
            let mut tag = head(["furnace", "blast_furnace", "smoker"][usize::from(f.kind.min(2))], *pos);
            tag.extend([
                ("cooking_time_spent".to_owned(), Tag::Int(f.cook as i32)),
                ("cooking_total_time".to_owned(), Tag::Int(f.cook_total as i32)),
                ("lit_time_remaining".to_owned(), Tag::Int(f.burn as i32)),
                ("lit_total_time".to_owned(), Tag::Int(f.burn_total as i32)),
                ("speed_multiplier".to_owned(), Tag::Float(f.speed)),
                ("Items".to_owned(), items(&f.items)),
                ("RecipesUsed".to_owned(), Tag::Compound(f.used.iter().map(|(id, n)| (if id.contains(':') { id.to_string() } else { format!("minecraft:{id}") }, Tag::Int(*n as i32))).collect())),
            ]);
            out.push(Tag::Compound(tag));
        }
        for (pos, cage) in self.cages().iter().filter(|(p, _)| inside(p)) {
            let mut tag = head(KINDS[cage.kind() as usize], *pos);
            tag.extend(cage.own.iter().cloned());
            out.push(Tag::Compound(tag));
        }
        let lone = |pos: &Pos| self.chests().get(pos).and_then(|s| lone_item(s.first()?));
        for (pos, shown) in self.shown_all().iter().filter(|(p, _)| inside(p)) {
            let mut tag = head(KINDS[shown.kind as usize], *pos);
            tag.extend(shown.data.iter().cloned());
            if shown.kind == POT_TYPE {
                tag.extend(lone(pos).map(|i| ("item".to_owned(), i)));
            }
            out.push(Tag::Compound(tag));
        }
        for (pos, bees) in self.hives().iter().filter(|(p, _)| inside(p)) {
            let mut tag = head("beehive", *pos);
            tag.push(("bees".to_owned(), Occupant::tag(bees)));
            out.push(Tag::Compound(tag));
        }
        for (pos, fire) in self.campfires().iter().filter(|(p, _)| inside(p)) {
            let mut tag = head("campfire", *pos);
            tag.extend([("Items".to_owned(), fire.items_tag()), ("CookingTimes".to_owned(), Tag::IntArray(fire.cooked.to_vec())), ("CookingTotalTimes".to_owned(), Tag::IntArray(fire.takes.to_vec()))]);
            out.push(Tag::Compound(tag));
        }
        for (pos, jukebox) in self.jukeboxes().iter().filter(|(p, _)| inside(p)) {
            let mut tag = head("jukebox", *pos);
            tag.extend(lone(pos).map(|i| ("RecordItem".to_owned(), i)));
            tag.extend(jukebox.since.map(|t| ("ticks_since_song_started".to_owned(), Tag::Long(t))));
            tag.extend(jukebox.playlist.map(|p| ("playlist_position".to_owned(), Tag::Int(p))));
            out.push(Tag::Compound(tag));
        }
        for (pos, all) in self.labels().iter().filter(|(p, _)| inside(p)) {
            let at = |t: &Tag, k: &str| t.get(k).and_then(Tag::as_int);
            let there = out.iter_mut().find(|t| (at(t, "x"), at(t, "y"), at(t, "z")) == (Some(pos.0), Some(pos.1), Some(pos.2)));
            match (there, block_at(*pos)) {
                (Some(Tag::Compound(tag)), _) => tag.extend(all.iter().cloned()),
                (None, Some(name @ ("beacon" | "enchanting_table"))) => {
                    let mut tag = head(name, *pos);
                    tag.extend(all.iter().cloned());
                    out.push(Tag::Compound(tag));
                }
                _ => {}
            }
        }
        out
    }

    /// Takes in block entities the game (or Paper) saved with a chunk, where nothing is
    /// known at that place already.
    pub fn take_in_from_game(&self, list: &[Tag]) {
        for tag in list {
            let n = |k: &str| tag.get(k).and_then(Tag::as_int);
            let (Some(x), Some(y), Some(z)) = (n("x"), n("y"), n("z")) else { continue };
            let pos = (x, y, z);
            let id = tag.get("id").and_then(Tag::as_str).unwrap_or("").trim_start_matches("minecraft:");
            let stacks = |slots: usize| -> Vec<Vec<u8>> {
                let mut out = vec![EMPTY.to_vec(); slots];
                for item in tag.get("Items").and_then(Tag::as_list).unwrap_or(&[]) {
                    let slot = item.get("Slot").and_then(Tag::as_int).unwrap_or(-1);
                    if let (Ok(slot), Some(stack)) = (usize::try_from(slot), crate::playerdata::item_from_tag(item)) {
                        if slot < slots {
                            out[slot] = stack;
                        }
                    }
                }
                out
            };
            if self.knows(pos) {
                continue;
            }
            if matches!(id, "chest" | "trapped_chest" | "barrel" | "shulker_box" | "hopper" | "dispenser" | "dropper" | "crafter" | "furnace" | "blast_furnace" | "smoker" | "brewing_stand" | "beacon" | "enchanting_table") {
                let all: Vec<(String, Tag)> = ["CustomName", "lock", "components", "primary_effect", "secondary_effect", "Levels", "Primary", "Secondary", "total_brew_time", "total_fuel", "speed_multiplier"].iter().filter(|k| id == "brewing_stand" || !crate::brewing::KEPT.contains(k)).filter(|k| id == "beacon" || !["Levels", "Primary", "Secondary"].contains(k)).filter_map(|k| Some(((*k).to_owned(), tag.get(k)?.clone()))).filter(|(_, v)| !matches!(v, Tag::Compound(f) if f.is_empty())).collect();
                if !all.is_empty() {
                    self.labels().insert(pos, all);
                }
            }
            match id {
                "sign" | "hanging_sign" => {
                    // A line is plain text, or a text component (its text taken).
                    let lines = |side: &str| -> [String; 4] {
                        let list = tag.get(side).and_then(|s| s.get("messages")).and_then(Tag::as_list).unwrap_or(&[]);
                        std::array::from_fn(|i| list.get(i).map_or_else(String::new, line_of))
                    };
                    let look = |side: &str, key: &str| tag.get(side).and_then(|s| s.get(key)).cloned();
                    let glows = |side: &str| look(side, "has_glowing_text").and_then(|g| g.as_int()).is_some_and(|n| n != 0);
                    let sign = Sign { front: lines("front_text"), back: lines("back_text"), waxed: tag.get("is_waxed").and_then(Tag::as_int).is_some_and(|n| n != 0), hanging: id == "hanging_sign", dye: [look("front_text", "color").and_then(|c| dye_of(c.as_str()?)), look("back_text", "color").and_then(|c| dye_of(c.as_str()?))], glowing: [glows("front_text"), glows("back_text")] };
                    self.signs().insert(pos, sign);
                }
                "lectern" => {
                    let book = tag.get("Book").and_then(crate::playerdata::item_from_tag).unwrap_or_else(|| EMPTY.to_vec());
                    self.chests().insert(pos, vec![book]);
                    self.marks().insert(pos, n("Page").unwrap_or(0));
                }
                "chiseled_bookshelf" => {
                    self.chests().insert(pos, stacks(6));
                    self.marks().insert(pos, n("last_interacted_slot").unwrap_or(-1) + 1);
                }
                "shelf" => {
                    self.chests().insert(pos, stacks(3));
                    self.marks().insert(pos, n("align_items_to_bottom").unwrap_or(0));
                }
                "command_block" => {
                    self.commands().insert(pos, Command::from_game(tag));
                }
                "chest" | "trapped_chest" | "barrel" | "shulker_box" => {
                    self.chests().insert(pos, stacks(CHEST_SLOTS));
                }
                "hopper" => {
                    self.chests().insert(pos, stacks(5));
                }
                "dispenser" | "dropper" | "crafter" => {
                    self.chests().insert(pos, stacks(9));
                    let off = tag.get("disabled_slots").map(crate::script::snbt::entries).unwrap_or_default().iter().filter_map(Tag::as_int).filter(|i| (0..9).contains(i)).fold(0, |all, i| all | 1 << i);
                    if off != 0 {
                        self.marks().insert(pos, off);
                    }
                }
                "furnace" | "blast_furnace" | "smoker" => {
                    let s = stacks(3);
                    let items = [s[0].clone(), s[1].clone(), s[2].clone()];
                    let u = |k: &str| n(k).unwrap_or(0).max(0) as u32;
                    let kind = match id {
                        "blast_furnace" => 1,
                        "smoker" => 2,
                        _ => 0,
                    };
                    self.furnaces().insert(pos, Furnace { items, burn: u("lit_time_remaining"), burn_total: u("lit_total_time"), cook: u("cooking_time_spent"), cook_total: u("cooking_total_time"), kind, used: match tag.get("RecipesUsed") {
                        Some(Tag::Compound(all)) => all.iter().filter_map(|(id, n)| Some((id.trim_start_matches("minecraft:").into(), u32::try_from(n.as_int()?).ok()?))).collect(),
                        _ => BTreeMap::new(),
                    }, speed: tag.get("speed_multiplier").and_then(crate::script::snbt::number).map_or(if kind > 0 { 2.0 } else { 1.0 }, |s| s as f32), spilt: None });
                }
                "conduit" => {
                    self.marks().insert(pos, 0);
                }
                "mob_spawner" | "trial_spawner" => {
                    let Tag::Compound(all) = tag else { continue };
                    let own = all.iter().filter(|(k, _)| !matches!(k.as_str(), "id" | "x" | "y" | "z" | "keepPacked")).cloned().collect();
                    self.cages().insert(pos, Cage { trial: id == "trial_spawner", own, fresh: true });
                    self.fresh.store(true, std::sync::atomic::Ordering::Relaxed);
                }
                "brewing_stand" => {
                    self.chests().insert(pos, stacks(5));
                    let (brew, fuel) = (n("BrewTime").unwrap_or(0), n("Fuel").unwrap_or(0));
                    self.marks().insert(pos, crate::brewing::Stand { brew, fuel, ..Default::default() }.to_mark());
                }
                "banner" | "skull" | "decorated_pot" | "copper_golem_statue" | "vault" => {
                    let (kind, keeps): (i32, &[&str]) = match id {
                        "banner" => (BANNER_TYPE, &["patterns", "CustomName", "components"]),
                        "skull" => (SKULL_TYPE, &["profile", "note_block_sound", "custom_name", "components"]),
                        "copper_golem_statue" => (STATUE_TYPE, &["components"]),
                        "vault" => (VAULT_TYPE, &["config", "shared_data", "server_data", "components"]),
                        _ => (POT_TYPE, &["sherds", "components"]),
                    };
                    if kind == POT_TYPE {
                        let item = tag.get("item").and_then(crate::playerdata::item_from_tag).unwrap_or_else(|| EMPTY.to_vec());
                        self.chests().insert(pos, vec![item]);
                    }
                    let data = keeps.iter().filter_map(|k| Some(((*k).to_owned(), tag.get(k)?.clone()))).collect();
                    self.shown_all().insert(pos, Shown { kind, data });
                }
                "end_gateway" => {
                    let Some(kind) = kind_number(id) else { continue };
                    let mut data: Vec<(String, Tag)> = ["Age", "exit_portal", "ExitPortal", "ExactTeleport", "CreationCause"].iter().filter_map(|k| Some(((*k).to_owned(), tag.get(k)?.clone()))).collect();
                    // Commands may spell the exit in either case; the gateway's own code looks for `exit_portal`.
                    if data.iter().any(|(k, _)| k == "ExitPortal") && !data.iter().any(|(k, _)| k == "exit_portal") {
                        if let Some((_, exit)) = data.iter().find(|(k, _)| k == "ExitPortal").cloned() {
                            data.push(("exit_portal".to_owned(), exit));
                        }
                    }
                    self.shown_all().insert(pos, Shown { kind: kind as i32, data });
                }
                "brushable_block" | "sculk_shrieker" => {
                    // What is buried in suspicious sand, and how often a shrieker has warned.
                    let (kind, keys): (i32, &[&str]) = if id == "brushable_block" { (BRUSHABLE_TYPE, &["LootTable", "LootTableSeed", "item"]) } else { (SHRIEKER_TYPE, &["warning_level"]) };
                    let data = keys.iter().filter_map(|k| Some(((*k).to_owned(), tag.get(k)?.clone()))).collect();
                    self.shown_all().insert(pos, Shown { kind, data });
                }
                n if crate::mapmaker::is_ours(n) => {
                    let Some(kind) = kind_number(n) else { continue };
                    let mut told = match tag {
                        Tag::Compound(all) => all.clone(),
                        _ => Vec::new(),
                    };
                    // Commands may spell these as `pos`, `size` and `ignore_entities`;
                    // the game saves them as `posX`.., `sizeX`.. and `ignoreEntities`.
                    let ints = |k: &str| tag.get(k).map(crate::script::snbt::entries).unwrap_or_default().iter().filter_map(Tag::as_int).collect::<Vec<_>>();
                    for (key, axis) in [("pos", ["posX", "posY", "posZ"]), ("size", ["sizeX", "sizeY", "sizeZ"])] {
                        for (i, field) in axis.iter().enumerate() {
                            if let Some(v) = ints(key).get(i) {
                                crate::script::snbt::put(&mut told, field, Tag::Int(*v));
                            }
                        }
                    }
                    if let Some(flag) = tag.get("ignore_entities") {
                        crate::script::snbt::put(&mut told, "ignoreEntities", flag.clone());
                    }
                    if n == "structure_block" {
                        for k in ["mode", "rotation", "mirror"] {
                            if let Some(Tag::String(v)) = tag.get(k) {
                                crate::script::snbt::put(&mut told, k, Tag::String(v.to_ascii_uppercase()));
                            }
                        }
                    }
                    self.shown_all().insert(pos, Shown { kind: kind as i32, data: crate::mapmaker::kept(n, &Tag::Compound(told)) });
                }
                "beehive" => {
                    let bees = tag.get("bees").map(Occupant::list).unwrap_or_default();
                    if bees.is_empty() {
                        continue;
                    }
                    self.hives().insert(pos, bees);
                }
                "campfire" => {
                    let items: [Vec<u8>; 4] = stacks(4).try_into().unwrap_or_default();
                    let times = |k: &str| -> [i32; 4] {
                        let all = tag.get(k).map(crate::script::snbt::entries).unwrap_or_default();
                        std::array::from_fn(|i| all.get(i).and_then(Tag::as_int).unwrap_or(0))
                    };
                    self.campfires().insert(pos, Campfire { items, cooked: times("CookingTimes"), takes: times("CookingTotalTimes") });
                }
                "jukebox" => {
                    let record = tag.get("RecordItem").and_then(crate::playerdata::item_from_tag).unwrap_or_else(|| EMPTY.to_vec());
                    self.chests().insert(pos, vec![record]);
                    let since = if let Some(Tag::Long(t)) = tag.get("ticks_since_song_started") { Some(*t) } else { None };
                    self.jukeboxes().insert(pos, Jukebox { since, playlist: n("playlist_position") });
                }
                _ => continue,
            }
            self.dirty.store(true, std::sync::atomic::Ordering::Relaxed);
        }
    }

    /// What goes with the chunk's packet: each entity's position and tag.
    pub fn in_chunk(&self, chunk: (i32, i32)) -> Vec<Entry> {
        let low = (chunk.0 * 16, i32::MIN, chunk.1 * 16);
        let high = (chunk.0 * 16 + 15, i32::MAX, chunk.1 * 16 + 15);
        let inside = |(x, _, z): &Pos| (low.0..=high.0).contains(x) && (low.2..=high.2).contains(z);
        let mut out: Vec<Entry> = self.signs().range(low..=high).filter(|(pos, _)| inside(pos)).map(|(pos, s)| (*pos, s.kind(), s.nbt())).collect();
        // A command block's command is only shown to one who opens it.
        out.extend(self.commands().range(low..=high).filter(|(pos, _)| inside(pos)).map(|(pos, _)| (*pos, COMMAND_TYPE, vec![10, 0])));
        out.extend(self.shown_all().range(low..=high).filter(|(pos, _)| inside(pos)).map(|(pos, s)| {
            // (Who had its reward, and what is in it, is the vault's own business; so is the table
            // suspicious sand has its item from.)
            let hushed = |k: &str| match s.kind {
                VAULT_TYPE => k != "shared_data",
                BRUSHABLE_TYPE => k != "item",
                SHRIEKER_TYPE => true,
                _ => false,
            };
            let told = s.data.iter().filter(|(k, _)| !hushed(k)).cloned().collect();
            (*pos, s.kind, crate::nbt::write_network(&Tag::Compound(told)))
        }));
        out.extend(self.campfires().range(low..=high).filter(|(pos, _)| inside(pos)).map(|(pos, f)| (*pos, CAMPFIRE_TYPE, crate::nbt::write_network(&crate::nbt::compound([("Items", f.items_tag())])))));
        out.extend(self.chests().range(low..=high).filter(|(pos, s)| s.len() == 3 && inside(pos)).map(|(pos, s)| {
            let items = Tag::List(s.iter().enumerate().filter_map(|(i, s)| crate::playerdata::item_tag(i as i8, s)).collect());
            (*pos, SHELF_TYPE, crate::nbt::write_network(&crate::nbt::compound([("Items", items), ("align_items_to_bottom", Tag::Byte(i8::from(self.mark(*pos) == Some(1))))])))
        }));
        out.extend(self.cages().range(low..=high).filter(|(pos, _)| inside(pos)).map(|(pos, c)| (*pos, c.kind(), c.shown())));
        out
    }

    pub fn load(path: &Path) -> Self {
        let this = Self::default();
        let Ok(text) = std::fs::read_to_string(path) else { return this };
        let Ok(root) = serde_json::from_str::<Value>(&text) else { return this };
        // The first version of the file was just the list of signs.
        let (list, chests) = match &root {
            Value::Array(list) => (list.clone(), Vec::new()),
            Value::Object(_) => (root["signs"].as_array().cloned().unwrap_or_default(), root["chests"].as_array().cloned().unwrap_or_default()),
            _ => return this,
        };
        let lines = |v: &Value| -> [String; 4] { std::array::from_fn(|i| v.get(i).and_then(Value::as_str).unwrap_or_default().to_owned()) };
        for entry in list {
            let n = |k: &str| entry[k].as_i64().map(|v| v as i32);
            if let (Some(x), Some(y), Some(z)) = (n("x"), n("y"), n("z")) {
                this.signs().insert((x, y, z), Sign { front: lines(&entry["front"]), back: lines(&entry["back"]), waxed: entry["waxed"].as_bool().unwrap_or(false), hanging: entry["hanging"].as_bool().unwrap_or(false), dye: std::array::from_fn(|i| entry["dye"][i].as_u64().map(|d| d as u8)), glowing: std::array::from_fn(|i| entry["glowing"][i].as_bool().unwrap_or(false)) });
            }
        }
        for entry in root["furnaces"].as_array().cloned().unwrap_or_default() {
            let n = |k: &str| entry[k].as_i64().map(|v| v as i32);
            let u = |k: &str| entry[k].as_u64().unwrap_or(0) as u32;
            if let (Some(x), Some(y), Some(z)) = (n("x"), n("y"), n("z")) {
                let items: [Vec<u8>; 3] = std::array::from_fn(|i| from_hex(entry["items"][i].as_str().unwrap_or("")));
                this.furnaces().insert((x, y, z), Furnace { items, burn: u("burn"), burn_total: u("burn_total"), cook: u("cook"), cook_total: u("cook_total"), kind: u("kind") as u8, used: entry["used"].as_object().into_iter().flatten().filter_map(|(id, n)| Some((id.as_str().into(), n.as_u64()? as u32))).collect(), ..Furnace::default() });
            }
        }
        for entry in chests {
            let n = |k: &str| entry[k].as_i64().map(|v| v as i32);
            if let (Some(x), Some(y), Some(z)) = (n("x"), n("y"), n("z")) {
                let mut items: Vec<Vec<u8>> = entry["items"].as_array().map(|a| a.iter().map(|h| from_hex(h.as_str().unwrap_or(""))).collect()).unwrap_or_default();
                if !matches!(items.len(), 1 | 3 | 5 | 6 | 9) {
                    items.resize(CHEST_SLOTS, EMPTY.to_vec());
                }
                this.chests().insert((x, y, z), items);
            }
        }
        for entry in root["labels"].as_array().into_iter().flatten() {
            let n = |i: usize| entry[i].as_i64().map(|v| v as i32);
            if let (Some(x), Some(y), Some(z), Some(Ok(Tag::Compound(all)))) = (n(0), n(1), n(2), entry[3].as_str().map(crate::script::snbt::parse)) {
                this.labels().insert((x, y, z), all);
            }
        }
        for entry in root.get("commands").and_then(Value::as_array).into_iter().flatten() {
            let n = |k: &str| entry[k].as_i64().map(|v| v as i32);
            if let (Some(x), Some(y), Some(z)) = (n("x"), n("y"), n("z")) {
                let flag = |k: &str| entry[k].as_bool().unwrap_or(false);
                let text = |k: &str| entry[k].as_str().map(str::to_owned);
                this.commands().insert((x, y, z), Command { command: text("command").unwrap_or_default(), auto: flag("auto"), powered: flag("powered"), condition_met: flag("met"), conditional: flag("conditional"), success: n("success").unwrap_or(0), track: flag("track"), output: text("output"), name: text("name"), last: entry["last"].as_i64().unwrap_or(0) });
            }
        }
        for entry in root.get("banners").and_then(Value::as_array).into_iter().flatten() {
            if let (Some(x), Some(y), Some(z)) = (entry[0].as_i64(), entry[1].as_i64(), entry[2].as_i64()) {
                this.shown_all().insert((x as i32, y as i32, z as i32), Shown { kind: BANNER_TYPE, data: Vec::new() });
            }
        }
        let place = |v: &Value| Some((v[0].as_i64()? as i32, v[1].as_i64()? as i32, v[2].as_i64()? as i32));
        for entry in root.get("shown").and_then(Value::as_array).into_iter().flatten() {
            if let (Some(pos), Some(kind), Some((Tag::Compound(data), _))) = (place(entry), entry[3].as_i64().filter(|k| (0..KINDS.len() as i64).contains(k)), crate::nbt::read_network(&from_hex(entry[4].as_str().unwrap_or("")))) {
                this.shown_all().insert(pos, Shown { kind: kind as i32, data });
            }
        }
        for entry in root.get("campfires").and_then(Value::as_array).into_iter().flatten() {
            if let Some(pos) = place(entry) {
                let time = |list: usize, i: usize| entry[list][i].as_i64().unwrap_or(0) as i32;
                this.campfires().insert(pos, Campfire { items: std::array::from_fn(|i| from_hex(entry[3][i].as_str().unwrap_or(""))), cooked: std::array::from_fn(|i| time(4, i)), takes: std::array::from_fn(|i| time(5, i)) });
            }
        }
        for entry in root.get("hives").and_then(Value::as_array).into_iter().flatten() {
            if let (Some(pos), Some(Ok(bees))) = (place(entry), entry[3].as_str().map(crate::script::snbt::parse)) {
                this.hives().insert(pos, Occupant::list(&bees));
            }
        }
        for entry in root.get("marks").and_then(Value::as_array).into_iter().flatten() {
            if let (Some(pos), Some(mark)) = (place(entry), entry[3].as_i64()) {
                this.marks().insert(pos, mark as i32);
            }
        }
        for entry in root.get("jukeboxes").and_then(Value::as_array).into_iter().flatten() {
            if let Some(pos) = place(entry) {
                this.jukeboxes().insert(pos, Jukebox { since: entry[3].as_i64(), playlist: entry[4].as_i64().map(|p| p as i32) });
            }
        }
        for entry in root.get("spawners").and_then(Value::as_array).into_iter().flatten() {
            if let (Some(x), Some(y), Some(z), Some(c)) = (entry[0].as_i64(), entry[1].as_i64(), entry[2].as_i64(), entry[3].as_str()) {
                let pos = (x as i32, y as i32, z as i32);
                // (Once only the creature was kept.)
                match c.starts_with('{').then(|| crate::script::snbt::parse(c)) {
                    None => this.set_spawner(pos, c),
                    Some(Ok(Tag::Compound(own))) => this.set_cage(pos, entry[4] == true, own, true),
                    Some(_) => {}
                }
            }
        }
        for (player, items) in root.get("ender").and_then(Value::as_object).into_iter().flatten() {
            let mut items: Vec<Vec<u8>> = items.as_array().map(|a| a.iter().map(|h| from_hex(h.as_str().unwrap_or(""))).collect()).unwrap_or_default();
            items.resize(CHEST_SLOTS, EMPTY.to_vec());
            this.ender.lock().unwrap_or_else(|e| e.into_inner()).insert(player.clone(), items);
        }
        this
    }

    /// Writes the file if anything changed since the last time. One that could not be written
    /// is written by the next save.
    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        if !self.dirty.swap(false, std::sync::atomic::Ordering::Relaxed) {
            return Ok(());
        }
        self.write_to(path).inspect_err(|_| self.dirty.store(true, std::sync::atomic::Ordering::Relaxed))
    }

    fn write_to(&self, path: &Path) -> std::io::Result<()> {
        let signs: Vec<Value> = self.signs().iter().map(|((x, y, z), s)| json!({ "x": x, "y": y, "z": z, "front": s.front, "back": s.back, "waxed": s.waxed, "hanging": s.hanging, "dye": s.dye, "glowing": s.glowing })).collect();
        let chests: Vec<Value> = self.chests().iter().map(|((x, y, z), items)| json!({ "x": x, "y": y, "z": z, "items": items.iter().map(|i| to_hex(i)).collect::<Vec<_>>() })).collect();
        let furnaces: Vec<Value> = self.furnaces().iter().map(|((x, y, z), f)| json!({ "x": x, "y": y, "z": z, "items": f.items.iter().map(|i| to_hex(i)).collect::<Vec<_>>(), "burn": f.burn, "burn_total": f.burn_total, "cook": f.cook, "cook_total": f.cook_total, "kind": f.kind, "used": f.used.iter().map(|(id, n)| (id.to_string(), json!(n))).collect::<serde_json::Map<_, _>>() })).collect();
        let ender: serde_json::Map<String, Value> = self.ender.lock().unwrap_or_else(|e| e.into_inner()).iter().map(|(player, items)| (player.clone(), json!(items.iter().map(|i| to_hex(i)).collect::<Vec<_>>()))).collect();
        let commands: Vec<Value> = self.commands().iter().map(|((x, y, z), c)| json!({ "x": x, "y": y, "z": z, "command": c.command, "auto": c.auto, "powered": c.powered, "met": c.condition_met, "conditional": c.conditional, "success": c.success, "track": c.track, "output": c.output, "name": c.name, "last": c.last })).collect();
        let shown: Vec<Value> = self.shown_all().iter().map(|((x, y, z), s)| json!([x, y, z, s.kind, to_hex(&crate::nbt::write_network(&Tag::Compound(s.data.clone())))])).collect();
        let campfires: Vec<Value> = self.campfires().iter().map(|((x, y, z), f)| json!([x, y, z, f.items.iter().map(|i| to_hex(i)).collect::<Vec<_>>(), f.cooked, f.takes])).collect();
        let jukeboxes: Vec<Value> = self.jukeboxes().iter().map(|((x, y, z), j)| json!([x, y, z, j.since, j.playlist])).collect();
        let hives: Vec<Value> = self.hives().iter().map(|((x, y, z), bees)| json!([x, y, z, crate::script::snbt::print(&Occupant::tag(bees))])).collect();
        let marks: Vec<Value> = self.marks().iter().map(|((x, y, z), m)| json!([x, y, z, m])).collect();
        let text = serde_json::to_string(&json!({ "marks": marks, "hives": hives, "labels": self.labels().iter().map(|((x, y, z), all)| json!([x, y, z, crate::script::snbt::print(&Tag::Compound(all.clone()))])).collect::<Vec<_>>(), "commands": commands, "signs": signs, "chests": chests, "furnaces": furnaces, "ender": ender, "shown": shown, "campfires": campfires, "jukeboxes": jukeboxes, "spawners": self.cages().iter().map(|((x, y, z), c)| json!([x, y, z, crate::script::snbt::print(&Tag::Compound(c.own.clone())), c.trial])).collect::<Vec<_>>() })).map_err(std::io::Error::other)?;
        let temp = path.with_extension("tmp");
        std::fs::write(&temp, text)?;
        std::fs::rename(temp, path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(lines: [&str; 4]) -> [String; 4] {
        lines.map(str::to_owned)
    }

    /// How long a stack burns in a furnace.
    fn burns(stack: &[u8]) -> (u32, f32) {
        (crate::container::item_of(stack).and_then(crate::smelting::burn_time).unwrap_or(0), 1.0)
    }

    #[test]
    fn signs_are_made_edited_and_found_by_chunk() {
        let be = BlockEntities::default();
        be.create((5, 70, -3), false);
        be.create((40, 70, 3), true);
        assert!(be.edit((5, 70, -3), true, text(["Hello", "", "", "x"])));
        assert!(!be.edit((9, 9, 9), true, text(["", "", "", ""])), "no sign there");
        let here = be.in_chunk((0, -1));
        assert_eq!(here.len(), 1);
        assert_eq!(here[0].0, (5, 70, -3));
        assert!(be.in_chunk((1, 0)).is_empty());
        assert_eq!(be.in_chunk((2, 0)).len(), 1);
        assert!(be.remove((5, 70, -3)));
        assert!(!be.remove((5, 70, -3)));
    }

    #[test]
    fn a_big_fill_and_chunks_being_sent_do_not_wait_for_each_other_for_ever() {
        let be = std::sync::Arc::new(BlockEntities::default());
        let (told, done) = std::sync::mpsc::channel();
        for of in 0..4 {
            let (be, told) = (be.clone(), told.clone());
            std::thread::spawn(move || {
                for i in 0..20_000 {
                    match of {
                        0 => drop(be.remove((i & 15, 70, 3))),
                        1 => drop(be.in_chunk((0, 0))),
                        2 => drop(be.knows((i & 15, 70, 3))),
                        _ => drop(be.to_game((0, 0), &|_| None)),
                    }
                }
                let _ = told.send(());
            });
        }
        for _ in 0..4 {
            done.recv_timeout(std::time::Duration::from_secs(60)).expect("two of them wait for each other");
        }
    }

    #[test]
    fn clicks_on_one_chest_at_the_same_moment_neither_double_nor_lose_things() {
        let be = std::sync::Arc::new(BlockEntities::default());
        let (at, stone) = ((1, 60, 1), crate::drops::item_named("stone").unwrap());
        be.create_chest(at);
        let full = |n: usize| (0..CHEST_SLOTS).map(|i| if i < n { crate::drops::stack_of(stone, 1) } else { EMPTY.to_vec() }).collect::<Vec<_>>();
        let mut taken = 0;
        for round in 0..200 {
            be.set_chest(at, full(CHEST_SLOTS));
            let took: usize = std::thread::scope(|s| {
                let all: Vec<_> = (0..4)
                    .map(|_| {
                        s.spawn(|| {
                            // Each takes whatever is first, over and over, as clicks do.
                            let mut took = 0;
                            loop {
                                let was = be.chest(at).unwrap();
                                let Some(i) = was.iter().position(|s| *s != EMPTY) else { return took };
                                let mut now = was.clone();
                                now[i] = EMPTY.to_vec();
                                took += usize::from(be.exchange(&[at], &was, &now));
                            }
                        })
                    })
                    .collect();
                all.into_iter().map(|t| t.join().unwrap()).sum()
            });
            assert_eq!(took, CHEST_SLOTS, "round {round}");
            taken += took;
        }
        assert_eq!(taken, 200 * CHEST_SLOTS);
        // While a hopper is at work on it no click changes it.
        let (was, now) = (full(0), full(1));
        let working = be.hold(&[at]);
        assert!(!be.exchange(&[at], &was, &now));
        drop(working);
        assert!(be.exchange(&[at], &was, &now));
        assert!(!be.exchange(&[at], &was, &now), "it is not as it was any more");
    }

    #[test]
    fn signs_are_kept_in_a_file() {
        let dir = std::env::temp_dir().join(format!("titan-be-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("blockentities.json");
        let be = BlockEntities::default();
        be.create((1, 2, 3), false);
        be.edit((1, 2, 3), false, text(["a", "b", "c", "d"]));
        // A save that fails is made up for by the next.
        assert!(be.save(&dir.join("not there").join("blockentities.json")).is_err());
        be.save(&path).unwrap();
        let again = BlockEntities::load(&path);
        assert_eq!(again.get((1, 2, 3)).unwrap().back, text(["a", "b", "c", "d"]));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_sign_keeps_the_look_of_its_lines_and_what_a_click_runs() {
        let be = BlockEntities::default();
        let tag = crate::script::snbt::parse("{id:'minecraft:sign',x:1,y:2,z:3,front_text:{messages:['a',{text:'b',color:'green'},{text:'c',click_event:{action:'run_command',command:'say hi'}},{text:'d'}]}}").unwrap();
        be.take_in_from_game(std::slice::from_ref(&tag));
        let sign = be.get((1, 2, 3)).unwrap();
        assert_eq!((sign.front[0].as_str(), sign.front[3].as_str()), ("a", "d"));
        assert_eq!((sign.commands(true), sign.commands(false)), (vec!["say hi".to_owned()], Vec::new()));
        let shown = crate::nbt::read_network(&sign.nbt()).unwrap().0;
        assert_eq!(shown.get("front_text").and_then(|s| s.get("messages")).and_then(Tag::as_list).unwrap()[1].get("color").and_then(Tag::as_str), Some("green"));
        // Written over by hand, it stays green.
        assert!(be.edit((1, 2, 3), true, text(["1", "2", "3", "4"])));
        let lines = be.get((1, 2, 3)).unwrap().front;
        assert_eq!(line_tag(&lines[1]).get("text").and_then(Tag::as_str), Some("2"));
        assert_eq!(line_tag(&lines[1]).get("color").and_then(Tag::as_str), Some("green"));
        assert_eq!(lines[0], "1");
    }

    #[test]
    fn the_tag_has_both_sides_and_wax() {
        let tag = Sign { front: text(["Hi", "", "", ""]), ..Sign::default() }.nbt();
        assert_eq!(tag[0], 10);
        assert_eq!(*tag.last().unwrap(), 0);
        let hay = String::from_utf8_lossy(&tag).into_owned();
        for key in ["front_text", "back_text", "is_waxed", "messages", "has_glowing_text"] {
            assert!(hay.contains(key), "{key}");
        }
    }

    #[test]
    fn chests_keep_their_contents_across_saving_and_loading() {
        let dir = std::env::temp_dir().join(format!("titan-chests-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("blockentities.json");
        let entities = BlockEntities::default();
        entities.create_chest((1, 2, 3));
        let mut items = entities.chest((1, 2, 3)).unwrap();
        assert_eq!(items.len(), CHEST_SLOTS);
        items[4] = vec![5, 0x82, 0x01, 0, 0];
        entities.set_chest((1, 2, 3), items.clone());
        entities.save(&path).unwrap();
        let back = BlockEntities::load(&path);
        assert_eq!(back.chest((1, 2, 3)), Some(items));
        assert!(back.remove((1, 2, 3)) && back.chest((1, 2, 3)).is_none());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    fn item(name: &str) -> i32 {
        crate::drops::item_named(name).unwrap()
    }

    #[test]
    fn a_furnace_burns_fuel_and_cooks_one_item_at_a_time() {
        use crate::drops::stack_of;
        let mut f = Furnace::default();
        f.items[0] = stack_of(item("raw_iron"), 2);
        f.items[1] = stack_of(item("coal"), 1);
        let mut lit_ever = false;
        for _ in 0..199 {
            f.tick(&burns);
            lit_ever |= f.lit();
        }
        assert!(lit_ever && f.items[2] == EMPTY.to_vec(), "not done after 199 ticks");
        assert_eq!(f.items[1], EMPTY.to_vec(), "the coal was used up");
        f.tick(&burns);
        assert_eq!(f.items[2], stack_of(item("iron_ingot"), 1));
        assert_eq!(f.items[0], stack_of(item("raw_iron"), 1));
        for _ in 0..200 {
            f.tick(&burns);
        }
        assert_eq!(f.items[2], stack_of(item("iron_ingot"), 2), "the second one needs no new fuel: coal burns 1600 ticks");
        assert_eq!(f.items[0], EMPTY.to_vec());
        assert_eq!(f.used, BTreeMap::from([("iron_ingot_from_smelting_raw_iron".into(), 2)]));
    }

    #[test]
    fn a_furnace_dries_a_sponge_into_a_bucket_and_cools_bit_by_bit() {
        use crate::drops::stack_of;
        let mut f = Furnace { burn: 300, ..Default::default() };
        f.items[0] = stack_of(item("wet_sponge"), 1);
        f.items[1] = stack_of(item("bucket"), 1);
        for _ in 0..200 {
            f.tick(&burns);
        }
        assert_eq!(f.items[1], stack_of(item("water_bucket"), 1));
        // Out of fuel half way: two ticks' work is lost each tick, not all of it at once.
        let mut f = Furnace { burn: 51, ..Default::default() };
        f.items[0] = stack_of(item("raw_iron"), 1);
        for _ in 0..50 {
            f.tick(&burns);
        }
        assert_eq!((f.cook, f.burn), (50, 1));
        f.tick(&burns);
        assert_eq!(f.cook, 48);
        // Other things to cook start afresh; more of the same do not.
        let all = BlockEntities::default();
        all.furnaces().insert((1, 2, 3), f.clone());
        f.items[0] = stack_of(item("raw_iron"), 5);
        all.set_furnace_items((1, 2, 3), f.items.clone());
        assert_eq!(all.furnace((1, 2, 3)).unwrap().cook, 48);
        f.items[0] = stack_of(item("raw_gold"), 5);
        all.set_furnace_items((1, 2, 3), f.items.clone());
        assert_eq!(all.furnace((1, 2, 3)).unwrap().cook, 0);
    }

    #[test]
    fn a_furnace_without_fuel_or_with_a_full_output_does_nothing() {
        use crate::drops::stack_of;
        let mut f = Furnace::default();
        f.items[0] = stack_of(item("raw_iron"), 1);
        assert!(!f.tick(&burns) && !f.lit(), "no fuel");
        f.items[1] = stack_of(item("coal"), 1);
        f.items[2] = stack_of(item("iron_ingot"), 64);
        f.tick(&burns);
        assert!(!f.lit(), "the output is full");
        f.items[2] = stack_of(item("copper_ingot"), 1);
        f.tick(&burns);
        assert!(!f.lit(), "a different item in the output blocks it");
    }

    #[test]
    fn furnaces_are_kept_in_the_file() {
        let dir = std::env::temp_dir().join(format!("titan-furn-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("blockentities.json");
        let entities = BlockEntities::default();
        entities.create_furnace_kind((1, 2, 3), 0);
        let mut items: [Vec<u8>; 3] = std::array::from_fn(|_| EMPTY.to_vec());
        items[0] = crate::drops::stack_of(item("raw_gold"), 3);
        items[1] = crate::drops::stack_of(item("coal"), 1);
        entities.set_furnace_items((1, 2, 3), items.clone());
        for _ in 0..10 {
            entities.tick_furnaces(0, |_| true, &|_, s| burns(s));
        }
        entities.save(&path).unwrap();
        let back = BlockEntities::load(&path).furnace((1, 2, 3)).unwrap();
        assert_eq!((back.items.clone(), back.cook, back.lit()), (entities.furnace((1, 2, 3)).unwrap().items, 10, true));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn what_is_buried_is_kept_and_only_its_item_is_shown() {
        let be = BlockEntities::default();
        let read = |text: &str| crate::script::snbt::parse(text).unwrap();
        be.take_in_from_game(&[
            read("{id:'minecraft:brushable_block',x:1,y:2,z:3,LootTable:'minecraft:archaeology/desert_pyramid',LootTableSeed:7L}"),
            read("{id:'minecraft:brushable_block',x:2,y:2,z:3,item:{id:'minecraft:emerald',count:1}}"),
            read("{id:'minecraft:sculk_shrieker',x:4,y:5,z:6,warning_level:2}"),
        ]);
        let all = be.to_game((0, 0), &|pos| Some(if pos.0 < 4 { "suspicious_sand" } else { "sculk_shrieker" }));
        let field = |x: i32, key: &str| all.iter().find(|t| t.get("x").and_then(Tag::as_int) == Some(x)).and_then(|t| t.get(key)).cloned();
        assert_eq!(field(1, "LootTable"), Some(Tag::String("minecraft:archaeology/desert_pyramid".to_owned())));
        assert_eq!(field(1, "LootTableSeed"), Some(Tag::Long(7)));
        assert!(field(2, "item").is_some());
        assert_eq!(field(4, "warning_level").as_ref().and_then(Tag::as_int), Some(2));
        // A player's game is told of the item, but not which table one comes from.
        let shown = be.in_chunk((0, 0));
        let sent = |x: i32| crate::nbt::read_network(&shown.iter().find(|(p, ..)| p.0 == x).unwrap().2).unwrap().0;
        assert_eq!((sent(1), sent(4)), (Tag::Compound(Vec::new()), Tag::Compound(Vec::new())));
        assert!(sent(2).get("item").is_some());
    }

    #[test]
    fn jigsaw_and_structure_block_data_from_commands_round_trips() {
        let be = BlockEntities::default();
        let read = |text: &str| crate::script::snbt::parse(text).unwrap();
        be.take_in_from_game(&[
            read("{id:'minecraft:jigsaw',x:1,y:2,z:3,name:'minecraft:village/plains/houses',target:'minecraft:village/plains/in',pool:'minecraft:village/plains/houses',final_state:'minecraft:oak_door[hinge=left]'}"),
            read("{id:'minecraft:structure_block',x:4,y:2,z:3,name:'demo:house',pos:[I;1,2,3],size:[I;4,5,6],mode:'save',rotation:'CLOCKWISE_90',mirror:'LEFT_RIGHT',metadata:'note',ignore_entities:1b,integrity:0.5,seed:42L}"),
        ]);
        let saved = be.to_game((0, 0), &|_| None);
        let at = |x: i32| saved.iter().find(|t| t.get("x").and_then(Tag::as_int) == Some(x)).unwrap();
        let jigsaw = at(1);
        assert_eq!(jigsaw.get("id").and_then(Tag::as_str), Some("minecraft:jigsaw"));
        for (key, want) in [
            ("name", "minecraft:village/plains/houses"),
            ("target", "minecraft:village/plains/in"),
            ("pool", "minecraft:village/plains/houses"),
            ("final_state", "minecraft:oak_door[hinge=left]"),
        ] {
            assert_eq!(jigsaw.get(key).and_then(Tag::as_str), Some(want), "{key}");
        }
        let structure = at(4);
        assert_eq!(structure.get("id").and_then(Tag::as_str), Some("minecraft:structure_block"));
        assert_eq!(structure.get("name").and_then(Tag::as_str), Some("demo:house"));
        assert_eq!(structure.get("mode").and_then(Tag::as_str), Some("SAVE"));
        assert_eq!(structure.get("rotation").and_then(Tag::as_str), Some("CLOCKWISE_90"));
        assert_eq!(structure.get("mirror").and_then(Tag::as_str), Some("LEFT_RIGHT"));
        assert_eq!(structure.get("metadata").and_then(Tag::as_str), Some("note"));
        assert_eq!(structure.get("ignoreEntities").and_then(Tag::as_int), Some(1));
        assert_eq!(structure.get("seed").and_then(|s| match s { Tag::Long(n) => Some(*n), _ => None }), Some(42));
        for (key, want) in [("posX", 1), ("posY", 2), ("posZ", 3), ("sizeX", 4), ("sizeY", 5), ("sizeZ", 6)] {
            assert_eq!(structure.get(key).and_then(Tag::as_int), Some(want), "{key}");
        }
        // Both are sent in the chunk packet under their block-entity type numbers.
        let sent = be.in_chunk((0, 0));
        assert_eq!(sent.iter().find(|(p, ..)| *p == (1, 2, 3)).map(|(_, k, _)| *k), kind_number("jigsaw").map(|k| k as i32));
        assert_eq!(sent.iter().find(|(p, ..)| *p == (4, 2, 3)).map(|(_, k, _)| *k), kind_number("structure_block").map(|k| k as i32));
        let jigsaw_sent = crate::nbt::read_network(&sent.iter().find(|(p, ..)| *p == (1, 2, 3)).unwrap().2).unwrap().0;
        assert_eq!(jigsaw_sent.get("final_state").and_then(Tag::as_str), Some("minecraft:oak_door[hinge=left]"));
    }

    #[test]
    fn end_gateway_and_beacon_data_from_commands_round_trips() {
        let be = BlockEntities::default();
        let read = |text: &str| crate::script::snbt::parse(text).unwrap();
        be.take_in_from_game(&[
            read("{id:'minecraft:end_gateway',x:1,y:2,z:3,Age:7L,ExitPortal:[I;200,-40,300],ExactTeleport:1b,CreationCause:'COMMAND'}"),
            read("{id:'minecraft:beacon',x:4,y:2,z:3,Levels:4,Primary:'minecraft:swiftness',Secondary:'minecraft:regeneration'}"),
        ]);
        let saved = be.to_game((0, 0), &|p| (p.0 == 4).then_some("beacon"));
        let at = |x: i32| saved.iter().find(|t| t.get("x").and_then(Tag::as_int) == Some(x)).unwrap();
        let gateway = at(1);
        assert_eq!(gateway.get("id").and_then(Tag::as_str), Some("minecraft:end_gateway"));
        assert_eq!(gateway.get("Age").and_then(|t| match t { Tag::Long(n) => Some(*n), _ => None }), Some(7));
        assert_eq!(gateway.get("ExactTeleport").and_then(Tag::as_int), Some(1));
        assert_eq!(gateway.get("CreationCause").and_then(Tag::as_str), Some("COMMAND"));
        assert_eq!(crate::script::snbt::entries(gateway.get("exit_portal").unwrap()).iter().filter_map(Tag::as_int).collect::<Vec<_>>(), vec![200, -40, 300]);
        assert_eq!(crate::script::snbt::entries(gateway.get("ExitPortal").unwrap()).iter().filter_map(Tag::as_int).collect::<Vec<_>>(), vec![200, -40, 300]);
        let beacon = at(4);
        assert_eq!(beacon.get("id").and_then(Tag::as_str), Some("minecraft:beacon"));
        assert_eq!(beacon.get("Levels").and_then(Tag::as_int), Some(4));
        assert_eq!(beacon.get("Primary").and_then(Tag::as_str), Some("minecraft:swiftness"));
        assert_eq!(beacon.get("Secondary").and_then(Tag::as_str), Some("minecraft:regeneration"));
        // The same data is loaded back from a saved chunk.
        let again = BlockEntities::default();
        again.take_in_from_game(&saved);
        let back = again.to_game((0, 0), &|p| (p.0 == 4).then_some("beacon"));
        assert_eq!(back.iter().find(|t| t.get("x").and_then(Tag::as_int) == Some(1)).and_then(|t| t.get("CreationCause")), Some(&Tag::String("COMMAND".to_owned())));
        assert_eq!(back.iter().find(|t| t.get("x").and_then(Tag::as_int) == Some(4)).and_then(|t| t.get("Levels")), Some(&Tag::Int(4)));
    }

    #[test]
    fn command_block_data_from_game_and_commands_round_trips() {
        let be = BlockEntities::default();
        let read = |text: &str| crate::script::snbt::parse(text).unwrap();
        be.take_in_from_game(std::slice::from_ref(&read("{id:'minecraft:command_block',x:1,y:2,z:3,Command:'say hi',SuccessCount:3,TrackOutput:1b,conditional:1b,auto:1b,powered:0b,conditionMet:1b,LastExecution:99L}")));
        let c = be.command((1, 2, 3)).unwrap();
        assert_eq!((c.command.as_str(), c.success, c.track, c.conditional, c.auto, c.condition_met, c.last), ("say hi", 3, true, true, true, true, 99));
        let tag = be.to_game((0, 0), &|_| None).remove(0);
        let field = |k: &str| tag.get(k);
        assert_eq!(field("Command"), Some(&Tag::String("say hi".to_owned())));
        assert_eq!(field("SuccessCount"), Some(&Tag::Int(3)));
        assert_eq!(field("TrackOutput").and_then(Tag::as_int), Some(1));
        assert_eq!(field("conditional").and_then(Tag::as_int), Some(1));
        assert_eq!(field("auto").and_then(Tag::as_int), Some(1));
        assert_eq!(field("LastExecution"), Some(&Tag::Long(99)));
        // And it survives the file round trip.
        let dir = std::env::temp_dir().join(format!("titan-cmd-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("blockentities.json");
        be.save(&path).unwrap();
        let back = BlockEntities::load(&path).command((1, 2, 3)).unwrap();
        assert_eq!(back, c);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
