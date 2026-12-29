//! Redstone: power, the wire that carries it, the parts that make, hold and
//! change it, and the blocks it works.
//!
//! It follows the game's rules. A block that gives power gives it "weakly" to
//! the blocks round it, and some give it "strongly" to one block (a lever to
//! the block it is on, a torch to the block over it, a repeater to the block in
//! front). A whole, solid block that is strongly powered passes the power on to
//! everything beside it, except that wire does not take power back out of a
//! block another wire powered. Wire loses one step of power for each block it
//! runs, and climbs or drops a block where nothing solid is in the way.
//!
//! Work is done as blocks change: each change is noted, and once a tick the
//! redstone near every noted change is looked at again, which may change more.
//! Parts that take time (torches, repeaters, comparators, observers, buttons,
//! pressure plates, lamps going out, dispensers) are put on the world's
//! schedule, so a clock or a long line runs at the game's speed.

use std::collections::{BTreeSet, HashMap};
use std::sync::{Mutex, OnceLock};

use crate::players::frame;
use crate::state::Shared;

mod wire;

pub use wire::Heading;

type Pos = (i32, i32, i32);
type Dir = (i32, i32, i32);

const UP: Dir = (0, 1, 0);
const DOWN: Dir = (0, -1, 0);
const SIDES: [Dir; 4] = [(0, 0, -1), (1, 0, 0), (0, 0, 1), (-1, 0, 0)];
const ALL: [Dir; 6] = [(0, -1, 0), (0, 1, 0), (0, 0, -1), (0, 0, 1), (-1, 0, 0), (1, 0, 0)];
/// How many redstone parts are looked at in one tick at most; the rest wait for the next.
const UPDATES_PER_TICK: usize = 20_000;

fn add(p: Pos, d: Dir) -> Pos {
    (p.0 + d.0, p.1 + d.1, p.2 + d.2)
}

fn neg(d: Dir) -> Dir {
    (-d.0, -d.1, -d.2)
}

fn dir_of(name: &str) -> Option<Dir> {
    Some(match name {
        "north" => (0, 0, -1),
        "south" => (0, 0, 1),
        "east" => (1, 0, 0),
        "west" => (-1, 0, 0),
        "up" => UP,
        "down" => DOWN,
        _ => return None,
    })
}

pub fn side_name(d: Dir) -> &'static str {
    match d {
        (0, 0, -1) => "north",
        (0, 0, 1) => "south",
        (1, 0, 0) => "east",
        (-1, 0, 0) => "west",
        (0, 1, 0) => "up",
        _ => "down",
    }
}

thread_local! {
    /// Whether what this thread changes now is wire coming to its power, all told of elsewhere.
    static SETTLING: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

thread_local! {
    /// Whether this thread takes a piston's head away to draw it in: the piston stays.
    static DRAWING_IN: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

pub fn drawing_in() -> bool {
    DRAWING_IN.get()
}

/// Takes the head at `at` out of the way, for its piston to draw in.
fn take_in(shared: &Shared, at: Pos) {
    DRAWING_IN.set(true);
    shared.edit_unseen(&[(at, 0)]);
    DRAWING_IN.set(false);
}

/// Changes wires without the redstone round them looked at again for it.
fn settling(work: impl FnOnce()) {
    SETTLING.set(true);
    work();
    SETTLING.set(false);
}

/// What a block is to redstone.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Role {
    /// Nothing: neither part nor a block that carries power.
    None,
    /// A whole solid block: it carries strong power on.
    Conductor,
    /// A structure block or a test block: whole and solid too, but power does something to it.
    MapMaker,
    Wire,
    Torch,
    WallTorch,
    Lever,
    Button,
    Plate,
    WeightedPlate,
    RedstoneBlock,
    Repeater,
    Comparator,
    Observer,
    Daylight,
    Lamp,
    Door,
    Trapdoor,
    Gate,
    Piston,
    NoteBlock,
    Tnt,
    Dispenser,
    Dropper,
    Hopper,
    /// Crafts what its grid holds when powered.
    Crafter,
    Rail,
    /// A plain rail, which power switches where three meet.
    Track,
    /// Gives power while a minecart is on it.
    Detector,
    Bell,
    Head,
    Bulb,
    Hook,
    Tripwire,
    Target,
    Rod,
    Sensor,
    /// Gives power while its record plays; it carries strong power on, too.
    Jukebox,
    /// Gives a pulse as its page is turned.
    Lectern,
    /// Gives power by how many look into it.
    TrappedChest,
    /// Joins the powered shelves beside it.
    Shelf,
    /// Runs its command when powered.
    Command,
}

impl Role {
    fn of(blocks: &crate::world::WorldBlocks, state: u16) -> Role {
        let name = blocks.name_of(state);
        match name {
            "redstone_wire" => Role::Wire,
            "redstone_torch" => Role::Torch,
            "redstone_wall_torch" => Role::WallTorch,
            "lever" => Role::Lever,
            "redstone_block" => Role::RedstoneBlock,
            "repeater" => Role::Repeater,
            "comparator" => Role::Comparator,
            "observer" => Role::Observer,
            "daylight_detector" => Role::Daylight,
            "redstone_lamp" => Role::Lamp,
            "piston" | "sticky_piston" => Role::Piston,
            "note_block" => Role::NoteBlock,
            "tnt" => Role::Tnt,
            "jukebox" => Role::Jukebox,
            "lectern" => Role::Lectern,
            "trapped_chest" => Role::TrappedChest,
            n if crate::books::is_shelf(n) => Role::Shelf,
            "dispenser" => Role::Dispenser,
            "dropper" => Role::Dropper,
            "hopper" => Role::Hopper,
            "crafter" => Role::Crafter,
            "powered_rail" | "activator_rail" => Role::Rail,
            "detector_rail" => Role::Detector,
            "rail" => Role::Track,
            "bell" => Role::Bell,
            n if (n.ends_with("_head") || n.ends_with("_skull")) && n != "piston_head" => Role::Head,
            "light_weighted_pressure_plate" | "heavy_weighted_pressure_plate" => Role::WeightedPlate,
            _ if name.ends_with("_button") => Role::Button,
            _ if name.ends_with("_pressure_plate") => Role::Plate,
            _ if name.ends_with("_trapdoor") => Role::Trapdoor,
            _ if name.ends_with("_door") => Role::Door,
            _ if name.ends_with("_fence_gate") => Role::Gate,
            _ if name.ends_with("copper_bulb") => Role::Bulb,
            "tripwire_hook" => Role::Hook,
            "tripwire" => Role::Tripwire,
            "target" => Role::Target,
            n if n.ends_with("lightning_rod") => Role::Rod,
            n if crate::script::blocks::is_command_block(n) => Role::Command,
            "structure_block" | "test_block" => Role::MapMaker,
            "sculk_sensor" | "calibrated_sculk_sensor" => Role::Sensor,
            // Whole, solid blocks carry power; light ones like glass and glowstone do not.
            _ if blocks.dampening(state) >= 15 && !matches!(name, "piston_head" | "moving_piston") => Role::Conductor,
            _ => Role::None,
        }
    }

    /// Parts that can give power (`isSignalSource`).
    fn gives(self) -> bool {
        matches!(self, Role::Wire | Role::Torch | Role::WallTorch | Role::Lever | Role::Button | Role::Plate | Role::WeightedPlate | Role::RedstoneBlock | Role::Repeater | Role::Comparator | Role::Observer | Role::Daylight | Role::Detector | Role::Target | Role::Rod | Role::Sensor | Role::Jukebox | Role::Lectern | Role::TrappedChest | Role::Hook)
    }

    /// Parts that do something when the power round them changes.
    fn reacts(self) -> bool {
        !matches!(self, Role::None | Role::Conductor | Role::Track | Role::RedstoneBlock | Role::Lever | Role::Button | Role::Plate | Role::WeightedPlate | Role::Detector | Role::Daylight | Role::Target | Role::Rod | Role::Sensor | Role::Jukebox | Role::Lectern | Role::TrappedChest)
    }
}

/// The redstone of one world.
#[derive(Default)]
pub struct Redstone {
    /// Where blocks changed since redstone was last looked at.
    dirty: Mutex<Vec<Pos>>,
    /// Each block state's role, worked out once.
    roles: OnceLock<Vec<Role>>,
    /// Changes that cannot alter any power (water flowing, leaves, grass spreading):
    /// only observers and sculk sensors near them are told.
    quiet: Mutex<Vec<Pos>>,
    /// Which block states are plain to redstone: no part, and nothing a comparator reads.
    plain: OnceLock<Vec<bool>>,
    /// What each comparator gives out (0 to 15).
    outputs: Mutex<HashMap<Pos, u8>>,
    /// Daylight detectors, which follow the sun.
    detectors: Mutex<BTreeSet<Pos>>,
    /// Sculk sensors, which listen for vibrations.
    sensors: Mutex<BTreeSet<Pos>>,
    /// Where players and creatures were last tick, with player ids (their steps make vibrations).
    #[allow(clippy::type_complexity)]
    walkers: Mutex<Vec<(Option<uuid::Uuid>, (f64, f64, f64))>>,
    /// What each creaking heart gives a comparator, for those whose creaking is about.
    hearts: Mutex<HashMap<Pos, u8>>,
    /// The frequency of the last thing each sensor heard, which is what it gives a comparator.
    last_heard: Mutex<HashMap<Pos, u8>>,
    /// Strings cut since redstone was last looked at, and the hooks still pulled by that, until when.
    cut: Mutex<Vec<Pos>>,
    tugged: Mutex<HashMap<Pos, i64>>,
    /// Where something that gives power went since redstone was last looked at.
    ended: Mutex<Vec<Pos>>,
    /// How many have each trapped chest open.
    openers: Mutex<HashMap<Pos, u8>>,
    /// How soon each redstone torch toggled, and how long ago it did so: a torch pulsing
    /// more than eight times in sixty ticks burns out for six seconds (`RedstoneTorch`).
    toggles: Mutex<HashMap<Pos, Vec<i64>>>,
    /// Torches that burned out: when they may light again.
    burned: Mutex<HashMap<Pos, i64>>,
    /// Blocks a piston is moving, by where each is going.
    moving: Mutex<HashMap<Pos, Piece>>,
    /// Players, creatures and dropped items a piston is carrying along over its move ticks.
    carries: Mutex<Vec<Carried>>,
}

/// How long a piston takes to carry whoever stands in its way (the game's two half-block steps).
const CARRY_TICKS: i64 = 2;

/// One thing a piston is carrying along, from where it stood to where the block puts it.
#[derive(Debug, Clone, PartialEq)]
enum Rider {
    Player(String),
    Mob(i32),
    Drop(i32),
}

/// A body sliding along with a piston's moving block.
#[derive(Debug, Clone)]
struct Carried {
    who: Rider,
    from: (f64, f64, f64),
    to: (f64, f64, f64),
    since: i64,
    due: i64,
}

/// A block on its way, a piston having moved it (the game's `PistonMovingBlockEntity`): the
/// place holds `moving_piston` until it arrives, three ticks on.
#[derive(Debug, Clone)]
struct Piece {
    /// What it becomes on arriving.
    state: u16,
    /// What it becomes if it is cut short (a piston's head still coming out goes to nothing).
    cut_short: u16,
    /// The way the piston that moved it faces, and whether that piston was pushing.
    facing: Dir,
    extending: bool,
    /// The tick it set off, and the one it arrives.
    since: i64,
    due: i64,
    /// Places the move touched, told to the players afresh once it is over.
    touched: Vec<Pos>,
}

impl Redstone {
    /// How far its creaking is from a creaking heart, if it has one about
    /// (`CreakingHeartBlockEntity.computeAnalogOutputSignal`).
    pub fn creaking_off(&self, heart: Pos, far: Option<f64>) {
        let signal = far.map_or(0, |d| 15 - (d.clamp(0.0, 32.0) / 32.0 * 15.0).floor() as u8);
        let mut hearts = self.hearts.lock().unwrap_or_else(|e| e.into_inner());
        let was = if signal == 0 { hearts.remove(&heart) } else { hearts.insert(heart, signal) }.unwrap_or(0);
        drop(hearts);
        if was != signal {
            self.changed(heart);
        }
    }

    /// Someone opened a trapped chest, or shut it.
    pub fn looked_into(&self, parts: &[Pos], open: bool) {
        let mut openers = self.openers.lock().unwrap_or_else(|e| e.into_inner());
        for p in parts {
            let now = openers.entry(*p).or_default();
            *now = if open { now.saturating_add(1) } else { now.saturating_sub(1) };
            if *now == 0 {
                openers.remove(p);
            }
        }
        drop(openers);
        for p in parts {
            self.changed(*p);
        }
    }

    /// The sculk sensors at the places asked for, and how far each hears.
    pub fn listeners(&self, shared: &Shared, near: impl Fn(Pos) -> bool) -> Vec<(Pos, i32)> {
        let sensors: Vec<Pos> = self.sensors.lock().unwrap_or_else(|e| e.into_inner()).iter().copied().filter(|p| near(*p)).collect();
        let name = |p: &Pos| shared.world.block_at_resident(p.0, p.1, p.2).map(|s| shared.world.blocks().name_of(s));
        sensors.into_iter().filter_map(|p| Some((p, match name(&p)? { "sculk_sensor" => 8, "calibrated_sculk_sensor" => 16, _ => return None }))).collect()
    }

    /// A block changed at `pos`: the redstone round it is looked at again this tick.
    pub fn changed(&self, pos: Pos) {
        self.dirty.lock().unwrap_or_else(|e| e.into_inner()).push(pos);
    }

    /// A block changed at `pos` from `old` to `new`. Where both are plain to redstone in
    /// the same way (air to water, leaves to air, dirt to grass), no power can have changed,
    /// so the parts round it are not looked over; observers and sensors still notice.
    pub fn changed_from(&self, shared: &Shared, pos: Pos, old: u16, new: u16) {
        crate::overlays::neighbours(shared, pos);
        if SETTLING.get() {
            return;
        }
        let roles = self.role_table(shared);
        let plain = self.plain.get_or_init(|| {
            let blocks = shared.world.blocks();
            (0..blocks.states()).map(|s| plain_to_redstone(blocks.name_of(s as u16), roles.get(s as usize).copied().unwrap_or(Role::None))).collect()
        });
        let at = |s: u16| usize::from(s);
        if roles.get(at(old)).is_some_and(|r| r.gives()) && !roles.get(at(new)).is_some_and(|r| r.gives()) {
            self.ended.lock().unwrap_or_else(|e| e.into_inner()).push(pos);
        }
        let string = |s: u16| roles.get(at(s)) == Some(&Role::Tripwire);
        if string(old) && !string(new) && shared.world.blocks().property(old, "disarmed") != Some("true") {
            self.cut.lock().unwrap_or_else(|e| e.into_inner()).push(pos);
        }
        let quiet = plain.get(at(old)).copied().unwrap_or(false) && plain.get(at(new)).copied().unwrap_or(false) && roles.get(at(old)) == roles.get(at(new));
        if quiet {
            self.quiet.lock().unwrap_or_else(|e| e.into_inner()).push(pos);
        } else {
            // (These do something of their own accord, and are found by looking for them.)
            let blocks = shared.world.blocks();
            if matches!(blocks.name_of(new), "sculk_shrieker" | "creaking_heart") && blocks.name_of(new) != blocks.name_of(old) {
                shared.sculk.look_again(pos);
            }
            self.changed(pos);
        }
    }

    /// A block changed at `pos` from `old` to `new`: sensors hear it as a
    /// vibration, of the frequency its kind gives (placing is 13, breaking 12,
    /// and changing a block's state 11). Pure fluid movement is not heard.
    pub fn vibration_at(&self, shared: &Shared, pos: Pos, old: u16, new: u16) {
        let blocks = shared.world.blocks();
        let (from, to) = (blocks.name_of(old), blocks.name_of(new));
        if from == to || (matches!(from, "water" | "lava") && matches!(to, "water" | "lava" | "air")) || matches!(to, "water" | "lava") {
            return;
        }
        let frequency = if to == "air" || from == "air" {
            if to == "air" { 12 } else { 13 }
        } else {
            11
        };
        if self.sensors.lock().unwrap_or_else(|e| e.into_inner()).is_empty() && !crate::overlays::wanted(crate::overlays::kind::EVENTS) {
            return;
        }
        // (Not the redstone working itself, nor the land growing: only what is built or broken.)
        let view = View::new(shared);
        if !matches!(view.role(pos), Role::None | Role::Conductor | Role::Track) || crate::world::growing() {
            return;
        }
        vibration(&view, (f64::from(pos.0) + 0.5, f64::from(pos.1) + 0.5, f64::from(pos.2) + 0.5), frequency);
    }

    fn role_table(&self, shared: &Shared) -> &[Role] {
        self.roles.get_or_init(|| {
            let blocks = shared.world.blocks();
            (0..blocks.states()).map(|s| Role::of(blocks, s as u16)).collect()
        })
    }
}

/// Whether a block, with its role, can change no power by coming or going: it is no part
/// (or only a whole block carrying power on, like the one it replaces), and no comparator
/// reads it (containers, and the blocks `state_signal` knows).
fn plain_to_redstone(name: &str, role: Role) -> bool {
    const READ: [&str; 21] = ["creaking_heart", "sculk_shrieker", "command_block", "chest", "barrel", "shulker_box", "furnace", "smoker", "brewing_stand", "lectern", "jukebox", "bookshelf", "pot", "cake", "composter", "cauldron", "portal_frame", "hive", "nest", "anchor", "shelf"];
    matches!(role, Role::None | Role::Conductor) && !READ.iter().any(|r| name.contains(r))
}

/// The view of the world redstone works from.
struct View<'a> {
    shared: &'a Shared,
    roles: &'a [Role],
    /// A block to read as another state: a wire about to be placed, before it is there.
    spot: Option<(Pos, u16)>,
}

