//! The game's structure templates, as the data tool packs them: one file,
//! read a template at a time, so only the templates a world actually uses
//! are ever unpacked.

use std::collections::HashMap;
use std::io::Read;
use std::sync::{Arc, Mutex, OnceLock};

type Pos = (i32, i32, i32);

static PACKED: &[u8] = include_bytes!("../data/templates.bin");

/// One of a template's connectors, where another piece can be joined on.
#[derive(Debug, Clone)]
pub struct Jigsaw {
    pub pos: Pos,
    /// The way it points, and which way is up for it: 0 down, 1 up, 2 north, 3 south, 4 west, 5 east.
    pub front: u8,
    pub top: u8,
    /// Whether the piece joined on may be turned any way about the connector.
    pub rollable: bool,
    pub name: String,
    pub pool: String,
    pub target: String,
    pub placement_priority: i32,
    pub selection_priority: i32,
    /// The block the connector turns into.
    pub final_state: String,
}

/// A template as it is stored: its size, the states it uses and its blocks.
#[derive(Debug)]
pub struct Raw {
    pub size: Pos,
    pub palette: Vec<String>,
    /// Other lists of states the template can be placed with instead (a shipwreck's kinds of wood).
    pub other_palettes: Vec<Vec<String>>,
    /// Position, state, and whether the block carries extra data.
    pub blocks: Vec<(Pos, usize, bool)>,
    /// The loot tables of the chests and barrels that have one, by position.
    pub loot: HashMap<Pos, String>,
    /// What else blocks hold, by position, as the server wrote it (`=<nbt>`).
    pub data: HashMap<Pos, Arc<str>>,
    /// The entities a pack's template comes with, spelled out: the block, the spot within it, and its data.
    pub entities: Vec<(Pos, String)>,
    /// Markers: notes at places in the template for the code that places it.
    pub markers: Vec<(Pos, String)>,
    /// The creatures it comes with: where, and what kind.
    pub creatures: Vec<(Pos, String)>,
    /// In the game's order: by height, then x, then z.
    pub jigsaws: Vec<Jigsaw>,
}

struct Index {
    /// Where each template's part lies in the file.
    parts: HashMap<String, (usize, usize)>,
    states: (usize, usize),
}

fn index() -> &'static Index {
    static INDEX: OnceLock<Index> = OnceLock::new();
    INDEX.get_or_init(|| {
        let u32_at = |at: usize| u32::from_le_bytes([PACKED[at], PACKED[at + 1], PACKED[at + 2], PACKED[at + 3]]) as usize;
        let count = u32_at(0);
        let mut at = 4;
        let mut entries = Vec::with_capacity(count);
        for _ in 0..count {
            let len = usize::from(u16::from_le_bytes([PACKED[at], PACKED[at + 1]]));
            let name = String::from_utf8_lossy(&PACKED[at + 2..at + 2 + len]).into_owned();
            at += 2 + len;
            entries.push((name, u32_at(at), u32_at(at + 4)));
            at += 8;
        }
        let states = (at + 4, u32_at(at));
        let body = states.0 + states.1;
        Index { parts: entries.into_iter().map(|(name, offset, len)| (name, (body + offset, len))).collect(), states }
    })
}

fn inflate(packed: &[u8]) -> String {
    let mut text = String::new();
    flate2::read::ZlibDecoder::new(packed).read_to_string(&mut text).expect("the packed templates are sound");
    text
}

/// Whether the game has a template of this name (without `minecraft:`).
pub fn has(name: &str) -> bool {
    index().parts.contains_key(name)
}

/// Every block state any template places.
pub fn all_states() -> Vec<String> {
    let (at, len) = index().states;
    let mut all: Vec<String> = inflate(&PACKED[at..at + len]).lines().map(str::to_owned).collect();
    for text in crate::packs::get().into_iter().flat_map(|o| o.templates.values()) {
        for line in text.lines() {
            match line.split_once(' ') {
                Some(("P", state)) => all.push(state.to_owned()),
                Some(("J", rest)) => all.extend(rest.rsplit(' ').next().map(str::to_owned)),
                _ => {}
            }
        }
    }
    all.sort_unstable();
    all.dedup();
    all
}

fn direction(name: &str) -> u8 {
    ["down", "up", "north", "south", "west", "east"].iter().position(|d| *d == name).unwrap_or(0) as u8
}

/// How many unpacked templates are kept at once.
const KEPT: usize = 96;

/// How big each template read so far is. Unlike the templates themselves these are all
/// kept: fitting a village's pieces together asks the size of every piece that might go
/// in each place, over and over, and reading a template again only for that is slow.
static SIZES: Mutex<Option<Sizes>> = Mutex::new(None);

type Sizes = HashMap<String, (i32, i32, i32)>;

/// A template's size, without reading it again if it has been read before.
pub fn size(name: &str) -> Option<(i32, i32, i32)> {
    let name = name.strip_prefix("minecraft:").unwrap_or(name);
    if let Some(known) = SIZES.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(HashMap::new).get(name) {
        return Some(*known);
    }
    raw(name).map(|t| t.size)
}

