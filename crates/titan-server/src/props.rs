//! Entities that are placed rather than born: item frames, paintings, armor
//! stands, the text, item and block displays data packs build with, and
//! interactions (boxes that notice clicks).
//!
//! Each keeps its fields as the game's own NBT, tidied so that every field is
//! there with the right type; what players are shown is worked out from that.
//! So `/summon`, `/data` and the world files all speak of the same thing.
//!
//! They are sent along with the chunk they are in and forgotten with it, since
//! a world may have many thousands of them. Kept in `props.dat` in the
//! dimension's folder, and in the game's own `entities` files.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard, OnceLock};

use titan_protocol::packets::play::{DataEntry, EntityEvent, EntityPositionSync, RemoveEntities, SetEntityData, SetEquipment, SetPassengers, SpawnObject};
use uuid::Uuid;

use crate::nbt::{Tag, compound};
use crate::physics::{Aabb, Body, Build, Intent, World};
use crate::players::frame;
use crate::script::snbt::{number, put};
use crate::script::{rich, uuid_of, uuid_tag};
use crate::state::Shared;

type Pos = (i32, i32, i32);
type V3 = (f64, f64, f64);
type Fields = Vec<(String, Tag)>;
type Chunk = (i32, i32);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Frame,
    GlowFrame,
    Painting,
    Stand,
    Text,
    Item,
    Block,
    Interaction,
    Cushion,
}

/// The names of every kind of thing that stands or hangs.
pub fn kind_names() -> Vec<&'static str> {
    KINDS.iter().map(|k| k.1).collect()
}

/// Each kind's name and its number among the game's entity types.
const KINDS: [(Kind, &str, i32); 9] = [
    (Kind::Frame, "item_frame", 76),
    (Kind::GlowFrame, "glow_item_frame", 62),
    (Kind::Painting, "painting", 96),
    (Kind::Stand, "armor_stand", 5),
    (Kind::Text, "text_display", 137),
    (Kind::Item, "item_display", 75),
    (Kind::Block, "block_display", 15),
    (Kind::Interaction, "interaction", 72),
    (Kind::Cushion, "cushion", 33),
];

impl Kind {
    pub fn named(name: &str) -> Option<Self> {
        KINDS.iter().find(|k| k.1 == name).map(|k| k.0)
    }

    fn row(self) -> &'static (Kind, &'static str, i32) {
        KINDS.iter().find(|k| k.0 == self).unwrap_or(&KINDS[0])
    }

    pub fn name(self) -> &'static str {
        self.row().1
    }

    fn frame(self) -> bool {
        matches!(self, Kind::Frame | Kind::GlowFrame)
    }

    /// Whether whatever breaks it leaves the thing itself, as an item.
    fn whole(self) -> bool {
        self.hangs() || self == Kind::Cushion
    }

    fn hangs(self) -> bool {
        self.frame() || self == Kind::Painting
    }

    fn display(self) -> bool {
        matches!(self, Kind::Text | Kind::Item | Kind::Block)
    }
}

/// The steps for the game's numbers for directions (down, up, north, south, west, east).
const FACES: [Pos; 6] = [(0, -1, 0), (0, 1, 0), (0, 0, -1), (0, 0, 1), (-1, 0, 0), (1, 0, 0)];
/// The same directions as they are numbered on the flat (south 0, west 1, north 2, east 3).
const FLAT: [i32; 6] = [0, 0, 2, 0, 1, 3];

/// The worn and held things of an armor stand by the number packets give their slots.
pub const SLOTS: [&str; 6] = ["mainhand", "offhand", "feet", "legs", "chest", "head"];
/// The bit of each slot in `DisabledSlots`.
const BITS: [u32; 6] = [0, 5, 1, 2, 3, 4];

/// How often a hanging thing looks at what it hangs on, and a standing stand at its floor.
const HANG_CHECK: u64 = 100;
const STAND_CHECK: u64 = 10;
/// How far off a player may be from what they click.
const REACH: f64 = 7.0;

struct Prop {
    id: i32,
    uuid: Uuid,
    kind: Kind,
    /// Its feet, or a hanging thing's middle.
    pos: V3,
    rot: (f32, f32),
    nbt: Fields,
    /// Where a hanging thing hangs, and which way it faces.
    cell: Pos,
    facing: u8,
    /// How an armor stand is falling, and whether it has come to rest.
    vel: V3,
    on_ground: bool,
    fall: f64,
    resting: bool,
    health: f32,
    /// Ticks it burns for yet.
    fire: i32,
    last_hit: i64,
    /// The entity it rides, and the player who rides it.
    mount: Option<i32>,
    rider: Option<(Uuid, i32)>,
}

#[derive(Default)]
struct List {
    all: BTreeMap<i32, Prop>,
    /// Which are in each chunk.
    at: HashMap<Chunk, Vec<i32>>,
    /// Those that ride something.
    riding: HashSet<i32>,
}

impl List {
    fn add(&mut self, p: Prop) {
        self.at.entry(chunk(p.pos)).or_default().push(p.id);
        if p.mount.is_some() {
            self.riding.insert(p.id);
        }
        self.all.insert(p.id, p);
    }

    fn take(&mut self, id: i32) -> Option<Prop> {
        let p = self.all.remove(&id)?;
        self.leave(chunk(p.pos), id);
        self.riding.remove(&id);
        Some(p)
    }

    fn leave(&mut self, from: Chunk, id: i32) {
        if let Some(l) = self.at.get_mut(&from) {
            l.retain(|i| *i != id);
            if l.is_empty() {
                self.at.remove(&from);
            }
        }
    }

    /// Those whose boxes might touch this one.
    fn near<'a>(&'a self, b: &Aabb) -> impl Iterator<Item = &'a Prop> {
        // The largest things reach a little out of their chunk.
        let lo = |v: f64| (v - 3.0).floor() as i32 >> 4;
        let hi = |v: f64| (v + 3.0).floor() as i32 >> 4;
        let (x, z) = (lo(b.min[0])..=hi(b.max[0]), (lo(b.min[2]), hi(b.max[2])));
        x.flat_map(move |x| (z.0..=z.1).map(move |z| (x, z))).filter_map(|c| self.at.get(&c)).flatten().filter_map(|id| self.all.get(id))
    }
}

#[derive(Default)]
pub struct Props {
    list: Mutex<List>,
    folder: Mutex<Option<std::path::PathBuf>>,
    loaded: OnceLock<()>,
    dirty: AtomicBool,
}

/// What came of a right-click.
#[derive(Debug, PartialEq, Eq)]
pub enum Used {
    /// Nothing here for it: another hand may try.
    Pass,
    /// It did something, and the hand keeps what it holds.
    Kept,
    /// One of what is in hand went into it.
    One,
    /// The hand now holds this.
    Swapped(Vec<u8>),
}

/// One as commands see it.
pub struct Seen {
    pub id: i32,
    pub uuid: Uuid,
    pub kind: &'static str,
    pub name: Option<String>,
    pub pos: V3,
    pub rot: (f32, f32),
    pub eye: f64,
    pub size: (f64, f64),
    pub tags: Vec<String>,
    pub riders: Vec<i32>,
    pub mount: Option<i32>,
    /// Who last struck and who last used an interaction.
    pub touched: (Option<Uuid>, Option<Uuid>),
}

fn chunk(p: V3) -> Chunk {
    ((p.0 / 16.0).floor() as i32, (p.2 / 16.0).floor() as i32)
}

fn cell(p: V3) -> Pos {
    (p.0.floor() as i32, p.1.floor() as i32, p.2.floor() as i32)
}

fn get<'a>(f: &'a Fields, key: &str) -> Option<&'a Tag> {
    f.iter().find(|(k, _)| k == key).map(|(_, v)| v)
}

fn whole(f: &Fields, key: &str) -> i32 {
    get(f, key).and_then(number).unwrap_or(0.0) as i32
}

fn is(f: &Fields, key: &str) -> bool {
    whole(f, key) != 0
}

fn fraction(f: &Fields, key: &str) -> f32 {
    get(f, key).and_then(number).unwrap_or(0.0) as f32
}

/// A stack as the game's NBT, or none for an empty hand.
fn item_nbt(stack: &[u8]) -> Option<Tag> {
    crate::container::item_of(stack)?;
    let Tag::Compound(mut f) = crate::playerdata::item_tag(0, stack)? else { return None };
    f.retain(|(k, _)| k != "Slot");
    Some(Tag::Compound(f))
}

fn stack_of(tag: Option<&Tag>) -> Vec<u8> {
    tag.and_then(crate::playerdata::item_from_tag).filter(|s| crate::container::item_of(s).is_some()).unwrap_or_else(|| vec![0])
}

fn empty(stack: &[u8]) -> bool {
    crate::container::item_of(stack).is_none()
}

/// The paintings there are: name, width, height, and whether a painting put up may turn out to be it.
fn paintings() -> &'static [(&'static str, i32, i32, bool)] {
    static ALL: OnceLock<Vec<(&'static str, i32, i32, bool)>> = OnceLock::new();
    ALL.get_or_init(|| {
        include_str!("../data/paintings.txt")
            .lines()
            .filter_map(|l| {
                let mut w = l.split(' ');
                Some((w.next()?, w.next()?.parse().ok()?, w.next()?.parse().ok()?, w.next().is_some()))
            })
            .filter(|(name, ..)| !crate::extras::of("painting_variant").any(|(n, _)| n == *name))
            .chain(crate::extras::of("painting_variant").map(|(name, p)| {
                let long = |key: &str| p[key].as_i64().unwrap_or(1).clamp(1, 16) as i32;
                (name, long("width"), long("height"), crate::script::packs::in_tag("painting_variant", "placeable", name) || crate::extras::get().tagged("painting_variant", "placeable", name))
            }))
            .collect()
    })
}

fn painting(f: &Fields) -> usize {
    let name = get(f, "variant").and_then(Tag::as_str).unwrap_or("");
    paintings().iter().position(|p| p.0 == name.trim_start_matches("minecraft:")).unwrap_or(0)
}

// ---- NBT ----

/// The words a field may be, the first being what it is when nothing is said.
fn one_of(t: &Tag, key: &str, words: &[&str]) -> Tag {
    let said = t.get(key).and_then(Tag::as_str).filter(|s| words.contains(s));
    Tag::String(said.unwrap_or(words[0]).to_owned())
}

const BILLBOARDS: [&str; 4] = ["fixed", "vertical", "horizontal", "center"];
const ITEM_POSES: [&str; 10] = ["none", "thirdperson_lefthand", "thirdperson_righthand", "firstperson_lefthand", "firstperson_righthand", "head", "gui", "ground", "fixed", "on_shelf"];
/// An armor stand's limbs and how they are held when nothing is said.
const LIMBS: [(&str, [f32; 3]); 6] = [("Head", [0.0; 3]), ("Body", [0.0; 3]), ("LeftArm", [-10.0, 0.0, -10.0]), ("RightArm", [-15.0, 0.0, 10.0]), ("LeftLeg", [-1.0, 0.0, -1.0]), ("RightLeg", [1.0, 0.0, 1.0])];

/// So many numbers in a list, if that is what it is.
fn numbers<const N: usize>(t: Option<&Tag>) -> Option<[f32; N]> {
    let l: Vec<f32> = t?.as_list()?.iter().filter_map(number).map(|n| n as f32).filter(|n| n.is_finite()).collect();
    l.try_into().ok()
}

fn floats(v: &[f32]) -> Tag {
    Tag::List(v.iter().map(|n| Tag::Float(*n)).collect())
}

/// A thing's fields from its NBT: every one the game keeps for its kind, in the game's
/// types, and what it does not know left out.
fn settled(kind: Kind, t: &Tag) -> Fields {
    let mut f: Fields = Vec::new();
    let num = |k: &str| t.get(k).and_then(number).filter(|n| n.is_finite());
    let flag = |k: &str| Tag::Byte(i8::from(num(k).is_some_and(|n| n != 0.0)));
    let int = |k: &str, usual: i32| Tag::Int(num(k).map_or(usual, |n| n as i64 as i32));
    let float = |k: &str, usual: f32| Tag::Float(num(k).map_or(usual, |n| n as f32));
    let mut put = |k: &str, v: Tag| f.push((k.to_owned(), v));
    for k in ["CustomNameVisible", "Silent", "NoGravity", "Glowing", "HasVisualFire", "Invulnerable"] {
        if num(k).is_some_and(|n| n != 0.0) {
            put(k, Tag::Byte(1));
        }
    }
    if let Some(name) = t.get("CustomName").and_then(rich::sound) {
        put("CustomName", name);
    }
    if let Some(Tag::List(tags)) = t.get("Tags") {
        let mut tags: Vec<Tag> = tags.iter().filter(|t| t.as_str().is_some()).cloned().collect();
        tags.truncate(1024);
        if !tags.is_empty() {
            put("Tags", Tag::List(tags));
        }
    }
    if let Some(Tag::Compound(data)) = t.get("data") {
        put("data", Tag::Compound(data.clone()));
    }
    let item = |k: &str| t.get(k).and_then(|i| item_nbt(&stack_of(Some(i))));
    if kind.frame() {
        if let Some(one) = crate::drops::with_count_one(&stack_of(t.get("Item"))).and_then(|s| item_nbt(&s)) {
            put("Item", one);
        }
        put("ItemRotation", Tag::Byte((num("ItemRotation").unwrap_or(0.0) as i32).rem_euclid(8) as i8));
        put("ItemDropChance", float("ItemDropChance", 1.0));
        put("Invisible", flag("Invisible"));
        put("Fixed", flag("Fixed"));
    }
    if kind == Kind::Painting {
        let mut named = Vec::new();
        named.extend(t.get("variant").cloned().map(|v| ("variant".to_owned(), v)));
        put("variant", Tag::String(format!("minecraft:{}", paintings()[painting(&named)].0)));
    }
    if kind == Kind::Stand {
        let mut worn = Vec::new();
        for name in SLOTS {
            if let Some(i) = t.get("equipment").and_then(|e| e.get(name)).and_then(|i| item_nbt(&stack_of(Some(i)))) {
                worn.push((name.to_owned(), i));
            }
        }
        if !worn.is_empty() {
            put("equipment", Tag::Compound(worn));
        }
        for k in ["Invisible", "Small", "ShowArms"] {
            put(k, flag(k));
        }
        put("DisabledSlots", int("DisabledSlots", 0));
        put("NoBasePlate", flag("NoBasePlate"));
        if num("Marker").is_some_and(|n| n != 0.0) {
            put("Marker", Tag::Byte(1));
        }
        let limbs = LIMBS.iter().map(|(k, usual)| ((*k).to_owned(), floats(&numbers::<3>(t.get("Pose").and_then(|p| p.get(k))).map_or(*usual, |v| v.map(|a| a % 360.0))))).collect();
        put("Pose", Tag::Compound(limbs));
    }
    if kind.display() {
        put("transformation", shape(t.get("transformation")).tag());
        put("billboard", one_of(t, "billboard", &BILLBOARDS));
        for k in ["interpolation_duration", "start_interpolation"] {
            put(k, int(k, 0));
        }
        put("teleport_duration", Tag::Int((num("teleport_duration").unwrap_or(0.0) as i32).clamp(0, 59)));
        for (k, usual) in [("view_range", 1.0), ("shadow_radius", 0.0), ("shadow_strength", 1.0), ("width", 0.0), ("height", 0.0)] {
            put(k, float(k, usual));
        }
        put("glow_color_override", int("glow_color_override", -1));
        if let Some(b) = t.get("brightness") {
            let part = |k: &str| b.get(k).and_then(number).map(|n| n as i32).filter(|n| (0..16).contains(n));
            if let (Some(block), Some(sky)) = (part("block"), part("sky")) {
                put("brightness", compound([("block", Tag::Int(block)), ("sky", Tag::Int(sky))]));
            }
        }
    }
    match kind {
        Kind::Text => {
            put("text", t.get("text").and_then(rich::sound).unwrap_or_else(|| Tag::String(String::new())));
            put("line_width", int("line_width", 200));
            put("background", int("background", 0x4000_0000));
            put("text_opacity", Tag::Byte(num("text_opacity").map_or(-1, |n| n as i64 as i8)));
            for k in ["shadow", "see_through", "default_background"] {
                put(k, flag(k));
            }
            put("alignment", one_of(t, "alignment", &["center", "left", "right"]));
        }
        Kind::Item => {
            if let Some(i) = item("item") {
                put("item", i);
            }
            put("item_display", one_of(t, "item_display", &ITEM_POSES));
        }
        Kind::Block => {
            let states = crate::anvil::States::get();
            put("block_state", states.entry(t.get("block_state").map_or(0, |b| states.lookup(b))));
        }
        Kind::Cushion => {
            put("color", one_of(t, "color", &crate::components::DYES));
        }
        Kind::Interaction => {
            put("width", float("width", 1.0));
            put("height", float("height", 1.0));
            put("response", flag("response"));
            for k in ["attack", "interaction"] {
                if let Some(a) = t.get(k) {
                    if let (Some(who), Some(when)) = (a.get("player").and_then(uuid_of), a.get("timestamp").and_then(number)) {
                        put(k, compound([("player", uuid_tag(who)), ("timestamp", Tag::Long(when as i64))]));
                    }
                }
            }
        }
        _ => {}
    }
    f
}

/// How a display is moved, turned and stretched.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Shape {
    moved: [f32; 3],
    left: [f32; 4],
    scale: [f32; 3],
    right: [f32; 4],
}

