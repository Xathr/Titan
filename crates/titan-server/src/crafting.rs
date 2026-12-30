//! Recipes: what a grid of items makes, what furnaces cook, stonecutters cut
//! and smithing tables put together.
//!
//! The game's own are in `recipes.txt`, one a line: its name, then the recipe
//! as data packs write it, with what unlocks it in the recipe book. Data
//! packs' recipes are read the same way and take the place of the game's of
//! the same name.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock, RwLock};

use serde_json::Value;

use crate::components::Patch;
use crate::menu::Stack;

/// The items an ingredient takes.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Takes {
    pub items: Vec<i32>,
    /// The tag it is written as, if it is one of the game's as the client has it.
    pub tag: Option<String>,
    /// Only stacks with just this data (a Java plugin's own items): each item, and what it has.
    pub exact: Vec<(i32, Vec<u8>)>,
}

impl Takes {
    pub fn has(&self, item: i32) -> bool {
        self.items.contains(&item)
    }

    fn fits(&self, stack: &Stack) -> bool {
        !stack.is_empty() && self.has(stack.item) && (self.exact.is_empty() || {
            let data = plain(&stack.data);
            self.exact.iter().any(|(item, own)| *item == stack.item && *own == data)
        })
    }
}

/// A stack's data written in the one way, to be held against another's.
fn plain(data: &[u8]) -> Vec<u8> {
    Patch::of(data).map_or_else(|| data.to_vec(), |p| p.to_bytes())
}

type Slot = Arc<Takes>;

/// What a recipe makes.
#[derive(Debug, Clone, Default)]
pub struct Made {
    /// `None` where it is what went in.
    pub item: Option<i32>,
    pub count: i32,
    pub data: Patch,
}

impl Made {
    pub fn stack(&self) -> Stack {
        Stack { item: self.item.unwrap_or(0), count: self.count, data: self.data.to_bytes() }
    }

    /// The result with the data `from` has, but where the recipe says otherwise
    /// (`TransmuteRecipe.createWithOriginalComponents`).
    fn out_of(&self, from: &Stack, extra: i32) -> Option<Stack> {
        let (item, count) = (self.item.unwrap_or(from.item), self.count + extra);
        if self.data.is_empty() {
            return Some(Stack { item, count, data: from.data.clone() });
        }
        let mut data = Patch::of(&from.data)?;
        for (kind, value) in &self.data.added {
            data.set(*kind, value.clone());
        }
        Some(Stack { item, count, data: data.to_bytes() })
    }
}

#[derive(Debug)]
pub enum Kind {
    Shaped { w: usize, h: usize, cells: Vec<Option<Slot>> },
    Shapeless(Vec<Slot>),
    /// One thing made another by adding things to it, its data kept (dyeing a shulker box).
    Transmute { input: Slot, material: Slot, min: usize, max: usize, add: bool },
    Dye { target: Slot, dye: Slot },
    /// Eight things round a potion take it up (tipped arrows).
    Imbue { source: Slot, material: Slot },
    BannerCopy(Slot),
    BookCopy { source: Slot, material: Slot, generations: (i32, i32) },
    Rocket { shell: Slot, fuel: Slot, star: Slot },
    Star { shapes: Vec<(u8, Slot)>, trail: Slot, twinkle: Slot, fuel: Slot, dye: Slot },
    Fade { target: Slot, dye: Slot },
    MapExtend { map: Slot, material: Slot },
    Repair,
    Shield { banner: Slot, target: Slot },
    /// The back, left, right and front of a pot.
    Pot([Slot; 4]),
    /// In a furnace (0), a blast furnace (1), a smoker (2) or on a campfire (3).
    Cook { place: u8, from: Slot, ticks: u32, xp: f32 },
    Cut(Slot),
    Upgrade { template: Option<Slot>, base: Slot, addition: Option<Slot> },
    /// An armour trim, by the number of its pattern.
    Trim { template: Slot, base: Slot, addition: Slot, pattern: i32 },
}

/// What puts a recipe in a player's book.
#[derive(Debug)]
pub enum Unlock {
    /// Having any of these.
    Has(Slot),
    /// Having something in this many places.
    Slots(usize),
    AtOnce,
    InWater,
}

#[derive(Debug)]
pub struct Recipe {
    /// Its name; the game's own without `minecraft:`.
    pub id: Arc<str>,
    pub kind: Kind,
    pub made: Made,
    /// Its number in the `recipe_book_category` registry.
    pub category: u8,
    pub group: Option<Arc<str>>,
    /// Whether the client says it was unlocked.
    pub notify: bool,
    pub unlock: Vec<Unlock>,
    /// The folder of the advancement that unlocks it.
    pub folder: Option<Arc<str>>,
}

impl Recipe {
    /// Whether it is never in the book, and made whether it is known or not.
    pub fn special(&self) -> bool {
        matches!(self.kind, Kind::BannerCopy(_) | Kind::BookCopy { .. } | Kind::Rocket { .. } | Kind::Star { .. } | Kind::Fade { .. } | Kind::MapExtend { .. } | Kind::Repair | Kind::Shield { .. } | Kind::Pot(_))
    }

    /// The item it gives, and how many, if it is a plain one.
    pub fn cooked_into(&self) -> Option<(i32, i32)> {
        Some((self.made.item?, self.made.count))
    }

    /// How long it takes to cook at the usual speed.
    pub fn cook_time(&self) -> u32 {
        if let Kind::Cook { ticks, .. } = self.kind { ticks } else { 0 }
    }

    /// How long it takes to cook, where things cook.
    pub fn cook_ticks(&self) -> u32 {
        match self.kind {
            // Blast furnaces and smokers cook twice as fast (the game's "fast cooking").
            Kind::Cook { place: 1 | 2, ticks, .. } => ticks.div_ceil(2),
            Kind::Cook { ticks, .. } => ticks,
            _ => 0,
        }
    }
}

/// Every recipe there is.
#[derive(Default)]
pub struct Table {
    /// In the order the game tries them: by name.
    pub list: Vec<Arc<Recipe>>,
    by_name: HashMap<Arc<str>, usize>,
    crafts: Vec<usize>,
    cooks: [HashMap<i32, usize>; 4],
    pub cuts: Vec<usize>,
    pub smithing: Vec<usize>,
    /// Which recipes having an item unlocks.
    pub unlocks: HashMap<i32, Vec<usize>>,
    /// The recipe book's entries: the recipe, and which of its displays.
    pub shows: Vec<(usize, u8)>,
    /// Each recipe's first entry in `shows`.
    pub first_show: Vec<usize>,
    /// What tells a client which items go where.
    pub packet: Vec<u8>,
    /// Goes up with each change.
    pub version: u32,
}