impl<'a> View<'a> {
    fn new(shared: &'a Shared) -> Self {
        Self { shared, roles: shared.redstone.role_table(shared), spot: None }
    }

    fn state(&self, p: Pos) -> Option<u16> {
        if let Some((_, state)) = self.spot.filter(|(at, _)| *at == p) {
            return Some(state);
        }
        self.shared.world.block_at_resident(p.0, p.1, p.2)
    }

    fn role(&self, p: Pos) -> Role {
        self.state(p).map_or(Role::None, |s| self.roles.get(usize::from(s)).copied().unwrap_or(Role::None))
    }

    fn prop(&self, p: Pos, key: &str) -> Option<&'static str> {
        self.state(p).and_then(|s| self.shared.world.blocks().property(s, key))
    }

    fn is(&self, p: Pos, key: &str, value: &str) -> bool {
        self.prop(p, key) == Some(value)
    }

    fn conductor(&self, p: Pos) -> bool {
        matches!(self.role(p), Role::Conductor | Role::Jukebox | Role::Command | Role::MapMaker)
    }

    fn set(&self, p: Pos, changes: &[(&str, &str)]) -> bool {
        let Some(state) = self.state(p) else { return false };
        let next = self.shared.world.blocks().changed(state, changes);
        next != state && self.shared.edit_block(p, next).unwrap_or(false)
    }

    fn facing(&self, p: Pos) -> Option<Dir> {
        self.prop(p, "facing").and_then(dir_of)
    }

    fn wire_power(&self, p: Pos) -> u8 {
        if self.role(p) == Role::Wire { self.prop(p, "power").and_then(|v| v.parse().ok()).unwrap_or(0) } else { 0 }
    }

    /// The block a lever, button or torch hangs on, as a step from it.
    fn attached(&self, p: Pos) -> Option<Dir> {
        match self.role(p) {
            Role::Torch | Role::Wire | Role::Plate | Role::WeightedPlate => Some(DOWN),
            Role::WallTorch => self.facing(p).map(neg),
            Role::Hook => self.facing(p).map(neg),
            Role::Lever | Role::Button => match self.prop(p, "face") {
                Some("floor") => Some(DOWN),
                Some("ceiling") => Some(UP),
                _ => self.facing(p).map(neg),
            },
            _ => None,
        }
    }

    /// The power the block at `p` gives the block a step `toward` from it.
    /// `direct` asks for strong power only; with `wires` off, wire gives none
    /// (how wire reads the blocks round it).
    fn signal(&self, p: Pos, toward: Dir, direct: bool, wires: bool) -> u8 {
        let on = |v: bool| if v { 15 } else { 0 };
        match self.role(p) {
            Role::RedstoneBlock => on(!direct),
            Role::Lever | Role::Button | Role::Hook => on(self.is(p, "powered", "true") && (!direct || self.attached(p) == Some(toward))),
            Role::Lectern => on(self.is(p, "powered", "true") && (!direct || toward == DOWN)),
            Role::TrappedChest => {
                let looking = self.shared.redstone.openers.lock().unwrap_or_else(|e| e.into_inner()).get(&p).copied().unwrap_or(0).min(15);
                if !direct || toward == DOWN { looking } else { 0 }
            }
            Role::Target => {
                if direct { 0 } else { self.prop(p, "power").and_then(|v| v.parse().ok()).unwrap_or(0) }
            }
            Role::Rod => on(self.is(p, "powered", "true") && (!direct || self.facing(p) == Some(neg(toward)))),
            Role::Sensor => {
                let power = self.prop(p, "power").and_then(|v| v.parse().ok()).unwrap_or(0);
                if !direct || toward == DOWN { power } else { 0 }
            }
            Role::Torch | Role::WallTorch => {
                let lit = self.is(p, "lit", "true");
                if direct { on(lit && toward == UP) } else { on(lit && self.attached(p) != Some(toward)) }
            }
            Role::Plate | Role::Detector => on(self.is(p, "powered", "true") && (!direct || toward == DOWN)),
            Role::WeightedPlate => {
                let power = self.prop(p, "power").and_then(|v| v.parse().ok()).unwrap_or(0);
                if !direct || toward == DOWN { power } else { 0 }
            }
            Role::Daylight => {
                if direct { 0 } else { self.prop(p, "power").and_then(|v| v.parse().ok()).unwrap_or(0) }
            }
            Role::Repeater => on(self.is(p, "powered", "true") && self.facing(p).map(neg) == Some(toward)),
            Role::Comparator => {
                if self.facing(p).map(neg) == Some(toward) {
                    self.shared.redstone.outputs.lock().unwrap_or_else(|e| e.into_inner()).get(&p).copied().unwrap_or(if self.is(p, "powered", "true") { 15 } else { 0 })
                } else {
                    0
                }
            }
            Role::Observer => on(self.is(p, "powered", "true") && self.facing(p).map(neg) == Some(toward)),
            Role::Wire if wires => {
                let power = self.wire_power(p);
                if toward == DOWN {
                    power
                } else if toward == UP {
                    0
                } else if self.prop(p, side_name(toward)).is_some_and(|v| v != "none") {
                    power
                } else {
                    0
                }
            }
            _ => 0,
        }
    }

    /// The strong power a solid block at `p` holds.
    fn strong_into(&self, p: Pos, wires: bool) -> u8 {
        ALL.iter().map(|&d| self.signal(add(p, d), neg(d), true, wires)).max().unwrap_or(0)
    }

    /// The power reaching `p` from the block a step `d` from it.
    fn power_from(&self, p: Pos, d: Dir, wires: bool) -> u8 {
        let q = add(p, d);
        if self.role(q) == Role::Jukebox && crate::blockuse::playing(self.shared, q) || self.role(q) == Role::MapMaker && crate::mapmaker::gives_power(self.shared, q) {
            15
        } else if self.conductor(q) {
            self.strong_into(q, wires)
        } else { self.signal(q, neg(d), false, wires) }
    }

    /// The most power reaching `p` from any side.
    fn input(&self, p: Pos) -> u8 {
        ALL.iter().map(|&d| self.power_from(p, d, true)).max().unwrap_or(0)
    }

    /// What a repeater or comparator gets from behind it.
    fn back_input(&self, p: Pos) -> u8 {
        let Some(back) = self.facing(p) else { return 0 };
        self.power_from(p, back, true).max(self.wire_power(add(p, back)))
    }

    /// What a repeater or comparator gets from its sides: wire, redstone blocks,
    /// repeaters and comparators; a repeater's lock (`diodes_only`) takes only
    /// the diodes (`DiodeBlock.getAlternateSignal` with `sideInputDiodesOnly`).
    fn side_input(&self, p: Pos, diodes_only: bool) -> u8 {
        let Some(back) = self.facing(p) else { return 0 };
        let sides = [(back.2, 0, -back.0), (-back.2, 0, back.0)];
        sides
            .iter()
            .map(|&d| {
                let q = add(p, d);
                match self.role(q) {
                    Role::Wire if !diodes_only => self.wire_power(q),
                    Role::RedstoneBlock if !diodes_only => 15,
                    Role::Repeater | Role::Comparator => self.signal(q, neg(d), false, true),
                    _ => 0,
                }
            })
            .max()
            .unwrap_or(0)
    }

    /// Whether wire would join up with the block at `q`, a step `d` from it.
    fn joins(&self, q: Pos, d: Dir) -> bool {
        match self.role(q) {
            Role::Wire | Role::RedstoneBlock | Role::Lever | Role::Button | Role::Torch | Role::WallTorch | Role::Plate | Role::WeightedPlate | Role::Daylight | Role::Comparator => true,
            Role::Repeater => self.facing(q).is_some_and(|f| f == d || f == neg(d)),
            Role::Observer => self.facing(q) == Some(d),
            _ => self.state(q).is_some_and(|s| matches!(self.shared.world.blocks().name_of(s), "target" | "trapped_chest" | "lectern" | "jukebox")),
        }
    }

    /// The power and the shape wire at `p` should have.
    fn wire_wanted(&self, p: Pos) -> (u8, [&'static str; 4]) {
        let above_open = !self.conductor(add(p, UP));
        let mut from_wire = 0u8;
        let mut from_blocks = 0u8;
        for &d in &ALL {
            from_blocks = from_blocks.max(self.power_from(p, d, false));
        }
        let mut shape = ["none"; 4];
        for (i, &d) in SIDES.iter().enumerate() {
            let q = add(p, d);
            from_wire = from_wire.max(self.wire_power(q));
            if self.conductor(q) {
                if above_open {
                    from_wire = from_wire.max(self.wire_power(add(q, UP)));
                }
            } else {
                from_wire = from_wire.max(self.wire_power(add(q, DOWN)));
            }
            let climbs = above_open && self.role(add(q, UP)) == Role::Wire;
            shape[i] = if climbs && self.conductor(q) {
                "up"
            } else if climbs || self.joins(q, d) || (!self.conductor(q) && self.role(add(q, DOWN)) == Role::Wire) {
                "side"
            } else {
                "none"
            };
        }
        let was_dot = SIDES.iter().all(|&d| self.is(p, side_name(d), "none"));
        let now_dot = shape.iter().all(|s| *s == "none");
        if !(was_dot && now_dot) {
            // A lone line runs on past its end; a wire joined to nothing is a cross.
            let (n, e, s, w) = (shape[0] != "none", shape[1] != "none", shape[2] != "none", shape[3] != "none");
            let (ns_empty, ew_empty) = (!n && !s, !e && !w);
            if !w && ns_empty {
                shape[3] = "side";
            }
            if !e && ns_empty {
                shape[1] = "side";
            }
            if !n && ew_empty {
                shape[0] = "side";
            }
            if !s && ew_empty {
                shape[2] = "side";
            }
        }
        (from_blocks.max(from_wire.saturating_sub(1)), shape)
    }
}

/// Redstone wire at `p` as it should be the moment it is placed: its power and its shape taken
/// from what is already beside it, so the client is never shown a cross that the first redstone
/// tick then takes away (which flickers).
pub fn placed(shared: &Shared, p: Pos, state: u16) -> u16 {
    let view = View { shared, roles: shared.redstone.role_table(shared), spot: Some((p, state)) };
    let (power, shape) = view.wire_wanted(p);
    let power = power.to_string();
    shared.world.blocks().changed(state, &[("power", &power), ("north", shape[0]), ("east", shape[1]), ("south", shape[2]), ("west", shape[3])])
}

/// Looks at the redstone round every block changed since the last tick.
pub fn tick(shared: &Shared, ticks: i64) {
    step_carries(shared, ticks);
    arrivals(shared, ticks);
    let view = View::new(shared);
    // Changes no power can come of: only what watches or listens near them notices.
    let quiet = std::mem::take(&mut *shared.redstone.quiet.lock().unwrap_or_else(|e| e.into_inner()));
    for pos in quiet {
        observed(&view, pos);
    }
    let cut = std::mem::take(&mut *shared.redstone.cut.lock().unwrap_or_else(|e| e.into_inner()));
    for pos in cut {
        tug(&view, pos, ticks);
    }
    let mut done = 0;
    let new_wire = shared.rules.new_wire();
    loop {
        let batch: Vec<Pos> = std::mem::take(&mut *shared.redstone.dirty.lock().unwrap_or_else(|e| e.into_inner()));
        if batch.is_empty() {
            break;
        }
        let mut seen = std::collections::HashSet::new();
        let ended = std::mem::take(&mut *shared.redstone.ended.lock().unwrap_or_else(|e| e.into_inner()));
        for (i, &pos) in batch.iter().enumerate() {
            if done >= UPDATES_PER_TICK {
                // Too much for one tick: the rest wait for the next.
                shared.redstone.dirty.lock().unwrap_or_else(|e| e.into_inner()).extend_from_slice(&batch[i..]);
                return;
            }
            observed(&view, pos);
            // Everything within two steps may be powered through what changed.
            for dx in -2i32..=2 {
                for dy in -2i32..=2 {
                    for dz in -2i32..=2 {
                        if dx.abs() + dy.abs() + dz.abs() > 2 {
                            continue;
                        }
                        let p = (pos.0 + dx, pos.1 + dy, pos.2 + dz);
                        let role = view.role(p);
                        if role == Role::Daylight {
                            note_detector(shared, p);
                        }
                        if role == Role::Sensor {
                            shared.redstone.sensors.lock().unwrap_or_else(|e| e.into_inner()).insert(p);
                        }
                        if role == Role::Track && (view.role(pos).gives() || ended.contains(&pos)) {
                            crate::fitting::switched(shared, p);
                        }
                        if role.reacts() && seen.insert(p) {
                            update(&view, p);
                            if role == Role::Wire && new_wire {
                                done += wire::run(&view, p, Heading::of(&view, pos, p));
                            }
                            done += 1;
                        }
                    }
                }
            }
        }
    }
    if ticks % 20 == 0 {
        daylight(&view);
    }
    plates(&view, ticks);
}

/// An observer watching the block at `pos` sees it change, and a note block over or under it
/// has another instrument.
fn observed(view: &View<'_>, pos: Pos) {
    for note in [add(pos, UP), add(pos, DOWN)] {
        if view.role(note) == Role::NoteBlock {
            view.set(note, &[("instrument", instrument_at(view, note))]);
        }
    }
    for &d in &ALL {
        let o = add(pos, d);
        if view.role(o) == Role::Observer && view.facing(o) == Some(neg(d)) && !view.is(o, "powered", "true") {
            view.shared.schedule(2, o);
        }
    }
}

/// A part's surroundings changed: it does what it should now.
fn update(v: &View<'_>, p: Pos) {
    let shared = v.shared;
    match v.role(p) {
        Role::Command => crate::script::blocks::power(shared, p, v.input(p) > 0),
        Role::MapMaker => crate::mapmaker::power(shared, p, v.input(p) > 0),
        Role::Wire => {
            let (mut power, shape) = v.wire_wanted(p);
            if shared.rules.new_wire() {
                // (Its power is worked out with the rest of the run's.)
                power = v.wire_power(p);
            }
            let power = power.to_string();
            v.set(p, &[("power", &power), ("north", shape[0]), ("east", shape[1]), ("south", shape[2]), ("west", shape[3])]);
        }
        Role::Torch | Role::WallTorch => {
            // A burned-out torch stays dark, whatever its signal, until its time is up.
            let dark = shared.redstone.burned.lock().unwrap_or_else(|e| e.into_inner()).get(&p).is_some_and(|until| *until > shared.world_ticks());
            let Some(at) = v.attached(p) else { return };
            let off = v.power_from(p, at, true) > 0;
            if !dark && off == v.is(p, "lit", "true") {
                shared.schedule(2, p);
            }
        }
        Role::Repeater => {
            let locked = v.side_input(p, true) > 0;
            v.set(p, &[("locked", if locked { "true" } else { "false" })]);
            if !locked && (v.back_input(p) > 0) != v.is(p, "powered", "true") {
                let delay: i64 = v.prop(p, "delay").and_then(|d| d.parse().ok()).unwrap_or(1);
                shared.schedule(delay * 2, p);
            }
        }
        Role::Comparator => {
            let wanted = comparator_output(v, p);
            let now = shared.redstone.outputs.lock().unwrap_or_else(|e| e.into_inner()).get(&p).copied().unwrap_or(0);
            if wanted != now || (wanted > 0) != v.is(p, "powered", "true") {
                shared.schedule(2, p);
            }
        }
        Role::Lamp => {
            let powered = v.input(p) > 0;
            if powered && !v.is(p, "lit", "true") {
                v.set(p, &[("lit", "true")]);
            } else if !powered && v.is(p, "lit", "true") {
                shared.schedule(4, p);
            }
        }
        Role::Door => {
            let other = if v.is(p, "half", "lower") { add(p, UP) } else { add(p, DOWN) };
            let powered = v.input(p) > 0 || v.input(other) > 0;
            if powered != v.is(p, "powered", "true") {
                let open = if powered { "true" } else { "false" };
                let was_open = v.is(p, "open", "true");
                v.set(p, &[("powered", open), ("open", open)]);
                v.set(other, &[("powered", open), ("open", open)]);
                if was_open != powered {
                    door_sound(v, p, powered);
                }
            }
        }
        Role::Trapdoor | Role::Gate => {
            let powered = v.input(p) > 0;
            if powered != v.is(p, "powered", "true") {
                let open = if powered { "true" } else { "false" };
                let was_open = v.is(p, "open", "true");
                v.set(p, &[("powered", open), ("open", open)]);
                if was_open != powered {
                    door_sound(v, p, powered);
                }
            }
        }
        Role::NoteBlock => {
            let instrument = instrument_at(v, p);
            v.set(p, &[("instrument", instrument)]);
            let powered = v.input(p) > 0;
            if powered != v.is(p, "powered", "true") {
                v.set(p, &[("powered", if powered { "true" } else { "false" })]);
                if powered {
                    play_note(shared, p);
                }
            }
        }
        Role::Tnt => {
            if shared.rules.on(crate::gamerules::rule::TNT_EXPLODES) && v.input(p) > 0 && shared.edit_block(p, 0).unwrap_or(false) {
                crate::explosion::prime_by(shared, p, 80, 0, Some("redstone"));
            }
        }
        Role::Piston => {
            let powered = piston_powered(v, p);
            let extended = v.is(p, "extended", "true");
            if powered && !extended {
                extend(v, p);
            } else if !powered && extended {
                retract(v, p);
            }
        }
        Role::Dispenser | Role::Dropper => {
            let powered = v.input(p) > 0 || v.input(add(p, UP)) > 0;
            let triggered = v.is(p, "triggered", "true");
            if powered && !triggered {
                v.set(p, &[("triggered", "true")]);
                shared.schedule(4, p);
            } else if !powered && triggered {
                v.set(p, &[("triggered", "false")]);
            }
        }
        Role::Crafter => {
            let powered = v.input(p) > 0;
            let triggered = v.is(p, "triggered", "true");
            if powered && !triggered {
                v.set(p, &[("triggered", "true")]);
                shared.schedule(4, p);
            } else if !powered && triggered {
                v.set(p, &[("triggered", "false")]);
            }
        }
        Role::Hopper => {
            let enabled = v.input(p) == 0;
            v.set(p, &[("enabled", if enabled { "true" } else { "false" })]);
        }
        Role::Rail => {
            let powered = v.input(p) > 0 || rail_fed(v, p);
            v.set(p, &[("powered", if powered { "true" } else { "false" })]);
        }
        Role::Bell => {
            let powered = v.input(p) > 0;
            if powered != v.is(p, "powered", "true") {
                v.set(p, &[("powered", if powered { "true" } else { "false" })]);
                if powered {
                    let face = match v.prop(p, "facing") { Some("south") => 3, Some("west") => 4, Some("east") => 5, _ => 2 };
                    shared.mobs.ring_bell(shared, p, face);
                }
            }
        }
        // A dragon's or a piglin's head moves its jaw or ears for as long as it is powered.
        Role::Head => {
            let powered = v.input(p) > 0;
            if powered != v.is(p, "powered", "true") {
                v.set(p, &[("powered", if powered { "true" } else { "false" })]);
            }
        }
        Role::Bulb => {
            let powered = v.input(p) > 0;
            if powered != v.is(p, "powered", "true") {
                // Each time it is switched on it toggles.
                let lit = if powered { !v.is(p, "lit", "true") } else { v.is(p, "lit", "true") };
                v.set(p, &[("powered", if powered { "true" } else { "false" }), ("lit", if lit { "true" } else { "false" })]);
                if powered {
                    sound(shared, if lit { "block.copper_bulb.turn_on" } else { "block.copper_bulb.turn_off" }, p, 1.0, 1.0);
                }
            }
        }
        Role::Hook => hook_update(v, p),
        Role::Shelf => crate::books::power_shelf(shared, p, v.input(p) > 0),
        Role::Tripwire => {
            // A string joins the strings and hooks beside it.
            let joins = |d: Dir| {
                let q = add(p, d);
                v.role(q) == Role::Tripwire || (v.role(q) == Role::Hook && v.facing(q) == Some(neg(d)))
            };
            let side = |d: Dir| if joins(d) { "true" } else { "false" };
            v.set(p, &[("north", side((0, 0, -1))), ("south", side((0, 0, 1))), ("east", side((1, 0, 0))), ("west", side((-1, 0, 0)))]);
        }
        Role::Observer => {}
        _ => {}
    }
}