const UNTURNED: [f32; 4] = [0.0, 0.0, 0.0, 1.0];

impl Shape {
    fn tag(&self) -> Tag {
        compound([("translation", floats(&self.moved)), ("left_rotation", floats(&self.left)), ("scale", floats(&self.scale)), ("right_rotation", floats(&self.right))])
    }
}

/// A display's shape: its four parts, or a matrix of sixteen numbers (row by row) that is
/// taken apart into them.
fn shape(t: Option<&Tag>) -> Shape {
    let parts = || {
        let turn = |k: &str| {
            let t = t?.get(k)?;
            if let Some(q) = numbers::<4>(Some(t)) {
                return Some(unit(q));
            }
            let (angle, [x, y, z]) = (t.get("angle").and_then(number)? as f32, numbers::<3>(t.get("axis"))?);
            let s = (angle / 2.0).sin();
            Some([x * s, y * s, z * s, (angle / 2.0).cos()])
        };
        Some(Shape { moved: numbers(t?.get("translation"))?, left: turn("left_rotation")?, scale: numbers(t?.get("scale"))?, right: turn("right_rotation")? })
    };
    parts().or_else(|| numbers::<16>(t).and_then(|m| taken_apart(&m))).unwrap_or(Shape { moved: [0.0; 3], left: UNTURNED, scale: [1.0; 3], right: UNTURNED })
}

fn unit(q: [f32; 4]) -> [f32; 4] {
    let long = q.iter().map(|v| v * v).sum::<f32>().sqrt();
    if long > 0.0 && long.is_finite() { q.map(|v| v / long) } else { UNTURNED }
}

/// Quaternions one after the other (the second turned by the first).
fn times(a: [f32; 4], b: [f32; 4]) -> [f32; 4] {
    let ([ax, ay, az, aw], [bx, by, bz, bw]) = (a, b);
    [aw * bx + ax * bw + ay * bz - az * by, aw * by - ax * bz + ay * bw + az * bx, aw * bz + ax * by - ay * bx + az * bw, aw * bw - ax * bx - ay * by - az * bz]
}

/// A three by three matrix, by row and column.
type M3 = [[f32; 3]; 3];

fn product(a: &M3, b: &M3) -> M3 {
    std::array::from_fn(|r| std::array::from_fn(|c| (0..3).map(|k| a[r][k] * b[k][c]).sum()))
}

fn flipped(a: &M3) -> M3 {
    std::array::from_fn(|r| std::array::from_fn(|c| a[c][r]))
}

/// A turn about one axis by the sine and cosine of half its angle, as a quaternion and as a matrix.
fn about(axis: usize, (sin, cos): (f32, f32)) -> ([f32; 4], M3) {
    let mut q = [0.0, 0.0, 0.0, cos];
    q[axis] = sin;
    let (c, s) = (cos * cos - sin * sin, 2.0 * sin * cos);
    let (a, b) = ((axis + 1) % 3, (axis + 2) % 3);
    let mut m = [[0.0; 3]; 3];
    m[axis][axis] = 1.0;
    m[a][a] = c;
    m[b][b] = c;
    m[a][b] = -s;
    m[b][a] = s;
    (q, m)
}

fn half(sin: f32, cos: f32) -> (f32, f32) {
    let w = 1.0 / (sin * sin + cos * cos).sqrt();
    (w * sin, w * cos)
}

/// The game's `MatrixUtil.svdDecompose`: a matrix as a turn, a stretch and a turn.
fn taken_apart(m: &[f32; 16]) -> Option<Shape> {
    let by = 1.0 / m[15];
    if !by.is_finite() {
        return None;
    }
    let a: M3 = std::array::from_fn(|r| std::array::from_fn(|c| m[r * 4 + c] * by));
    let mut s = product(&flipped(&a), &a);
    let mut v = UNTURNED;
    let jacobi = |a11: f32, a12: f32, a22: f32| {
        let (sh, ch) = (a12, 2.0 * (a11 - a22));
        if (3.0 + 2.0 * 2.0f32.sqrt()) * sh * sh < ch * ch { half(sh, ch) } else { ((std::f32::consts::FRAC_PI_8).sin(), (std::f32::consts::FRAC_PI_8).cos()) }
    };
    for _ in 0..5 {
        for (axis, i, j) in [(2, 0, 1), (1, 0, 2), (0, 1, 2)] {
            if s[i][j] * s[i][j] + s[j][i] * s[j][i] > 1.0e-6 {
                let mut p = jacobi(s[i][i], 0.5 * (s[i][j] + s[j][i]), s[j][j]);
                if axis == 1 {
                    p.0 = -p.0;
                }
                let (q, t) = about(axis, p);
                v = times(v, q);
                s = product(&flipped(&t), &product(&s, &t));
            }
        }
    }
    v = unit(v);
    let (flat0, flat1) = (s[0][0] < 1.0e-6, s[1][1] < 1.0e-6);
    let mut b = product(&a, &turned(v));
    let givens = |a1: f32, a2: f32| {
        let p = a1.hypot(a2);
        let (mut sh, mut ch) = (if p > 1.0e-6 { a2 } else { 0.0 }, a1.abs() + p.max(1.0e-6));
        if a1 < 0.0 {
            std::mem::swap(&mut sh, &mut ch);
        }
        half(sh, ch)
    };
    let mut u = UNTURNED;
    let mut step = |b: &mut M3, axis: usize, p: (f32, f32)| {
        let (q, t) = about(axis, p);
        u = times(u, q);
        *b = product(&flipped(&t), b);
    };
    let p = if flat0 { givens(b[1][1], -b[0][1]) } else { givens(b[0][0], b[1][0]) };
    step(&mut b, 2, p);
    let p = if flat0 { givens(b[2][2], -b[0][2]) } else { givens(b[0][0], b[2][0]) };
    step(&mut b, 1, (-p.0, p.1));
    let p = if flat1 { givens(b[2][2], -b[1][2]) } else { givens(b[1][1], b[2][1]) };
    step(&mut b, 0, p);
    let shape = Shape { moved: [m[3] * by, m[7] * by, m[11] * by], left: u, scale: [b[0][0], b[1][1], b[2][2]], right: [-v[0], -v[1], -v[2], v[3]] };
    shape.left.iter().chain(&shape.scale).chain(&shape.right).all(|n| n.is_finite()).then_some(shape)
}

/// A quaternion as a matrix.
fn turned([x, y, z, w]: [f32; 4]) -> M3 {
    [
        [w * w + x * x - y * y - z * z, 2.0 * (x * y - z * w), 2.0 * (x * z + y * w)],
        [2.0 * (x * y + z * w), w * w - x * x + y * y - z * z, 2.0 * (y * z - x * w)],
        [2.0 * (x * z - y * w), 2.0 * (y * z + x * w), w * w - x * x - y * y + z * z],
    ]
}

// ---- what players are shown ----

/// One entry of an entity's data: its place, its type and its bytes.
type Shown = (u8, i32, Vec<u8>);

mod serial {
    pub const BYTE: i32 = 0;
    pub const INT: i32 = 1;
    pub const FLOAT: i32 = 3;
    pub const TEXT: i32 = 5;
    pub const MAYBE_TEXT: i32 = 6;
    pub const STACK: i32 = 7;
    pub const BOOL: i32 = 8;
    pub const ANGLES: i32 = 9;
    pub const DIRECTION: i32 = 12;
    pub const BLOCK: i32 = 14;
    pub const PAINTING: i32 = 34;
    pub const DYE: i32 = 43;
    pub const VECTOR: i32 = 39;
    pub const QUATERNION: i32 = 40;
}

/// Where displays keep the tick their next change starts from.
const START: u8 = 8;

/// All of a thing's entity data, from its fields.
fn shown(kind: Kind, f: &Fields, facing: u8, burning: bool) -> Vec<Shown> {
    use serial::*;
    use titan_protocol::WriteExt;
    let mut out: Vec<Shown> = Vec::new();
    let var = |n: i32| {
        let mut b = Vec::new();
        b.write_varint(n);
        b
    };
    let floats = |v: &[f32]| v.iter().flat_map(|n| n.to_be_bytes()).collect::<Vec<u8>>();
    let mut put = |at: u8, kind: i32, bytes: Vec<u8>| out.push((at, kind, bytes));
    let flags = u8::from(burning || is(f, "HasVisualFire")) | if is(f, "Invisible") { 0x20 } else { 0 } | if is(f, "Glowing") { 0x40 } else { 0 };
    put(0, BYTE, vec![flags]);
    let name = get(f, "CustomName").map_or_else(|| vec![0], |n| [vec![1], crate::nbt::write_network(n)].concat());
    put(2, MAYBE_TEXT, name);
    for (at, k) in [(3, "CustomNameVisible"), (4, "Silent"), (5, "NoGravity")] {
        put(at, BOOL, vec![u8::from(is(f, k))]);
    }
    if kind.hangs() {
        put(8, DIRECTION, var(i32::from(facing)));
    }
    match kind {
        Kind::Frame | Kind::GlowFrame => {
            put(9, STACK, stack_of(get(f, "Item")));
            put(10, INT, var(whole(f, "ItemRotation")));
        }
        Kind::Painting => put(9, PAINTING, var(painting(f) as i32 + 1)),
        Kind::Stand => {
            let look = [("Small", 1), ("ShowArms", 4), ("NoBasePlate", 8), ("Marker", 16)].iter().filter(|(k, _)| is(f, k)).map(|k| k.1).sum::<u8>();
            put(15, BYTE, vec![look]);
            for (i, (k, usual)) in LIMBS.iter().enumerate() {
                put(16 + i as u8, ANGLES, floats(&numbers::<3>(get(f, "Pose").and_then(|p| p.get(k))).unwrap_or(*usual)));
            }
        }
        Kind::Interaction => {
            put(8, FLOAT, floats(&[fraction(f, "width")]));
            put(9, FLOAT, floats(&[fraction(f, "height")]));
            put(10, BOOL, vec![u8::from(is(f, "response"))]);
        }
        Kind::Cushion => {
            put(8, DYE, var(dyed(f) as i32));
        }
        Kind::Text | Kind::Item | Kind::Block => {
            for (at, k) in [(START, "start_interpolation"), (9, "interpolation_duration"), (10, "teleport_duration"), (22, "glow_color_override")] {
                put(at, INT, var(whole(f, k)));
            }
            let s = shape(get(f, "transformation"));
            put(11, VECTOR, floats(&s.moved));
            put(12, VECTOR, floats(&s.scale));
            put(13, QUATERNION, floats(&s.left));
            put(14, QUATERNION, floats(&s.right));
            let word = |k: &str, list: &[&str]| get(f, k).and_then(Tag::as_str).and_then(|w| list.iter().position(|b| *b == w)).unwrap_or(0) as u8;
            put(15, BYTE, vec![word("billboard", &BILLBOARDS)]);
            let light = get(f, "brightness").map_or(-1, |b| {
                let part = |k: &str| b.get(k).and_then(Tag::as_int).unwrap_or(0);
                part("block") << 4 | part("sky") << 20
            });
            put(16, INT, var(light));
            for (at, k) in [(17, "view_range"), (18, "shadow_radius"), (19, "shadow_strength"), (20, "width"), (21, "height")] {
                put(at, FLOAT, floats(&[fraction(f, k)]));
            }
            match kind {
                Kind::Text => {
                    put(23, TEXT, crate::nbt::write_network(get(f, "text").unwrap_or(&Tag::String(String::new()))));
                    put(24, INT, var(whole(f, "line_width")));
                    put(25, INT, var(whole(f, "background")));
                    put(26, BYTE, vec![whole(f, "text_opacity") as u8]);
                    let style = [("shadow", 1), ("see_through", 2), ("default_background", 4)].iter().filter(|(k, _)| is(f, k)).map(|k| k.1).sum::<u8>();
                    put(27, BYTE, vec![style | word("alignment", &["center", "left", "right"]) << 3]);
                }
                Kind::Item => {
                    put(23, STACK, stack_of(get(f, "item")));
                    put(24, BYTE, vec![word("item_display", &ITEM_POSES)]);
                }
                _ => put(23, BLOCK, var(get(f, "block_state").map_or(0, |b| i32::from(crate::anvil::States::get().lookup(b))))),
            }
        }
    }
    out
}

impl Prop {
    fn new(shared: &Shared, kind: Kind, pos: V3, rot: (f32, f32), tag: &Tag) -> Self {
        let mut p = Self { id: shared.next_entity_id(), uuid: tag.get("UUID").and_then(uuid_of).unwrap_or_else(Uuid::new_v4), kind, pos, rot, nbt: settled(kind, tag), cell: cell(pos), facing: 3, vel: (0.0, 0.0, 0.0), on_ground: false, fall: 0.0, resting: kind != Kind::Stand, health: 20.0, fire: 0, last_hit: i64::MIN / 2, mount: None, rider: None };
        p.read_rest(tag);
        p
    }