impl Table {
    /// Whether some smithing recipe takes this as its template (0), what is worked on (1) or what is added (2).
    pub fn smithed_with(&self, place: usize, stack: &Stack) -> bool {
        self.smithing.iter().map(|i| &self.list[*i].kind).any(|kind| {
            let (template, base, addition) = match kind {
                Kind::Upgrade { template, base, addition } => (template.as_ref(), base, addition.as_ref()),
                Kind::Trim { template, base, addition, .. } => (Some(template), base, Some(addition)),
                _ => return false,
            };
            [template, Some(base), addition].get(place).copied().flatten().is_some_and(|t| t.fits(stack))
        })
    }

    /// Whether a stonecutter cuts this.
    pub fn cut(&self, stack: &Stack) -> bool {
        self.cuts.iter().any(|i| matches!(&self.list[*i].kind, Kind::Cut(from) if from.fits(stack)))
    }

    fn new(list: Vec<Arc<Recipe>>, version: u32) -> Self {
        let mut this = Self { list, version, ..Self::default() };
        for (i, r) in this.list.iter().enumerate() {
            this.by_name.insert(r.id.clone(), i);
            match &r.kind {
                Kind::Cook { place, from, .. } => {
                    for item in &from.items {
                        this.cooks[usize::from(*place)].entry(*item).or_insert(i);
                    }
                }
                Kind::Cut(_) => this.cuts.push(i),
                Kind::Upgrade { .. } | Kind::Trim { .. } => this.smithing.push(i),
                _ => this.crafts.push(i),
            }
            for u in &r.unlock {
                if let Unlock::Has(what) = u {
                    for item in &what.items {
                        this.unlocks.entry(*item).or_default().push(i);
                    }
                }
            }
            this.first_show.push(this.shows.len());
            this.shows.extend((0..crate::recipebook::displays(r)).map(|n| (i, n)));
        }
        this.packet = crate::station::recipes_packet(&this);
        this
    }

    /// A recipe by name, with `minecraft:` or without.
    pub fn named(&self, name: &str) -> Option<usize> {
        self.by_name.get(name.strip_prefix("minecraft:").unwrap_or(name)).copied()
    }

    /// Every item that cooks in a furnace (0), blast furnace (1), smoker (2) or on a campfire (3).
    pub fn cooked(&self, place: usize) -> impl Iterator<Item = i32> {
        self.cooks[place].keys().copied()
    }

    pub fn cook(&self, item: i32, place: u8) -> Option<&Arc<Recipe>> {
        self.cooks.get(usize::from(place))?.get(&item).map(|i| &self.list[*i])
    }
}

fn own() -> &'static Arc<Table> {
    static OWN: OnceLock<Arc<Table>> = OnceLock::new();
    OWN.get_or_init(|| {
        // Most ingredients are in many recipes: each is kept once.
        let mut seen: HashMap<String, Slot> = HashMap::new();
        let mut words: HashMap<String, Arc<str>> = HashMap::new();
        let mut takes = |v: &Value| Some(seen.entry(v.to_string()).or_insert_with(|| Arc::new(game_takes(v))).clone());
        let mut list: Vec<Arc<Recipe>> = include_str!("../data/recipes.txt")
            .lines()
            .filter_map(|line| {
                let (id, json) = line.split_once(' ')?;
                let json: Value = serde_json::from_str(json).ok()?;
                let mut r = parse(id, &json, &mut takes)?;
                let mut word = |v: &Value| v.as_str().map(|s| words.entry(s.to_owned()).or_insert_with(|| s.into()).clone());
                r.group = word(&json["group"]);
                r.folder = word(&json["folder"]);
                r.unlock = json["unlock"].as_array().into_iter().flatten().filter_map(|u| Some(match u.as_str() {
                    Some("in water") => Unlock::InWater,
                    Some("at once") => Unlock::AtOnce,
                    Some("10 slots") => Unlock::Slots(10),
                    _ => Unlock::Has(takes(u)?),
                })).collect();
                Some(Arc::new(r))
            })
            .collect();
        list.sort_by(|a, b| a.id.cmp(&b.id));
        Arc::new(Table::new(list, 0))
    })
}

fn game_takes(v: &Value) -> Takes {
    match v {
        Value::String(s) => match s.strip_prefix('#') {
            Some(tag) => Takes { items: crate::script::game_item_tag(tag).unwrap_or_default(), tag: Some(format!("minecraft:{tag}")), ..Takes::default() },
            None => Takes { items: crate::drops::item_named(s).into_iter().collect(), ..Takes::default() },
        },
        Value::Array(list) => Takes { items: list.iter().flat_map(|v| game_takes(v).items).collect(), ..Takes::default() },
        _ => Takes::default(),
    }
}

/// The recipes with the data packs' among them, if there are any.
static WITH_PACKS: RwLock<Option<Arc<Table>>> = RwLock::new(None);

/// What Java plugins made of the recipes: theirs, and the names of those they took out.
static PLUGINS: RwLock<(Vec<Arc<Recipe>>, BTreeSet<String>)> = RwLock::new((Vec::new(), BTreeSet::new()));
/// They have changed since the table was last put together. (A plugin adds hundreds in a row.)
static STALE: AtomicBool = AtomicBool::new(false);

/// A Java plugin's recipe: `json` as a data pack has it, and what it makes, a stack in full.
pub fn plugin_recipe(id: &str, json: &Value, made: &Stack) -> bool {
    let mut takes = |v: &Value| {
        let mut out = game_takes(&v["any"]);
        for one in v["exact"].as_array().into_iter().flatten().filter_map(Value::as_str) {
            let stack = Stack::from_raw(&crate::java::stack_of(one));
            if !stack.is_empty() {
                out.items.push(stack.item);
                out.exact.push((stack.item, plain(&stack.data)));
            }
        }
        (!out.items.is_empty()).then(|| Arc::new(out))
    };
    let Some(mut r) = parse(id, json, &mut takes) else { return false };
    r.made = Made { item: Some(made.item), count: made.count, data: Patch::of(&made.data).unwrap_or_default() };
    let mut kept = PLUGINS.write().unwrap_or_else(|e| e.into_inner());
    kept.0.retain(|o| o.id != r.id);
    kept.1.remove(&*r.id);
    kept.0.push(Arc::new(r));
    STALE.store(true, Ordering::Release);
    true
}

/// A Java plugin takes a recipe out; true if there was one.
pub fn drop_recipe(id: &str) -> bool {
    let id = id.strip_prefix("minecraft:").unwrap_or(id);
    let there = table().named(id).is_some();
    if there {
        let mut kept = PLUGINS.write().unwrap_or_else(|e| e.into_inner());
        kept.0.retain(|o| &*o.id != id);
        kept.1.insert(id.to_owned());
        STALE.store(true, Ordering::Release);
    }
    there
}