/// A tripwire hook: hooked up (with string all the way to a hook facing it,
/// at most forty blocks off) and pulled (if any of the string is stepped on).
fn hook_update(v: &View<'_>, p: Pos) {
    let Some(face) = v.facing(p) else { return };
    if v.shared.redstone.tugged.lock().unwrap_or_else(|e| e.into_inner()).get(&p).is_some_and(|until| *until > v.shared.world_ticks()) {
        return;
    }
    let mut line = Vec::new();
    let mut other = None;
    for i in 1..=41 {
        let q = (p.0 + face.0 * i, p.1, p.2 + face.2 * i);
        match v.role(q) {
            Role::Tripwire => line.push(q),
            Role::Hook if v.facing(q) == Some(neg(face)) && i > 1 => {
                other = Some(q);
                break;
            }
            _ => break,
        }
    }
    let attached = other.is_some();
    let pulled = attached && line.iter().any(|q| v.is(*q, "powered", "true") && !v.is(*q, "disarmed", "true"));
    let flag = |b: bool| if b { "true" } else { "false" };
    let (was, joined) = (v.is(p, "powered", "true"), v.is(p, "attached", "true"));
    for hook in std::iter::once(p).chain(other) {
        v.set(hook, &[("attached", flag(attached)), ("powered", flag(pulled))]);
    }
    for q in &line {
        v.set(*q, &[("attached", flag(attached))]);
    }
    if was != pulled {
        sound(v.shared, if pulled { "block.tripwire.click_on" } else { "block.tripwire.click_off" }, p, 0.4, if pulled { 0.6 } else { 0.5 });
    } else if joined != attached {
        let pitch = if attached { 0.7 } else { 1.2 / (v.shared.drops.roll() as f32 * 0.2 + 0.9) };
        sound(v.shared, if attached { "block.tripwire.attach" } else { "block.tripwire.detach" }, p, 0.4, pitch);
    }
}

/// A string that is cut pulls the hooks it was between, for half a second (but not if it was
/// cut with shears, which disarms it first: `TripWireBlock.updateSource`).
fn tug(v: &View<'_>, cut: Pos, ticks: i64) {
    let end = |d: Dir| {
        for i in 1..=41 {
            let q = (cut.0 + d.0 * i, cut.1, cut.2 + d.2 * i);
            match v.role(q) {
                Role::Tripwire => continue,
                Role::Hook if v.facing(q) == Some(neg(d)) => return Some((q, i)),
                _ => return None,
            }
        }
        None
    };
    for d in [(1, 0, 0), (0, 0, 1)] {
        let (Some((one, a)), Some((other, b))) = (end(d), end(neg(d))) else { continue };
        if a + b > 41 {
            continue;
        }
        for hook in [one, other] {
            let was = v.is(hook, "powered", "true");
            v.shared.redstone.tugged.lock().unwrap_or_else(|e| e.into_inner()).insert(hook, ticks + 10);
            v.set(hook, &[("attached", "true"), ("powered", "true")]);
            v.shared.schedule(10, hook);
            if !was {
                sound(v.shared, "block.tripwire.click_on", hook, 0.4, 0.6);
            }
        }
    }
}

/// Hooks joined to the string at `p`, so they can look again.
fn hooks_of(v: &View<'_>, p: Pos) -> Vec<Pos> {
    let mut out = Vec::new();
    for d in SIDES {
        for i in 1..=41 {
            let q = (p.0 + d.0 * i, p.1, p.2 + d.2 * i);
            match v.role(q) {
                Role::Tripwire => continue,
                Role::Hook if v.facing(q) == Some(neg(d)) => out.push(q),
                _ => {}
            }
            break;
        }
    }
    out
}

/// A sculk sensor found where the world was made (an ancient city's), to listen from now on.
pub fn add_sensor(shared: &Shared, pos: Pos) {
    shared.redstone.sensors.lock().unwrap_or_else(|e| e.into_inner()).insert(pos);
}

/// Something moved or changed at `at`: sculk sensors within reach that are
/// listening go off, stronger the nearer (`SculkSensorBlock`). What made it
/// decides the vibration's frequency: a block placed or broken is 13 or 12, a
/// player or creature stepping is 1, one taking a hit is 7, and a container
/// or door opening is 10, closing 9. A calibrated sensor powered on its
/// amethyst side hears only the vibration whose frequency matches that
/// signal's strength, as in the game.
fn vibration(v: &View<'_>, at: (f64, f64, f64), frequency: u8) {
    crate::overlays::heard(v.shared, at, frequency);
    if v.shared.redstone.sensors.lock().unwrap_or_else(|e| e.into_inner()).is_empty() {
        return;
    }
    let sensors: Vec<Pos> = v.shared.redstone.sensors.lock().unwrap_or_else(|e| e.into_inner()).iter().copied().collect();
    let blocks = v.shared.world.blocks();
    let tagged = |p: Pos, tag: &str| v.state(p).is_some_and(|s| crate::script::packs::in_tag("block", tag, blocks.name_of(s)));
    // What happens on wool or a carpet makes no sound a sensor hears.
    let source = (at.0.floor() as i32, at.1.floor() as i32, at.2.floor() as i32);
    if tagged(source, "dampens_vibrations") || tagged((source.0, (at.1 - 0.2).floor() as i32, source.2), "dampens_vibrations") {
        return;
    }
    for s in sensors {
        let calibrated = v.state(s).is_some_and(|st| blocks.name_of(st) == "calibrated_sculk_sensor");
        // A calibrated sensor hears twice as far, and waits half as long.
        let reach = if calibrated { 16.0 } else { 8.0 };
        let distance = ((f64::from(s.0) + 0.5 - at.0).powi(2) + (f64::from(s.1) + 0.5 - at.1).powi(2) + (f64::from(s.2) + 0.5 - at.2).powi(2)).sqrt();
        if !(0.5..=reach).contains(&distance) {
            continue;
        }
        if v.role(s) != Role::Sensor {
            v.shared.redstone.sensors.lock().unwrap_or_else(|e| e.into_inner()).remove(&s);
            continue;
        }
        if !v.is(s, "sculk_sensor_phase", "inactive") {
            continue;
        }
        // A calibrated sensor powered on its amethyst side hears only the
        // vibration whose frequency matches that signal's strength; with no
        // power on that side it hears everything.
        if calibrated && let Some(facing) = v.facing(s) {
            let wanted = v.power_from(s, facing, true);
            if wanted > 0 && wanted != frequency {
                continue;
            }
        }
        // Wool anywhere on the way between the two stops it.
        let to = (f64::from(s.0) + 0.5, f64::from(s.1) + 0.5, f64::from(s.2) + 0.5);
        let steps = (distance * 4.0).ceil() as i32;
        let muffled = (1..steps).any(|i| {
            let t = f64::from(i) / f64::from(steps);
            let p = ((at.0 + (to.0 - at.0) * t).floor() as i32, (at.1 + (to.1 - at.1) * t).floor() as i32, (at.2 + (to.2 - at.2) * t).floor() as i32);
            p != s && tagged(p, "occludes_vibration_signals")
        });
        if muffled {
            continue;
        }
        let power = (15 - (distance / reach * 15.0).floor() as i32).max(1);
        v.shared.redstone.last_heard.lock().unwrap_or_else(|e| e.into_inner()).insert(s, frequency);
        v.set(s, &[("sculk_sensor_phase", "active"), ("power", &power.to_string())]);
        sound(v.shared, "block.sculk_sensor.clicking", s, 1.0, 1.0);
        v.shared.sculk.heard(s);
        v.shared.schedule(if calibrated { 10 } else { 30 }, s);
    }
}

/// An arrow (or other shot) struck the block at `cell`, at `hit`: a target
/// gives a signal by how near the middle of its face it was hit (`TargetBlock`).
/// Returns the signal it gives (0 if it is no target).
pub fn hit_target(shared: &Shared, cell: Pos, hit: (f64, f64, f64)) -> i32 {
    let v = View::new(shared);
    if v.role(cell) != Role::Target {
        return 0;
    }
    let rel = (hit.0 - f64::from(cell.0) - 0.5, hit.1 - f64::from(cell.1) - 0.5, hit.2 - f64::from(cell.2) - 0.5);
    // The axis it came in on is the one it got furthest along; the other two say how far off the middle.
    let (ax, ay, az) = (rel.0.abs(), rel.1.abs(), rel.2.abs());
    let off = if ax >= ay && ax >= az { ay.max(az) } else if ay >= az { ax.max(az) } else { ax.max(ay) };
    let power = ((15.0 * ((0.5 - off) / 0.5).clamp(0.0, 1.0)).ceil() as i32).clamp(1, 15);
    v.set(cell, &[("power", &power.to_string())]);
    shared.schedule(20, cell);
    power
}

/// Redstone ore that is struck, clicked or stepped on glows, till it is its turn to grow (which puts it out).
pub fn lit_ore(shared: &Shared, p: Pos) {
    let blocks = shared.world.blocks();
    let Some(state) = shared.world.block_at_resident(p.0, p.1, p.2) else { return };
    if !matches!(blocks.name_of(state), "redstone_ore" | "deepslate_redstone_ore") || blocks.property(state, "lit") == Some("true") {
        return;
    }
    let lit = blocks.changed(state, &[("lit", "true")]);
    let _ = shared.edit_block(p, lit);
}

/// A part whose time came (from the world's schedule). Returns whether `pos`
/// was a redstone part.
pub fn scheduled(shared: &Shared, p: Pos) -> bool {
    let v = View::new(shared);
    // A torch that has burned out lies dark until its time is up.
    let now = shared.world_ticks();
    let dark_until = {
        let mut burned = shared.redstone.burned.lock().unwrap_or_else(|e| e.into_inner());
        match burned.get(&p).copied() {
            Some(until) if until > now => Some(until),
            Some(_) => {
                burned.remove(&p);
                shared.redstone.toggles.lock().unwrap_or_else(|e| e.into_inner()).remove(&p);
                None
            }
            None => None,
        }
    };
    if let Some(until) = dark_until {
        v.set(p, &[("lit", "false")]);
        shared.schedule(until - now, p);
        return true;
    }
    match v.role(p) {
        Role::Torch | Role::WallTorch => {
            if let Some(at) = v.attached(p) {
                let lit = v.power_from(p, at, true) == 0;
                // More than eight toggles within sixty ticks burns the torch out for six seconds
                // (`RedstoneTorch`): it goes dark and stays so until its time is up.
                let toggled = lit != v.is(p, "lit", "true");
                let mut toggles = shared.redstone.toggles.lock().unwrap_or_else(|e| e.into_inner());
                let list = toggles.entry(p).or_default();
                list.retain(|t| now - *t < 60);
                if toggled {
                    list.push(now);
                }
                if list.len() > 8 {
                    list.clear();
                    drop(toggles);
                    let until = now + 160;
                    shared.redstone.burned.lock().unwrap_or_else(|e| e.into_inner()).insert(p, until);
                    v.set(p, &[("lit", "false")]);
                    shared.schedule(until - now, p);
                    return true;
                }
                drop(toggles);
                v.set(p, &[("lit", if lit { "true" } else { "false" })]);
            }
        }
        Role::Repeater => {
            if !v.is(p, "locked", "true") {
                let powered = v.back_input(p) > 0;
                v.set(p, &[("powered", if powered { "true" } else { "false" })]);
                // A pulse shorter than the delay still comes out whole.
                if powered && v.back_input(p) == 0 {
                    let delay: i64 = v.prop(p, "delay").and_then(|d| d.parse().ok()).unwrap_or(1);
                    shared.schedule(delay * 2, p);
                }
            }
        }
        Role::Comparator => {
            let out = comparator_output(&v, p);
            let before = shared.redstone.outputs.lock().unwrap_or_else(|e| e.into_inner()).insert(p, out).unwrap_or(0);
            let flipped = v.set(p, &[("powered", if out > 0 { "true" } else { "false" })]);
            if before != out && !flipped {
                // Only its strength changed: what it feeds is told all the same.
                shared.redstone.changed(p);
            }
        }
        Role::Lamp => {
            if v.input(p) == 0 {
                v.set(p, &[("lit", "false")]);
            }
        }
        Role::Rod => {
            v.set(p, &[("powered", "false")]);
        }
        Role::Button => {
            if v.is(p, "powered", "true") {
                // (An arrow still in a wooden one holds it.)
                if standing_on(&v, p) > 0 {
                    shared.schedule(30, p);
                    return true;
                }
                v.set(p, &[("powered", "false")]);
                pressed_sound(shared, v.state(p).map_or("", |s| shared.world.blocks().name_of(s)), p, false);
            }
        }
        Role::Observer => {
            if v.is(p, "powered", "true") {
                v.set(p, &[("powered", "false")]);
            } else {
                v.set(p, &[("powered", "true")]);
                shared.schedule(2, p);
            }
        }
        Role::Plate | Role::WeightedPlate => {
            let weight = standing_on(&v, p);
            set_plate(&v, p, weight);
            if weight > 0 {
                shared.schedule(if v.role(p) == Role::WeightedPlate { 10 } else { 20 }, p);
            }
        }
        Role::Detector => press_rail(&v, p),
        Role::Lectern => {
            v.set(p, &[("powered", "false")]);
        }
        Role::Dispenser | Role::Dropper => dispense(&v, p),
        Role::Crafter => {
            if v.is(p, "crafting", "true") {
                v.set(p, &[("crafting", "false")]);
            } else {
                craft(&v, p);
            }
        }
        Role::Tripwire => {
            // Still stepped on: it stays down.
            let on = standing_on(&v, p) > 0;
            v.set(p, &[("powered", if on { "true" } else { "false" })]);
            if on {
                shared.schedule(10, p);
            }
            for hook in hooks_of(&v, p) {
                hook_update(&v, hook);
            }
        }
        // The pull of a string that was cut is over.
        Role::Hook => {
            shared.redstone.tugged.lock().unwrap_or_else(|e| e.into_inner()).remove(&p);
            hook_update(&v, p);
        }
        Role::Target => {
            v.set(p, &[("power", "0")]);
        }
        Role::Sensor => {
            if v.is(p, "sculk_sensor_phase", "active") {
                v.set(p, &[("sculk_sensor_phase", "cooldown"), ("power", "0")]);
                shared.schedule(10, p);
            } else {
                v.set(p, &[("sculk_sensor_phase", "inactive")]);
            }
        }
        _ => return false,
    }
    true
}

/// The comparator's output: what comes in from behind (a container's fill
/// counts), against the strongest side.
fn comparator_output(v: &View<'_>, p: Pos) -> u8 {
    let Some(back) = v.facing(p) else { return 0 };
    let behind = add(p, back);
    let mut input = v.back_input(p);
    let shelf = |q: Pos| v.role(q) == Role::Shelf && v.facing(q) != Some(back);
    if shelf(behind) {
        // (A shelf is read from behind only.)
    } else if let Some(fill) = container_signal(v, behind) {
        // The container's fill and the weak redstone power on it from beside it
        // are both inputs: the strongest of them wins, as in the game.
        input = input.max(fill).max(v.strong_into(behind, true));
    } else if v.conductor(behind) && input < 15 {
        // A container behind the block, or an item frame hung on its far side.
        if let Some(fill) = container_signal(v, add(behind, back)).max(v.shared.props.signal(behind, back)) {
            input = input.max(fill);
        }
    }
    let side = v.side_input(p, false);
    if v.is(p, "mode", "subtract") { input.saturating_sub(side) } else if input >= side { input } else { 0 }
}