    /// What of its NBT is not among its fields: how it hangs, falls and burns.
    fn read_rest(&mut self, tag: &Tag) {
        let num = |k: &str| tag.get(k).and_then(number);
        if self.kind.hangs() {
            let at: Vec<i32> = match tag.get("block_pos") {
                Some(Tag::IntArray(v)) => v.clone(),
                Some(Tag::List(l)) => l.iter().filter_map(Tag::as_int).collect(),
                _ => Vec::new(),
            };
            // One too far from where it says it is is not believed, as in the game.
            if let [x, y, z] = at[..] {
                if (f64::from(x) - self.pos.0).abs() < 16.0 && (f64::from(y) - self.pos.1).abs() < 16.0 && (f64::from(z) - self.pos.2).abs() < 16.0 {
                    self.cell = (x, y, z);
                }
            }
            let flat = |n: f64| [3, 4, 2, 5][(n as i32).rem_euclid(4) as usize];
            self.facing = if self.kind == Kind::Painting { num("facing").map_or(3, flat) } else { num("Facing").map_or(0, |n| (n as i32).rem_euclid(6) as u8) };
            self.hang();
        } else {
            self.health = num("Health").map_or(self.health, |n| (n as f32).clamp(0.0, 20.0));
            self.fire = num("Fire").map_or(0, |n| (n as i32).max(0));
            if let Some([x, y, z]) = numbers::<3>(tag.get("Motion")) {
                self.vel = (f64::from(x), f64::from(y), f64::from(z));
            }
            self.resting = self.kind != Kind::Stand;
        }
    }

    /// Puts a hanging thing where the middle of its box is, looking away from the wall.
    fn hang(&mut self) {
        let b = self.bounds();
        self.pos = ((b.min[0] + b.max[0]) / 2.0, (b.min[1] + b.max[1]) / 2.0, (b.min[2] + b.max[2]) / 2.0);
        self.rot = match self.facing {
            0 => (0.0, 90.0),
            1 => (0.0, -90.0),
            f => (FLAT[usize::from(f)] as f32 * 90.0, 0.0),
        };
    }

    fn size(&self) -> (f64, f64) {
        match self.kind {
            Kind::Stand if is(&self.nbt, "Marker") => (0.0, 0.0),
            Kind::Stand if is(&self.nbt, "Small") => (0.25, 0.9875),
            Kind::Stand => (0.5, 1.975),
            Kind::Interaction => (f64::from(fraction(&self.nbt, "width")).max(0.0), f64::from(fraction(&self.nbt, "height")).max(0.0)),
            Kind::Text | Kind::Item | Kind::Block => (0.0, 0.0),
            Kind::Cushion => (1.0, 0.25),
            _ => (0.5, 0.5),
        }
    }

    fn eye(&self) -> f64 {
        match self.kind {
            Kind::Stand if is(&self.nbt, "Marker") => 0.0,
            Kind::Stand if is(&self.nbt, "Small") => 0.9875,
            Kind::Stand => 1.7775,
            Kind::Interaction => self.size().1 * 0.85,
            _ => 0.0,
        }
    }

    /// Its box: for a hanging thing a slab against its wall.
    fn bounds(&self) -> Aabb {
        if !self.kind.hangs() {
            let (w, h) = self.size();
            return Aabb::of(self.pos, w, h);
        }
        let (w, h) = if self.kind == Kind::Painting {
            let p = paintings()[painting(&self.nbt)];
            (p.1, p.2)
        } else {
            (0, 0)
        };
        slab(self.cell, self.facing, w, h)
    }

    fn spawn(&self) -> SpawnObject {
        // A hanging thing is told by the block it hangs in, and which way it faces.
        let (x, y, z) = self.told();
        SpawnObject { entity_id: self.id, uuid: self.uuid, kind: self.kind.row().2, x, y, z, data: if self.kind.hangs() { i32::from(self.facing) } else { 0 }, velocity: self.vel, yaw: self.rot.0, pitch: self.rot.1 }
    }

    fn told(&self) -> V3 {
        if self.kind.hangs() { (f64::from(self.cell.0), f64::from(self.cell.1), f64::from(self.cell.2)) } else { self.pos }
    }

    fn shown(&self) -> Vec<Shown> {
        shown(self.kind, &self.nbt, self.facing, self.fire > 0)
    }

    /// Everything a player who comes to see it is sent, taken in at one go.
    fn packets(&self, out: &mut Vec<u8>) {
        let _ = titan_protocol::packets::play::bundled(out, |out| {
            self.all_packets(out);
            Ok(())
        });
    }

    fn all_packets(&self, out: &mut Vec<u8>) {
        let _ = titan_protocol::encode_typed(out, &self.spawn());
        let usual = usual(self.kind);
        let entries = self.shown().into_iter().zip(usual).filter(|(a, b)| a != *b).map(|(a, _)| DataEntry::Raw(a.0, a.1, a.2)).collect::<Vec<_>>();
        if !entries.is_empty() {
            let _ = titan_protocol::encode_typed(out, &SetEntityData { entity_id: self.id, entries });
        }
        let worn: Vec<(u8, Vec<u8>)> = (0..6).map(|i| (i as u8, self.worn(i))).filter(|(_, s)| !empty(s)).collect();
        if !worn.is_empty() {
            let _ = titan_protocol::encode_typed(out, &SetEquipment { entity_id: self.id, entries: worn });
        }
    }

    fn worn(&self, slot: usize) -> Vec<u8> {
        if self.kind != Kind::Stand {
            return vec![0];
        }
        stack_of(get(&self.nbt, "equipment").and_then(|e| e.get(SLOTS[slot])))
    }

    fn wear(&mut self, slot: usize, stack: &[u8]) {
        let mut worn = match get(&self.nbt, "equipment") {
            Some(Tag::Compound(f)) => f.clone(),
            _ => Vec::new(),
        };
        worn.retain(|(k, _)| k != SLOTS[slot]);
        worn.extend(item_nbt(stack).map(|i| (SLOTS[slot].to_owned(), i)));
        self.nbt.retain(|(k, _)| k != "equipment");
        if !worn.is_empty() {
            self.nbt.push(("equipment".to_owned(), Tag::Compound(worn)));
        }
    }

    /// Changes it by `f` and shows those near what came of it.
    fn change<R>(&mut self, shared: &Shared, f: impl FnOnce(&mut Self) -> R) -> R {
        let (before, worn) = (self.shown(), (0..6).map(|i| self.worn(i)).collect::<Vec<_>>());
        let out = f(self);
        self.show(shared, &before, &worn, false);
        out
    }

    fn show(&self, shared: &Shared, before: &[Shown], worn: &[Vec<u8>], again: bool) {
        let entries: Vec<DataEntry> = self.shown().into_iter().zip(before).filter(|(a, b)| a != *b || (again && self.kind.display() && a.0 == START)).map(|(a, _)| DataEntry::Raw(a.0, a.1, a.2)).collect();
        if !entries.is_empty() {
            self.tell(shared, frame(&SetEntityData { entity_id: self.id, entries }));
        }
        let entries: Vec<(u8, Vec<u8>)> = (0..6).map(|i| (i as u8, self.worn(i))).filter(|(i, s)| worn[usize::from(*i)] != *s).collect();
        if !entries.is_empty() {
            self.tell(shared, frame(&SetEquipment { entity_id: self.id, entries }));
        }
    }

    fn tell(&self, shared: &Shared, packet: crate::players::Frame) {
        let c = cell(self.pos);
        shared.players.broadcast_near(packet, c.0, c.2);
    }

    fn sound(&self, shared: &Shared, name: &str, volume: f32, pitch: f32) {
        use titan_protocol::packets::play::{Sound, sound_source};
        if is(&self.nbt, "Silent") {
            return;
        }
        if let Some(sound) = crate::sounds::id(name) {
            self.tell(shared, frame(&Sound { sound, source: sound_source::NEUTRAL, pos: self.pos, volume, pitch }));
        }
    }

    /// Its name as text, if it was given one.
    fn name(&self) -> Option<String> {
        get(&self.nbt, "CustomName").map(rich::plain)
    }

    fn tags(&self) -> Vec<String> {
        get(&self.nbt, "Tags").and_then(Tag::as_list).unwrap_or(&[]).iter().filter_map(Tag::as_str).map(str::to_owned).collect()
    }

    /// All its NBT, as the game saves it (without what rides it).
    fn tag(&self) -> Fields {
        let doubles = |(x, y, z): V3| Tag::List(vec![Tag::Double(x), Tag::Double(y), Tag::Double(z)]);
        let mut f = vec![
            ("id".to_owned(), Tag::String(format!("minecraft:{}", self.kind.name()))),
            ("Pos".to_owned(), doubles(self.pos)),
            ("Motion".to_owned(), doubles(self.vel)),
            ("Rotation".to_owned(), floats(&[self.rot.0, self.rot.1])),
            ("fall_distance".to_owned(), Tag::Double(self.fall)),
            ("Fire".to_owned(), Tag::Short(self.fire.clamp(0, 32_767) as i16)),
            ("Air".to_owned(), Tag::Short(300)),
            ("OnGround".to_owned(), Tag::Byte(i8::from(self.on_ground))),
            ("Invulnerable".to_owned(), Tag::Byte(0)),
            ("PortalCooldown".to_owned(), Tag::Int(0)),
            ("UUID".to_owned(), uuid_tag(self.uuid)),
        ];
        if self.kind.hangs() {
            f.push(("block_pos".to_owned(), Tag::IntArray(vec![self.cell.0, self.cell.1, self.cell.2])));
            if self.kind == Kind::Painting {
                f.push(("facing".to_owned(), Tag::Byte(FLAT[usize::from(self.facing)] as i8)));
            } else {
                f.push(("Facing".to_owned(), Tag::Byte(self.facing as i8)));
            }
        }
        if self.kind == Kind::Stand {
            f.push(("Health".to_owned(), Tag::Float(self.health)));
        }
        for (k, v) in &self.nbt {
            put(&mut f, k, v.clone());
        }
        f
    }
}

/// The box of something hung in a block: `w` by `h` blocks for a painting, a frame's own size for 0.
fn slab(cell: Pos, facing: u8, w: i32, h: i32) -> Aabb {
    let d = FACES[usize::from(facing)];
    let mut mid = [f64::from(cell.0) + 0.5 - f64::from(d.0) * 0.468_75, f64::from(cell.1) + 0.5 - f64::from(d.1) * 0.468_75, f64::from(cell.2) + 0.5 - f64::from(d.2) * 0.468_75];
    let (wide, high) = if w == 0 { (0.75, 0.75) } else { (f64::from(w), f64::from(h)) };
    if w != 0 {
        // One an even number of blocks wide sits half a block over: to its left, as it looks out.
        let shift = |n: i32| if n % 2 == 0 { 0.5 } else { 0.0 };
        mid[0] += f64::from(d.2) * shift(w);
        mid[2] -= f64::from(d.0) * shift(w);
        mid[1] += shift(h);
    }
    let size = [if d.0 == 0 { wide } else { 0.0625 }, if d.1 == 0 { high } else { 0.0625 }, if d.2 == 0 { wide } else { 0.0625 }];
    Aabb { min: std::array::from_fn(|i| mid[i] - size[i] / 2.0), max: std::array::from_fn(|i| mid[i] + size[i] / 2.0) }
}

/// The data of a kind with nothing said of it, which need not be sent.
fn usual(kind: Kind) -> &'static [Shown] {
    static ALL: OnceLock<Vec<Vec<Shown>>> = OnceLock::new();
    let all = ALL.get_or_init(|| KINDS.iter().map(|k| shown(k.0, &settled(k.0, &Tag::Compound(Vec::new())), 3, false)).collect());
    &all[KINDS.iter().position(|k| k.0 == kind).unwrap_or(0)]
}

fn overlap(a: &Aabb, b: &Aabb) -> bool {
    (0..3).all(|i| a.min[i] < b.max[i] && a.max[i] > b.min[i])
}

/// Whether something may be hung on a block (the game's `isSolid`, and repeaters and comparators).
fn holds(shared: &Shared, at: Pos, flat: bool) -> bool {
    let Some(state) = shared.world.block_at_resident(at.0, at.1, at.2) else { return false };
    let name = shared.world.blocks().name_of(state);
    if flat && matches!(name, "repeater" | "comparator") {
        return true;
    }
    if matches!(name, "azalea" | "flowering_azalea" | "big_dripleaf" | "chorus_flower" | "chorus_plant" | "end_rod" | "ladder" | "scaffolding" | "snow") {
        return false;
    }
    const ENDS: [&str; 15] = ["_banner", "_wall", "_fence_gate", "_sign", "_pressure_plate", "_chain", "lantern", "lightning_rod", "_amethyst_bud", "amethyst_cluster", "_coral", "_coral_fan", "_coral_wall_fan", "pointed_dripstone", "sulfur_spike"];
    if matches!(name, "bamboo_sapling" | "bell" | "cake" | "cobweb" | "conduit" | "dried_ghast" | "icicle" | "moving_piston" | "sculk_vein" | "turtle_egg") {
        return true;
    }
    if ENDS.iter().any(|e| name.ends_with(e)) && (!name.contains("coral") || name.starts_with("dead_")) {
        return true;
    }
    let Some(b) = crate::physics::bounds_of(state) else { return false };
    let size: [f64; 3] = std::array::from_fn(|i| b.max[i] - b.min[i]);
    (size[0] + size[1] + size[2]) / 3.0 >= 0.729_166_666_666_666_6 || size[1] >= 1.0
}

/// Whether something can hang (or go on hanging) there: no block in its way, all of its
/// back held up, and nothing else of its kind or facing its way in the same place.
fn fits(shared: &Shared, list: &List, kind: Kind, area: &Aabb, facing: u8, itself: i32) -> bool {
    if (World { shared, on_lava: false }).collides(area) {
        return false;
    }
    let d = FACES[usize::from(facing)];
    let back = area.moved([f64::from(d.0) * -0.5, f64::from(d.1) * -0.5, f64::from(d.2) * -0.5]);
    let from: [i32; 3] = std::array::from_fn(|i| (back.min[i] + 1.0e-7).floor() as i32);
    let to: [i32; 3] = std::array::from_fn(|i| (back.max[i] - 1.0e-7).floor() as i32);
    for x in from[0]..=to[0] {
        for y in from[1]..=to[1] {
            for z in from[2]..=to[2] {
                if !holds(shared, (x, y, z), d.1 == 0) {
                    return false;
                }
            }
        }
    }
    !list.near(area).any(|o| o.id != itself && o.kind.hangs() && (o.facing == facing || (kind == Kind::Painting && o.kind == kind)) && overlap(&o.bounds(), area))
}

/// Whether all the chunks round a box are there, so that what is not loaded is not taken for a wall.
fn there(shared: &Shared, b: &Aabb) -> bool {
    let at = |v: f64| v.floor() as i32 >> 4;
    [(b.min[0] - 1.5, b.min[2] - 1.5), (b.min[0] - 1.5, b.max[2] + 1.5), (b.max[0] + 1.5, b.min[2] - 1.5), (b.max[0] + 1.5, b.max[2] + 1.5)].iter().all(|(x, z)| shared.world.is_resident(at(*x), at(*z)))
}

/// The slot something would be worn or held in, by the number packets give it.
fn slot_for(stack: &[u8]) -> usize {
    match crate::uses::worn_at(&crate::menu::Stack::from_raw(stack)) {
        Some((45, _)) => 1,
        Some((key, _)) => 10 - usize::from(key),
        None => 0,
    }
}