pub fn table() -> Arc<Table> {
    if STALE.swap(false, Ordering::AcqRel) {
        let list = PACKS.read().unwrap_or_else(|e| e.into_inner()).clone();
        put_together(&list);
    }
    WITH_PACKS.read().unwrap_or_else(|e| e.into_inner()).as_ref().unwrap_or_else(|| own()).clone()
}

/// Puts data packs' recipes among the game's, those of the same name in place of them.
pub fn set_pack_recipes(packs: Vec<Recipe>) {
    let packs: Vec<Arc<Recipe>> = packs.into_iter().map(|mut r| {
        // What unlocks one of the game's still does.
        if let Some(i) = own().named(&r.id)
            && let old = &own().list[i]
        {
            r.folder = old.folder.clone();
            r.unlock = old.unlock.iter().map(|u| match u {
                Unlock::Has(what) => Unlock::Has(what.clone()),
                Unlock::Slots(n) => Unlock::Slots(*n),
                Unlock::AtOnce => Unlock::AtOnce,
                Unlock::InWater => Unlock::InWater,
            }).collect();
        }
        Arc::new(r)
    }).collect();
    put_together(&packs);
    *PACKS.write().unwrap_or_else(|e| e.into_inner()) = packs;
}

/// The data packs' own.
static PACKS: RwLock<Vec<Arc<Recipe>>> = RwLock::new(Vec::new());

fn put_together(packs: &[Arc<Recipe>]) {
    let plugins = PLUGINS.read().unwrap_or_else(|e| e.into_inner());
    let mut kept = WITH_PACKS.write().unwrap_or_else(|e| e.into_inner());
    // Most worlds have none, and leave this as it is.
    if packs.is_empty() && plugins.0.is_empty() && plugins.1.is_empty() && kept.is_none() {
        return;
    }
    let version = kept.as_ref().map_or(0, |t| t.version) + 1;
    let mut all: BTreeMap<(String, String), Arc<Recipe>> = BTreeMap::new();
    // By name, then by whose it is, as the game orders them.
    let place = |id: &str| id.split_once(':').map_or_else(|| (id.to_owned(), "minecraft".to_owned()), |(space, name)| (name.to_owned(), space.to_owned()));
    for r in &own().list {
        all.insert(place(&r.id), r.clone());
    }
    for r in packs.iter().chain(&plugins.0) {
        all.insert(place(&r.id), r.clone());
    }
    all.retain(|_, r| !plugins.1.contains(&*r.id));
    *kept = Some(Arc::new(Table::new(all.into_values().collect(), version)));
}

/// Reads a recipe as data packs write it; `takes` reads its ingredients.
pub fn parse(id: &str, r: &Value, takes: &mut dyn FnMut(&Value) -> Option<Slot>) -> Option<Recipe> {
    let bare = |s: &'_ str| s.strip_prefix("minecraft:").unwrap_or(s).to_owned();
    let result = &r["result"];
    let made = Made {
        item: match result.as_str().or_else(|| result["id"].as_str()).or_else(|| result["item"].as_str()) {
            Some(name) => Some(crate::drops::item_named(&bare(name))?),
            None => None,
        },
        count: result["count"].as_i64().unwrap_or(1) as i32,
        data: match result.get("components") {
            Some(c) => Patch::of(&crate::components::from_nbt(Some(&crate::script::from_json(c)))).unwrap_or_default(),
            None => Patch::default(),
        },
    };
    let mut take = |key: &str| r.get(key).and_then(&mut *takes);
    let kind = match bare(r["type"].as_str()?).as_str() {
        "crafting_shaped" => {
            let mut rows: Vec<Vec<char>> = r["pattern"].as_array()?.iter().filter_map(|l| Some(l.as_str()?.chars().collect())).collect();
            let wide = rows.iter().map(Vec::len).max()?;
            rows.iter_mut().for_each(|row| row.resize(wide, ' '));
            // Empty rows and columns round it count for nothing.
            let used = |row: &Vec<char>| row.iter().any(|c| *c != ' ');
            let (top, bottom) = (rows.iter().position(used)?, rows.iter().rposition(used)?);
            let column = |x: &usize| rows.iter().any(|row| row[*x] != ' ');
            let (left, right) = ((0..wide).find(column)?, (0..wide).rfind(column)?);
            let mut cells = Vec::new();
            for row in &rows[top..=bottom] {
                for c in &row[left..=right] {
                    cells.push(if *c == ' ' { None } else { Some(takes(&r["key"][c.to_string()])?) });
                }
            }
            Kind::Shaped { w: right - left + 1, h: bottom - top + 1, cells }
        }
        "crafting_shapeless" => Kind::Shapeless(r["ingredients"].as_array()?.iter().map(&mut *takes).collect::<Option<_>>()?),
        "crafting_transmute" => {
            let range = |end: &str, usual: usize| match &r["material_count"] {
                Value::Null => if end == "max" { 1 } else { usual },
                Value::Number(n) => n.as_u64().unwrap_or(1) as usize,
                v => v[end].as_u64().map_or(usual, |n| n as usize),
            };
            Kind::Transmute { input: take("input")?, material: take("material")?, min: range("min", 1), max: range("max", 8), add: r["add_material_count_to_result"] == true }
        }
        "crafting_dye" => Kind::Dye { target: take("target")?, dye: take("dye")? },
        "crafting_imbue" => Kind::Imbue { source: take("source")?, material: take("material")? },
        "crafting_special_bannerduplicate" => Kind::BannerCopy(take("banner")?),
        "crafting_special_bookcloning" => {
            let g = &r["allowed_generations"];
            let end = |end: &str, usual| g.as_i64().or_else(|| g[end].as_i64()).unwrap_or(usual) as i32;
            Kind::BookCopy { source: take("source")?, material: take("material")?, generations: (end("min", 0), end("max", 1)) }
        }
        "crafting_special_firework_rocket" => Kind::Rocket { shell: take("shell")?, fuel: take("fuel")?, star: take("star")? },
        "crafting_special_firework_star" => {
            const SHAPES: [&str; 5] = ["small_ball", "large_ball", "star", "creeper", "burst"];
            let (trail, twinkle, fuel, dye) = (take("trail")?, take("twinkle")?, take("fuel")?, take("dye")?);
            let shapes = r["shapes"].as_object()?.iter().filter_map(|(name, v)| Some((SHAPES.iter().position(|s| *s == bare(name))? as u8, takes(v)?))).collect();
            Kind::Star { shapes, trail, twinkle, fuel, dye }
        }
        "crafting_special_firework_star_fade" => Kind::Fade { target: take("target")?, dye: take("dye")? },
        "crafting_special_mapextending" => Kind::MapExtend { map: take("map")?, material: take("material")? },
        "crafting_special_repairitem" => Kind::Repair,
        "crafting_special_shielddecoration" => Kind::Shield { banner: take("banner")?, target: take("target")? },
        "crafting_decorated_pot" => Kind::Pot([take("back")?, take("left")?, take("right")?, take("front")?]),
        cooking @ ("smelting" | "blasting" | "smoking" | "campfire_cooking") => {
            let place = match cooking { "smelting" => 0, "blasting" => 1, "smoking" => 2, _ => 3 };
            Kind::Cook { place, from: take("ingredient")?, ticks: r["cookingtime"].as_u64().unwrap_or(200) as u32, xp: r["experience"].as_f64().unwrap_or(0.0) as f32 }
        }
        "stonecutting" => Kind::Cut(take("ingredient")?),
        "smithing_transform" => Kind::Upgrade { template: take("template"), base: take("base")?, addition: take("addition") },
        "smithing_trim" => Kind::Trim { template: take("template")?, base: take("base")?, addition: take("addition")?, pattern: crate::config_data::registry_entry_id("trim_pattern", &bare(r["pattern"].as_str()?))? },
        _ => return None,
    };
    let keeps_what_went_in = matches!(kind, Kind::Transmute { .. } | Kind::MapExtend { .. } | Kind::Repair | Kind::Trim { .. });
    if made.item.is_none() && !keeps_what_went_in {
        return None;
    }
    let named = r["category"].as_str().unwrap_or("misc");
    let category = match (&kind, named) {
        (Kind::Cut(_), _) => 10,
        (Kind::Upgrade { .. } | Kind::Trim { .. }, _) => 11,
        (Kind::Cook { place: 0, .. }, "food") => 4,
        (Kind::Cook { place: 0, .. }, "blocks") => 5,
        (Kind::Cook { place: 0, .. }, _) => 6,
        (Kind::Cook { place: 1, .. }, "blocks") => 7,
        (Kind::Cook { place: 1, .. }, _) => 8,
        (Kind::Cook { place: 2, .. }, _) => 9,
        (Kind::Cook { .. }, _) => 12,
        (_, "building") => 0,
        (_, "redstone") => 1,
        (_, "equipment") => 2,
        _ => 3,
    };
    let group = r["group"].as_str().filter(|g| !g.is_empty()).map(Into::into);
    Some(Recipe { id: bare(id).into(), kind, made, category, group, notify: r["show_notification"] != false, unlock: Vec::new(), folder: None })
}