/// How full a container is, as the game reads it for a comparator (0 to 15);
/// for the blocks that tell a comparator something by their state, that.
fn container_signal(v: &View<'_>, p: Pos) -> Option<u8> {
    if let Some(signal) = state_signal(v, p) {
        return Some(signal);
    }
    let entities = v.shared.world.entities();
    let stacks: Vec<Vec<u8>> = if let Some(parts) = crate::container::chest_parts(v.shared, p).filter(|parts| parts.len() == 2) {
        // (Both halves of a double chest count.)
        parts.iter().flat_map(|q| entities.chest(*q).unwrap_or_else(|| vec![vec![0]; crate::blockentity::CHEST_SLOTS])).collect()
    } else if let Some(items) = entities.chest(p) {
        items
    } else {
        entities.furnace(p)?.items.to_vec()
    };
    // A crafter tells how many of its slots are filled or switched off.
    if v.role(p) == Role::Crafter {
        let off = entities.switched_off(p);
        return Some(stacks.iter().enumerate().filter(|(i, s)| off & 1 << i != 0 || crate::container::item_of(s).is_some()).count() as u8);
    }
    Some(fullness(&stacks))
}

/// How full some slots are, as a comparator tells it.
pub fn fullness(stacks: &[Vec<u8>]) -> u8 {
    let mut full = 0.0f32;
    let mut any = false;
    for stack in stacks {
        let Some(item) = crate::container::item_of(stack) else { continue };
        let count = crate::drops::count_of(stack);
        if count > 0 {
            any = true;
            full += count as f32 / crate::iteminfo::max_stack(item).max(1) as f32;
        }
    }
    if stacks.is_empty() { 0 } else { ((full / stacks.len() as f32) * 14.0).floor() as u8 + u8::from(any) }
}

/// Whether a block carries power on, as a whole solid one does.
pub fn conducts(shared: &Shared, p: Pos) -> bool {
    let blocks = shared.world.blocks();
    shared.world.block_at_resident(p.0, p.1, p.2).is_some_and(|s| matches!(Role::of(blocks, s), Role::Conductor | Role::Jukebox | Role::Command | Role::MapMaker))
}

/// What a block's state tells a comparator (`getAnalogOutputSignal`): a
/// composter its level, a cauldron how full, a cake how much is left, an end
/// portal frame whether it has an eye, a nest or hive its honey, a respawn
/// anchor its charges.
fn state_signal(v: &View<'_>, p: Pos) -> Option<u8> {
    let state = v.state(p)?;
    let blocks = v.shared.world.blocks();
    let int = |name: &str| blocks.property(state, name).and_then(|l| l.parse::<u8>().ok());
    Some(match blocks.name_of(state) {
        "composter" => int("level")?,
        "water_cauldron" | "powder_snow_cauldron" => int("level")?,
        "lava_cauldron" => 3,
        "cauldron" => 0,
        "detector_rail" => if v.is(p, "powered", "true") { v.shared.vehicles.on_detector(v.shared, p).unwrap_or(0) } else { 0 },
        n if crate::script::blocks::is_command_block(n) => v.shared.world.entities().command(p).map_or(0, |c| c.success.clamp(0, 15) as u8),
        "jukebox" => crate::blockuse::jukebox_signal(v.shared, p),
        "lectern" => crate::books::lectern_signal(v.shared, p),
        "chiseled_bookshelf" => v.shared.world.entities().mark(p).unwrap_or(0).clamp(0, 6) as u8,
        n if crate::books::is_shelf(n) => crate::books::shelf_signal(v.shared, p),
        "cake" => (7 - int("bites")?) * 2,
        n if n.ends_with("_cake") => 14,
        n if n.ends_with("copper_golem_statue") => 1 + ["standing", "sitting", "running", "star"].iter().position(|pose| v.is(p, "copper_golem_pose", pose))? as u8,
        n if n.ends_with("copper_bulb") => if v.is(p, "lit", "true") { 15 } else { 0 },
        // How near the creaking is to its heart, and how the last thing a sensor heard sounded.
        "creaking_heart" => v.shared.redstone.hearts.lock().unwrap_or_else(|e| e.into_inner()).get(&p).copied().unwrap_or(0),
        "sculk_sensor" | "calibrated_sculk_sensor" if v.is(p, "sculk_sensor_phase", "active") => v.shared.redstone.last_heard.lock().unwrap_or_else(|e| e.into_inner()).get(&p).copied().unwrap_or(0),
        "sculk_sensor" | "calibrated_sculk_sensor" => 0,
        "end_portal_frame" => if blocks.property(state, "eye") == Some("true") { 15 } else { 0 },
        "bee_nest" | "beehive" => int("honey_level")?,
        "respawn_anchor" => (u16::from(int("charges")?) * 15 / 4) as u8,
        _ => return None,
    })
}

/// Whether a piston has power: from any side but its face, or (as in the game)
/// at the block over it.
fn piston_powered(v: &View<'_>, p: Pos) -> bool {
    let face = v.facing(p);
    let here = ALL.iter().filter(|&&d| Some(d) != face).any(|&d| v.power_from(p, d, true) > 0);
    let over = add(p, UP);
    here || ALL.iter().filter(|&&d| d != DOWN).any(|&d| v.power_from(over, d, true) > 0)
}

/// What becomes of a block a piston moves (the game's `PushReaction`, with what is too hard to
/// move or keeps something counted as staying).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Push {
    Moves,
    /// It is not moved, and holds the piston up.
    Stays,
    /// It comes off, dropping what it drops: plants, torches, wire, leaves, doors.
    Breaks,
    /// It is pushed, but not drawn or dragged along: glazed terracotta.
    PushedOnly,
}

/// How a piston takes a block, by the state's number.
pub fn push_of(shared: &Shared, state: u16) -> Push {
    static KINDS: std::sync::OnceLock<Vec<Push>> = std::sync::OnceLock::new();
    let kinds = KINDS.get_or_init(|| {
        let mut by_name = HashMap::new();
        for line in include_str!("../data/pistons.txt").lines() {
            let mut words = line.split(' ');
            let kind = match words.next() {
                Some("stay") => Push::Stays,
                Some("break") => Push::Breaks,
                _ => Push::PushedOnly,
            };
            by_name.extend(words.map(|name| (name, kind)));
        }
        let blocks = shared.world.blocks();
        (0..blocks.states()).map(|s| by_name.get(blocks.name_of(s as u16)).copied().unwrap_or(Push::Moves)).collect()
    });
    kinds.get(usize::from(state)).copied().unwrap_or(Push::Moves)
}

/// How a piston takes the block at a place as it stands now (one with its head out stays).
fn push_at(v: &View<'_>, p: Pos, state: u16) -> Push {
    if matches!(v.role(p), Role::Piston) && v.is(p, "extended", "true") { Push::Stays } else { push_of(v.shared, state) }
}

/// Whether a piston can move a block one step `dir` (`PistonBaseBlock.isPushable`). `crush`:
/// one that would break counts too. `along`: the way it is joined to what moves it.
fn pushable(v: &View<'_>, p: Pos, state: u16, dir: Dir, crush: bool, along: Dir) -> bool {
    let (low, high) = v.shared.limits();
    if !(low..=high).contains(&p.1) || v.shared.border.shape().outside_by((f64::from(p.0) + 0.5, f64::from(p.2) + 0.5), v.shared.world_ticks()) > 0.0 {
        return false;
    }
    if v.shared.world.blocks().is_air(state) {
        return true;
    }
    if dir == DOWN && p.1 == low || dir == UP && p.1 == high {
        return false;
    }
    match push_at(v, p, state) {
        Push::Moves => true,
        Push::Stays => false,
        Push::Breaks => crush,
        Push::PushedOnly => dir == along,
    }
}

/// Whether a block sticks to the blocks round it when a piston moves it.
fn sticky(name: &str) -> bool {
    matches!(name, "slime_block" | "honey_block")
}

/// What a piston moves, in the order it is moved in, and what is broken on the way.
type Moves = (Vec<(Pos, u16)>, Vec<(Pos, u16)>);

/// The blocks a piston at `piston`, facing `face`, moves as it puts out its head (`out`) or
/// draws it in: the game's `PistonStructureResolver`. A row of blocks goes before it, and slime
/// and honey drag along what sticks to them (but not each other). At most twelve; `None` if
/// something is in the way.
fn resolve(v: &View<'_>, piston: Pos, face: Dir, out: bool) -> Option<Moves> {
    let mut found = Resolver { v, piston, dir: if out { face } else { neg(face) }, moving: Vec::new(), broken: Vec::new() };
    let start = if out { add(piston, face) } else { add(add(piston, face), face) };
    let state = v.state(start)?;
    if !pushable(v, start, state, found.dir, false, face) {
        // (What breaks right before it does not hold it up.)
        return (out && push_at(v, start, state) == Push::Breaks).then(|| (Vec::new(), vec![(start, state)]));
    }
    if !found.line(start, found.dir)? {
        return None;
    }
    let mut i = 0;
    while let Some(&(at, state)) = found.moving.get(i) {
        if sticky(v.shared.world.blocks().name_of(state)) && !found.branches(at, state)? {
            return None;
        }
        i += 1;
    }
    Some((found.moving, found.broken))
}

/// How many blocks a piston moves at most.
const MOST_MOVED: usize = 12;

struct Resolver<'a> {
    v: &'a View<'a>,
    piston: Pos,
    /// The way everything is moved.
    dir: Dir,
    moving: Vec<(Pos, u16)>,
    broken: Vec<(Pos, u16)>,
}

// (Each says whether the piston may still move: `Some(false)` if not, `None` where the land is not there.)
impl Resolver<'_> {
    fn clings(&self, a: u16, b: u16) -> bool {
        let blocks = self.v.shared.world.blocks();
        let (a, b) = (blocks.name_of(a), blocks.name_of(b));
        // Slime and honey do not hold each other.
        !(sticky(a) && sticky(b) && a != b) && (sticky(a) || sticky(b))
    }

    /// The row of blocks through `start`: what sticks to it from behind, itself, and all before it.
    fn line(&mut self, start: Pos, from: Dir) -> Option<bool> {
        let (v, dir) = (self.v, self.dir);
        let blocks = v.shared.world.blocks();
        let state = v.state(start)?;
        if blocks.is_air(state) || !pushable(v, start, state, dir, false, from) || start == self.piston || self.moving.iter().any(|m| m.0 == start) {
            return Some(true);
        }
        if self.moving.len() + 1 > MOST_MOVED {
            return Some(false);
        }
        let mut row = vec![(start, state)];
        while let Some(&(last, state)) = row.last().filter(|b| sticky(blocks.name_of(b.1))) {
            let behind = add(last, neg(dir));
            let next = v.state(behind)?;
            if blocks.is_air(next) || !self.clings(state, next) || !pushable(v, behind, next, dir, false, neg(dir)) || behind == self.piston {
                break;
            }
            row.push((behind, next));
            if self.moving.len() + row.len() > MOST_MOVED {
                return Some(false);
            }
        }
        let mut added = row.len();
        self.moving.extend(row.into_iter().rev());
        let mut at = add(start, dir);
        loop {
            // Up against a row that moves already: this one goes in before it.
            if let Some(met) = self.moving.iter().position(|m| m.0 == at) {
                let len = self.moving.len();
                self.moving[met..].rotate_right(added.min(len - met));
                for i in 0..=met + added {
                    let Some(&(spot, state)) = self.moving.get(i) else { break };
                    if sticky(blocks.name_of(state)) && !self.branches(spot, state)? {
                        return Some(false);
                    }
                }
                return Some(true);
            }
            let next = v.state(at)?;
            if blocks.is_air(next) {
                return Some(true);
            }
            if !pushable(v, at, next, dir, true, dir) || at == self.piston {
                return Some(false);
            }
            if push_at(v, at, next) == Push::Breaks {
                self.broken.push((at, next));
                return Some(true);
            }
            if self.moving.len() >= MOST_MOVED {
                return Some(false);
            }
            self.moving.push((at, next));
            added += 1;
            at = add(at, dir);
        }
    }

    /// What sticks to the sides of a block of slime or honey.
    fn branches(&mut self, at: Pos, state: u16) -> Option<bool> {
        for d in ALL {
            if d == self.dir || d == neg(self.dir) {
                continue;
            }
            let beside = add(at, d);
            if self.clings(self.v.state(beside)?, state) && !self.line(beside, d)? {
                return Some(false);
            }
        }
        Some(true)
    }
}

/// How long a moved block is on its way: two ticks moving, and it is put down on the third.
const MOVE_TICKS: i64 = 3;

/// Tells the players' games a piston moved (`level.blockEvent`): each works the move out for
/// itself from that and draws the blocks sliding, as the game's own server has them do.
fn piston_event(shared: &Shared, p: Pos, action: u8, face: Dir) {
    let Some(block) = shared.world.block_at(p.0, p.1, p.2).and_then(crate::statistics::block_id) else { return };
    let param = ALL.iter().position(|d| *d == face).unwrap_or(0) as u8;
    shared.players.broadcast_near(frame(&titan_protocol::packets::play::BlockEvent { pos: p, action, param, block }), p.0, p.2);
}

/// Sets what `resolve` worked out moving one step `dir`, for a piston facing `facing`: each
/// block leaves its place and is a moving block where it is going, until it arrives. `also` is
/// one more moving block that comes from nowhere (the piston's head, or the piston itself
/// drawing its head in): where, what it becomes, and what if it is cut short.
fn start_move(v: &View<'_>, (moving, broken): Moves, dir: Dir, facing: Dir, also: Option<(Pos, u16, u16)>, piston: Pos) {
    let shared = v.shared;
    let blocks = shared.world.blocks();
    for (spot, state) in broken {
        crate::building::break_by_world(shared, spot, state);
    }
    let extending = dir == facing;
    let now = shared.world_ticks();
    let on_its_way = |sticky: bool| blocks.parse_state(&format!("moving_piston[facing={},type={}]", side_name(facing), if sticky { "sticky" } else { "normal" })).unwrap_or(0);
    let going: Vec<Pos> = moving.iter().map(|&(pos, _)| add(pos, dir)).chain(also.map(|a| a.0)).collect();
    let mut touched: Vec<Pos> = moving.iter().map(|&(pos, _)| pos).chain(going.iter().copied()).chain([piston, add(piston, facing)]).collect();
    touched.sort_unstable();
    touched.dedup();
    // Left behind: nothing, where no other block is coming in.
    let mut edits: Vec<(Pos, u16)> = moving.iter().filter(|(pos, _)| !going.contains(pos)).map(|&(pos, _)| (pos, 0)).collect();
    edits.extend(moving.iter().map(|&(pos, _)| (add(pos, dir), on_its_way(false))));
    {
        let mut pieces = shared.redstone.moving.lock().unwrap_or_else(|e| e.into_inner());
        for &(pos, state) in &moving {
            pieces.insert(add(pos, dir), Piece { state, cut_short: state, facing, extending, since: now, due: now + MOVE_TICKS, touched: Vec::new() });
        }
        if let Some((pos, state, cut_short)) = also {
            let sticky = blocks.property(state, "type") == Some("sticky") || blocks.name_of(state) == "sticky_piston";
            edits.push((pos, on_its_way(sticky)));
            pieces.insert(pos, Piece { state, cut_short, facing, extending, since: now, due: now + MOVE_TICKS, touched });
        } else if let Some(first) = moving.first() {
            if let Some(piece) = pieces.get_mut(&add(first.0, dir)) {
                piece.touched = touched;
            }
        }
    }
    // (Unseen: the games draw the move themselves, and are told how things stand once it is over.)
    shared.edit_unseen(&edits);
    // Whoever stood where a block has come is carried along before it.
    for &(pos, _) in &moving {
        carry(shared, add(pos, dir), dir);
    }
}

/// A block (or a piston's head) has come into `cell` moving `dir`: whoever is in its way slides
/// along with it over [`CARRY_TICKS`], as the game moves collided entities half a block a tick.
fn carry(shared: &Shared, cell: Pos, dir: Dir) {
    let players = shared.players.carried_by(cell, dir);
    let mobs = shared.mobs.carried_by(cell, dir);
    let drops = shared.drops.carried_by(cell, dir);
    if players.is_empty() && mobs.is_empty() && drops.is_empty() {
        return;
    }
    let now = shared.world_ticks();
    let mut carries = shared.redstone.carries.lock().unwrap_or_else(|e| e.into_inner());
    for (name, from, to) in players {
        remember(&mut carries, Rider::Player(name), from, to, now);
    }
    for (id, from, to) in mobs {
        remember(&mut carries, Rider::Mob(id), from, to, now);
    }
    for (id, from, to) in drops {
        remember(&mut carries, Rider::Drop(id), from, to, now);
    }
}

/// The lid of a shulker box going up takes what is in its way with it, over its half second (a
/// player's own game moves them).
pub fn lid_lifts(shared: &Shared, pos: Pos, way: Dir) {
    let over = add(pos, way);
    let mobs = shared.mobs.carried_by(over, way);
    let drops = shared.drops.carried_by(over, way);
    let now = shared.world_ticks();
    let mut carries = shared.redstone.carries.lock().unwrap_or_else(|e| e.into_inner());
    let bodies = mobs.into_iter().map(|(id, from, to)| (Rider::Mob(id), from, to)).chain(drops.into_iter().map(|(id, from, to)| (Rider::Drop(id), from, to)));
    for (who, from, to) in bodies {
        // (It opens half a block; `to` is clear of a whole one.)
        let by = f64::from(way.0) * (to.0 - from.0) + f64::from(way.1) * (to.1 - from.1) + f64::from(way.2) * (to.2 - from.2) - 0.5;
        if by > 0.01 {
            let to = (from.0 + f64::from(way.0) * by, from.1 + f64::from(way.1) * by, from.2 + f64::from(way.2) * by);
            carries.retain(|c| c.who != who);
            carries.push(Carried { who, from, to, since: now, due: now + 10 });
        }
    }
}