impl Props {
    fn list(&self) -> MutexGuard<'_, List> {
        self.list.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn touched(&self) {
        self.dirty.store(true, Ordering::Relaxed);
    }

    // ---- keeping them ----

    pub fn set_folder(&self, dir: &std::path::Path) {
        *self.folder.lock().unwrap_or_else(|e| e.into_inner()) = Some(dir.to_owned());
    }

    /// Reads them back, once: from `props.dat`; or in a world that has none, from the
    /// `frames.txt` of an older Titan and the `entities` files of the game or Paper.
    fn load(&self, shared: &Shared) {
        self.loaded.get_or_init(|| {
            let Some(dir) = self.folder.lock().unwrap_or_else(|e| e.into_inner()).clone() else { return };
            let mut list = self.list();
            if let Ok(bytes) = std::fs::read(dir.join("props.dat")) {
                match crate::nbt::ungzip(&bytes).and_then(|b| crate::nbt::read_root(&b)) {
                    Ok(root) => {
                        for t in root.get("Props").and_then(Tag::as_list).unwrap_or(&[]) {
                            take_in(shared, &mut list, t, None);
                        }
                    }
                    Err(err) => {
                        tracing::warn!(%err, "could not read props.dat; it is kept as props.dat.bad");
                        let _ = std::fs::rename(dir.join("props.dat"), dir.join("props.dat.bad"));
                    }
                }
                return;
            }
            for line in std::fs::read_to_string(dir.join("frames.txt")).unwrap_or_default().lines() {
                if let Some((kind, t)) = old_frame(line) {
                    let at = numbers::<3>(t.get("Pos")).map_or((0.0, 0.0, 0.0), |p| (f64::from(p[0]), f64::from(p[1]), f64::from(p[2])));
                    list.add(Prop::new(shared, kind, at, (0.0, 0.0), &t));
                }
            }
            for entry in std::fs::read_dir(crate::layout::land(&dir).join("entities")).into_iter().flatten().flatten() {
                if !entry.file_name().to_string_lossy().ends_with(".mca") {
                    continue;
                }
                let Ok(bytes) = std::fs::read(entry.path()) else { continue };
                for chunk in crate::anvil::decode_tag_region(&bytes) {
                    for t in chunk.get("Entities").and_then(Tag::as_list).unwrap_or(&[]) {
                        take_in(shared, &mut list, t, None);
                    }
                }
            }
            if !list.all.is_empty() {
                self.touched();
            }
        });
    }

    pub fn save(&self) {
        if self.loaded.get().is_none() || !self.dirty.swap(false, Ordering::Relaxed) {
            return;
        }
        let Some(dir) = self.folder.lock().unwrap_or_else(|e| e.into_inner()).clone() else { return };
        let all: Vec<Tag> = self.for_the_game().into_iter().map(|(_, t)| t).collect();
        let bytes = crate::nbt::gzip(&crate::nbt::write_root(&compound([("Props", Tag::List(all))])));
        let (path, new) = (dir.join("props.dat"), dir.join("props.dat.tmp"));
        if let Err(err) = std::fs::write(&new, bytes).and_then(|()| std::fs::rename(&new, &path)) {
            tracing::warn!(%err, "could not save the frames, paintings, stands and displays");
            self.touched();
        }
    }

    /// Every one as the game keeps it, with its chunk: those that ride another within it.
    pub fn for_the_game(&self) -> Vec<(Chunk, Tag)> {
        fn with_riders(list: &List, p: &Prop, depth: u32) -> Tag {
            let mut f = p.tag();
            let on: Vec<Tag> = if depth > 16 { Vec::new() } else { list.riding.iter().filter_map(|id| list.all.get(id)).filter(|r| r.mount == Some(p.id)).map(|r| with_riders(list, r, depth + 1)).collect() };
            if !on.is_empty() {
                f.push(("Passengers".to_owned(), Tag::List(on)));
            }
            Tag::Compound(f)
        }
        let list = self.list();
        list.all.values().filter(|p| p.mount.is_none_or(|m| !list.all.contains_key(&m))).map(|p| (chunk(p.pos), with_riders(&list, p, 0))).collect()
    }

    // ---- who sees them ----

    /// What a player is sent along with chunks: all that is in them.
    pub fn chunk_packets(&self, shared: &Shared, chunks: &[Chunk], out: &mut Vec<u8>) {
        self.load(shared);
        let mut vehicles: Vec<i32> = Vec::new();
        {
            let list = self.list();
            if list.at.is_empty() {
                return;
            }
            for p in chunks.iter().filter_map(|c| list.at.get(c)).flatten().filter_map(|id| list.all.get(id)) {
                p.packets(out);
                vehicles.extend(p.mount);
                if p.rider.is_some() || list.riding.iter().any(|r| list.all.get(r).is_some_and(|r| r.mount == Some(p.id))) {
                    vehicles.push(p.id);
                }
            }
        }
        vehicles.sort_unstable();
        vehicles.dedup();
        for v in vehicles {
            let _ = titan_protocol::encode_typed(out, &SetPassengers { vehicle: v, passengers: self.on(shared, v) });
        }
    }

    /// Those in chunks a player saw from `old` and does not from `new`, to be taken away.
    pub fn left_behind(&self, old: Chunk, was: i32, new: Chunk, radius: i32) -> Vec<i32> {
        let within = |c: Chunk, by: Chunk, r: i32| (c.0 - by.0).abs() <= r && (c.1 - by.1).abs() <= r;
        let list = self.list();
        // (Word of things in the rows of chunks beyond those sent reaches a player as well.)
        list.at.iter().filter(|(c, _)| within(**c, old, was + 2) && !crate::sight::has(new, radius, **c)).flat_map(|(_, l)| l.iter().copied()).collect()
    }

    /// Everyone riding `vehicle`, whatever it is. (Not to be called while holding the list.)
    fn on(&self, shared: &Shared, vehicle: i32) -> Vec<i32> {
        {
            let list = self.list();
            if let Some(p) = list.all.get(&vehicle) {
                return p.rider.iter().map(|r| r.1).chain(riders(&list, vehicle)).collect();
            }
        }
        shared.mobs.riders(vehicle).or_else(|| crate::things::seen_one(shared, vehicle).map(|t| t.riders)).unwrap_or_default()
    }

    /// Tells everyone near who rides `vehicle` now.
    fn tell_riders(&self, shared: &Shared, vehicle: i32) {
        let mine: Vec<i32> = riders(&self.list(), vehicle);
        // (A creature keeps count of what it carries, and tells of it itself.)
        if !shared.mobs.carry_props(shared, vehicle, mine.clone()) && !shared.vehicles.carry_props(shared, vehicle, mine) {
            let passengers = self.on(shared, vehicle);
            shared.players.broadcast(frame(&SetPassengers { vehicle, passengers }));
        }
    }

    // ---- making and changing ----

    /// Makes one from its NBT (`/summon`).
    pub fn summon(&self, shared: &Shared, kind: Kind, at: V3, tag: &Tag) -> i32 {
        self.load(shared);
        let numbers = |k: &str| -> Vec<f64> { tag.get(k).and_then(Tag::as_list).unwrap_or(&[]).iter().filter_map(number).filter(|n| n.is_finite()).collect() };
        let at = if let [x, y, z] = numbers("Pos")[..] { (x, y, z) } else { at };
        let rot = if let [y, p] = numbers("Rotation")[..] { (y as f32, p as f32) } else { (0.0, 0.0) };
        self.put_up(shared, Prop::new(shared, kind, at, rot, tag))
    }

    fn put_up(&self, shared: &Shared, p: Prop) -> i32 {
        let mut out = Vec::new();
        p.packets(&mut out);
        p.tell(shared, out.into());
        let (id, framed) = (p.id, p.kind.frame().then_some(p.cell));
        self.list().add(p);
        self.touched();
        notice(shared, framed);
        id
    }

    /// Runs `f` on one, showing what changed.
    fn with<R>(&self, shared: &Shared, id: i32, f: impl FnOnce(&mut Prop) -> R) -> Option<R> {
        let mut list = self.list();
        let out = list.all.get_mut(&id).map(|p| p.change(shared, f));
        if out.is_some() {
            self.touched();
        }
        out
    }

    /// All of one's NBT.
    pub fn nbt_of(&self, id: i32) -> Option<Tag> {
        let mut t = Tag::Compound(self.list().all.get(&id)?.tag());
        without_ours(&mut t);
        if let Tag::Compound(f) = &mut t {
            f.retain(|(k, _)| k != "id");
        }
        Some(t)
    }

    /// Makes one what its NBT says (`/data`).
    pub fn set_nbt(&self, shared: &Shared, id: i32, tag: &Tag) -> bool {
        let numbers = |k: &str| -> Vec<f64> { tag.get(k).and_then(Tag::as_list).unwrap_or(&[]).iter().filter_map(number).filter(|n| n.is_finite()).collect() };
        let mut list = self.list();
        let Some(p) = list.all.get_mut(&id) else { return false };
        let (before, worn, was) = (p.shown(), (0..6).map(|i| p.worn(i)).collect::<Vec<_>>(), (p.told(), p.rot, p.facing));
        p.nbt = settled(p.kind, tag);
        let old = p.pos;
        if let [x, y, z] = numbers("Pos")[..] {
            p.pos = (x, y, z);
            if p.pos != old {
                p.cell = cell(p.pos);
            }
        }
        if let [yaw, pitch] = numbers("Rotation")[..] {
            p.rot = (yaw as f32, pitch as f32);
        }
        let moved_to = (p.kind.hangs() && p.pos != old).then_some(p.cell);
        p.read_rest(tag);
        if let Some(c) = moved_to {
            p.cell = c;
            p.hang();
        }
        p.show(shared, &before, &worn, true);
        let (now, at) = ((p.told(), p.rot, p.facing), p.pos);
        p.pos = old;
        let framed = p.kind.frame().then_some(p.cell);
        if now != was {
            shift(shared, &mut list, id, at);
        } else if let Some(p) = list.all.get_mut(&id) {
            p.pos = at;
        }
        drop(list);
        self.touched();
        notice(shared, framed);
        true
    }

    /// Adds or takes away a tag. False if there was nothing to do.
    pub fn tag(&self, id: i32, tag: &str, add: bool) -> bool {
        let mut list = self.list();
        let Some(p) = list.all.get_mut(&id) else { return false };
        let mut tags = p.tags();
        let done = crate::mobs::script::retag(&mut tags, tag, add);
        if done {
            p.nbt.retain(|(k, _)| k != "Tags");
            if !tags.is_empty() {
                p.nbt.push(("Tags".to_owned(), Tag::List(tags.into_iter().map(Tag::String).collect())));
            }
            self.touched();
        }
        done
    }

    /// Moves one, and turns it if `rot` says so.
    pub fn move_to(&self, shared: &Shared, id: i32, to: V3, rot: Option<(f32, f32)>) -> bool {
        self.climb_down(shared, id);
        let mut list = self.list();
        let Some(p) = list.all.get_mut(&id) else { return false };
        if let Some(rot) = rot {
            p.rot = rot;
        }
        let mut to = to;
        if p.kind.hangs() {
            let old = p.pos;
            p.cell = cell(to);
            p.hang();
            to = p.pos;
            p.pos = old;
        }
        (p.vel, p.fall) = ((0.0, 0.0, 0.0), 0.0);
        p.resting = p.kind != Kind::Stand;
        shift(shared, &mut list, id, to);
        drop(list);
        self.touched();
        self.follow(shared);
        true
    }

    /// What one holds or wears: a stand's six slots, a frame's item (0), a display's (0).
    pub fn stack(&self, id: i32, slot: usize) -> Vec<u8> {
        let list = self.list();
        let Some(p) = list.all.get(&id) else { return vec![0] };
        match p.kind {
            Kind::Stand if slot < 6 => p.worn(slot),
            k if k.frame() && slot == 0 => stack_of(get(&p.nbt, "Item")),
            Kind::Item if slot == 0 => stack_of(get(&p.nbt, "item")),
            _ => vec![0],
        }
    }

    pub fn set_stack(&self, shared: &Shared, id: i32, slot: usize, stack: &[u8]) -> bool {
        let done = self.with(shared, id, |p| match p.kind {
            Kind::Stand if slot < 6 => {
                p.wear(slot, stack);
                Some(None)
            }
            k if (k.frame() || k == Kind::Item) && slot == 0 => {
                let key = if k == Kind::Item { "item" } else { "Item" };
                let one = if k.frame() { crate::drops::with_count_one(stack).unwrap_or_else(|| vec![0]) } else { stack.to_vec() };
                p.nbt.retain(|(k, _)| k != key);
                p.nbt.extend(item_nbt(&one).map(|i| (key.to_owned(), i)));
                Some(k.frame().then_some(p.cell))
            }
            _ => None,
        });
        let Some(Some(framed)) = done else { return false };
        notice(shared, framed);
        true
    }

    /// Takes one away without a trace.
    pub fn remove(&self, shared: &Shared, id: i32) -> bool {
        let Some(p) = self.list().take(id) else { return false };
        self.gone(shared, &p);
        true
    }

    /// Says that one is no more, and lets go of what rode it.
    fn gone(&self, shared: &Shared, p: &Prop) {
        p.tell(shared, frame(&RemoveEntities { entity_ids: vec![p.id] }));
        self.touched();
        let mut left = Vec::new();
        {
            let mut list = self.list();
            for id in riders(&list, p.id) {
                list.riding.remove(&id);
                left.extend(list.all.get_mut(&id).map(|r| {
                    r.mount = None;
                    r.resting = r.kind != Kind::Stand;
                    (r.told(), r.id)
                }));
            }
        }
        if let Some(v) = p.mount {
            self.tell_riders(shared, v);
        }
        notice(shared, p.kind.frame().then_some(p.cell));
    }

    // ---- commands ----

    /// All there are (of one kind, if asked), for selectors.
    /// The armor stands that press what they stand on, with how wide and high each is (one that
    /// only marks a place presses nothing).
    pub fn stands(&self) -> Vec<(i32, V3, f64, f64)> {
        let list = self.list();
        list.all.values().filter(|p| p.kind == Kind::Stand && !is(&p.nbt, "Marker")).map(|p| (p.id, p.pos, p.size().0, p.size().1)).collect()
    }

    pub fn seen(&self, only: Option<&str>) -> Vec<Seen> {
        let list = self.list();
        list.all.values().filter(|p| only.is_none_or(|k| k == p.kind.name())).map(|p| see(&list, p)).collect()
    }

    pub fn seen_one(&self, id: i32) -> Option<Seen> {
        let list = self.list();
        list.all.get(&id).map(|p| see(&list, p))
    }

    /// Puts one on another entity. False if it cannot go there.
    pub fn mount(&self, shared: &Shared, id: i32, vehicle: i32) -> bool {
        {
            let mut list = self.list();
            // Not on itself, nor on what rides it.
            let mut on = Some(vehicle);
            for _ in 0..64 {
                match on {
                    Some(v) if v == id => return false,
                    Some(v) => on = list.all.get(&v).and_then(|p| p.mount),
                    None => break,
                }
            }
            let Some(p) = list.all.get_mut(&id).filter(|p| p.mount.is_none() && !p.kind.hangs()) else { return false };
            p.mount = Some(vehicle);
            (p.vel, p.resting) = ((0.0, 0.0, 0.0), true);
            list.riding.insert(id);
        }
        self.touched();
        self.follow(shared);
        self.tell_riders(shared, vehicle);
        true
    }