/// Whether the items can be matched one to one with the ingredients' choices.
fn assign(items: &[&Stack], cells: &[Slot], used: &mut [bool], at: usize) -> bool {
    if at == items.len() {
        return true;
    }
    for (i, cell) in cells.iter().enumerate() {
        if !used[i] && cell.fits(items[at]) {
            used[i] = true;
            if assign(items, cells, used, at + 1) {
                return true;
            }
            used[i] = false;
        }
    }
    false
}

/// A crafting grid with the empty rows and columns round what lies in it left out.
struct Input<'a> {
    w: usize,
    h: usize,
    cells: Vec<&'a Stack>,
    filled: Vec<&'a Stack>,
}

impl<'a> Input<'a> {
    fn of(grid: &'a [Stack], width: usize) -> Option<Self> {
        let used = || (0..grid.len()).filter(|i| !grid[*i].is_empty());
        let (left, right) = (used().map(|i| i % width).min()?, used().map(|i| i % width).max()?);
        let (top, bottom) = (used().next()? / width, used().next_back()? / width);
        let cells = (top..=bottom).flat_map(|y| (left..=right).map(move |x| &grid[y * width + x])).collect();
        Some(Self { w: right - left + 1, h: bottom - top + 1, cells, filled: used().map(|i| &grid[i]).collect() })
    }

    /// The one thing `is` holds for, if there is just one, and the rest.
    fn split(&self, is: impl Fn(&Stack) -> bool) -> Option<(&'a Stack, Vec<&'a Stack>)> {
        let (one, rest): (Vec<_>, Vec<_>) = self.filled.iter().partition(|s| is(s));
        if let [one] = one[..] { Some((one, rest)) } else { None }
    }
}

/// The number of a kind of data by name.
fn data_kind(name: &str) -> u32 {
    crate::components::names().iter().position(|n| *n == name).unwrap_or(0) as u32
}

macro_rules! kinds {
    ($($name:ident = $text:literal;)*) => {
        $(fn $name() -> u32 {
            static KIND: OnceLock<u32> = OnceLock::new();
            *KIND.get_or_init(|| data_kind($text))
        })*
    };
}

kinds! {
    dyed_color = "dyed_color";
    banner_patterns = "banner_patterns";
    base_color = "base_color";
    written_book = "written_book_content";
    explosion = "firework_explosion";
    fireworks = "fireworks";
    potion_contents = "potion_contents";
    pot_decorations = "pot_decorations";
    map_id = "map_id";
    map_post = "map_post_processing";
    trim_kind = "trim";
}

pub const COLOURS: [&str; 16] = ["white", "orange", "magenta", "light_blue", "yellow", "lime", "pink", "gray", "light_gray", "cyan", "purple", "blue", "brown", "green", "red", "black"];
/// The colours dyes give leather, and those they give fireworks.
const TINTS: [u32; 16] = [16_383_998, 16_351_261, 13_061_821, 3_847_130, 16_701_501, 8_439_583, 15_961_002, 4_673_362, 10_329_495, 1_481_884, 8_991_416, 3_949_738, 8_606_770, 6_192_150, 11_546_150, 1_908_001];
const SPARKS: [i32; 16] = [15_790_320, 15_435_844, 12_801_229, 6_719_955, 14_602_026, 4_312_372, 14_188_952, 4_408_131, 11_250_603, 2_651_799, 8_073_150, 2_437_522, 5_320_730, 3_887_386, 11_743_532, 1_973_019];

/// The colour of a dye or a banner, by its place among the sixteen.
fn colour(item: i32, end: &str) -> Option<usize> {
    let name = crate::drops::item_name(item)?.strip_suffix(end)?;
    COLOURS.iter().position(|c| *c == name)
}

/// How many patterns a banner has.
fn patterns(stack: &Stack) -> Option<(usize, Option<Vec<u8>>)> {
    let value = Patch::of(&stack.data)?.take(banner_patterns());
    Some((value.as_ref().and_then(|v| v.first()).map_or(0, |n| usize::from(*n)), value))
}

/// The colour of a dye, by its place among the sixteen.
pub fn dye(item: i32) -> Option<usize> {
    colour(item, "_dye")
}