/// A template by name (`village/plains/houses/plains_small_house_1`).
pub fn raw(name: &str) -> Option<Arc<Raw>> {
    static KEEP: Mutex<Option<HashMap<String, Arc<Raw>>>> = Mutex::new(None);
    let name = name.strip_prefix("minecraft:").unwrap_or(name);
    if let Some(found) = KEEP.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(HashMap::new).get(name) {
        return Some(found.clone());
    }
    let extra = crate::packs::get().and_then(|o| o.templates.get(name));
    let text = match extra {
        Some(text) => text.clone(),
        None => {
            let &(at, len) = index().parts.get(name)?;
            inflate(&PACKED[at..at + len])
        }
    };
    let mut raw = Raw { size: (0, 0, 0), palette: Vec::new(), other_palettes: Vec::new(), blocks: Vec::new(), loot: HashMap::new(), data: HashMap::new(), entities: Vec::new(), creatures: Vec::new(), markers: Vec::new(), jigsaws: Vec::new() };
    for line in text.lines() {
        let mut parts = line.split(' ');
        let kind = parts.next().unwrap_or("");
        match kind {
            "T" => {
                parts.next();
                let mut int = || parts.next().and_then(|p| p.parse::<i32>().ok()).unwrap_or(0);
                raw.size = (int(), int(), int());
            }
            "N" => raw.other_palettes.push(Vec::new()),
            "P" => match raw.other_palettes.last_mut() {
                Some(palette) => palette.push(line[2..].to_owned()),
                None => raw.palette.push(line[2..].to_owned()),
            },
            "B" => {
                let mut int = || parts.next().and_then(|p| p.parse::<i32>().ok()).unwrap_or(0);
                let pos = (int(), int(), int());
                let state = int() as usize;
                let data = parts.next() == Some("n");
                if let Some(table) = parts.next() {
                    raw.loot.insert(pos, table.to_owned());
                }
                raw.blocks.push((pos, state, data));
            }
            // `D x y z <nbt>` and `C x y z <dx> <dy> <dz> <nbt>`: the rest of the line is kept as it is.
            "D" | "C" => {
                let mut words = line.splitn(5, ' ').skip(1);
                let mut int = || words.next().and_then(|p| p.parse::<i32>().ok()).unwrap_or(0);
                let pos = (int(), int(), int());
                let rest = words.next().unwrap_or("");
                if kind == "D" {
                    raw.data.insert(pos, format!("={rest}").into());
                } else {
                    raw.entities.push((pos, rest.to_owned()));
                }
            }
            "M" => {
                let mut int = || parts.next().and_then(|p| p.parse::<i32>().ok()).unwrap_or(0);
                let pos = (int(), int(), int());
                raw.markers.push((pos, parts.next().unwrap_or("").to_owned()));
            }
            "E" => {
                let mut int = || parts.next().and_then(|p| p.parse::<i32>().ok()).unwrap_or(0);
                let pos = (int(), int(), int());
                raw.creatures.push((pos, parts.next().unwrap_or("").to_owned()));
            }
            "J" => {
                let int = |parts: &mut std::str::Split<'_, char>| parts.next().and_then(|p| p.parse::<i32>().ok()).unwrap_or(0);
                let pos = (int(&mut parts), int(&mut parts), int(&mut parts));
                let state = int(&mut parts) as usize;
                let word = |parts: &mut std::str::Split<'_, char>| parts.next().unwrap_or("").to_owned();
                let joint = word(&mut parts);
                let (name, pool, target) = (word(&mut parts), word(&mut parts), word(&mut parts));
                let (placement_priority, selection_priority) = (int(&mut parts), int(&mut parts));
                let final_state = word(&mut parts);
                let orientation = raw.palette.get(state).and_then(|s| s.split("orientation=").nth(1)).map_or("north_up", |o| o.trim_end_matches(']'));
                let (front, top) = orientation.split_once('_').unwrap_or(("north", "up"));
                let front = direction(front);
                // Unless the template says, a connector pointing sideways keeps its piece upright.
                let rollable = match joint.as_str() {
                    "rollable" => true,
                    "aligned" => false,
                    _ => front < 2,
                };
                raw.jigsaws.push(Jigsaw { pos, front, top: direction(top), rollable, name, pool, target, placement_priority, selection_priority, final_state });
            }
            _ => {}
        }
    }
    raw.jigsaws.sort_by_key(|j| (j.pos.1, j.pos.0, j.pos.2));
    let raw = Arc::new(raw);
    // (A data pack's templates may change with the pack, so only the game's own are kept.)
    if extra.is_none() {
        SIZES.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(HashMap::new).insert(name.to_owned(), raw.size);
    }
    let mut keep = KEEP.lock().unwrap_or_else(|e| e.into_inner());
    let keep = keep.get_or_insert_with(HashMap::new);
    if keep.len() >= KEPT {
        keep.clear();
    }
    keep.insert(name.to_owned(), raw.clone());
    Some(raw)
}