    /// Takes one off what it rides.
    pub fn climb_down(&self, shared: &Shared, id: i32) -> bool {
        let vehicle = {
            let mut list = self.list();
            list.riding.remove(&id);
            let Some(p) = list.all.get_mut(&id) else { return false };
            p.resting = p.kind != Kind::Stand;
            let Some(v) = p.mount.take() else { return false };
            p.tell(shared, sync(p));
            v
        };
        self.touched();
        self.tell_riders(shared, vehicle);
        true
    }

    /// Whether it is a cushion.
    pub fn soft(&self, id: i32) -> bool {
        self.list().all.get(&id).is_some_and(|p| p.kind == Kind::Cushion)
    }

    /// Seats a player on one (`/ride`).
    pub fn seat(&self, shared: &Shared, rider: (Uuid, i32), id: i32) -> bool {
        {
            let mut list = self.list();
            let Some(p) = list.all.get_mut(&id).filter(|p| p.rider.is_none() && !p.kind.hangs()) else { return false };
            p.rider = Some(rider);
        }
        self.tell_riders(shared, id);
        true
    }

    pub fn mount_id(&self, rider: Uuid) -> Option<i32> {
        self.list().all.values().find(|p| p.rider.is_some_and(|r| r.0 == rider)).map(|p| p.id)
    }

    /// The players who ride a prop, each with where that is.
    pub fn all_riders(&self, out: &mut Vec<(Uuid, (f64, f64, f64))>) {
        out.extend(self.list().all.values().filter_map(|p| p.rider.map(|r| (r.0, (p.pos.0, p.pos.1 + p.size().1 - 0.6, p.pos.2)))));
    }

    /// The player gets off. Returns where they should stand.
    pub fn dismount(&self, shared: &Shared, rider: Uuid) -> Option<V3> {
        let (id, at) = {
            let mut list = self.list();
            let p = list.all.values_mut().find(|p| p.rider.is_some_and(|r| r.0 == rider))?;
            p.rider = None;
            if p.kind == Kind::Cushion {
                p.sound(shared, "entity.cushion.get_up", 1.0, 1.0);
            }
            (p.id, (p.pos.0, p.pos.1 + p.size().1, p.pos.2))
        };
        self.tell_riders(shared, id);
        Some(at)
    }

    // ---- players ----

    /// A frame, painting or armor stand item used on a block's face. True if it was put up.
    pub fn place(&self, shared: &Shared, stack: &[u8], beside: Pos, face: u8, yaw: f32) -> bool {
        let Some(name) = crate::container::item_of(stack).and_then(crate::drops::item_name) else { return false };
        let Some(kind) = Kind::named(name).filter(|k| k.hangs() || *k == Kind::Stand) else { return false };
        self.load(shared);
        let mut tag = own_data(stack);
        let Some(at) = room(beside) else { return false };
        if kind == Kind::Stand {
            let area = Aabb::of(at, 0.5, 1.975);
            if face == 0 || (World { shared, on_lava: false }).collides(&area) || self.in_the_way(shared, &area) {
                return false;
            }
            let yaw = (((yaw - 180.0 + 180.0).rem_euclid(360.0) - 180.0 + 22.5) / 45.0).floor() * 45.0;
            let p = Prop::new(shared, kind, at, (yaw, 0.0), &tag);
            p.sound(shared, "entity.armor_stand.place", 0.75, 0.8);
            self.put_up(shared, p);
            return true;
        }
        if kind == Kind::Painting && face < 2 {
            return false;
        }
        let chosen = tag.get("variant").is_some();
        if let Tag::Compound(f) = &mut tag {
            put(f, "block_pos", Tag::IntArray(vec![beside.0, beside.1, beside.2]));
            if kind == Kind::Painting {
                put(f, "facing", Tag::Byte(FLAT[usize::from(face)] as i8));
            } else {
                put(f, "Facing", Tag::Byte(face as i8));
            }
        }
        {
            let list = self.list();
            if kind == Kind::Painting && !chosen {
                // Of all that fit, one of the largest.
                let fitting: Vec<&(&str, i32, i32, bool)> = paintings().iter().filter(|p| p.3 && fits(shared, &list, kind, &slab(beside, face, p.1, p.2), face, 0)).collect();
                let Some(most) = fitting.iter().map(|p| p.1 * p.2).max() else { return false };
                let largest: Vec<_> = fitting.into_iter().filter(|p| p.1 * p.2 == most).collect();
                let one = largest[(shared.drops.roll() * largest.len() as f64) as usize % largest.len()].0;
                if let Tag::Compound(f) = &mut tag {
                    put(f, "variant", Tag::String(format!("minecraft:{one}")));
                }
            }
        }
        let p = Prop::new(shared, kind, at, (0.0, 0.0), &tag);
        if !is(&p.nbt, "Fixed") && !fits(shared, &self.list(), kind, &p.bounds(), face, 0) {
            return false;
        }
        p.sound(shared, &format!("entity.{}.place", kind.name()), 1.0, 1.0);
        self.put_up(shared, p);
        true
    }

    /// A cushion laid on top of a block, at the height clicked (`CushionItem.useOn`). True if it lies there now.
    pub fn lay(&self, shared: &Shared, stack: &[u8], cell: Pos, height: f64, yaw: f32) -> bool {
        let Some(colour) = crate::container::item_of(stack).and_then(crate::drops::item_name).and_then(|n| n.strip_suffix("_cushion")) else { return false };
        self.load(shared);
        let mut tag = own_data(stack);
        if let Tag::Compound(f) = &mut tag {
            put(f, "color", Tag::String(colour.to_owned()));
        }
        let world = World { shared, on_lava: false };
        let p = Prop::new(shared, Kind::Cushion, (f64::from(cell.0) + 0.5, height, f64::from(cell.2) + 0.5), (((yaw / 90.0).round() * 90.0).rem_euclid(360.0), 0.0), &tag);
        let area = p.bounds();
        let foot = Aabb { min: area.min, max: [area.max[0], area.min[1] + 1.0 / 64.0, area.max[2]] };
        if !lies_on(&world, &area) || filled(&world, &foot) || self.list().near(&area).any(|o| o.kind == Kind::Cushion && overlap(&o.bounds(), &area)) {
            return false;
        }
        p.sound(shared, "entity.cushion.place", 0.75, 0.8);
        self.put_up(shared, p);
        true
    }

    /// A dispenser dresses an armor stand in front of it, where it has nothing on yet.
    pub fn dress(&self, shared: &Shared, front: Pos, key: u8, stack: &[u8]) -> bool {
        self.load(shared);
        let slot = if key == 45 { 1 } else { usize::from(10 - key) };
        let cell = Aabb { min: [f64::from(front.0), f64::from(front.1), f64::from(front.2)], max: [f64::from(front.0) + 1.0, f64::from(front.1) + 1.0, f64::from(front.2) + 1.0] };
        let bare = |p: &&Prop| p.kind == Kind::Stand && overlap(&p.bounds(), &cell) && crate::container::item_of(&p.worn(slot)).is_none() && !p.shut(slot);
        let found = self.list().near(&cell).find(bare).map(|p| p.id);
        found.is_some_and(|id| self.set_stack(shared, id, slot, stack))
    }

    /// An armor stand from a dispenser, facing the way it does.
    pub fn dispense(&self, shared: &Shared, stack: &[u8], front: Pos, yaw: f32) -> bool {
        let Some(at) = room(front) else { return false };
        self.load(shared);
        let p = Prop::new(shared, Kind::Stand, at, (yaw, 0.0), &own_data(stack));
        self.put_up(shared, p);
        true
    }

    /// Whether a player, a creature or another of these is in the box.
    fn in_the_way(&self, shared: &Shared, area: &Aabb) -> bool {
        let mine = self.list().near(area).any(|p| overlap(&p.bounds(), area) && p.bounds().max != p.bounds().min);
        mine || shared.players.targets_all().iter().any(|(_, p)| overlap(&Aabb::of(*p, 0.6, 1.8), area)) || shared.mobs.bodies().iter().any(|(_, p, h)| overlap(&Aabb::of(*p, 0.6, *h), area))
    }

    /// The elytra frame of an end city's ship: hung on the wall beside `pos`.
    pub fn add_elytra(&self, shared: &Shared, pos: Pos) {
        let blocks = shared.world.blocks();
        let solid = |p: Pos| shared.world.block_at(p.0, p.1, p.2).is_some_and(|s| blocks.dampening(s) >= 15);
        let face = (2..6u8).find(|&f| {
            let d = FACES[usize::from(f)];
            solid((pos.0 - d.0, pos.1 - d.1, pos.2 - d.2))
        });
        let (Some(face), Some(at)) = (face, room(pos)) else { return };
        self.load(shared);
        if self.list().near(&slab(pos, face, 0, 0)).any(|p| p.cell == pos && p.facing == face && p.kind.frame()) {
            return;
        }
        let tag = compound([("block_pos", Tag::IntArray(vec![pos.0, pos.1, pos.2])), ("Facing", Tag::Byte(face as i8)), ("Item", compound([("id", Tag::String("minecraft:elytra".to_owned())), ("count", Tag::Int(1))]))]);
        let p = Prop::new(shared, Kind::Frame, at, (0.0, 0.0), &tag);
        self.put_up(shared, p);
    }

    /// A player right-clicked `id` with `held`, at `spot` from its feet. `None` if it is
    /// none of these.
    pub fn interact(&self, shared: &Shared, id: i32, held: &[u8], spot: V3, (who, feet): (Uuid, V3), creative: bool) -> Option<Used> {
        let now = shared.world_ticks();
        let mut list = self.list();
        let p = list.all.get_mut(&id)?;
        if far(feet, p.pos) {
            return Some(Used::Pass);
        }
        if p.kind == Kind::Cushion {
            // A player sits down on it, unless somebody does already.
            drop(list);
            let me = shared.players.entity_id_of(who)?;
            if self.seat(shared, (who, me), id)
                && let Some(p) = self.list().all.get(&id)
            {
                p.sound(shared, "entity.cushion.sit", 1.0, 1.0);
            }
            return Some(Used::Kept);
        }
        let used = p.change(shared, |p| match p.kind {
            Kind::Interaction => {
                put(&mut p.nbt, "interaction", compound([("player", uuid_tag(who)), ("timestamp", Tag::Long(now))]));
                Used::Kept
            }
            Kind::Frame | Kind::GlowFrame => {
                if is(&p.nbt, "Fixed") {
                    return Used::Pass;
                }
                if get(&p.nbt, "Item").is_none() {
                    let Some(item) = crate::drops::with_count_one(held).and_then(|one| item_nbt(&one)) else { return Used::Pass };
                    p.nbt.push(("Item".to_owned(), item));
                    p.sound(shared, &format!("entity.{}.add_item", p.kind.name()), 1.0, 1.0);
                    return Used::One;
                }
                let turned = (whole(&p.nbt, "ItemRotation") + 1) % 8;
                put(&mut p.nbt, "ItemRotation", Tag::Byte(turned as i8));
                p.sound(shared, &format!("entity.{}.rotate_item", p.kind.name()), 1.0, 1.0);
                Used::Kept
            }
            Kind::Stand => p.dress(held, spot, creative),
            _ => Used::Pass,
        });
        let framed = p.kind.frame().then_some(p.cell);
        drop(list);
        if used != Used::Pass {
            self.touched();
            notice(shared, framed);
        }
        Some(used)
    }

    /// A player hit `id`. `None` if it is none of these; else whether the blow landed as
    /// one on a creature does (a frame coming down is no fight).
    pub fn attack(&self, shared: &Shared, id: i32, (who, feet): (Uuid, V3), mode: i32) -> Option<bool> {
        let (creative, now) = (mode == 1, shared.world_ticks());
        let mut list = self.list();
        let p = list.all.get_mut(&id)?;
        if far(feet, p.pos) {
            return Some(false);
        }
        if p.kind == Kind::Cushion {
            // One blow does for it. (Nobody breaks one in adventure mode.)
            if mode != 2 && (creative || !is(&p.nbt, "Invulnerable")) {
                drop(list);
                self.fell(shared, id, !creative, false);
            }
            return Some(false);
        }
        if p.kind == Kind::Interaction {
            put(&mut p.nbt, "attack", compound([("player", uuid_tag(who)), ("timestamp", Tag::Long(now))]));
            drop(list);
            self.touched();
            return Some(false);
        }
        if is(&p.nbt, "Invulnerable") && !creative {
            return Some(false);
        }
        if p.kind == Kind::Stand {
            if is(&p.nbt, "Marker") || is(&p.nbt, "Invisible") || mode == 2 {
                return Some(false);
            }
            if !creative && now - p.last_hit > 5 {
                p.last_hit = now;
                p.tell(shared, frame(&EntityEvent { entity_id: id, event: 32 }));
                return Some(true);
            }
            drop(list);
            self.fell(shared, id, !creative, !creative);
            return Some(true);
        }
        if !p.kind.hangs() {
            return Some(false);
        }
        let fixed = is(&p.nbt, "Fixed");
        if fixed && !creative {
            return Some(false);
        }
        if p.kind.frame() && !fixed && get(&p.nbt, "Item").is_some() {
            // The first hit takes out what it holds.
            let framed = Some(p.emptied(shared, !creative));
            drop(list);
            self.touched();
            notice(shared, framed);
            return Some(false);
        }
        drop(list);
        self.fell(shared, id, !creative, !creative);
        Some(false)
    }

    /// Harm of a kind (`/damage`) on one, as `ArmorStand`, `ItemFrame` and `BlockAttachedEntity`
    /// take it: how much does not matter, only from what, and whom (a creature, or a player in a
    /// game mode). Whether it counts as hurt by it.
    pub fn harm(&self, shared: &Shared, id: i32, cause: &str, creature: bool, by: Option<i32>) -> bool {
        let of = |tag: &str| crate::powers::harm_is(shared, cause, tag);
        let (through, creative) = (of("bypasses_invulnerability"), by == Some(1));
        if creature && !shared.rules.on(crate::gamerules::rule::MOB_GRIEFING) {
            return false;
        }
        let mut list = self.list();
        let Some(p) = list.all.get_mut(&id) else { return false };
        if is(&p.nbt, "Invulnerable") && !through && !creative {
            return false;
        }
        if p.kind.whole() {
            let fixed = is(&p.nbt, "Fixed");
            if fixed && !through && !creative || p.kind == Kind::Cushion && matches!(by, Some(2 | 3)) {
                return false;
            }
            if p.kind.frame() && !fixed && !of("is_explosion") && get(&p.nbt, "Item").is_some() {
                let framed = p.emptied(shared, !creative);
                drop(list);
                self.touched();
                notice(shared, Some(framed));
                return true;
            }
            drop(list);
            self.fell(shared, id, !creative, !creative);
            return true;
        }
        if p.kind != Kind::Stand {
            return false;
        }
        if through {
            drop(list);
            self.remove(shared, id);
            return false;
        }
        if is(&p.nbt, "Marker") || is(&p.nbt, "Invisible") {
            return false;
        }
        // (What brings it down without being a blow: it is gone, but was not hurt.)
        let breaks = if of("is_explosion") {
            true
        } else if of("ignites_armor_stands") {
            if p.fire > 0 {
                p.health -= 0.15;
            } else {
                p.fire = 100;
                p.show_fire(shared);
            }
            p.health <= 0.5
        } else if of("burns_armor_stands") && p.health > 0.5 {
            p.health -= 4.0;
            p.health <= 0.5
        } else {
            let kills = of("always_kills_armor_stands");
            if !kills && !of("can_break_armor_stand") || matches!(by, Some(2 | 3)) {
                return false;
            }
            let now = shared.world_ticks();
            if !creative && !kills && now - p.last_hit > 5 {
                p.last_hit = now;
                p.tell(shared, frame(&EntityEvent { entity_id: id, event: 32 }));
            } else {
                drop(list);
                self.fell(shared, id, !creative, !creative);
            }
            return true;
        };
        drop(list);
        if breaks {
            self.fell(shared, id, false, true);
        }
        false
    }