/// A banner with one more pattern on it, in the colour of a dye; no banner takes more than six.
pub fn woven(banner: &Stack, dye: &Stack, pattern: i32) -> Option<Stack> {
    let (layers, value) = patterns(banner)?;
    if layers >= 6 {
        return None;
    }
    let mut list = vec![layers as u8 + 1];
    list.extend(value.iter().flat_map(|v| v.iter().skip(1)));
    titan_protocol::WriteExt::write_varint(&mut list, pattern + 1);
    titan_protocol::WriteExt::write_varint(&mut list, self::dye(dye.item)? as i32);
    let mut data = Patch::of(&banner.data)?;
    data.set(banner_patterns(), list);
    Some(Stack { item: banner.item, count: 1, data: data.to_bytes() })
}

/// An item dyed with colours by number, on top of the one it has.
pub fn dyed(stack: &Stack, dyes: &[usize]) -> Option<Stack> {
    let now = Patch::of(&stack.data)?.take(dyed_color()).and_then(|v| Some(u32::from_be_bytes(v.try_into().ok()?)));
    let mut data = Patch::of(&stack.data)?;
    data.set(dyed_color(), mix(now, dyes).to_be_bytes().to_vec());
    Some(Stack { data: data.to_bytes(), ..stack.clone() })
}

/// `DyedItemColor.applyDyes`: the middle of the colours, made as strong as they were.
fn mix(now: Option<u32>, dyes: &[usize]) -> u32 {
    let all: Vec<u32> = now.into_iter().chain(dyes.iter().map(|d| TINTS[*d])).collect();
    let part = |c: u32, shift: u32| (c >> shift & 0xFF) as i32;
    let n = all.len() as i32;
    let [r, g, b] = [16, 8, 0].map(|s| all.iter().map(|c| part(*c, s)).sum::<i32>() / n);
    let strong = all.iter().map(|c| part(*c, 16).max(part(*c, 8)).max(part(*c, 0))).sum::<i32>() as f32 / n as f32;
    let most = r.max(g).max(b) as f32;
    let [r, g, b] = [r, g, b].map(|c| (c as f32 * strong / most) as i32 as u32 & 0xFF);
    r << 16 | g << 8 | b
}

/// A firework star's data (`FireworkExplosion`).
fn star_data(shape: u8, colours: &[usize], trail: bool, twinkle: bool) -> Vec<u8> {
    let mut out = vec![shape];
    out.extend(colour_list(colours));
    out.extend([0, u8::from(trail), u8::from(twinkle)]);
    out
}

fn colour_list(colours: &[usize]) -> Vec<u8> {
    let mut out = vec![colours.len() as u8];
    colours.iter().for_each(|c| out.extend(SPARKS[*c].to_be_bytes()));
    out
}