/// Starts (or restarts) one body's slide with a block.
fn remember(carries: &mut Vec<Carried>, who: Rider, from: (f64, f64, f64), to: (f64, f64, f64), now: i64) {
    carries.retain(|c| c.who != who);
    carries.push(Carried { who, from, to, since: now, due: now + CARRY_TICKS });
}

/// Moves each carried body the share of its way that has come due, and forgets those that arrived.
fn step_carries(shared: &Shared, ticks: i64) {
    let due: Vec<Carried> = {
        let mut carries = shared.redstone.carries.lock().unwrap_or_else(|e| e.into_inner());
        if carries.is_empty() {
            return;
        }
        std::mem::take(&mut *carries)
    };
    let mut still = Vec::new();
    for c in due {
        let span = (c.due - c.since).max(1) as f64;
        let fraction = ((ticks - c.since).max(0) as f64 / span).clamp(0.0, 1.0);
        let at = ((c.from.0 + (c.to.0 - c.from.0) * fraction), (c.from.1 + (c.to.1 - c.from.1) * fraction), (c.from.2 + (c.to.2 - c.from.2) * fraction));
        place(shared, &c.who, at);
        if fraction < 1.0 {
            still.push(c);
        }
    }
    if !still.is_empty() {
        let mut carries = shared.redstone.carries.lock().unwrap_or_else(|e| e.into_inner());
        // (A body another piston picked up while this was being worked out keeps its newer slide,
        // which would otherwise be undone by the one it had before.)
        still.retain(|c| !carries.iter().any(|newer| newer.who == c.who));
        carries.extend(still);
    }
}

/// Puts one carried body at a place.
fn place(shared: &Shared, who: &Rider, at: (f64, f64, f64)) {
    match who {
        Rider::Player(name) => { let _ = shared.players.teleport(name, at); }
        Rider::Mob(id) => shared.mobs.move_to(shared, *id, at),
        Rider::Drop(id) => shared.drops.move_to(*id, at),
    }
}

/// A moved block arrives (or, `early`, is cut short where it is going): it is itself again.
/// False if nothing was on its way there.
fn arrive(shared: &Shared, at: Pos, early: bool) -> bool {
    let Some(piece) = shared.redstone.moving.lock().unwrap_or_else(|e| e.into_inner()).remove(&at) else { return false };
    let blocks = shared.world.blocks();
    if shared.world.block_at(at.0, at.1, at.2).is_some_and(|s| blocks.name_of(s) == "moving_piston") {
        let state = if early { piece.cut_short } else { piece.state };
        // (It does not bring water with it.)
        let state = if blocks.property(state, "waterlogged") == Some("true") { blocks.changed(state, &[("waterlogged", "false")]) } else { state };
        let _ = shared.edit_block(at, state);
    }
    // The games worked the move out for themselves: each place is told as it now stands, in
    // case one came to something else.
    let now: Vec<(Pos, u16)> = piece.touched.iter().filter_map(|&p| Some((p, shared.world.block_at(p.0, p.1, p.2)?))).collect();
    shared.announce(&now);
    true
}

/// Puts down the moved blocks whose time has come.
fn arrivals(shared: &Shared, ticks: i64) {
    let due: Vec<Pos> = {
        let pieces = shared.redstone.moving.lock().unwrap_or_else(|e| e.into_inner());
        if pieces.is_empty() {
            return;
        }
        let mut due: Vec<Pos> = pieces.iter().filter(|(_, piece)| piece.due <= ticks).map(|(pos, _)| *pos).collect();
        due.sort_unstable();
        due
    };
    for at in due {
        arrive(shared, at, false);
    }
}

/// Puts down every block a piston is still moving, at once: before the world is saved, so no
/// block is written as on its way to somewhere.
pub fn settle_moves(shared: &Shared) {
    step_carries(shared, i64::MAX);
    arrivals(shared, i64::MAX);
}

/// Pushes the blocks in front of a piston one step and puts out its head.
fn extend(v: &View<'_>, p: Pos) {
    let shared = v.shared;
    let Some(face) = v.facing(p) else { return };
    let blocks = shared.world.blocks();
    let Some(moves) = resolve(v, p, face, true) else { return };
    if refused(shared, true, p, face, &moves) {
        return;
    }
    piston_event(shared, p, 0, face);
    let sticky = v.state(p).is_some_and(|s| blocks.name_of(s) == "sticky_piston");
    let head = blocks.parse_state(&format!("piston_head[facing={},short=false,type={}]", side_name(face), if sticky { "sticky" } else { "normal" })).unwrap_or(0);
    start_move(v, moves, face, face, Some((add(p, face), head, 0)), p);
    let state = v.state(p).unwrap_or(0);
    let _ = shared.edit_block(p, blocks.changed(state, &[("extended", "true")]));
    carry(shared, add(p, face), face);
    push_creatures(shared, add(p, face), face);
    sound(shared, "block.piston.extend", p, 0.5, 0.7);
}

/// Whether a plugin stops a piston. `out`: it is putting out its head, else drawing it in.
fn refused(shared: &Shared, out: bool, p: Pos, face: Dir, (moving, broken): &Moves) -> bool {
    if !crate::java::listens(crate::java::PISTON) {
        return false;
    }
    let cells: Vec<Pos> = moving.iter().chain(broken).map(|m| m.0).collect();
    crate::java::piston(shared.dim, out, p, side_of(face), &cells)
}

/// A direction as the game counts the sides: down, up, north, south, west, east.
fn side_of(face: Dir) -> usize {
    [(0, -1, 0), (0, 1, 0), (0, 0, -1), (0, 0, 1), (-1, 0, 0), (1, 0, 0)].iter().position(|d| *d == face).unwrap_or(0)
}

/// A piston's head came out at `at`, facing `face`: whoever stands in its way is shoved
/// along by `PistonMovingBlockEntity.moveCollidedEntities` (one block in a tick).
fn push_creatures(shared: &Shared, at: Pos, face: Dir) {
    let (fx, fy, fz) = (f64::from(face.0), f64::from(face.1), f64::from(face.2));
    let (x0, y0, z0) = (f64::from(at.0), f64::from(at.1), f64::from(at.2));
    let (x1, y1, z1) = (x0 + 1.0, y0 + 1.0, z0 + 1.0);
    // The cuboid a head fills, widened a hair so anything touching it is caught.
    let inside = |pos: (f64, f64, f64), half: f64, tall: f64| {
        pos.0 + half > x0 && pos.0 - half < x1 && pos.2 + half > z0 && pos.2 - half < z1 && pos.1 + tall > y0 && pos.1 < y1
    };
    for (uuid, pos) in shared.players.targets_all() {
        if inside(pos, 0.3, 1.8) {
            shared.players.fling(uuid, (fx * 0.51, fy * 0.51, fz * 0.51));
        }
    }
    for m in shared.mobs.seen() {
        if inside(m.pos, m.size.0 / 2.0, m.size.1) {
            shared.mobs.fling(m.id, (fx * 0.51, fy * 0.51, fz * 0.51));
        }
    }
}

/// Whether a sticky piston facing `face` draws back the block at `two`, two before it.
fn drawn_in(v: &View<'_>, two: Pos, face: Dir) -> bool {
    v.state(two).is_some_and(|s| !v.shared.world.blocks().is_air(s) && push_at(v, two, s) == Push::Moves && pushable(v, two, s, neg(face), false, face))
}

/// Draws a piston's head back in, and with it (if it is sticky) the block in front and
/// whatever is stuck to it (`PistonBaseBlock.triggerEvent`, events 1 and 2).
fn retract(v: &View<'_>, p: Pos) {
    let shared = v.shared;
    let Some(face) = v.facing(p) else { return };
    let blocks = shared.world.blocks();
    let head = add(p, face);
    let state = v.state(p).unwrap_or(0);
    let sticky = blocks.name_of(state) == "sticky_piston";
    let now = shared.world_ticks();
    // A block the piston has only just sent on its way is let go of where it is going, and
    // not drawn back: how a sticky piston given a short pulse leaves its block behind.
    let two = add(head, face);
    let sent = shared.redstone.moving.lock().unwrap_or_else(|e| e.into_inner()).get(&two).filter(|piece| piece.facing == face && piece.extending).map(|piece| piece.since);
    if crate::java::listens(crate::java::PISTON) {
        // (What it would draw back, looked at as if its head were out of the way already.)
        let open = View { shared, roles: v.roles, spot: Some((head, 0)) };
        let moves = if sticky && sent.is_none() && drawn_in(&open, two, face) { resolve(&open, p, face, false) } else { None };
        if refused(shared, false, p, face, &moves.unwrap_or_default()) {
            return;
        }
    }
    piston_event(shared, p, if sent.is_some_and(|since| now - since <= 1) { 2 } else { 1 }, face);
    // Its head, if still coming out, is gone.
    arrive(shared, head, true);
    let at_rest = blocks.changed(state, &[("extended", "false")]);
    let mut drawn = false;
    if sticky {
        if sent.is_some() {
            arrive(shared, two, true);
        } else {
            if drawn_in(v, two, face) {
                // (The head is out of the way first, as the game takes it away before it looks.)
                if v.state(head).is_some_and(|s| blocks.name_of(s) == "piston_head") {
                    take_in(shared, head);
                }
                if let Some(moves) = resolve(v, p, face, false) {
                    start_move(v, moves, neg(face), face, Some((p, at_rest, at_rest)), p);
                    drawn = true;
                }
            }
        }
    }
    if !drawn {
        start_move(v, (Vec::new(), Vec::new()), neg(face), face, Some((p, at_rest, at_rest)), p);
        if v.state(head).is_some_and(|s| blocks.name_of(s) == "piston_head") {
            take_in(shared, head);
        }
    }
    sound(shared, "block.piston.contract", p, 0.5, 0.65);
}

/// What a note block below `p` plays with, from the block under it.
/// The instrument every block gives a note block (`instruments.txt`); a harp where it says nothing.
fn instrument_of(block: &str) -> &'static str {
    static ALL: OnceLock<HashMap<&'static str, &'static str>> = OnceLock::new();
    let all = ALL.get_or_init(|| {
        let lines = include_str!("../data/instruments.txt").lines().filter(|l| !l.starts_with('#'));
        lines.filter_map(|l| l.split_once(' ')).flat_map(|(instrument, blocks)| blocks.split(' ').map(move |b| (b, instrument))).collect()
    });
    all.get(block).copied().unwrap_or("harp")
}

/// Those that play from over the note block: the heads.
fn of_a_head(instrument: &str) -> bool {
    matches!(instrument, "zombie" | "skeleton" | "creeper" | "dragon" | "wither_skeleton" | "piglin" | "custom_head")
}