    /// Breaks one: its own item falls if `itself`, and what it holds if `contents`.
    fn fell(&self, shared: &Shared, id: i32, itself: bool, contents: bool) {
        let Some(p) = self.list().take(id) else { return };
        self.gone(shared, &p);
        let drops = shared.rules.on(crate::gamerules::rule::ENTITY_DROPS);
        if p.kind == Kind::Stand {
            p.sound(shared, "entity.armor_stand.break", 1.0, 1.0);
            if let (Some(particle), Some(planks)) = (crate::particles::id("block"), shared.world.blocks().state_of("oak_planks")) {
                use titan_protocol::WriteExt;
                let mut block = Vec::new();
                block.write_varint(i32::from(planks));
                let (w, h) = p.size();
                crate::particles::show_with(shared, particle, block, (p.pos.0, p.pos.1 + h * 2.0 / 3.0, p.pos.2), ((w / 4.0) as f32, (h / 4.0) as f32, (w / 4.0) as f32), 0.05, 10);
            }
        } else if p.kind == Kind::Cushion {
            p.sound(shared, "entity.cushion.break", 1.0, 1.0);
            if let (Some(particle), Some(wool)) = (crate::particles::id("block"), shared.world.blocks().state_of(&format!("{}_wool", crate::components::DYES[dyed(&p.nbt)]))) {
                use titan_protocol::WriteExt;
                let mut block = Vec::new();
                block.write_varint(i32::from(wool));
                crate::particles::show_with(shared, particle, block, (p.pos.0, p.pos.1 + 0.25 * 2.0 / 3.0, p.pos.2), (0.25, 0.0625, 0.25), 0.05, 10);
            }
        } else if p.kind.hangs() && (drops || p.kind.frame()) {
            p.sound(shared, &format!("entity.{}.break", p.kind.name()), 1.0, 1.0);
        }
        if is(&p.nbt, "Fixed") || (p.kind.whole() && !drops) {
            return;
        }
        if itself {
            let drop_name = if p.kind == Kind::Cushion {
                format!("{}_cushion", crate::components::DYES[dyed(&p.nbt)])
            } else {
                p.kind.name().to_owned()
            };
            if let Some(item) = crate::drops::item_named(&drop_name) {
                let mut stack = crate::menu::Stack::from_raw(&crate::drops::stack_of(item, 1));
                if let Some(name) = get(&p.nbt, "CustomName") {
                    stack.data = crate::components::from_nbt(Some(&compound([("minecraft:custom_name", name.clone())])));
                }
                p.let_fall(shared, stack.to_raw());
            }
        }
        if contents {
            for i in 0..6 {
                let worn = p.worn(i);
                if !empty(&worn) && !crate::powers::has(&crate::menu::Stack::from_raw(&worn), "prevent_equipment_drop") {
                    shared.drops.spawn(&shared.players, shared.next_entity_id(), (p.pos.0, p.pos.1 + 1.0, p.pos.2), worn);
                }
            }
            let framed = if p.kind.frame() { stack_of(get(&p.nbt, "Item")) } else { vec![0] };
            if !empty(&framed) && f64::from(fraction(&p.nbt, "ItemDropChance")) > shared.drops.roll() {
                p.let_fall(shared, framed);
            }
        }
    }

    /// An explosion: stands and hanging things near it come apart, their contents with them.
    pub fn blast(&self, shared: &Shared, center: V3, power: f32) {
        let reach = f64::from(power) * 2.0;
        let area = Aabb { min: [center.0 - reach, center.1 - reach, center.2 - reach], max: [center.0 + reach, center.1 + reach, center.2 + reach] };
        let hit: Vec<(i32, bool)> = self
            .list()
            .near(&area)
            .filter(|p| (p.kind.whole() || p.kind == Kind::Stand) && !is(&p.nbt, "Invulnerable") && !is(&p.nbt, "Fixed"))
            .filter(|p| p.kind != Kind::Stand || !(is(&p.nbt, "Invisible") || is(&p.nbt, "Marker")))
            .filter(|p| ((p.pos.0 - center.0).powi(2) + (p.pos.1 - center.1).powi(2) + (p.pos.2 - center.2).powi(2)).sqrt() <= reach)
            .map(|p| (p.id, p.kind.whole()))
            .collect();
        for (id, hangs) in hit {
            self.fell(shared, id, hangs, true);
        }
    }

    /// An arrow or a trident (`cause`) at `at`, shot by a creature or by a player in a game mode:
    /// knocks out a frame's item, brings down what hangs, breaks a stand. True if it hit one.
    /// `spared` is asked, by its number, whether something is not to be hurt.
    pub fn struck(&self, shared: &Shared, at: V3, cause: &str, (creature, by): (bool, Option<i32>), spared: impl FnOnce(i32) -> bool) -> bool {
        let id = {
            let list = self.list();
            let spot = Aabb { min: [at.0 - 0.3, at.1 - 0.3, at.2 - 0.3], max: [at.0 + 0.3, at.1 + 0.3, at.2 + 0.3] };
            let Some(p) = list.near(&spot).find(|p| (p.kind.whole() || (p.kind == Kind::Stand && !is(&p.nbt, "Marker"))) && overlap(&p.bounds(), &spot)) else { return false };
            if is(&p.nbt, "Fixed") || is(&p.nbt, "Invulnerable") || (p.kind == Kind::Stand && is(&p.nbt, "Invisible")) {
                return true;
            }
            p.id
        };
        if spared(id) {
            return false;
        }
        self.harm(shared, id, cause, creature, by);
        true
    }

    /// What the item in a frame on the far side of `block` tells a comparator that faces
    /// `d`: 0 for an empty one, else how far it is turned. `None` with no frame there (or several).
    pub fn signal(&self, block: Pos, d: Pos) -> Option<u8> {
        let facing = FACES.iter().position(|f| *f == d)? as u8;
        let at = (block.0 + d.0, block.1 + d.1, block.2 + d.2);
        let list = self.list();
        let mut there = list.at.get(&(at.0 >> 4, at.2 >> 4))?.iter().filter_map(|id| list.all.get(id)).filter(|p| p.kind.frame() && p.cell == at && p.facing == facing);
        let p = there.next()?;
        if there.next().is_some() {
            return None;
        }
        Some(if get(&p.nbt, "Item").is_none() { 0 } else { whole(&p.nbt, "ItemRotation") as u8 % 8 + 1 })
    }

    /// The maps in frames a player round `middle` can see: the map, where it hangs, and
    /// which way it faces.
    pub fn maps_near(&self, middle: Chunk, radius: i32) -> Vec<(i32, Pos, i32)> {
        let list = self.list();
        list.at
            .iter()
            .filter(|(c, _)| (c.0 - middle.0).abs() <= radius && (c.1 - middle.1).abs() <= radius)
            .flat_map(|(_, l)| l)
            .filter_map(|id| list.all.get(id))
            .filter(|p| p.kind.frame())
            .filter_map(|p| Some((crate::maps::id_of(&stack_of(get(&p.nbt, "Item")))?, p.cell, FLAT[usize::from(p.facing)] * 90)))
            .collect()
    }

    /// What a middle click on one picks.
    pub fn picked(&self, id: i32) -> Option<crate::menu::Stack> {
        let list = self.list();
        let p = list.all.get(&id)?;
        let shown = crate::menu::Stack::from_raw(&stack_of(get(&p.nbt, "Item").or_else(|| get(&p.nbt, "item"))));
        if !shown.is_empty() {
            return Some(shown);
        }
        // (A knot gives its lead.)
        crate::drops::item_named(p.kind.name()).or_else(|| (p.kind.name() == "leash_knot").then(|| crate::drops::item_named("lead")).flatten()).map(|item| crate::menu::Stack::new(item, 1))
    }

    // ---- time ----

    pub fn tick(&self, shared: &Shared, now: u64) {
        self.load(shared);
        self.follow(shared);
        let (mut falls, mut broken): (Vec<i32>, Vec<i32>) = Default::default();
        {
            let mut list = self.list();
            let mut hanging = Vec::new();
            for p in list.all.values_mut() {
                let turn = now.wrapping_add(p.id as u64);
                if p.kind.hangs() {
                    if turn % HANG_CHECK == 0 && !is(&p.nbt, "Fixed") {
                        hanging.push(p.id);
                    }
                } else if p.kind == Kind::Cushion && turn % 100 == 0 && shared.world.is_resident(chunk(p.pos).0, chunk(p.pos).1) {
                    // Every five seconds it looks whether it still lies on something, and out of fire.
                    let area = p.bounds();
                    let world = World { shared, on_lava: false };
                    let held = lies_on(&world, &area) && !world.holds_any(&area, &["fire", "soul_fire"]);
                    if !held {
                        broken.push(p.id);
                    }
                } else if p.kind == Kind::Stand && (!p.resting || p.fire > 0 || turn % STAND_CHECK == 0) && p.mount.is_none() && shared.world.is_resident(chunk(p.pos).0, chunk(p.pos).1) {
                    match stand(shared, p, turn) {
                        Fate::Stands => {}
                        Fate::Moved => self.touched(),
                        Fate::Burnt => broken.push(p.id),
                        Fate::Lost => falls.push(p.id),
                    }
                }
            }
            for id in hanging {
                let p = &list.all[&id];
                let area = p.bounds();
                if there(shared, &area) && !fits(shared, &list, p.kind, &area, p.facing, id) {
                    broken.push(id);
                }
            }
        }
        for id in broken {
            let hangs = self.list().all.get(&id).is_some_and(|p| p.kind.whole());
            self.fell(shared, id, hangs, true);
        }
        for id in falls {
            self.remove(shared, id);
        }
        if now % 20 == 0 {
            // A player who has left rides nothing.
            let left: Vec<Uuid> = self.list().all.values().filter_map(|p| p.rider.map(|r| r.0)).filter(|r| shared.players.entity_id_of(*r).is_none()).collect();
            for who in left {
                self.dismount(shared, who);
            }
        }
    }

    /// Moves what rides along with what it rides.
    fn follow(&self, shared: &Shared) {
        let (mut from_mobs, mut pairs): (Vec<i32>, Vec<(i32, i32)>) = Default::default();
        {
            let list = self.list();
            if list.riding.is_empty() {
                return;
            }
            for id in &list.riding {
                if let Some(v) = list.all.get(id).and_then(|p| p.mount) {
                    pairs.push((*id, v));
                    if !list.all.contains_key(&v) {
                        from_mobs.push(v);
                    }
                }
            }
        }
        let tops: HashMap<i32, V3> = from_mobs.into_iter().filter_map(|v| {
            let on = shared.mobs.seen_one(v).map(|m| (m.pos, m.size.1)).or_else(|| crate::things::seen_one(shared, v).map(|t| (t.pos, 0.1875)));
            on.map(|(pos, up)| (v, (pos.0, pos.1 + up, pos.2)))
        }).collect();
        let mut list = self.list();
        let mut crossed = Vec::new();
        for (id, v) in pairs {
            let to = tops.get(&v).copied().or_else(|| list.all.get(&v).map(|p| (p.pos.0, p.pos.1 + p.size().1, p.pos.2)));
            match to {
                Some(to) => {
                    if list.all.get(&id).is_some_and(|p| p.pos != to) && carry(shared, &mut list, id, to) {
                        crossed.push(v);
                    }
                }
                None => {
                    // What it rode is gone.
                    list.riding.remove(&id);
                    if let Some(p) = list.all.get_mut(&id) {
                        p.mount = None;
                        p.resting = p.kind != Kind::Stand;
                        p.tell(shared, sync(p));
                    }
                }
            }
        }
        drop(list);
        // Whoever sees them come now is told what they ride.
        for v in crossed {
            self.tell_riders(shared, v);
        }
    }
}

enum Fate {
    Stands,
    Moved,
    Burnt,
    /// It fell out of the world.
    Lost,
}

/// One tick of an armor stand: it falls, burns, and comes to rest.
fn stand(shared: &Shared, p: &mut Prop, turn: u64) -> Fate {
    if is(&p.nbt, "Marker") {
        p.resting = true;
        return Fate::Stands;
    }
    let (w, h) = p.size();
    let world = World { shared, on_lava: false };
    let area = Aabb::of(p.pos, w, h);
    if turn % STAND_CHECK == 0 {
        let (water, lava) = world.fluid_depths(&area);
        let c = cell(p.pos);
        let here = shared.world.block_at_resident(c.0, c.1, c.2).map_or("air", |s| shared.world.blocks().name_of(s));
        let before = p.fire > 0;
        if water > 0.0 {
            p.fire = 0;
        } else if !is(&p.nbt, "Invulnerable") && !is(&p.nbt, "Invisible") {
            if lava > 0.0 {
                p.fire = p.fire.max(300);
            } else if matches!(here, "fire" | "soul_fire" | "campfire" | "soul_campfire") {
                if p.fire > 0 {
                    p.health -= 0.15 * STAND_CHECK as f32;
                }
                p.fire = p.fire.max(100);
            }
        }
        if before != (p.fire > 0) {
            p.show_fire(shared);
        }
        if p.resting && !is(&p.nbt, "NoGravity") && !world.collides(&area.moved([0.0, -0.01, 0.0])) {
            p.resting = false;
        }
    }
    if p.fire > 0 {
        p.fire -= 1;
        if p.fire % 20 == 0 && p.health > 0.5 {
            p.health -= 4.0;
        }
        if p.fire == 0 {
            p.show_fire(shared);
        }
        if p.health <= 0.5 {
            return Fate::Burnt;
        }
    }
    if p.resting {
        return Fate::Stands;
    }
    if is(&p.nbt, "NoGravity") {
        p.resting = true;
        return Fate::Stands;
    }
    let before = p.pos;
    let mut body = Body { pos: p.pos, vel: p.vel, on_ground: p.on_ground, fall: p.fall, ..Default::default() };
    crate::physics::tick(&world, &mut body, &Build { width: w, height: h, step: 0.0, jump: 0.0, gravity: 0.08, on_lava: false, low: false, feel: Default::default() }, Intent::default());
    // (It stays in its chunk: nothing pushes it sideways but a command's Motion, a few blocks at most.)
    if chunk(body.pos) != chunk(before) {
        (body.pos.0, body.pos.2) = (before.0, before.2);
        (body.vel.0, body.vel.2) = (0.0, 0.0);
    }
    (p.pos, p.vel, p.on_ground, p.fall) = (body.pos, body.vel, body.on_ground, body.fall);
    if p.pos.1 < shared.void_y() {
        return Fate::Lost;
    }
    p.resting = p.on_ground && p.pos == before;
    if p.pos == before {
        return Fate::Stands;
    }
    p.tell(shared, sync(p));
    Fate::Moved
}