impl Recipe {
    /// What the grid makes by this recipe, if it is what it asks for.
    fn makes(&self, input: &Input<'_>, full_maps: &[i32]) -> Option<Stack> {
        let made = &self.made;
        let with = |mut stack: Stack, kind: u32, value: Vec<u8>| {
            let mut data = Patch::of(&stack.data)?;
            data.set(kind, value);
            stack.data = data.to_bytes();
            Some(stack)
        };
        let dyes_of = |rest: &[&Stack], dye: &Slot| rest.iter().map(|s| colour(s.item, "_dye").filter(|_| dye.has(s.item))).collect::<Option<Vec<usize>>>().filter(|d| !d.is_empty());
        match &self.kind {
            Kind::Shaped { w, h, cells } => {
                let fits = *w == input.w && *h == input.h && [false, true].iter().any(|mirror| {
                    (0..*h).all(|y| {
                        (0..*w).all(|x| {
                            let stack = input.cells[y * w + x];
                            cells[y * w + if *mirror { w - 1 - x } else { x }].as_ref().map_or(stack.is_empty(), |want| want.fits(stack))
                        })
                    })
                });
                fits.then(|| made.stack())
            }
            Kind::Shapeless(cells) => {
                if cells.len() != input.filled.len() {
                    return None;
                }
                assign(&input.filled, cells, &mut vec![false; cells.len()], 0).then(|| made.stack())
            }
            Kind::Transmute { input: from, material, min, max, add } => {
                if !(min + 1..=max + 1).contains(&input.filled.len()) {
                    return None;
                }
                let (one, rest) = input.split(|s| from.has(s.item))?;
                if !rest.iter().all(|s| material.has(s.item)) {
                    return None;
                }
                let stack = made.out_of(one, if *add { rest.len() as i32 } else { 0 })?;
                // Nothing would come of it.
                (stack.count != 1 || !stack.same(one)).then_some(stack)
            }
            Kind::Dye { target, dye } => {
                let (one, rest) = input.split(|s| target.has(s.item))?;
                let dyes = dyes_of(&rest, dye)?;
                let now = Patch::of(&one.data)?.take(dyed_color()).and_then(|v| Some(u32::from_be_bytes(v.try_into().ok()?)));
                with(made.out_of(one, 0)?, dyed_color(), mix(now, &dyes).to_be_bytes().to_vec())
            }
            Kind::Imbue { source, material } => {
                if input.w != 3 || input.h != 3 || !input.cells.iter().enumerate().all(|(i, s)| if i == 4 { source.fits(s) } else { material.fits(s) }) {
                    return None;
                }
                match Patch::of(&input.cells[4].data)?.take(potion_contents()) {
                    Some(potion) => with(made.stack(), potion_contents(), potion),
                    None => Some(made.stack()),
                }
            }
            Kind::BannerCopy(banner) => {
                let [a, b] = input.filled[..] else { return None };
                if !banner.has(a.item) || !banner.has(b.item) || colour(a.item, "_banner")? != colour(b.item, "_banner")? {
                    return None;
                }
                match (patterns(a)?.0, patterns(b)?.0) {
                    (1..=6, 0) => made.out_of(a, 0),
                    (0, 1..=6) => made.out_of(b, 0),
                    _ => None,
                }
            }
            Kind::BookCopy { source, material, generations } => {
                let (one, rest) = input.split(|s| source.has(s.item))?;
                if rest.is_empty() || !rest.iter().all(|s| material.has(s.item)) {
                    return None;
                }
                let mut data = Patch::of(&one.data)?;
                let mut book = data.take(written_book())?;
                let at = generation_at(&book)?;
                let generation = i32::from(book[at]);
                if !(generations.0..=generations.1).contains(&generation) {
                    return None;
                }
                book[at] += 1;
                data.set(written_book(), book);
                Some(Stack { data: data.to_bytes(), ..made.out_of(one, rest.len() as i32 - 1)? })
            }
            Kind::Rocket { shell, fuel, star } => {
                let (_, rest) = input.split(|s| shell.has(s.item))?;
                let (powder, stars): (Vec<&Stack>, Vec<&Stack>) = rest.iter().partition(|s| fuel.has(s.item));
                if !(1..=3).contains(&powder.len()) || !stars.iter().all(|s| star.has(s.item)) {
                    return None;
                }
                let bursts: Vec<Vec<u8>> = stars.iter().filter_map(|s| Patch::of(&s.data)?.take(explosion())).collect();
                let mut value = vec![powder.len() as u8, bursts.len() as u8];
                bursts.iter().for_each(|b| value.extend(b));
                // (One of powder with no stars is as a rocket comes.)
                if value == [1, 0] { Some(made.stack()) } else { with(made.stack(), fireworks(), value) }
            }
            Kind::Star { shapes, trail, twinkle, fuel, dye } => {
                let (mut shape, mut trails, mut twinkles, mut powder, mut dyes) = (None, 0, 0, 0, Vec::new());
                for s in &input.filled {
                    if twinkle.has(s.item) {
                        twinkles += 1;
                    } else if trail.has(s.item) {
                        trails += 1;
                    } else if fuel.has(s.item) {
                        powder += 1;
                    } else if let Some(c) = colour(s.item, "_dye").filter(|_| dye.has(s.item)) {
                        dyes.push(c);
                    } else {
                        let found = shapes.iter().find(|(_, what)| what.has(s.item))?.0;
                        if shape.replace(found).is_some() {
                            return None;
                        }
                    }
                }
                if powder != 1 || dyes.is_empty() || trails > 1 || twinkles > 1 {
                    return None;
                }
                with(made.stack(), explosion(), star_data(shape.unwrap_or(0), &dyes, trails > 0, twinkles > 0))
            }
            Kind::Fade { target, dye } => {
                let (one, rest) = input.split(|s| target.has(s.item))?;
                let dyes = dyes_of(&rest, dye)?;
                let old = Patch::of(&one.data)?.take(explosion()).unwrap_or_else(|| star_data(0, &[], false, false));
                // Its shape and colours, then the new fading colours in place of the old, then the rest.
                let fades = 2 + usize::from(*old.get(1)?) * 4;
                let after = fades + 1 + usize::from(*old.get(fades)?) * 4;
                let value = [old.get(..fades)?, &colour_list(&dyes), old.get(after..)?].concat();
                with(made.out_of(one, 0)?, explosion(), value)
            }
            Kind::MapExtend { map, material } => {
                if input.w != 3 || input.h != 3 || !input.cells.iter().enumerate().all(|(i, s)| if i == 4 { map.fits(s) } else { material.fits(s) }) {
                    return None;
                }
                let one = input.cells[4];
                let id = crate::maps::id_of(&one.to_raw())?;
                if full_maps.contains(&id) {
                    return None;
                }
                // Drawn anew, one step further out, when it is taken.
                with(made.out_of(&Stack { count: 1, ..one.clone() }, 0)?, map_post(), vec![1])
            }
            Kind::Repair => {
                let [a, b] = input.filled[..] else { return None };
                let max = crate::iteminfo::uses(a)?;
                if a.item != b.item || a.count != 1 || b.count != 1 {
                    return None;
                }
                let left = |s: &Stack| max.saturating_sub(crate::enchant::damage(s));
                let stack = crate::enchant::with_damage(&Stack::new(a.item, 1), max.saturating_sub(left(a) + left(b) + max * 5 / 100));
                let mut curses: Vec<(i32, i32)> = Vec::new();
                for (id, level) in crate::enchant::of(a).into_iter().chain(crate::enchant::of(b)).filter(|(id, _)| crate::enchant::in_tag(*id, "curse")) {
                    match curses.iter_mut().find(|c| c.0 == id) {
                        Some(c) => c.1 = c.1.max(level),
                        None => curses.push((id, level)),
                    }
                }
                Some(crate::enchant::apply(&stack, &curses))
            }
            Kind::Shield { banner, target } => {
                let [a, b] = input.filled[..] else { return None };
                let (flag, shield) = if banner.has(a.item) { (a, b) } else { (b, a) };
                if !banner.has(flag.item) || !target.has(shield.item) || patterns(shield)?.0 > 0 {
                    return None;
                }
                let stack = with(made.out_of(shield, 0)?, base_color(), vec![colour(flag.item, "_banner")? as u8])?;
                match patterns(flag)? {
                    (1.., Some(value)) => with(stack, banner_patterns(), value),
                    _ => Some(stack),
                }
            }
            Kind::Pot(sides) => {
                if input.w != 3 || input.h != 3 || input.filled.len() != 4 || ![1, 3, 5, 7].iter().zip(sides).all(|(i, side)| side.fits(input.cells[*i])) {
                    return None;
                }
                // (All bricks is as a pot comes.)
                if [1, 3, 5, 7].iter().all(|i| crate::drops::item_name(input.cells[*i].item) == Some("brick") && input.cells[*i].data.iter().all(|b| *b == 0)) {
                    return Some(made.stack());
                }
                let mut value = Vec::new();
                for i in [1, 3, 5, 7] {
                    let raw = Stack { count: 1, ..input.cells[i].clone() }.to_raw();
                    // Whether there is one, then the item, how many, and its data: a stack puts how many first.
                    let id = (1..raw.len()).find(|n| raw[*n] & 0x80 == 0)? + 1;
                    value.push(1);
                    value.extend_from_slice(&raw[1..id]);
                    value.push(1);
                    value.extend_from_slice(&raw[id..]);
                }
                with(made.stack(), pot_decorations(), value)
            }
            Kind::Cook { .. } | Kind::Cut(_) | Kind::Upgrade { .. } | Kind::Trim { .. } => None,
        }
    }

    /// Whether a grid makes this.
    pub fn fits(&self, grid: &[Stack], width: usize) -> bool {
        Input::of(grid, width).is_some_and(|input| self.makes(&input, &[]).is_some())
    }

    /// What a smithing table makes by this recipe.
    pub fn smiths(&self, template: &Stack, base: &Stack, addition: &Stack) -> Option<Stack> {
        let fits = |want: &Option<Slot>, stack: &Stack| want.as_ref().map_or(stack.is_empty(), |w| w.fits(stack));
        match &self.kind {
            Kind::Upgrade { template: t, base: b, addition: a } if fits(t, template) && b.fits(base) && fits(a, addition) => self.made.out_of(base, 0),
            Kind::Trim { template: t, base: b, addition: a, pattern } if t.fits(template) && b.fits(base) && a.fits(addition) => {
                let material = match crate::drops::item_name(addition.item)? {
                    name @ ("diamond" | "emerald" | "quartz" | "redstone") => name,
                    "lapis_lazuli" => "lapis",
                    name => name.strip_suffix("_ingot").or_else(|| name.strip_suffix("_shard")).or_else(|| name.strip_suffix("_brick"))?,
                };
                let material = crate::config_data::registry_entry_id("trim_material", material)?;
                let value = vec![material as u8 + 1, *pattern as u8 + 1];
                let mut data = Patch::of(&base.data)?;
                // The same trim again is nothing new.
                if data.take(trim_kind()).as_ref() == Some(&value) {
                    return None;
                }
                data.set(trim_kind(), value);
                Some(Stack { item: base.item, count: 1, data: data.to_bytes() })
            }
            _ => None,
        }
    }