/// What a note block at `p` plays: the head over it, or the block under it (`NoteBlock.setInstrument`).
fn instrument_at(v: &View<'_>, p: Pos) -> &'static str {
    let by = |q: Pos| v.state(q).map_or("harp", |s| instrument_of(v.shared.world.blocks().name_of(s)));
    match by(add(p, UP)) {
        head if of_a_head(head) => head,
        _ => Some(by(add(p, DOWN))).filter(|i| !of_a_head(i)).unwrap_or("harp"),
    }
}

/// A note block sounds its note, with a note rising from it.
pub fn play_note(shared: &Shared, p: Pos) {
    let Some(state) = shared.world.block_at(p.0, p.1, p.2) else { return };
    let blocks = shared.world.blocks();
    let instrument = blocks.property(state, "instrument").unwrap_or("harp");
    // Nothing comes out of a note block with something over it, but for a head.
    let head = of_a_head(instrument);
    if !head && shared.world.block_at(p.0, p.1 + 1, p.2).is_some_and(|s| !blocks.is_air(s)) {
        return;
    }
    let note: i32 = blocks.property(state, "note").and_then(|n| n.parse().ok()).unwrap_or(0);
    let Some(note) = crate::happen::tell(crate::happen::Of::Note, || about![shared.dim, p.0, p.1, p.2, instrument, note]).number(note) else { return };
    shared.mobs.note_played(p);
    let source = titan_protocol::packets::play::sound_source::RECORDS;
    let middle = (f64::from(p.0) + 0.5, f64::from(p.1) + 0.5, f64::from(p.2) + 0.5);
    match instrument {
        // A player's head has a sound of its own, if it was given one.
        "custom_head" => {
            if let Some(crate::nbt::Tag::String(name)) = shared.world.entities().label((p.0, p.1 + 1, p.2), "note_block_sound") {
                shared.players.broadcast_near(frame(&titan_protocol::packets::play::NamedSound { name, source, pos: middle, volume: 3.0, pitch: 1.0 }), p.0, p.2);
            }
        }
        _ if head => {
            let of = if instrument == "dragon" { "ender_dragon" } else { instrument };
            crate::sounds::play(shared, &format!("block.note_block.imitate.{of}"), source, middle, 3.0, 1.0);
        }
        _ => {
            crate::sounds::play(shared, &format!("block.note_block.{instrument}"), source, middle, 3.0, 2f32.powf((note - 12) as f32 / 12.0));
            // The note particle takes its colour from the speed given.
            let colour = f64::from(note) / 24.0;
            crate::particles::show(shared, "note", (middle.0, f64::from(p.1) + 1.2, middle.2), (colour as f32, 0.0, 0.0), 1.0, 0);
        }
    }
}

fn door_sound(v: &View<'_>, p: Pos, open: bool) {
    let Some(state) = v.state(p) else { return };
    let name = v.shared.world.blocks().name_of(state);
    sound(v.shared, &door_sound_name(name, open), p, 1.0, 1.0);
}

/// The sound a door, trapdoor or gate makes opening or shutting.
pub fn door_sound_name(name: &str, open: bool) -> String {
    let kind = if name.ends_with("_fence_gate") {
        "fence_gate"
    } else if name.starts_with("iron_") && name.ends_with("_trapdoor") {
        "iron_trapdoor"
    } else if name.ends_with("_trapdoor") {
        "wooden_trapdoor"
    } else if name.starts_with("iron_") {
        "iron_door"
    } else {
        "wooden_door"
    };
    format!("block.{kind}.{}", if open { "open" } else { "close" })
}

pub fn sound(shared: &Shared, name: &str, p: Pos, volume: f32, pitch: f32) {
    if let Some(sound) = crate::sounds::id(name) {
        let at = (f64::from(p.0) + 0.5, f64::from(p.1) + 0.5, f64::from(p.2) + 0.5);
        shared.players.broadcast_near(frame(&titan_protocol::packets::play::Sound { sound, source: titan_protocol::packets::play::sound_source::BLOCKS, pos: at, volume, pitch }), p.0, p.2);
    }
}

/// Whether a powered or activator rail is fed through the rails of its kind
/// next to it (up to eight away from the power, as in the game).
fn rail_fed(v: &View<'_>, p: Pos) -> bool {
    let Some(kind) = v.state(p) else { return false };
    let kind = v.shared.world.blocks().name_of(kind);
    let straight_x = v.prop(p, "shape").is_some_and(|s| s.contains("east"));
    let steps: [Dir; 2] = if straight_x { [(1, 0, 0), (-1, 0, 0)] } else { [(0, 0, 1), (0, 0, -1)] };
    steps.iter().any(|&d| {
        let mut at = p;
        for _ in 0..8 {
            let next = [add(at, d), add(add(at, d), UP), add(add(at, d), DOWN)].into_iter().find(|&q| v.state(q).is_some_and(|s| v.shared.world.blocks().name_of(s) == kind));
            let Some(q) = next else { return false };
            if v.input(q) > 0 {
                return true;
            }
            at = q;
        }
        false
    })
}

/// Whether a block gets power from any side.
pub fn fed(shared: &Shared, p: Pos) -> bool {
    View::new(shared).input(p) > 0
}

/// Something that can press what it touches, as wide and high as it is.
#[derive(Clone, Copy)]
struct Presser {
    id: i32,
    pos: (f64, f64, f64),
    half: f64,
    tall: f64,
    /// A player, a creature or an armor stand: what stone plates feel.
    living: bool,
    arrow: bool,
    /// It lies still, so it need not be looked at every tick.
    still: bool,
}

impl Presser {
    /// Whether it touches a box in a block, in sixteenths of it.
    fn touches(&self, p: Pos, lo: [f64; 3], hi: [f64; 3]) -> bool {
        let over = |at: f64, long: f64, cell: i32, lo: f64, hi: f64| at < f64::from(cell) + hi / 16.0 && at + long > f64::from(cell) + lo / 16.0;
        let wide = self.half * 2.0;
        over(self.pos.0 - self.half, wide, p.0, lo[0], hi[0]) && over(self.pos.1, self.tall, p.1, lo[1], hi[1]) && over(self.pos.2 - self.half, wide, p.2, lo[2], hi[2])
    }

    /// The blocks it is in.
    fn cells(self) -> impl Iterator<Item = Pos> {
        let span = |lo: f64, hi: f64| ((lo + 1.0e-5).floor() as i32)..=((hi - 1.0e-5).floor() as i32);
        let (x, y, z) = self.pos;
        span(x - self.half, x + self.half).flat_map(move |cx| span(z - self.half, z + self.half).flat_map(move |cz| span(y, y + self.tall).map(move |cy| (cx, cy, cz))))
    }
}

/// Everything in the world that presses what it touches (not bats, markers and displays:
/// `Entity.isIgnoringBlockTriggers`).
fn pressers(shared: &Shared, mut f: impl FnMut(Presser)) {
    for (id, pos, tall) in shared.players.standing() {
        f(Presser { id, pos, half: 0.3, tall, living: true, arrow: false, still: false });
    }
    for (id, pos, wide, tall) in shared.mobs.pressing() {
        f(Presser { id, pos, half: wide / 2.0, tall, living: true, arrow: false, still: false });
    }
    for (id, pos, wide, tall) in shared.props.stands() {
        f(Presser { id, pos, half: wide / 2.0, tall, living: true, arrow: false, still: true });
    }
    crate::things::each(shared, &mut |t| {
        let (core, (wide, tall)) = (t.core(), t.size());
        let still = core.vel.0.abs() + core.vel.2.abs() < 1.0e-3 && (core.on_ground || core.vel.1.abs() < 1.0e-3);
        f(Presser { id: core.id, pos: core.pos, half: wide / 2.0, tall, living: false, arrow: matches!(t.kind(), "arrow" | "spectral_arrow" | "trident"), still });
    });
}

/// Whether something that touches a block presses it: a plate from above, a string where it
/// hangs, a wooden button if it is an arrow.
fn presses(v: &View<'_>, p: Pos, by: &Presser) -> bool {
    let name = || v.state(p).map_or("", |s| v.shared.world.blocks().name_of(s));
    match v.role(p) {
        Role::Plate if !by.living && matches!(name(), "stone_pressure_plate" | "polished_blackstone_pressure_plate") => false,
        Role::Plate | Role::WeightedPlate => by.touches(p, [1.0, 0.0, 1.0], [15.0, 4.0, 15.0]),
        Role::Tripwire if v.is(p, "attached", "true") => by.touches(p, [0.0, 1.0, 0.0], [16.0, 2.5, 16.0]),
        Role::Tripwire => by.touches(p, [0.0; 3], [16.0, 8.0, 16.0]),
        Role::Button if by.arrow && !matches!(name(), "stone_button" | "polished_blackstone_button") => {
            let (lo, hi) = button_box(v, p);
            by.touches(p, lo, hi)
        }
        _ => false,
    }
}

/// Where a button sticks out of what it is on.
fn button_box(v: &View<'_>, p: Pos) -> ([f64; 3], [f64; 3]) {
    let deep = if v.is(p, "powered", "true") { 1.0 } else { 2.0 };
    let along_x = v.facing(p).is_some_and(|f| f.0 == 0);
    let (wide, thick) = if along_x { ([5.0, 6.0], [11.0, 10.0]) } else { ([6.0, 5.0], [10.0, 11.0]) };
    match (v.prop(p, "face"), v.facing(p)) {
        (Some("floor"), _) => ([wide[0], 0.0, wide[1]], [thick[0], deep, thick[1]]),
        (Some("ceiling"), _) => ([wide[0], 16.0 - deep, wide[1]], [thick[0], 16.0, thick[1]]),
        (_, Some((0, _, -1))) => ([5.0, 6.0, 16.0 - deep], [11.0, 10.0, 16.0]),
        (_, Some((0, _, 1))) => ([5.0, 6.0, 0.0], [11.0, 10.0, deep]),
        (_, Some((1, ..))) => ([0.0, 6.0, 5.0], [deep, 10.0, 11.0]),
        _ => ([16.0 - deep, 6.0, 5.0], [16.0, 10.0, 11.0]),
    }
}

/// How many things press what is at `p`.
fn standing_on(v: &View<'_>, p: Pos) -> usize {
    let mut n = 0;
    pressers(v.shared, |by| n += usize::from(presses(v, p, &by)));
    n
}

/// The sound of a button or a plate, by what it is made of (`BlockSetType`).
pub fn pressed_sound(shared: &Shared, name: &str, p: Pos, on: bool) {
    let of = match name {
        n if n.contains("stone") => "stone",
        n if n.contains("weighted") => "metal",
        n if n.starts_with("cherry") => "cherry_wood",
        n if n.starts_with("bamboo") => "bamboo_wood",
        n if n.starts_with("crimson") || n.starts_with("warped") => "nether_wood",
        _ => "wooden",
    };
    let what = if name.ends_with("_button") { "button" } else { "pressure_plate" };
    sound(shared, &format!("block.{of}_{what}.click_{}", if on { "on" } else { "off" }), p, 1.0, 1.0);
}

/// A detector rail gives power while a minecart is on it, and looks again every second.
fn press_rail(v: &View<'_>, p: Pos) {
    let on = v.shared.vehicles.on_detector(v.shared, p).is_some();
    v.set(p, &[("powered", if on { "true" } else { "false" })]);
    if on {
        v.shared.schedule(20, p);
    }
    // (A comparator beside it reads what the minecart holds.)
    v.shared.redstone.changed(p);
}

fn set_plate(v: &View<'_>, p: Pos, weight: usize) {
    let Some(state) = v.state(p) else { return };
    let name = v.shared.world.blocks().name_of(state);
    let before = v.is(p, "powered", "true") || v.prop(p, "power").is_some_and(|w| w != "0");
    if v.role(p) == Role::WeightedPlate {
        let power = if name.starts_with("light") { weight.min(15) } else { weight.div_ceil(10).min(15) };
        v.set(p, &[("power", &power.to_string())]);
    } else {
        v.set(p, &[("powered", if weight > 0 { "true" } else { "false" })]);
    }
    let now = weight > 0;
    if before != now {
        pressed_sound(v.shared, name, p, now);
    }
}

/// A sneaking player's step is quiet: a listening sculk sensor or warden that
/// would have heard it reports `avoid_vibration` for them instead.
fn sneak_step(v: &View<'_>, player: uuid::Uuid, at: (f64, f64, f64)) {
    if v.shared.mobs.nearby(at, 16.0).iter().any(|(_, kind, _)| *kind == "warden") {
        crate::advancements::award(v.shared, player, "avoid_vibration", &Default::default());
        return;
    }
    let sensors: Vec<Pos> = v.shared.redstone.sensors.lock().unwrap_or_else(|e| e.into_inner()).iter().copied().collect();
    let blocks = v.shared.world.blocks();
    for s in sensors {
        let calibrated = v.state(s).is_some_and(|st| blocks.name_of(st) == "calibrated_sculk_sensor");
        let reach = if calibrated { 16.0 } else { 8.0 };
        let distance = ((f64::from(s.0) + 0.5 - at.0).powi(2) + (f64::from(s.1) + 0.5 - at.1).powi(2) + (f64::from(s.2) + 0.5 - at.2).powi(2)).sqrt();
        if !(0.5..=reach).contains(&distance) {
            continue;
        }
        if v.role(s) != Role::Sensor {
            v.shared.redstone.sensors.lock().unwrap_or_else(|e| e.into_inner()).remove(&s);
            continue;
        }
        if !v.is(s, "sculk_sensor_phase", "inactive") {
            continue;
        }
        crate::advancements::award(v.shared, player, "avoid_vibration", &Default::default());
        return;
    }
}

/// Pressure plates under players, creatures and things go down.
fn plates(v: &View<'_>, ticks: i64) {
    let bodies = v.shared.players.solid_bodies();
    for at in v.shared.players.positions() {
        crate::nature::changing::stood_on(v.shared, at, None);
    }
    #[allow(clippy::type_complexity)]
    let mut walkers: Vec<(Option<uuid::Uuid>, bool, (f64, f64, f64))> = bodies.iter().map(|(id, at, sneaking)| (Some(*id), *sneaking, *at)).collect();
    for (kind, at) in v.shared.mobs.walking() {
        crate::nature::changing::stood_on(v.shared, at, Some(kind));
        walkers.push((None, false, at));
    }
    // Steps make vibrations, heard by sculk sensors; a sneaking player's are quiet.
    if !v.shared.redstone.sensors.lock().unwrap_or_else(|e| e.into_inner()).is_empty() {
        let now: Vec<(Option<uuid::Uuid>, (f64, f64, f64))> = walkers.iter().map(|(id, _, at)| (*id, *at)).collect();
        let before = std::mem::replace(&mut *v.shared.redstone.walkers.lock().unwrap_or_else(|e| e.into_inner()), now);
        for (id, sneaking, at) in &walkers {
            let close = |b: &(f64, f64, f64)| (b.0 - at.0).hypot(b.2 - at.2) <= 0.05 && (b.1 - at.1).abs() <= 0.05;
            let moved = !before.is_empty()
                && match *id {
                    Some(player) => !before.iter().any(|(b, old)| *b == Some(player) && close(old)),
                    None => before.iter().all(|(_, old)| !close(old)),
                };
            if !moved {
                continue;
            }
            if let (Some(player), true) = (*id, *sneaking) {
                sneak_step(v, player, *at);
            } else {
                vibration(v, *at, 1);
            }
        }
    }
    for p in v.shared.vehicles.carts() {
        if v.role(p) == Role::Detector && !v.is(p, "powered", "true") {
            press_rail(v, p);
        }
    }
    // Plates, string and wooden buttons go down under what touches them. (What is down already
    // looks again by itself; what lies still is looked at now and then, for a plate put under it.)
    let mut down: Vec<Pos> = Vec::new();
    pressers(v.shared, |by| {
        if by.still && (ticks + i64::from(by.id)) % 10 != 0 {
            return;
        }
        for p in by.cells() {
            if matches!(v.role(p), Role::Plate | Role::WeightedPlate | Role::Tripwire | Role::Button) && !down.contains(&p) && !is_down(v, p) && presses(v, p, &by) {
                down.push(p);
            }
        }
    });
    for p in down {
        let role = v.role(p);
        match role {
            Role::Tripwire => {
                v.set(p, &[("powered", "true")]);
                for hook in hooks_of(v, p) {
                    hook_update(v, hook);
                }
            }
            Role::Button => {
                v.set(p, &[("powered", "true")]);
                pressed_sound(v.shared, v.state(p).map_or("", |s| v.shared.world.blocks().name_of(s)), p, true);
            }
            _ => set_plate(v, p, standing_on(v, p).max(1)),
        }
        v.shared.schedule(match role { Role::Button => 30, Role::Plate => 20, _ => 10 }, p);
    }
}

/// Whether a plate, a string or a button is pressed already.
fn is_down(v: &View<'_>, p: Pos) -> bool {
    v.is(p, "powered", "true") || v.prop(p, "power").is_some_and(|w| w != "0")
}

/// Daylight detectors give power by the height of the sun (or of the moon, inverted).
fn daylight(v: &View<'_>) {
    let shared = v.shared;
    let list: Vec<Pos> = shared.redstone.detectors.lock().unwrap_or_else(|e| e.into_inner()).iter().copied().collect();
    if list.is_empty() || !crate::environment::place(shared).skylight {
        return;
    }
    let darken = i32::from(crate::environment::sky_darken(shared));
    for p in list {
        if v.role(p) != Role::Daylight {
            shared.redstone.detectors.lock().unwrap_or_else(|e| e.into_inner()).remove(&p);
            continue;
        }
        // (`DaylightDetectorBlock.updateSignalStrength`: the sky's light, less the lower the sun is.)
        let sky = v.shared.world.light_resident(p.0, p.1, p.2).map_or(15, |l| i32::from(l.0)) - darken;
        let level = if v.is(p, "inverted", "true") {
            15 - sky
        } else if sky > 0 {
            let sun = crate::environment::number(shared, "visual/sun_angle", Some(p)).to_radians();
            let over = if sun < std::f64::consts::PI { 0.0 } else { std::f64::consts::TAU };
            (f64::from(sky) * (sun + (over - sun) * 0.2).cos()).round() as i32
        } else {
            sky
        };
        v.set(p, &[("power", &level.clamp(0, 15).to_string())]);
    }
}

/// A daylight detector was placed (or found): it is kept up with the sun.
pub fn note_detector(shared: &Shared, p: Pos) {
    shared.redstone.detectors.lock().unwrap_or_else(|e| e.into_inner()).insert(p);
}

/// A crafter was powered: what its grid makes comes out of its front (into a
/// container there if there is one), one of each thing in the grid used up.
fn craft(v: &View<'_>, p: Pos) {
    let shared = v.shared;
    let Some(state) = v.state(p) else { return };
    let face = match shared.world.blocks().property(state, "orientation").and_then(|o| o.split('_').next()) {
        Some("down") => DOWN,
        Some("up") => UP,
        Some("north") => (0, 0, -1),
        Some("south") => (0, 0, 1),
        Some("west") => (-1, 0, 0),
        _ => (1, 0, 0),
    };
    let held = shared.world.entities().hold(&[p]);
    let Some(mut items) = shared.world.entities().chest(p) else { return };
    items.resize(9, crate::blockentity::EMPTY.to_vec());
    let grid: Vec<crate::menu::Stack> = items.iter().map(|s| crate::menu::Stack::from_raw(s)).collect();
    let full_maps = shared.maps.full(grid.iter().filter(|s| s.data.len() > 2).filter_map(|s| crate::maps::id_of(&s.to_raw())));
    let Some(crafted) = crate::crafting::craft(&grid, 3, &full_maps) else {
        sound(shared, "block.crafter.fail", p, 1.0, 1.0);
        shared.players.broadcast_near(frame(&titan_protocol::packets::play::LevelEvent { event: 1050, pos: p, data: 0 }), p.0, p.2);
        return;
    };
    let mut out = vec![if crate::crafting::unfinished_map(&crafted.stack) { shared.maps.finished(&crafted.stack) } else { crafted.stack.clone() }];
    match crate::happen::tell(crate::happen::Of::Crafter, || about![shared.dim, p.0, p.1, p.2, crate::java::looks::item(&out[0].to_raw())]) {
        crate::happen::Answer::Yes => {}
        crate::happen::Answer::No => return,
        crate::happen::Answer::Instead(other) => out[0] = crate::menu::Stack::from_raw(&crate::java::looks::stack_of(&other)),
    }
    // A bucket in a recipe comes out empty after what it made.
    out.extend(crafted.recipe.leaves(&grid).into_iter().filter(|s| !s.is_empty()));
    for slot in items.iter_mut().filter(|s| crate::container::item_of(s).is_some()) {
        *slot = crate::drops::one_less(slot).flatten().unwrap_or_else(|| crate::blockentity::EMPTY.to_vec());
    }
    shared.world.entities().set_chest(p, items);
    drop(held);
    let front = add(p, face);
    let mut thrown = false;
    for made in out.iter().map(crate::menu::Stack::to_raw) {
        let side = into_side(face);
        let mut left = crate::menu::Stack::from_raw(&made);
        if let Some(mut store) = crate::store::Store::at(shared, front) {
            let one = crate::menu::Stack { count: 1, ..left.clone() }.to_raw();
            while left.count > 0 && store.put(&one, Some(side)) {
                left.count -= 1;
            }
            store.save();
        }
        if left.count > 0 {
            let made = left.to_raw();
            let at = (f64::from(p.0) + 0.5 + f64::from(face.0) * 0.7, f64::from(p.1) + 0.5 + f64::from(face.1) * 0.7, f64::from(p.2) + 0.5 + f64::from(face.2) * 0.7);
            shared.drops.spawn_moving(&shared.players, shared.next_entity_id(), at, (f64::from(face.0) * 0.1, f64::from(face.1) * 0.1, f64::from(face.2) * 0.1), made, 10);
            thrown = true;
        }
    }
    if thrown {
        for (who, _, _, _, at, _) in shared.players.everyone().into_iter().filter(|e| e.3.dim == shared.dim) {
            if (at.0 - f64::from(p.0) - 0.5).abs() < 8.8 && (at.2 - f64::from(p.2) - 0.5).abs() < 8.8 && at.1 < f64::from(p.1) + 9.0 && at.1 + 1.8 > f64::from(p.1) - 8.0 {
                crate::advancements::award(shared, who, "crafter_recipe_crafted", &crate::advancements::Event { recipe: Some(&crafted.recipe.id), ..Default::default() });
            }
        }
    }
    v.set(p, &[("crafting", "true")]);
    shared.schedule(6, p);
    sound(shared, "block.crafter.craft", p, 1.0, 1.0);
    shared.players.broadcast_near(frame(&titan_protocol::packets::play::LevelEvent { event: 1049, pos: p, data: 0 }), p.0, p.2);
}

/// The side of a container that something pushed this way comes in by.
pub fn into_side(face: Pos) -> crate::store::Side {
    match face.1 {
        -1 => crate::store::Side::Top,
        1 => crate::store::Side::Bottom,
        _ => crate::store::Side::Flank,
    }
}

/// A dispenser or dropper was set off: out goes one of the things in it.
fn dispense(v: &View<'_>, p: Pos) {
    let Some(face) = v.facing(p) else { return };
    crate::dispenser::fire(v.shared, p, face, v.role(p) == Role::Dispenser);
}

/// The game's number for a direction (down, up, north, south, west, east).
pub fn face_index(d: Dir) -> i32 {
    match d {
        (0, -1, 0) => 0,
        (0, 1, 0) => 1,
        (0, 0, -1) => 2,
        (0, 0, 1) => 3,
        (-1, 0, 0) => 4,
        _ => 5,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn flat() -> std::sync::Arc<Shared> {
        let config = crate::config::Config { world_dir: std::path::PathBuf::new(), world_type: "flat".to_owned(), online_mode: false, ..Default::default() };
        std::sync::Arc::new(Shared::new(config, Default::default()).unwrap())
    }

    fn put(shared: &Shared, pos: Pos, spec: &str) {
        let state = shared.world.blocks().parse_state(spec).unwrap();
        shared.edit_block(pos, state).unwrap();
    }

    fn name(shared: &Shared, pos: Pos) -> String {
        shared.world.blocks().describe(shared.world.block_at(pos.0, pos.1, pos.2).unwrap())
    }

    /// Runs the world on for `n` ticks: scheduled parts, then redstone.
    fn run(shared: &Shared, n: i64) {
        for _ in 0..n {
            let t = shared.advance_world();
            shared.run_scheduled(t);
            tick(shared, t);
        }
    }

    const Y: i32 = -60;

    #[test]
    fn redstone_dust_and_string_can_be_placed() {
        let shared = flat();
        let blocks = shared.world.blocks();
        let dust = blocks.state_for_item(crate::drops::item_named("redstone").unwrap()).unwrap();
        assert_eq!(blocks.name_of(dust), "redstone_wire");
        let string = blocks.state_for_item(crate::drops::item_named("string").unwrap()).unwrap();
        assert_eq!(blocks.name_of(string), "tripwire");
    }

    #[test]
    fn wire_is_placed_already_shaped_not_as_a_cross() {
        let shared = flat();
        // A straight run of wire east to west, then one placed against its side.
        put(&shared, (0, Y, 0), "redstone_wire[north=none,south=none,east=side,west=none,power=0]");
        let wire = shared.world.blocks().parse_state("redstone_wire[north=none,south=none,east=none,west=none,power=0]").unwrap();
        let shaped = placed(&shared, (0, Y, 1), wire);
        let text = shared.world.blocks().describe(shaped);
        assert!(text.contains("north=side") && !text.contains("east=side"), "took its shape from the wire beside it: {text}");
    }

    #[test]
    fn a_torch_toggled_too_often_burns_out_for_a_while() {
        let shared = flat();
        // A torch on a stone block, with a lever on that block's wall: flick the lever.
        put(&shared, (1, Y, 0), "stone");
        put(&shared, (0, Y, 0), "lever[face=wall,facing=west,powered=false]");
        put(&shared, (1, Y + 1, 0), "redstone_torch[lit=true]");
        for i in 0..10 {
            put(&shared, (0, Y, 0), if i % 2 == 0 { "lever[face=wall,facing=west,powered=true]" } else { "lever[face=wall,facing=west,powered=false]" }); run(&shared, 3); }
        // After more than eight toggles in a minute it is dark, and stays so.
        assert!(name(&shared, (1, Y + 1, 0)).contains("lit=false"), "{}", name(&shared, (1, Y + 1, 0)));
    }

    #[test]
    fn a_lever_powers_wire_that_fades_and_lights_a_lamp() {
        let shared = flat();
        put(&shared, (0, Y, 0), "lever[face=floor,facing=east,powered=false]");
        for x in 1..=15 {
            put(&shared, (x, Y, 0), "redstone_wire[north=side,south=side,east=side,west=side,power=0]");
        }
        put(&shared, (16, Y, 0), "redstone_lamp[lit=false]");
        run(&shared, 3);
        assert!(name(&shared, (16, Y, 0)).contains("lit=false"));
        put(&shared, (0, Y, 0), "lever[face=floor,facing=east,powered=true]");
        run(&shared, 3);
        assert!(name(&shared, (1, Y, 0)).contains("power=15"), "{}", name(&shared, (1, Y, 0)));
        assert!(name(&shared, (15, Y, 0)).contains("power=1,"), "{}", name(&shared, (15, Y, 0)));
        assert!(name(&shared, (5, Y, 0)).contains("east=side") && name(&shared, (5, Y, 0)).contains("north=none"), "a straight line: {}", name(&shared, (5, Y, 0)));
        assert!(name(&shared, (16, Y, 0)).contains("lit=true"));
        // Off again: the wire empties and the lamp goes out a moment later.
        put(&shared, (0, Y, 0), "lever[face=floor,facing=east,powered=false]");
        run(&shared, 30);
        assert!(name(&shared, (8, Y, 0)).contains("power=0"), "{}", name(&shared, (8, Y, 0)));
        assert!(name(&shared, (16, Y, 0)).contains("lit=false"));
    }

    /// Whatever is built, wire of the redstone experiment comes to the power it always did.
    #[test]
    fn the_new_wire_settles_as_the_old() {
        let (old, new) = (flat(), flat());
        new.rules.heed_packs(&["minecraft:redstone_experiments".to_owned()]);
        assert!(new.rules.new_wire() && !old.rules.new_wire());
        let mut n = 12345u64;
        let mut any = |below: u64| {
            n = n.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
            (n >> 33) % below
        };
        let mut powered = 0;
        for round in 0..400 {
            let p = (any(7) as i32, Y + any(3) as i32, any(7) as i32);
            let floor = old.world.block_at(p.0, p.1 - 1, p.2) == old.world.blocks().parse_state("stone").ok();
            let spec = match any(14) {
                0..=3 => "stone",
                4..=9 if floor || p.1 == Y => "redstone_wire[north=side,south=side,east=side,west=side,power=0]",
                10 => "redstone_block",
                11 => "glass",
                12 => "redstone_lamp[lit=false]",
                _ => "air",
            };
            for shared in [&old, &new] {
                put(shared, p, spec);
                run(shared, 8);
            }
            for x in -1..8 {
                for y in Y - 1..Y + 5 {
                    for z in -1..8 {
                        let (a, b) = (name(&old, (x, y, z)), name(&new, (x, y, z)));
                        assert_eq!(a, b, "at {x} {y} {z} after {round}: {spec} at {p:?}");
                        powered += usize::from(a.contains("redstone_wire") && !a.contains("power=0"));
                    }
                }
            }
        }
        assert!(powered > 1000, "there was power to compare: {powered}");
    }

    #[test]
    fn a_lever_works_a_lamp_and_a_repeater_through_the_new_wire() {
        let shared = flat();
        shared.rules.heed_packs(&["minecraft:redstone_experiments".to_owned()]);
        put(&shared, (0, Y, 0), "lever[face=floor,facing=east,powered=false]");
        for x in 1..=15 {
            put(&shared, (x, Y, 0), "redstone_wire[north=side,south=side,east=side,west=side,power=0]");
        }
        put(&shared, (16, Y, 0), "stone");
        put(&shared, (17, Y, 0), "redstone_lamp[lit=false]");
        put(&shared, (16, Y, 1), "repeater[delay=1,facing=north,locked=false,powered=false]");
        put(&shared, (5, Y, 1), "redstone_lamp[lit=false]");
        run(&shared, 3);
        put(&shared, (0, Y, 0), "lever[face=floor,facing=east,powered=true]");
        run(&shared, 1);
        assert!(name(&shared, (1, Y, 0)).contains("power=15") && name(&shared, (15, Y, 0)).contains("power=1,"));
        assert!(name(&shared, (17, Y, 0)).contains("lit=true"), "through the stone at its end");
        assert!(name(&shared, (5, Y, 1)).contains("lit=false"), "the line runs past it");
        run(&shared, 3);
        assert!(name(&shared, (16, Y, 1)).contains("powered=true"));
        put(&shared, (0, Y, 0), "lever[face=floor,facing=east,powered=false]");
        run(&shared, 8);
        assert!((1..=15).all(|x| name(&shared, (x, Y, 0)).contains("power=0")));
        assert!(name(&shared, (17, Y, 0)).contains("lit=false") && name(&shared, (16, Y, 1)).contains("powered=false"));
    }

    #[test]
    fn a_torch_turns_off_when_its_block_is_powered_and_a_repeater_waits() {
        let shared = flat();
        // lever on a stone block with a torch on its far side; torch -> wire -> repeater -> lamp
        put(&shared, (0, Y, 0), "lever[face=wall,facing=west,powered=false]");
        put(&shared, (1, Y, 0), "stone");
        put(&shared, (2, Y, 0), "redstone_wall_torch[facing=east,lit=true]");
        put(&shared, (3, Y, 0), "redstone_wire[north=side,south=side,east=side,west=side,power=0]");
        put(&shared, (4, Y, 0), "repeater[delay=4,facing=west,locked=false,powered=false]");
        put(&shared, (5, Y, 0), "redstone_lamp[lit=false]");
        run(&shared, 12);
        assert!(name(&shared, (4, Y, 0)).contains("powered=true"), "{}", name(&shared, (4, Y, 0)));
        assert!(name(&shared, (5, Y, 0)).contains("lit=true"));
        put(&shared, (0, Y, 0), "lever[face=wall,facing=west,powered=true]");
        run(&shared, 3);
        assert!(name(&shared, (2, Y, 0)).contains("lit=false"), "{}", name(&shared, (2, Y, 0)));
        assert!(name(&shared, (4, Y, 0)).contains("powered=true"), "the repeater still holds");
        run(&shared, 10);
        assert!(name(&shared, (4, Y, 0)).contains("powered=false"));
        run(&shared, 5);
        assert!(name(&shared, (5, Y, 0)).contains("lit=false"));
    }

    #[test]
    fn a_comparator_reads_a_composter_a_cake_and_a_frame() {
        let shared = flat();
        let v = View::new(&shared);
        put(&shared, (0, Y, 0), "composter[level=4]");
        put(&shared, (1, Y, 0), "cake[bites=3]");
        put(&shared, (2, Y, 0), "end_portal_frame[eye=true,facing=north]");
        put(&shared, (3, Y, 0), "respawn_anchor[charges=2]");
        assert_eq!(container_signal(&v, (0, Y, 0)), Some(4));
        assert_eq!(container_signal(&v, (1, Y, 0)), Some(8));
        assert_eq!(container_signal(&v, (2, Y, 0)), Some(15));
        assert_eq!(container_signal(&v, (3, Y, 0)), Some(7));
        put(&shared, (4, Y, 0), "stone");
        assert_eq!(container_signal(&v, (4, Y, 0)), None);
    }

    #[test]
    fn a_crafter_crafts_when_powered_and_a_dropper_fills_a_chest() {
        let shared = flat();
        let item = |n: &str| crate::drops::stack_of(crate::drops::item_named(n).unwrap(), 1);
        put(&shared, (0, Y, 0), "crafter[crafting=false,orientation=east_up,triggered=false]");
        let mut grid = vec![crate::blockentity::EMPTY.to_vec(); 9];
        grid[4] = item("oak_log");
        shared.world.entities().create_box((0, Y, 0), 9);
        shared.world.entities().set_chest((0, Y, 0), grid);
        put(&shared, (1, Y, 0), "chest[facing=north,type=single,waterlogged=false]");
        shared.world.entities().create_chest((1, Y, 0));
        put(&shared, (-1, Y, 0), "redstone_block");
        run(&shared, 12);
        let chest = shared.world.entities().chest((1, Y, 0)).unwrap();
        assert!(chest.iter().any(|s| crate::container::item_of(s) == crate::drops::item_named("oak_planks") && crate::drops::count_of(s) == 4), "four planks in the chest");
        assert!(shared.world.entities().chest((0, Y, 0)).unwrap().iter().all(|s| crate::container::item_of(s).is_none()), "the log was used");
        // A dropper puts its things into the chest in front of it.
        put(&shared, (5, Y, 0), "dropper[facing=east,triggered=false]");
        shared.world.entities().create_box((5, Y, 0), 9);
        let mut held = vec![crate::blockentity::EMPTY.to_vec(); 9];
        held[0] = item("diamond");
        shared.world.entities().set_chest((5, Y, 0), held);
        put(&shared, (6, Y, 0), "chest[facing=north,type=single,waterlogged=false]");
        shared.world.entities().create_chest((6, Y, 0));
        put(&shared, (4, Y, 0), "redstone_block");
        run(&shared, 8);
        assert!(shared.world.entities().chest((6, Y, 0)).unwrap().iter().any(|s| crate::container::item_of(s) == crate::drops::item_named("diamond")));
    }

    #[test]
    fn a_piston_pushes_and_a_sticky_one_pulls_back() {
        let shared = flat();
        put(&shared, (0, Y, 0), "sticky_piston[extended=false,facing=east]");
        put(&shared, (1, Y, 0), "oak_planks");
        put(&shared, (2, Y, 0), "stone");
        put(&shared, (0, Y, 1), "redstone_block");
        run(&shared, 8);
        assert!(name(&shared, (0, Y, 0)).contains("extended=true"));
        assert!(name(&shared, (1, Y, 0)).starts_with("piston_head"), "{}", name(&shared, (1, Y, 0)));
        assert_eq!(name(&shared, (2, Y, 0)), "oak_planks");
        assert_eq!(name(&shared, (3, Y, 0)), "stone");
        shared.edit_block((0, Y, 1), 0).unwrap();
        run(&shared, 8);
        assert!(name(&shared, (0, Y, 0)).contains("extended=false"));
        assert_eq!(name(&shared, (1, Y, 0)), "oak_planks", "pulled back");
        assert_eq!(name(&shared, (3, Y, 0)), "stone");
        // Obsidian will not move.
        put(&shared, (2, Y, 0), "obsidian");
        put(&shared, (0, Y, 1), "redstone_block");
        run(&shared, 8);
        assert!(name(&shared, (0, Y, 0)).contains("extended=false"));
    }

    /// Neither half of a piston that is out stays without the other (`PistonHeadBlock`), and one
    /// drawing in keeps its base.
    #[test]
    fn a_piston_that_is_out_goes_as_a_whole() {
        for (kind, gone) in [("piston", (0, Y, 0)), ("piston", (1, Y, 0)), ("sticky_piston", (0, Y, 0)), ("sticky_piston", (1, Y, 0))] {
            let shared = flat();
            put(&shared, (0, Y, 0), &format!("{kind}[extended=false,facing=east]"));
            put(&shared, (0, Y, 1), "redstone_block");
            run(&shared, 8);
            assert!(name(&shared, (1, Y, 0)).starts_with("piston_head"));
            shared.take_block(gone).unwrap();
            crate::support::settle(&shared);
            run(&shared, 8);
            assert_eq!((name(&shared, (0, Y, 0)), name(&shared, (1, Y, 0))), ("air".to_owned(), "air".to_owned()), "{kind}, {gone:?} broken");
        }
        // Another block's going does nothing to it, and it draws in whole.
        for kind in ["piston", "sticky_piston"] {
            let shared = flat();
            put(&shared, (0, Y, 0), &format!("{kind}[extended=false,facing=up]"));
            put(&shared, (0, Y + 2, 0), "stone");
            put(&shared, (0, Y, 1), "redstone_block");
            run(&shared, 8);
            shared.edit_block((0, Y + 2, 0), 0).unwrap();
            crate::support::settle(&shared);
            assert!(name(&shared, (0, Y + 1, 0)).starts_with("piston_head"), "{kind}");
            shared.edit_block((0, Y, 1), 0).unwrap();
            run(&shared, 8);
            crate::support::settle(&shared);
            assert!(name(&shared, (0, Y, 0)).starts_with(&format!("{kind}[extended=false")), "{kind} {}", name(&shared, (0, Y, 0)));
            assert_eq!(name(&shared, (0, Y + 1, 0)), "air");
        }
    }

    #[test]
    fn a_pistons_blocks_are_three_ticks_on_their_way() {
        let shared = flat();
        put(&shared, (0, Y, 0), "sticky_piston[extended=false,facing=east]");
        put(&shared, (1, Y, 0), "oak_planks");
        put(&shared, (0, Y, 1), "redstone_block");
        // The tick it goes: the piston is out, and its head and the block are on their way.
        let mut gone = 0;
        while !name(&shared, (0, Y, 0)).contains("extended=true") {
            run(&shared, 1);
            gone += 1;
            assert!(gone < 6);
        }
        assert_eq!(name(&shared, (1, Y, 0)), "moving_piston[facing=east,type=sticky]");
        assert_eq!(name(&shared, (2, Y, 0)), "moving_piston[facing=east,type=normal]");
        run(&shared, 2);
        assert_eq!(name(&shared, (2, Y, 0)), "moving_piston[facing=east,type=normal]", "still on its way after two ticks");
        run(&shared, 1);
        assert!(name(&shared, (1, Y, 0)).starts_with("piston_head"));
        assert_eq!(name(&shared, (2, Y, 0)), "oak_planks");
        // Drawn back: the piston itself is a moving block while its head comes in, and the block with it.
        shared.edit_block((0, Y, 1), 0).unwrap();
        let mut gone = 0;
        while name(&shared, (0, Y, 0)).starts_with("sticky_piston") {
            run(&shared, 1);
            gone += 1;
            assert!(gone < 6);
        }
        assert_eq!(name(&shared, (0, Y, 0)), "moving_piston[facing=east,type=sticky]");
        assert_eq!(name(&shared, (1, Y, 0)), "moving_piston[facing=east,type=normal]");
        assert_eq!(name(&shared, (2, Y, 0)), "air");
        run(&shared, 3);
        assert!(name(&shared, (0, Y, 0)).contains("extended=false"));
        assert_eq!(name(&shared, (1, Y, 0)), "oak_planks");
        // What is on its way cannot be pushed by another piston, and is put down at once when the world is saved.
        put(&shared, (0, Y, 1), "redstone_block");
        while !name(&shared, (0, Y, 0)).contains("extended=true") {
            run(&shared, 1);
        }
        let v = View::new(&shared);
        assert_eq!(push_at(&v, (2, Y, 0), shared.world.block_at(2, Y, 0).unwrap()), Push::Stays);
        settle_moves(&shared);
        assert_eq!(name(&shared, (2, Y, 0)), "oak_planks");
        assert!(shared.redstone.moving.lock().unwrap().is_empty());
    }

    #[test]
    fn what_a_piston_moves_breaks_and_leaves() {
        let shared = flat();
        let is = |name: &str| push_of(&shared, shared.world.blocks().parse_state(name).unwrap());
        for name in ["oak_leaves", "torch", "stone_button", "moss_block", "redstone_wire", "shulker_box", "water", "red_bed"] {
            assert_eq!(is(name), Push::Breaks, "{name}");
        }
        for name in ["obsidian", "chest", "barrel", "anvil", "oak_sign", "nether_portal"] {
            assert_eq!(is(name), Push::Stays, "{name}");
        }
        assert_eq!((is("stone"), is("slime_block"), is("red_glazed_terracotta")), (Push::Moves, Push::Moves, Push::PushedOnly));
        let h = Y + 10;
        // Slime drags what is beside it, but no honey, glazed terracotta or leaves, and pushes what is before it.
        put(&shared, (0, h, 0), "sticky_piston[extended=false,facing=east]");
        put(&shared, (1, h, 0), "slime_block");
        put(&shared, (2, h, 0), "red_glazed_terracotta");
        put(&shared, (3, h, 0), "torch");
        put(&shared, (1, h + 1, 0), "oak_planks");
        put(&shared, (1, h, 1), "honey_block");
        put(&shared, (1, h, -1), "red_glazed_terracotta");
        let v = View::new(&shared);
        let (moving, broken) = resolve(&v, (0, h, 0), (1, 0, 0), true).unwrap();
        assert_eq!(moving.iter().map(|m| m.0).collect::<Vec<_>>(), [(1, h, 0), (2, h, 0), (1, h + 1, 0)]);
        assert_eq!(broken.iter().map(|m| m.0).collect::<Vec<_>>(), [(3, h, 0)]);
        // Nothing past twelve, and nothing through what stays.
        put(&shared, (3, h, 0), "chest");
        assert!(resolve(&v, (0, h, 0), (1, 0, 0), true).is_none());
        for x in 1..=13 {
            put(&shared, (x, h + 3, 0), "stone");
        }
        assert!(resolve(&v, (0, h + 3, 0), (1, 0, 0), true).is_none());
        put(&shared, (13, h + 3, 0), "air");
        assert_eq!(resolve(&v, (0, h + 3, 0), (1, 0, 0), true).unwrap().0.len(), 12);
    }

    #[test]
    fn a_sticky_piston_given_a_short_pulse_leaves_its_block_behind() {
        let shared = flat();
        put(&shared, (0, Y, 0), "sticky_piston[extended=false,facing=east]");
        put(&shared, (1, Y, 0), "oak_planks");
        put(&shared, (0, Y, 1), "redstone_block");
        while !name(&shared, (0, Y, 0)).contains("extended=true") {
            run(&shared, 1);
        }
        // The power goes while the block is still on its way.
        shared.edit_block((0, Y, 1), 0).unwrap();
        run(&shared, 8);
        assert!(name(&shared, (0, Y, 0)).contains("extended=false"), "{}", name(&shared, (0, Y, 0)));
        assert_eq!(name(&shared, (1, Y, 0)), "air", "the head is gone");
        assert_eq!(name(&shared, (2, Y, 0)), "oak_planks", "let go of where it was going");
    }

    #[test]
    fn a_piston_carries_along_whoever_stands_before_it() {
        let shared = flat();
        // A player in front of the head, and one in front of the block a second piston pushes.
        for (n, name, at) in [(61u128, "Front", (1.5, f64::from(Y), 0.5)), (62, "Beyond", (2.5, f64::from(Y), 10.5)), (63, "Aside", (1.5, f64::from(Y), 3.5))] {
            let slot = shared.players.reserve(uuid::Uuid::from_u128(n), name, shared.next_entity_id()).unwrap();
            slot.announce();
            shared.players.teleport(name, at);
            std::mem::forget(slot);
        }
        put(&shared, (0, Y, 0), "piston[extended=false,facing=east]");
        put(&shared, (0, Y, 1), "redstone_block");
        put(&shared, (0, Y, 10), "piston[extended=false,facing=east]");
        put(&shared, (1, Y, 10), "stone");
        put(&shared, (0, Y, 11), "redstone_block");
        let at = |name: &str| shared.players.position_of(name).unwrap().1;
        let mut halfway = false;
        let mut before = at("Front").0;
        for _ in 0..6 {
            run(&shared, 1);
            let now = at("Front").0;
            if (now - before).abs() > 0.001 && (now - 2.31).abs() > 0.001 {
                halfway = true;
            }
            before = now;
        }
        assert!(halfway, "whoever stands in the way slides part of the way, not all at once");
        assert!((at("Front").0 - 2.31).abs() < 0.001 && at("Front").2 == 0.5, "{:?}", at("Front"));
        assert!((at("Beyond").0 - 3.31).abs() < 0.001, "{:?}", at("Beyond"));
        assert_eq!(at("Aside"), (1.5, f64::from(Y), 3.5), "nothing came their way");
        // Standing on a piston that points up, one is lifted.
        assert_eq!(crate::physics::carried_out((0.5, 5.0, 0.5), 0.6, 1.8, (0, 5, 0), (0, 1, 0)), Some((0.5, 6.01, 0.5)));
        assert_eq!(crate::physics::carried_out((0.5, 5.0, 0.5), 0.6, 1.8, (0, 6, 0), (0, -1, 0)), Some((0.5, 6.0 - 1.8 - 0.01, 0.5)));
        assert_eq!(crate::physics::carried_out((0.5, 5.0, 0.5), 0.6, 1.8, (2, 5, 0), (1, 0, 0)), None);
    }

    #[test]
    fn slime_drags_what_is_stuck_to_it_and_a_tripwire_pulls_its_hooks() {
        let shared = flat();
        // Off the ground: slime on the floor would drag the whole floor.
        const U: i32 = Y + 3;
        put(&shared, (0, U, 0), "sticky_piston[extended=false,facing=east]");
        put(&shared, (1, U, 0), "slime_block");
        put(&shared, (1, U + 1, 0), "stone");
        put(&shared, (1, U, 1), "oak_planks");
        put(&shared, (-1, U, 0), "redstone_block");
        run(&shared, 8);
        assert_eq!(name(&shared, (2, U, 0)), "slime_block");
        assert_eq!(name(&shared, (2, U + 1, 0)), "stone", "carried on top");
        assert_eq!(name(&shared, (2, U, 1)), "oak_planks", "dragged at the side");
        shared.edit_block((-1, U, 0), 0).unwrap();
        run(&shared, 8);
        assert_eq!(name(&shared, (1, U, 0)), "slime_block", "pulled back");
        assert_eq!(name(&shared, (1, U + 1, 0)), "stone");
        // Two hooks with string between them, each on a block.
        put(&shared, (9, Y, 0), "stone");
        put(&shared, (15, Y, 0), "stone");
        put(&shared, (10, Y, 0), "tripwire_hook[attached=false,facing=east,powered=false]");
        for x in 11..14 {
            put(&shared, (x, Y, 0), "tripwire[attached=false,disarmed=false,east=false,north=false,powered=false,south=false,west=false]");
        }
        put(&shared, (14, Y, 0), "tripwire_hook[attached=false,facing=west,powered=false]");
        run(&shared, 2);
        assert!(name(&shared, (10, Y, 0)).contains("attached=true"), "{}", name(&shared, (10, Y, 0)));
        assert!(name(&shared, (12, Y, 0)).contains("east=true"));
        put(&shared, (12, Y, 0), "tripwire[attached=true,disarmed=false,east=true,north=false,powered=true,south=false,west=true]");
        run(&shared, 2);
        assert!(name(&shared, (14, Y, 0)).contains("powered=true"), "{}", name(&shared, (14, Y, 0)));
    }

    #[test]
    fn a_target_answers_an_arrow_and_a_sculk_sensor_hears_blocks_change() {
        let shared = flat();
        put(&shared, (0, Y, 0), "target[power=0]");
        run(&shared, 1);
        hit_target(&shared, (0, Y, 0), (0.5, f64::from(Y) + 0.5, 0.0));
        assert!(name(&shared, (0, Y, 0)).contains("power=15"), "{}", name(&shared, (0, Y, 0)));
        run(&shared, 22);
        assert!(name(&shared, (0, Y, 0)).contains("power=0"), "{}", name(&shared, (0, Y, 0)));
        put(&shared, (10, Y, 0), "sculk_sensor[power=0,sculk_sensor_phase=inactive,waterlogged=false]");
        run(&shared, 2);
        put(&shared, (13, Y, 0), "stone");
        run(&shared, 2);
        let s = name(&shared, (10, Y, 0));
        assert!(s.contains("phase=active") && !s.contains("power=0"), "{s}");
        run(&shared, 45);
        assert!(name(&shared, (10, Y, 0)).contains("phase=inactive"), "{}", name(&shared, (10, Y, 0)));
        // Wool put down makes no sound, and muffles what happens behind it; from another side the sensor still hears.
        put(&shared, (11, Y, 0), "white_wool");
        run(&shared, 2);
        assert!(name(&shared, (10, Y, 0)).contains("phase=inactive"), "wool is silent");
        shared.edit_block((13, Y, 0), 0).unwrap();
        run(&shared, 2);
        assert!(name(&shared, (10, Y, 0)).contains("phase=inactive"), "behind the wool");
        put(&shared, (10, Y, 3), "stone");
        run(&shared, 2);
        assert!(name(&shared, (10, Y, 0)).contains("phase=active"));
    }

    #[test]
    fn doors_lamps_and_note_blocks_follow_power() {
        let shared = flat();
        put(&shared, (0, Y, 0), "oak_door[facing=north,half=lower,hinge=left,open=false,powered=false]");
        put(&shared, (0, Y + 1, 0), "oak_door[facing=north,half=upper,hinge=left,open=false,powered=false]");
        put(&shared, (3, Y, 0), "note_block");
        put(&shared, (1, Y, 0), "stone_button[face=floor,facing=north,powered=true]");
        put(&shared, (4, Y, 0), "redstone_torch[lit=true]");
        run(&shared, 2);
        assert!(name(&shared, (0, Y + 1, 0)).contains("open=true"));
        assert!(name(&shared, (3, Y, 0)).contains("powered=true"));
        // The button pops out on its own after a second.
        shared.schedule(20, (1, Y, 0));
        run(&shared, 25);
        assert!(name(&shared, (1, Y, 0)).contains("powered=false"));
        assert!(name(&shared, (0, Y, 0)).contains("open=false"));
    }

    #[test]
    fn an_observer_pulses_and_a_comparator_reads_a_chest() {
        let shared = flat();
        put(&shared, (0, Y, 0), "observer[facing=north,powered=false]");
        put(&shared, (0, Y, 1), "redstone_lamp[lit=false]");
        put(&shared, (0, Y, -1), "stone");
        run(&shared, 3);
        assert!(name(&shared, (0, Y, 0)).contains("powered=true"), "{}", name(&shared, (0, Y, 0)));
        run(&shared, 1);
        assert!(name(&shared, (0, Y, 1)).contains("lit=true"));
        run(&shared, 10);
        assert!(name(&shared, (0, Y, 0)).contains("powered=false"));
        // A chest with one stack of 64 in 27 slots reads as 1.
        put(&shared, (5, Y, 0), "chest[facing=north,type=single,waterlogged=false]");
        shared.world.entities().create_chest((5, Y, 0));
        let mut items = vec![vec![0u8]; 27];
        items[0] = crate::drops::stack_of(crate::drops::item_named("stone").unwrap(), 64);
        items[1] = crate::drops::stack_of(crate::drops::item_named("stone").unwrap(), 64);
        shared.world.entities().set_chest((5, Y, 0), items);
        put(&shared, (6, Y, 0), "comparator[facing=west,mode=compare,powered=false]");
        put(&shared, (7, Y, 0), "redstone_wire[north=side,south=side,east=side,west=side,power=0]");
        run(&shared, 4);
        assert!(name(&shared, (7, Y, 0)).contains("power=2"), "{}", name(&shared, (7, Y, 0)));
    }

    #[test]
    fn a_comparator_takes_the_stronger_of_a_container_and_rear_power() {
        let shared = flat();
        // An empty chest gives no fill, but a powered repeater pointing into it
        // puts weak redstone power on it, which the comparator must also read.
        put(&shared, (3, Y, 0), "redstone_block");
        put(&shared, (4, Y, 0), "repeater[delay=1,facing=west,locked=false,powered=true]");
        put(&shared, (5, Y, 0), "chest[facing=north,type=single,waterlogged=false]");
        shared.world.entities().create_chest((5, Y, 0));
        put(&shared, (6, Y, 0), "comparator[facing=west,mode=compare,powered=false]");
        put(&shared, (7, Y, 0), "redstone_wire[north=side,south=side,east=side,west=side,power=0]");
        run(&shared, 8);
        assert_eq!(shared.redstone.outputs.lock().unwrap().get(&(6, Y, 0)).copied(), Some(15));
        assert!(name(&shared, (7, Y, 0)).contains("power=15"), "{}", name(&shared, (7, Y, 0)));
    }

    #[test]
    fn only_a_diode_on_its_side_locks_a_repeater() {
        let shared = flat();
        // The repeater's back (input) is west, its output east into the lamp.
        put(&shared, (1, Y, 0), "redstone_block");
        put(&shared, (2, Y, 0), "repeater[delay=1,facing=west,locked=false,powered=false]");
        put(&shared, (3, Y, 0), "redstone_lamp[lit=false]");
        // Power on the side from a redstone block or wire does not lock it.
        put(&shared, (2, Y, 2), "redstone_block");
        put(&shared, (2, Y, 1), "redstone_wire[north=side,south=side,east=side,west=side,power=0]");
        run(&shared, 8);
        assert!(name(&shared, (2, Y, 1)).contains("power=15"), "{}", name(&shared, (2, Y, 1)));
        assert!(name(&shared, (2, Y, 0)).contains("locked=false"), "{}", name(&shared, (2, Y, 0)));
        assert!(name(&shared, (3, Y, 0)).contains("lit=true"), "{}", name(&shared, (3, Y, 0)));
        // A redstone block touching its side does not lock it either.
        put(&shared, (2, Y, 1), "redstone_block");
        run(&shared, 4);
        assert!(name(&shared, (2, Y, 0)).contains("locked=false"), "{}", name(&shared, (2, Y, 0)));
        // Only a diode whose output points into its side locks it.
        put(&shared, (2, Y, 1), "repeater[delay=1,facing=south,locked=false,powered=false]");
        run(&shared, 8);
        assert!(name(&shared, (2, Y, 0)).contains("locked=true"), "{}", name(&shared, (2, Y, 0)));
        put(&shared, (2, Y, 2), "air");
        run(&shared, 4);
        assert!(name(&shared, (2, Y, 0)).contains("locked=false"), "{}", name(&shared, (2, Y, 0)));
    }

    #[test]
    fn a_wooden_plate_feels_an_item_and_a_stone_one_does_not() {
        let shared = flat();
        put(&shared, (0, Y, 0), "oak_pressure_plate");
        put(&shared, (4, Y, 0), "stone_pressure_plate");
        put(&shared, (8, Y, 0), "light_weighted_pressure_plate");
        for x in [0, 4, 8] {
            let stack = crate::menu::Stack::new(crate::drops::item_named("stone").unwrap(), 1).to_raw();
            shared.drops.spawn_moving(&shared.players, shared.next_entity_id(), (f64::from(x) + 0.5, f64::from(Y) + 0.02, 0.5), (0.0, 0.0, 0.0), stack, 0);
        }
        run(&shared, 11);
        assert!(name(&shared, (0, Y, 0)).contains("powered=true"));
        assert!(name(&shared, (4, Y, 0)).contains("powered=false"));
        assert!(name(&shared, (8, Y, 0)).contains("power=1"));
    }

    #[test]
    fn cutting_a_string_gives_a_pulse_unless_it_is_disarmed() {
        let shared = flat();
        let hooks = [(0, Y + 1, 0), (4, Y + 1, 0)];
        let lay = || {
            put(&shared, (-1, Y + 1, 0), "stone");
            put(&shared, (5, Y + 1, 0), "stone");
            put(&shared, hooks[0], "tripwire_hook[facing=east]");
            put(&shared, hooks[1], "tripwire_hook[facing=west]");
            for x in 1..4 {
                put(&shared, (x, Y + 1, 0), "tripwire");
            }
            run(&shared, 12);
        };
        lay();
        assert!(name(&shared, hooks[0]).contains("attached=true"), "{}", name(&shared, hooks[0]));
        put(&shared, (2, Y + 1, 0), "air");
        run(&shared, 2);
        assert!(hooks.iter().all(|h| name(&shared, *h).contains("powered=true")));
        run(&shared, 12);
        assert!(hooks.iter().all(|h| name(&shared, *h).contains("powered=false")));
        lay();
        let string = shared.world.block_at(2, Y + 1, 0).unwrap();
        shared.edit_block((2, Y + 1, 0), shared.world.blocks().changed(string, &[("disarmed", "true")])).unwrap();
        put(&shared, (2, Y + 1, 0), "air");
        run(&shared, 2);
        assert!(hooks.iter().all(|h| name(&shared, *h).contains("powered=false")));
    }

    #[test]
    fn note_blocks_take_after_what_is_under_and_heads_follow_power() {
        let shared = flat();
        let of = |under: &str| instrument_of(under);
        assert_eq!([of("stone"), of("oak_planks"), of("gold_block"), of("dirt")], ["basedrum", "bass", "bell", "harp"]);
        put(&shared, (0, Y, 0), "dragon_head");
        put(&shared, (1, Y, 0), "redstone_block");
        run(&shared, 3);
        assert!(name(&shared, (0, Y, 0)).contains("powered=true"));
        put(&shared, (1, Y, 0), "air");
        run(&shared, 3);
        assert!(name(&shared, (0, Y, 0)).contains("powered=false"));
        // A comparator reads a bulb.
        put(&shared, (5, Y, 0), "copper_bulb[lit=true]");
        put(&shared, (6, Y, 0), "comparator[facing=west]");
        run(&shared, 6);
        assert!(name(&shared, (6, Y, 0)).contains("powered=true"));
    }
}