fn see(list: &List, p: &Prop) -> Seen {
    let by = |k: &str| get(&p.nbt, k).and_then(|t| t.get("player")).and_then(uuid_of);
    Seen { id: p.id, uuid: p.uuid, kind: p.kind.name(), name: p.name(), pos: p.pos, rot: p.rot, eye: p.eye(), size: p.size(), tags: p.tags(), riders: p.rider.iter().map(|r| r.1).chain(riders(list, p.id)).collect(), mount: p.mount, touched: (by("attack"), by("interaction")) }
}

fn riders(list: &List, vehicle: i32) -> Vec<i32> {
    let mut on: Vec<i32> = list.riding.iter().filter(|id| list.all.get(id).is_some_and(|p| p.mount == Some(vehicle))).copied().collect();
    on.sort_unstable();
    on
}

fn sync(p: &Prop) -> crate::players::Frame {
    let (x, y, z) = p.told();
    frame(&EntityPositionSync { entity_id: p.id, x, y, z, yaw: p.rot.0, pitch: p.rot.1, head_yaw: p.rot.0, on_ground: p.on_ground })
}

/// Puts one somewhere else and tells of it: those who see both places see it go, those who
/// see only the new one see it come, and for the rest it is gone.
fn shift(shared: &Shared, list: &mut List, id: i32, to: V3) {
    carry(shared, list, id, to);
    if let Some(p) = list.all.get(&id) {
        p.tell(shared, sync(p));
    }
}

/// The same without a word to those who see both, as when it rides something. True if it
/// went into another chunk.
fn carry(shared: &Shared, list: &mut List, id: i32, to: V3) -> bool {
    let Some(p) = list.all.get_mut(&id) else { return false };
    let (old, new) = (chunk(p.pos), chunk(to));
    p.pos = to;
    if old == new {
        return false;
    }
    let mut out = Vec::new();
    p.packets(&mut out);
    shared.players.broadcast_between(out.into(), new, old);
    shared.players.broadcast_between(frame(&RemoveEntities { entity_ids: vec![id] }), old, new);
    list.leave(old, id);
    list.at.entry(new).or_default().push(id);
    true
}

/// A frame's item changed or went: comparators behind the block it hangs on look again.
fn notice(shared: &Shared, framed: Option<Pos>) {
    if let Some(at) = framed {
        shared.redstone.changed(at);
    }
}

/// The number of the colour a cushion has.
fn dyed(f: &Fields) -> usize {
    match get(f, "color") {
        Some(Tag::String(c)) => crate::components::DYES.iter().position(|d| d == c).unwrap_or(0),
        _ => 0,
    }
}

/// Whether a cushion there has something under it and is not walled in (`Cushion.wouldSurviveAt`).
fn lies_on(world: &World<'_>, area: &Aabb) -> bool {
    let under = Aabb { min: [area.min[0] + 1e-7, area.min[1] - 1.0 / 64.0, area.min[2] + 1e-7], max: [area.max[0] - 1e-7, area.min[1], area.max[2] - 1e-7] };
    world.collides(&under) && !filled(world, area)
}

/// Whether one block fills the whole of a box.
fn filled(world: &World<'_>, area: &Aabb) -> bool {
    world.colliders(area).iter().any(|b| (0..3).all(|i| b.min[i] <= area.min[i] + 1e-6 && b.max[i] >= area.max[i] - 1e-6))
}

fn far(feet: V3, at: V3) -> bool {
    (feet.0 - at.0).powi(2) + (feet.1 + 1.6 - at.1).powi(2) + (feet.2 - at.2).powi(2) > REACH * REACH
}

/// The middle of a block's floor, if it is in the world.
fn room(at: Pos) -> Option<V3> {
    crate::world::World::in_bounds(at.0, at.1, at.2).then(|| (f64::from(at.0) + 0.5, f64::from(at.1), f64::from(at.2) + 0.5))
}

/// What an item says of the entity it becomes: its own entity data, its name, a painting's picture.
fn own_data(stack: &[u8]) -> Tag {
    let data = crate::components::to_nbt(&crate::menu::Stack::from_raw(stack).data);
    let part = |k: &str| data.iter().find(|(n, _)| n.trim_start_matches("minecraft:") == k).map(|(_, v)| v.clone());
    let mut f = match part("entity_data") {
        Some(Tag::Compound(f)) => f,
        _ => Vec::new(),
    };
    f.retain(|(k, _)| !matches!(k.as_str(), "UUID" | "Pos" | "id" | "block_pos" | "Passengers"));
    if let Some(name) = part("custom_name") {
        put(&mut f, "CustomName", name);
    }
    if let Some(v) = part("painting/variant") {
        put(&mut f, "variant", v);
    }
    Tag::Compound(f)
}

/// Takes in an entity from a world file, if it is one of these, and what rides it.
fn take_in(shared: &Shared, list: &mut List, t: &Tag, on: Option<i32>) {
    let kind = t.get("id").and_then(Tag::as_str).and_then(|n| Kind::named(n.trim_start_matches("minecraft:")));
    let pos: Vec<f64> = t.get("Pos").and_then(Tag::as_list).unwrap_or(&[]).iter().filter_map(number).filter(|n| n.is_finite()).collect();
    let mut me = None;
    if let (Some(kind), [x, y, z]) = (kind, &pos[..]) {
        let [yaw, pitch] = numbers::<2>(t.get("Rotation")).unwrap_or_default();
        let mut p = Prop::new(shared, kind, (*x, *y, *z), (yaw, pitch), t);
        // Two of one name would be told apart by nothing.
        if list.all.values().any(|o| o.uuid == p.uuid) {
            return;
        }
        p.mount = on;
        p.resting |= on.is_some();
        me = Some(p.id);
        list.add(p);
    }
    for r in t.get("Passengers").and_then(Tag::as_list).unwrap_or(&[]) {
        take_in(shared, list, r, me);
    }
}

/// A line of an older Titan's `frames.txt`: `x y z facing rotation item [glow]`.
fn old_frame(line: &str) -> Option<(Kind, Tag)> {
    let p: Vec<&str> = line.split_whitespace().collect();
    let n = |i: usize| p.get(i).and_then(|v| v.parse::<i32>().ok());
    let (x, y, z, facing, rotation) = (n(0)?, n(1)?, n(2)?, n(3)?, n(4)?);
    let mut f = vec![
        ("Pos".to_owned(), floats(&[x as f32, y as f32, z as f32])),
        ("block_pos".to_owned(), Tag::List(vec![Tag::Int(x), Tag::Int(y), Tag::Int(z)])),
        ("Facing".to_owned(), Tag::Byte(facing as i8)),
        ("ItemRotation".to_owned(), Tag::Byte(rotation as i8)),
    ];
    let hex = p.get(5).copied().unwrap_or("-");
    let stack: Vec<u8> = (0..hex.len() / 2).filter_map(|i| u8::from_str_radix(hex.get(2 * i..2 * i + 2)?, 16).ok()).collect();
    if !stack.is_empty() {
        f.extend(item_nbt(&stack).map(|i| ("Item".to_owned(), i)));
    }
    Some((if p.get(6) == Some(&"glow") { Kind::GlowFrame } else { Kind::Frame }, Tag::Compound(f)))
}

/// Takes Titan's own notes on items out of NBT that is to be shown.
fn without_ours(t: &mut Tag) {
    match t {
        Tag::Compound(f) => {
            f.retain(|(k, _)| k != "titan_stack");
            f.iter_mut().for_each(|(_, v)| without_ours(v));
        }
        Tag::List(l) => l.iter_mut().for_each(without_ours),
        _ => {}
    }
}

impl Prop {
    /// Takes what a frame holds out of it, and lets it fall if it `falls`. Where the frame is.
    fn emptied(&mut self, shared: &Shared, falls: bool) -> Pos {
        let item = self.change(shared, |p| {
            let item = stack_of(get(&p.nbt, "Item"));
            p.nbt.retain(|(k, _)| k != "Item");
            item
        });
        self.sound(shared, &format!("entity.{}.remove_item", self.kind.name()), 1.0, 1.0);
        if falls && f64::from(fraction(&self.nbt, "ItemDropChance")) > shared.drops.roll() {
            self.let_fall(shared, item);
        }
        self.cell
    }

    /// Shows whether it is on fire.
    fn show_fire(&self, shared: &Shared) {
        let flags = shown(self.kind, &self.nbt, self.facing, self.fire > 0).swap_remove(0);
        self.tell(shared, frame(&SetEntityData { entity_id: self.id, entries: vec![DataEntry::Raw(flags.0, flags.1, flags.2)] }));
    }

    fn let_fall(&self, shared: &Shared, stack: Vec<u8>) {
        let d = if self.kind.hangs() { FACES[usize::from(self.facing)] } else { (0, 0, 0) };
        let down = if self.kind.frame() && self.facing == 0 { -0.25 } else { 0.0 };
        shared.drops.spawn(&shared.players, shared.next_entity_id(), (self.pos.0 + f64::from(d.0) * 0.15, self.pos.1 + down, self.pos.2 + f64::from(d.2) * 0.15), stack);
    }

    /// Whether a slot is shut to players: by `DisabledSlots`, or a hand of a stand with no arms.
    fn shut(&self, slot: usize) -> bool {
        whole(&self.nbt, "DisabledSlots") as u32 & 1 << BITS[slot] != 0 || (slot < 2 && !is(&self.nbt, "ShowArms"))
    }

    /// A stand is given, or asked for, something to wear or hold.
    fn dress(&mut self, held: &[u8], spot: V3, creative: bool) -> Used {
        let name = crate::container::item_of(held).and_then(crate::drops::item_name);
        if name == Some("name_tag") {
            let Tag::Compound(data) = Tag::Compound(crate::components::to_nbt(&crate::menu::Stack::from_raw(held).data)) else { return Used::Pass };
            let Some((_, called)) = data.into_iter().find(|(k, _)| k.trim_start_matches("minecraft:") == "custom_name") else { return Used::Pass };
            put(&mut self.nbt, "CustomName", called);
            return Used::One;
        }
        if is(&self.nbt, "Marker") {
            return Used::Pass;
        }
        let slot = slot_for(held);
        if empty(held) {
            let clicked = self.clicked(spot.1);
            let slot = if self.shut(clicked) { slot } else { clicked };
            return if empty(&self.worn(slot)) { Used::Pass } else { self.swap(slot, held, creative) };
        }
        if self.shut(slot) { Used::Pass } else { self.swap(slot, held, creative) }
    }

    /// The slot at the height clicked, of those with something in them.
    fn clicked(&self, y: f64) -> usize {
        let small = is(&self.nbt, "Small");
        let y = if small { y / 0.5 } else { y };
        let has = |slot: usize| !empty(&self.worn(slot));
        if y >= 0.1 && y < 0.1 + if small { 0.8 } else { 0.45 } && has(2) {
            2
        } else if y >= 0.9 + if small { 0.3 } else { 0.0 } && y < 0.9 + if small { 1.0 } else { 0.7 } && has(4) {
            4
        } else if y >= 0.4 && y < 0.4 + if small { 1.0 } else { 0.8 } && has(3) {
            3
        } else if y >= 1.6 && has(5) {
            5
        } else {
            usize::from(!has(0) && has(1))
        }
    }