    /// What is left in each place of the grid once one of each thing in it is
    /// used up: a bucket, a bottle, the banner or book that was copied.
    pub fn leaves(&self, grid: &[Stack]) -> Vec<Stack> {
        let mut book = true;
        grid.iter()
            .map(|s| {
                let left = match crate::drops::item_name(s.item).filter(|_| !s.is_empty()) {
                    Some("water_bucket" | "lava_bucket" | "milk_bucket") => crate::drops::item_named("bucket"),
                    Some("dragon_breath" | "honey_bottle") => crate::drops::item_named("glass_bottle"),
                    _ => None,
                };
                if let Some(left) = left {
                    return Stack::new(left, 1);
                }
                let kept = match &self.kind {
                    Kind::BannerCopy(_) => patterns(s).is_some_and(|p| p.0 > 0),
                    Kind::BookCopy { .. } => Patch::of(&s.data).is_some_and(|mut d| d.take(written_book()).is_some()) && std::mem::take(&mut book),
                    _ => false,
                };
                if kept && !s.is_empty() { Stack { count: 1, ..s.clone() } } else { Stack::EMPTY }
            })
            .collect()
    }
}

/// Where a written book's data says how many copies it is from the first:
/// after its title (with one for those who may not read it, or not) and who wrote it.
fn generation_at(book: &[u8]) -> Option<usize> {
    let word = |at: usize| -> Option<usize> {
        let (mut len, mut n) = (0usize, 0);
        loop {
            // A VarInt is five bytes at most: refuse a sixth before the shift runs off.
            if n > 4 {
                return None;
            }
            let b = *book.get(at + n)?;
            len |= usize::from(b & 0x7F) << (7 * n);
            n += 1;
            if b & 0x80 == 0 {
                return Some(at + n + len);
            }
        }
    };
    let mut at = word(0)?;
    at = if *book.get(at)? == 1 { word(at + 1)? } else { at + 1 };
    let at = word(at)?;
    (*book.get(at)? < 0x7F).then_some(at)
}

/// Something crafted, and by which recipe.
pub struct Crafted {
    pub recipe: Arc<Recipe>,
    pub stack: Stack,
}

/// What a grid (row by row, each so wide) makes. `full_maps` are the maps that
/// already show as much as a map can.
pub fn craft(grid: &[Stack], width: usize, full_maps: &[i32]) -> Option<Crafted> {
    let input = Input::of(grid, width)?;
    let table = table();
    table.crafts.iter().find_map(|i| {
        let recipe = &table.list[*i];
        Some(Crafted { stack: recipe.makes(&input, full_maps)?, recipe: recipe.clone() })
    })
}

/// The kind of data that says a map is to be drawn anew once it is made.
pub fn unfinished_map(stack: &Stack) -> bool {
    stack.data.len() > 2 && Patch::of(&stack.data).is_some_and(|d| d.has(map_post()))
}

/// How a map is to be finished once it is taken: locked (0) or zoomed out (1).
pub fn how_unfinished(stack: &Stack) -> Option<u8> {
    Patch::of(&stack.data)?.take(map_post())?.first().copied()
}

/// A map to be finished so once it is taken.
pub fn map_to_finish(stack: &Stack, how: u8) -> Stack {
    let mut data = Patch::of(&stack.data).unwrap_or_default();
    data.set(map_post(), vec![how]);
    Stack { data: data.to_bytes(), ..stack.clone() }
}