    fn swap(&mut self, slot: usize, held: &[u8], creative: bool) -> Used {
        let has = self.worn(slot);
        let barred = |by: u32| whole(&self.nbt, "DisabledSlots") as u32 & 1 << (BITS[slot] + by) != 0;
        if (!empty(&has) && barred(8)) || (empty(&has) && barred(16)) {
            return Used::Pass;
        }
        if empty(&has) && !empty(held) && (creative || crate::drops::count_of(held) > 1) {
            let Some(one) = crate::drops::with_count_one(held) else { return Used::Pass };
            self.wear(slot, &one);
            return Used::One;
        }
        if crate::drops::count_of(held) > 1 {
            return Used::Pass;
        }
        self.wear(slot, held);
        Used::Swapped(has)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    fn flat(dir: Option<&std::path::Path>) -> Arc<Shared> {
        let config = crate::config::Config { world_dir: dir.map(std::path::Path::to_path_buf).unwrap_or_default(), world_type: "flat".to_owned(), online_mode: false, plugins: false, ..Default::default() };
        let shared = Shared::new(config, Default::default()).unwrap().with_nether().unwrap();
        for x in -2..3 {
            for z in -2..3 {
                shared.world.block_at(x * 16, 0, z * 16);
            }
        }
        shared
    }

    fn stack(name: &str, count: u32) -> Vec<u8> {
        crate::drops::stack_of(crate::drops::item_named(name).unwrap(), count)
    }

    /// The one of a kind there is.
    fn only(shared: &Shared, kind: &str) -> i32 {
        let all = shared.props.seen(Some(kind));
        assert_eq!(all.len(), 1, "{kind}");
        all[0].id
    }

    /// The items lying about, by name, all picked up.
    fn lying(shared: &Shared) -> Vec<String> {
        let mut out: Vec<String> = shared.drops.seen().into_iter().filter_map(|(id, ..)| {
            let s = shared.drops.stack(id)?;
            crate::things::remove(shared, id);
            Some(crate::drops::item_name(crate::container::item_of(&s)?)?.to_owned())
        }).collect();
        out.sort();
        out
    }

    const ME: (Uuid, V3) = (Uuid::from_u128(5), (0.5, -60.0, 0.5));

    fn wall(shared: &Shared, from: Pos, to: Pos) {
        let stone = shared.world.blocks().state_of("stone").unwrap();
        for x in from.0..=to.0 {
            for y in from.1..=to.1 {
                for z in from.2..=to.2 {
                    shared.edit_block((x, y, z), stone).unwrap();
                }
            }
        }
    }

    #[test]
    fn a_cushion_lies_on_something_seats_one_and_comes_back_in_its_colour() {
        let shared = flat(None);
        let slot = shared.players.reserve(ME.0, "Sitter", 0).unwrap();
        wall(&shared, (0, -60, 0), (0, -60, 0));
        let red = stack("red_cushion", 1);
        assert!(!shared.props.lay(&shared, &red, (3, -58, 1), -58.0, 0.0), "nothing under it");
        assert!(!shared.props.lay(&shared, &red, (0, -60, 0), -60.0, 0.0), "inside a stone");
        assert!(shared.props.lay(&shared, &red, (0, -59, 0), -59.0, 80.0));
        assert!(!shared.props.lay(&shared, &red, (0, -59, 0), -59.0, 0.0), "one is there");
        let id = only(&shared, "cushion");
        let nbt = shared.props.nbt_of(id).unwrap();
        assert_eq!(nbt.get("color"), Some(&Tag::String("red".to_owned())));
        assert_eq!(shared.props.seen(None)[0].rot.0, 90.0);
        let sit = || shared.props.interact(&shared, id, &[0], (0.0, 0.0, 0.0), ME, false);
        assert_eq!(sit(), Some(Used::Kept));
        assert_eq!(shared.props.mount_id(ME.0), Some(id));
        assert_eq!(shared.props.seen(None)[0].riders, [slot.entity_id()], "everyone is told who sits there");
        assert_eq!(shared.props.dismount(&shared, ME.0), Some((0.5, -58.75, 0.5)));
        shared.props.attack(&shared, id, ME, 2);
        assert_eq!(shared.props.seen(None).len(), 1, "not in adventure mode");
        shared.props.attack(&shared, id, ME, 0);
        assert_eq!((shared.props.seen(None).len(), lying(&shared)), (0, vec!["red_cushion".to_owned()]));
        // With what it lies on gone, it falls within five seconds.
        assert!(shared.props.lay(&shared, &red, (0, -59, 0), -59.0, 0.0));
        shared.edit_block((0, -60, 0), 0).unwrap();
        (0..=100).for_each(|t| shared.props.tick(&shared, t));
        assert_eq!((shared.props.seen(None).len(), lying(&shared)), (0, vec!["red_cushion".to_owned()]));
        std::mem::forget(slot);
    }

    #[test]
    fn a_frame_takes_an_item_turns_it_and_gives_it_back() {
        let shared = flat(None);
        wall(&shared, (0, -60, 0), (0, -59, 0));
        assert!(!shared.props.place(&shared, &stack("item_frame", 1), (3, -58, 1), 3, 0.0), "nothing to hang on");
        assert!(shared.props.place(&shared, &stack("item_frame", 1), (0, -60, 1), 3, 0.0));
        assert!(!shared.props.place(&shared, &stack("glow_item_frame", 1), (0, -60, 1), 3, 0.0), "one frame a face");
        let id = only(&shared, "item_frame");
        assert_eq!(shared.props.signal((0, -60, 0), (0, 0, 1)), Some(0));
        let diamonds = stack("diamond", 5);
        let click = || shared.props.interact(&shared, id, &diamonds, (0.0, 0.0, 0.0), ME, false);
        assert_eq!(click(), Some(Used::One));
        assert_eq!(crate::drops::count_of(&shared.props.stack(id, 0)), 1);
        assert_eq!(shared.props.signal((0, -60, 0), (0, 0, 1)), Some(1));
        assert_eq!(click(), Some(Used::Kept));
        assert_eq!(shared.props.signal((0, -60, 0), (0, 0, 1)), Some(2));
        assert_eq!(shared.props.attack(&shared, id, ME, 0), Some(false));
        assert_eq!((shared.props.stack(id, 0), lying(&shared)), (vec![0], vec!["diamond".to_owned()]));
        shared.props.attack(&shared, id, ME, 0);
        assert_eq!((shared.props.seen(None).len(), lying(&shared)), (0, vec!["item_frame".to_owned()]));
        assert_eq!(shared.props.interact(&shared, 12345, &diamonds, (0.0, 0.0, 0.0), ME, false), None);
        // With its block gone it comes down by itself.
        assert!(shared.props.place(&shared, &stack("item_frame", 1), (0, -60, 1), 3, 0.0));
        shared.edit_block((0, -60, 0), 0).unwrap();
        for now in 0..HANG_CHECK {
            shared.props.tick(&shared, now);
        }
        assert_eq!((shared.props.seen(None).len(), lying(&shared)), (0, vec!["item_frame".to_owned()]));
    }

    #[test]
    fn a_painting_is_one_of_the_largest_that_fit() {
        let shared = flat(None);
        let paint = stack("painting", 1);
        wall(&shared, (0, -60, 0), (3, -57, 0));
        assert!(!shared.props.place(&shared, &paint, (0, -56, 0), 1, 0.0), "not on a floor");
        assert!(shared.props.place(&shared, &paint, (1, -59, 1), 3, 0.0));
        let id = only(&shared, "painting");
        let nbt = shared.props.nbt_of(id).unwrap();
        let name = nbt.get("variant").and_then(Tag::as_str).unwrap().trim_start_matches("minecraft:").to_owned();
        let p = paintings().iter().find(|p| p.0 == name).unwrap();
        assert_eq!((p.1, p.2), (4, 4), "{name}");
        assert!(!shared.props.place(&shared, &paint, (3, -57, 1), 3, 0.0), "the wall is full");
        shared.props.attack(&shared, id, ME, 1);
        assert_eq!((shared.props.seen(None).len(), lying(&shared).len()), (0, 0));
        // A single block has room for a small one.
        wall(&shared, (8, -60, 0), (8, -60, 0));
        assert!(shared.props.place(&shared, &paint, (8, -60, 1), 3, 0.0));
        let nbt = shared.props.nbt_of(only(&shared, "painting")).unwrap();
        assert!(nbt.get("variant").and_then(Tag::as_str).is_some_and(|n| paintings().iter().any(|p| n.ends_with(p.0) && p.1 * p.2 == 1)));
    }

    #[test]
    fn an_armor_stand_is_dressed_undressed_and_broken() {
        let shared = flat(None);
        assert!(shared.props.place(&shared, &stack("armor_stand", 1), (2, -60, 0), 1, 100.0));
        assert!(!shared.props.place(&shared, &stack("armor_stand", 1), (2, -60, 0), 1, 0.0), "one is there");
        let id = only(&shared, "armor_stand");
        assert_eq!(shared.props.seen_one(id).unwrap().rot.0, -90.0);
        let use_with = |held: &[u8], y: f64| shared.props.interact(&shared, id, held, (0.0, y, 0.0), ME, false).unwrap();
        assert_eq!(use_with(&stack("iron_helmet", 1), 0.5), Used::Swapped(vec![0]));
        assert_eq!(use_with(&stack("diamond_helmet", 1), 0.5), Used::Swapped(stack("iron_helmet", 1)));
        assert_eq!(use_with(&stack("diamond_boots", 1), 0.5), Used::Swapped(vec![0]));
        assert_eq!(use_with(&stack("diamond_sword", 1), 1.0), Used::Pass, "it has no arms");
        assert_eq!(use_with(&[0], 0.2), Used::Swapped(stack("diamond_boots", 1)));
        assert_eq!(use_with(&[0], 0.2), Used::Pass);
        assert_eq!(shared.props.attack(&shared, id, ME, 0), Some(true));
        assert!(shared.props.seen_one(id).is_some(), "once only shakes it");
        shared.props.attack(&shared, id, ME, 0);
        assert_eq!((shared.props.seen(None).len(), lying(&shared)), (0, vec!["armor_stand".to_owned(), "diamond_helmet".to_owned()]));
        // One in the air falls, and then rests.
        shared.props.summon(&shared, Kind::Stand, (4.5, -50.0, 4.5), &Tag::Compound(Vec::new()));
        for now in 0..100 {
            shared.props.tick(&shared, now);
        }
        let id = only(&shared, "armor_stand");
        assert_eq!(shared.props.seen_one(id).unwrap().pos, (4.5, -60.0, 4.5));
        assert!(shared.props.list().all[&id].resting);
        // An explosion leaves nothing of it but what it wore.
        shared.props.set_stack(&shared, id, 5, &stack("carved_pumpkin", 1));
        shared.props.blast(&shared, (6.0, -60.0, 4.5), 4.0);
        assert_eq!((shared.props.seen(None).len(), lying(&shared)), (0, vec!["carved_pumpkin".to_owned()]));
        // Fire burns one down.
        let fire = shared.world.blocks().state_of("fire").unwrap();
        shared.props.summon(&shared, Kind::Stand, (4.5, -60.0, 4.5), &Tag::Compound(Vec::new()));
        shared.edit_block((4, -60, 4), fire).unwrap();
        for now in 0..200 {
            shared.props.tick(&shared, now);
        }
        assert_eq!(shared.props.seen(None).len(), 0);
    }

    #[test]
    fn a_stand_minds_only_some_kinds_of_harm() {
        let shared = flat(None);
        let stand = |nbt: &str| shared.props.summon(&shared, Kind::Stand, (2.5, -60.0, 0.5), &crate::script::snbt::parse(nbt).unwrap());
        let there = |id: i32| shared.props.seen_one(id).is_some();
        let harm = |id: i32, cause: &str| shared.props.harm(&shared, id, cause, false, None);
        shared.age_for_tests(100);
        let id = stand("{}");
        shared.props.set_stack(&shared, id, 5, &stack("diamond_helmet", 1));
        for cause in ["generic", "fall", "magic", "mob_attack"] {
            assert!(!harm(id, cause), "{cause} is nothing to it");
        }
        // Two blows, one soon after the other, and it comes apart.
        assert!(harm(id, "player_attack") && there(id));
        shared.age_for_tests(110);
        assert!(harm(id, "player_attack") && there(id), "too long after the first");
        shared.age_for_tests(113);
        assert!(harm(id, "mace_smash") && !there(id));
        assert_eq!(lying(&shared), ["armor_stand", "diamond_helmet"]);
        let id = stand("{}");
        assert!(harm(id, "arrow") && !there(id), "an arrow does it at once");
        assert_eq!(lying(&shared), ["armor_stand"]);
        // An explosion, and being told to go, do not count as hurting it.
        let id = stand("{}");
        shared.props.set_stack(&shared, id, 5, &stack("diamond_helmet", 1));
        assert!(!harm(id, "explosion") && !there(id));
        assert_eq!(lying(&shared), ["diamond_helmet"]);
        let id = stand("{Invulnerable:1b}");
        assert!(!harm(id, "player_attack") && !harm(id, "player_attack") && there(id));
        assert!(!harm(id, "generic_kill") && !there(id) && lying(&shared).is_empty());
        let id = stand("{}");
        assert!(!harm(id, "in_fire") && there(id));
        assert!(shared.props.nbt_of(id).and_then(|t| t.get("Fire").and_then(Tag::as_int)).is_some_and(|f| f == 100), "it is set alight");
        for _ in 0..5 {
            assert!(!harm(id, "on_fire"));
        }
        assert!(!there(id), "and burns down");
        let id = stand("{Marker:1b}");
        assert!(!harm(id, "player_attack") && !harm(id, "arrow") && there(id), "a marker cannot be hurt");
    }

    #[test]
    fn they_are_kept_with_all_they_hold() {
        let dir = std::env::temp_dir().join(format!("titan-props-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let shared = flat(Some(&dir));
        // An older Titan's list of frames comes first.
        let hex: String = stack("clock", 1).iter().map(|b| format!("{b:02x}")).collect();
        std::fs::write(dir.join("frames.txt"), format!("0 -60 1 3 2 {hex}\n5 -60 1 3 0 - glow\n")).unwrap();
        shared.props.tick(&shared, 1);
        assert_eq!(shared.props.stack(only(&shared, "item_frame"), 0), stack("clock", 1));
        assert_eq!(shared.props.signal((0, -60, 0), (0, 0, 1)), Some(3));
        only(&shared, "glow_item_frame");
        let text = crate::script::snbt::parse("{text:{text:hi,color:red},Tags:[a],transformation:{translation:[0f,1f,0f],left_rotation:[0f,0f,0f,1f],scale:[2f,2f,2f],right_rotation:[0f,0f,0f,1f]}}").unwrap();
        let below = shared.props.summon(&shared, Kind::Block, (2.5, -58.0, 2.5), &crate::script::snbt::parse("{block_state:{id:stone_stairs,properties:{facing:east}}}").unwrap());
        let above = shared.props.summon(&shared, Kind::Text, (2.5, -58.0, 2.5), &text);
        assert!(shared.props.mount(&shared, above, below));
        assert!(!shared.props.mount(&shared, below, above), "not on what rides it");
        let had = shared.props.nbt_of(above).unwrap();
        shared.props.save();
        for from_the_game in [false, true] {
            if from_the_game {
                // The same out of the game's own files, where there is no props.dat.
                shared.mobs.save_for_the_game(&dir, shared.props.for_the_game()).unwrap();
                if let Ok(keep) = std::env::var("KEEP_PROPS") {
                    std::fs::copy(dir.join("entities/r.0.0.mca"), keep).unwrap();
                }
                std::fs::remove_file(dir.join("props.dat")).unwrap();
                std::fs::remove_file(dir.join("frames.txt")).unwrap();
            }
            let again = flat(Some(&dir));
            again.props.tick(&again, 1);
            assert_eq!(again.props.seen(None).len(), 4);
            let above = only(&again, "text_display");
            assert_eq!(again.props.nbt_of(above).unwrap(), had);
            assert_eq!(again.props.seen_one(above).unwrap().mount, Some(only(&again, "block_display")));
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_matrix_is_taken_apart_as_the_game_does_it() {
        for line in include_str!("../data/shapes_test.txt").lines() {
            let n: Vec<f32> = line.split_whitespace().map(|w| w.parse().unwrap()).collect();
            let s = shape(Some(&floats(&n[..16])));
            let got: Vec<f32> = s.moved.into_iter().chain(s.left).chain(s.scale).chain(s.right).collect();
            assert!(got.iter().zip(&n[16..]).all(|(a, b)| (a - b).abs() < 0.002), "{line}\n{got:?}");
        }
    }

    #[test]
    fn every_kind_is_shown_in_packets_that_read_back() {
        let shared = flat(None);
        let nbt = [
            ("item_frame", "{Facing:3b,Item:{id:diamond_sword,count:1,components:{custom_name:'x'}},ItemRotation:3b,Invisible:1b}"),
            ("glow_item_frame", "{Facing:1b}"),
            ("painting", "{facing:1b,variant:pointer}"),
            ("armor_stand", "{ShowArms:1b,Small:1b,Pose:{Head:[10f,20f,30f]},equipment:{head:{id:diamond_helmet},mainhand:{id:stick,count:3}},CustomName:{text:Bob,color:red},CustomNameVisible:1b}"),
            ("text_display", "{text:['a',{text:'b\\U0001f600',bold:1b,click_event:{action:run_command,command:'/x'}},{translate:'block.minecraft.stone',with:[1,'x',{text:y}]}],alignment:right,shadow:1b,brightness:{block:15,sky:3},background:-1,billboard:center}"),
            ("item_display", "{item:{id:clock},item_display:gui,view_range:2f,teleport_duration:100,start_interpolation:-1,interpolation_duration:20}"),
            ("block_display", "{block_state:{Name:'minecraft:oak_stairs',Properties:{half:top}},transformation:[1f,0f,0f,0.5f,0f,2f,0f,0f,0f,0f,1f,0f,0f,0f,0f,1f],glow_color_override:255,Glowing:1b}"),
            ("interaction", "{width:2.5f,height:0.5f,response:1b}"),
        ];
        let mut out = Vec::new();
        for (kind, nbt) in nbt {
            let id = shared.props.summon(&shared, Kind::named(kind).unwrap(), (3.5, -60.0, 3.5), &crate::script::snbt::parse(nbt).unwrap());
            shared.props.list().all[&id].packets(&mut out);
        }
        let mut hex = String::new();
        let mut rest = &out[..];
        let mut n = 0;
        while !rest.is_empty() {
            let mut r = titan_protocol::Reader::new(rest);
            let size = r.read_varint().unwrap() as usize;
            let at = rest.len() - r.remaining();
            hex.extend(rest[at..at + size].iter().map(|b| format!("{b:02x}")));
            hex.push('\n');
            rest = &rest[at + size..];
            n += 1;
        }
        // Eight made, all eight with something to say of themselves, one with things on, and each
        // between two marks that have it taken in at one go.
        assert_eq!(n, 17 + 16);
        if let Ok(keep) = std::env::var("KEEP_PACKETS") {
            std::fs::write(keep, hex).unwrap();
        }
    }
}