/// A map made to show another one's land from further out, once that one is drawn.
pub fn finished_map(stack: &Stack, id: i32) -> Stack {
    let mut data = Patch::of(&stack.data).unwrap_or_default();
    data.take(map_post());
    let mut value = Vec::new();
    titan_protocol::WriteExt::write_varint(&mut value, id);
    data.set(map_id(), value);
    Stack { data: data.to_bytes(), ..stack.clone() }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(name: &str) -> i32 {
        crate::drops::item_named(name).unwrap()
    }

    fn one(name: &str) -> Stack {
        Stack::new(item(name), 1)
    }

    /// Recipes, ingredients and results as the game's own code writes and works them out.
    /// (`TITAN_RECIPES` may name a file with every one of them.)
    fn games() -> String {
        std::env::var("TITAN_RECIPES").map_or_else(|_| include_str!("../tests/recipes.txt").to_owned(), |p| std::fs::read_to_string(p).unwrap())
    }

    fn bytes(hex: &str) -> Vec<u8> {
        (0..hex.len() / 2).map(|i| u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16).unwrap()).collect()
    }

    /// A stack with its data in one order.
    fn plainly(s: &Stack) -> (i32, i32, Patch) {
        if s.is_empty() {
            return (0, 0, Patch::default());
        }
        let mut d = Patch::of(&s.data).unwrap_or_default();
        d.added.sort();
        d.removed.sort();
        (s.item, s.count, d)
    }

    #[test]
    fn crafting_is_as_the_game_works_it_out() {
        let mut wrong = Vec::new();
        let mut n = 0;
        for line in games().lines().filter_map(|l| l.strip_prefix("C ")) {
            let f: Vec<&str> = line.split(' ').collect();
            let stacks = |s: &str| s.split(',').map(|h| Stack::from_raw(&bytes(h))).collect::<Vec<_>>();
            let (grid, left) = (stacks(f[2]), stacks(f[5]));
            let made = craft(&grid, f[0].parse().unwrap(), &[]);
            let ours = made.as_ref().map_or("-", |c| &*c.recipe.id);
            let result = made.as_ref().map_or(Stack::EMPTY, |c| c.stack.clone());
            n += 1;
            if ours != f[3] || plainly(&result) != plainly(&Stack::from_raw(&bytes(f[4]))) {
                wrong.push(format!("{line}\n   {ours} {:?}", result));
            } else if let Some(c) = &made {
                let leaves = c.recipe.leaves(&grid);
                // (The game's are of the part of the grid that is used; here, of all of it.)
                let some = |l: &[Stack]| l.iter().filter(|s| !s.is_empty()).map(plainly).collect::<Vec<_>>();
                if some(&leaves) != some(&left) {
                    wrong.push(format!("{line}\n   leaves {leaves:?}"));
                }
            }
        }
        assert!(n > 100);
        assert!(wrong.is_empty(), "{} of {n} wrong\n{}", wrong.len(), wrong[..wrong.len().min(12)].join("\n"));
    }

    #[test]
    fn recipes_are_shown_as_the_game_shows_them() {
        let table = own();
        let mut wrong = Vec::new();
        let (mut n, mut seen) = (0, HashMap::<String, u8>::new());
        let games = games();
        for line in games.lines().filter_map(|l| l.strip_prefix("D ")) {
            let f: Vec<&str> = line.split(' ').collect();
            let r = &table.list[table.named(f[0]).unwrap()];
            let at = seen.entry(f[0].to_owned()).or_default();
            let mut shown = Vec::new();
            crate::recipebook::write_display(&mut shown, r, *at);
            *at += 1;
            let (needs, _) = crate::recipebook::needs(r);
            let mut need = vec![1, needs.len() as u8];
            needs.iter().for_each(|t| crate::recipebook::holders(&mut need, t));
            n += 1;
            if shown != bytes(f[4]) || need != bytes(f[5]) || r.category.to_string() != f[1] || r.group.as_deref().unwrap_or("-") != f[2] || r.notify.to_string() != f[3] {
                let hex = |b: &[u8]| b.iter().map(|b| format!("{b:02x}")).collect::<String>();
                wrong.push(format!("{line}\n   {} {} {:?} {} {}", r.id, r.category, r.group, hex(&shown), hex(&need)));
            }
        }
        assert!(n > 100);
        assert!(wrong.is_empty(), "{} of {n} wrong\n{}", wrong.len(), wrong[..wrong.len().min(12)].join("\n"));
        assert_eq!(table.shows.len(), 1798, "entries in the book");
    }

    #[test]
    fn what_goes_in_each_station_is_as_the_game_says() {
        let packet = &own().packet;
        let mut ours = HashMap::new();
        let mut r = titan_protocol::Reader::new(packet);
        for _ in 0..r.read_varint().unwrap() {
            let name = r.read_string(100).unwrap();
            let mut ids: Vec<i32> = (0..r.read_varint().unwrap()).map(|_| r.read_varint().unwrap()).collect();
            ids.sort_unstable();
            ours.insert(name.trim_start_matches("minecraft:").to_owned(), ids);
        }
        assert_eq!(r.read_varint().unwrap(), 382, "stonecutter recipes");
        let games = games();
        for line in games.lines().filter_map(|l| l.strip_prefix("S ")) {
            let (name, hex) = line.split_once(' ').unwrap();
            let raw = bytes(hex);
            let mut r = titan_protocol::Reader::new(&raw);
            let mut ids: Vec<i32> = (0..r.read_varint().unwrap()).map(|_| r.read_varint().unwrap()).collect();
            ids.sort_unstable();
            assert_eq!(ours.get(name), Some(&ids), "{name}");
        }
    }

    #[test]
    fn a_recipe_clicked_in_the_book_is_laid_out() {
        use crate::recipebook::{Bag, place};
        let table = own();
        let recipe = |n: &str| table.list[table.named(n).unwrap()].clone();
        let mut bag = Bag { slots: vec![Stack::EMPTY; 37], selected: 0, dropped: Vec::new() };
        bag.slots[3] = Stack::new(item("oak_planks"), 10);
        bag.slots[12] = Stack::new(item("stick"), 5);
        let mut grid = vec![Stack::EMPTY; 9];
        assert!(!place(&mut bag, &mut grid, 3, None, &recipe("wooden_pickaxe"), false, false));
        let made = craft(&grid, 3, &[]).unwrap();
        assert_eq!(made.stack.item, item("wooden_pickaxe"));
        assert_eq!((bag.slots[3].count, bag.slots[12].count), (7, 3));
        // Again: one more of each. All that can be: three of them, for the planks.
        assert!(!place(&mut bag, &mut grid, 3, None, &recipe("wooden_pickaxe"), false, false));
        assert_eq!((bag.slots[3].count, bag.slots[12].count), (4, 1));
        assert!(!place(&mut bag, &mut grid, 3, None, &recipe("stick"), true, false));
        assert_eq!(grid.iter().map(|s| s.count.max(0)).sum::<i32>(), 10, "all ten planks: {grid:?}");
        // Not enough: the grid is cleared and the recipe only shown.
        assert!(place(&mut bag, &mut grid, 3, None, &recipe("furnace"), false, false));
        assert!(grid.iter().all(Stack::is_empty));
        assert_eq!(bag.slots.iter().filter(|s| s.item == item("oak_planks")).map(|s| s.count).sum::<i32>(), 10);
        assert!(bag.dropped.is_empty());
    }

    #[test]
    fn a_named_item_in_the_grid_is_not_counted_as_a_plain_ingredient() {
        use crate::recipebook::{Bag, place};
        let table = own();
        let recipe = |n: &str| table.list[table.named(n).unwrap()].clone();
        let oak = item("oak_planks");
        let stick = item("stick");
        let mut bag = Bag { slots: vec![Stack::EMPTY; 37], selected: 0, dropped: Vec::new() };
        bag.slots[0] = Stack::new(oak, 2);
        bag.slots[1] = Stack::new(stick, 2);
        let mut grid = vec![Stack::EMPTY; 9];
        grid[0] = crate::enchant::with_name(&Stack::new(oak, 1), Some("Odd"));
        // Only two plain planks are available, so the recipe is shown as a ghost instead
        // of laying out a half-filled grid with the named plank counted twice.
        assert!(place(&mut bag, &mut grid, 3, None, &recipe("wooden_pickaxe"), false, false));
        assert!(grid.iter().all(Stack::is_empty));
        assert_eq!(bag.slots.iter().filter(|s| s.item == oak).map(|s| s.count).sum::<i32>(), 3);
        assert!(bag.slots.iter().any(|s| crate::enchant::name(s).as_deref() == Some("Odd")));
        assert!(bag.dropped.is_empty());
    }

    #[test]
    fn having_something_teaches_what_it_is_for() {
        let table = own();
        let taught = |n: &str| table.unlocks[&item(n)].iter().map(|i| &*table.list[*i].id).collect::<Vec<_>>();
        assert!(taught("oak_log").contains(&"oak_planks"));
        assert!(taught("cobblestone").contains(&"stone_pickaxe"));
        assert!(!taught("cobblestone").contains(&"wooden_pickaxe"));
        assert!(table.list[table.named("crafting_table").unwrap()].unlock.iter().any(|u| matches!(u, Unlock::AtOnce)));
        assert!(craft(&[one("oak_log"), Stack::EMPTY, Stack::EMPTY, Stack::EMPTY], 2, &[]).is_some());
    }
}
