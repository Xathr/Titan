//! Advancements (the game's advancement screen): the game's own tree of
//! them (from its data, laid out as `TreeNodePosition` lays it out), each
//! player's progress, and the criteria Titan sees met: items come into the
//! inventory, a dimension entered, a biome or structure come into, a creature
//! killed, bred or tamed, food eaten, a bed slept in, a trade, a raid won.
//! Progress is kept in `advancements/<uuid>.json` in the world folder.

use std::collections::{BTreeMap, HashMap};
use std::sync::{Mutex, OnceLock};

use titan_protocol::{Encode, Packet, WriteExt};
use uuid::Uuid;

/// What the recipes' hidden advancements come after.
const RECIPES: &str = "recipes/root";

/// Whether a recipe's advancement has a criterion of this name (any one of them is enough).
fn recipe_part(id: &str, name: &str) -> bool {
    if id == RECIPES { name == "impossible" } else { name.starts_with("has_") || matches!(name, "unlock_right_away" | "in_water") }
}

/// What a criterion asks, flattened from the game's conditions.
#[derive(Debug, serde::Deserialize)]
struct Criterion {
    trigger: String,
    /// Groups of items, every group needing one of its items (names, or `#tags`).
    items: Vec<Vec<String>>,
    entities: Vec<String>,
    /// What directly struck (an arrow, fireball, ...), not the player or creature behind it.
    #[serde(default)]
    direct: Vec<String>,
    biomes: Vec<String>,
    structures: Vec<String>,
    dimensions: Vec<String>,
    /// Varieties of a creature it asks for (which cat, which wolf); any when empty.
    #[serde(default)]
    variants: Vec<String>,
    /// The recipes it asks for; any when empty.
    #[serde(default)]
    recipes: Vec<String>,
    /// The blocks it asks for (names, or `#tags`), and what state they must be in.
    #[serde(default)]
    blocks: Vec<String>,
    #[serde(default)]
    state: BTreeMap<String, String>,
    /// The loot tables it asks for.
    #[serde(default)]
    tables: Vec<String>,
    /// The least a number may be (a beacon's levels).
    #[serde(default)]
    at_least: Option<f64>,
    /// The effects they must all be under at once.
    #[serde(default)]
    effects: Vec<String>,
    /// Counts distinct kinds struck (Arbalistic), not kills of one kind.
    #[serde(default)]
    unique: bool,
    /// Whether the creature must be a baby, or must not be.
    #[serde(default)]
    baby: Option<bool>,
    /// A hive with a lit campfire smoking it from below.
    #[serde(default)]
    smokey: bool,
    /// A jukebox that actually plays a song.
    #[serde(default)]
    playable: bool,
    /// The tool is enchanted with silk touch.
    #[serde(default)]
    silk_touch: bool,
    /// The victim wears the illagers' ominous banner on its head.
    #[serde(default)]
    ominous_banner: bool,
    /// An arrangement of blocks the game asks for (a heart between logs, a shelf and a comparator).
    #[serde(default)]
    arrangement: Option<String>,
    /// What the effects came from (an axolotl); any when empty.
    #[serde(default)]
    sources: Vec<String>,
    /// What rode along (a goat in a boat); any when empty.
    #[serde(default)]
    passengers: Vec<String>,
    /// False when it has conditions the server doesn't check: then it is never met.
    exact: bool,
}

#[derive(Debug, serde::Deserialize)]
struct Advancement {
    id: String,
    parent: Option<String>,
    title: String,
    description: String,
    icon: String,
    frame: String,
    toast: bool,
    /// Whether everyone is told in chat.
    chat: bool,
    hidden: bool,
    background: Option<String>,
    criteria: BTreeMap<String, Criterion>,
    requirements: Vec<Vec<String>>,
    /// Of a data pack: its texts are as written rather than keys to translate.
    #[serde(skip)]
    pack: bool,
    /// Has no icon and is not shown (a data pack's way of noticing things).
    #[serde(skip)]
    unseen: bool,
    /// The function and points it gives.
    #[serde(skip)]
    reward: (Option<String>, u32),
    /// The recipes it teaches.
    #[serde(skip)]
    teaches: Vec<String>,
    /// Where it sits in its tab, worked out once loaded.
    #[serde(skip)]
    at: (f32, f32),
}

/// The game's own advancements.
fn games() -> &'static Vec<Advancement> {
    static ALL: OnceLock<Vec<Advancement>> = OnceLock::new();
    ALL.get_or_init(|| {
        let mut list: Vec<Advancement> = serde_json::from_str(include_str!("../data/advancements.json")).unwrap_or_default();
        layout(&mut list);
        list
    })
}

impl Advancement {
    /// An advancement as a data pack writes it.
    fn of_pack(id: &str, json: &serde_json::Value) -> Self {
        use serde_json::Value;
        let bare = |s: &str| s.trim_start_matches("minecraft:").to_owned();
        let shown = &json["display"];
        let text = |v: &Value| titan_protocol::text::strip_codes(&crate::admin::text_of(&match v { Value::String(s) => s.clone(), v => v.to_string() }));
        let names = |v: &Value| -> Vec<String> { match v { Value::String(s) => vec![bare(s)], Value::Array(l) => l.iter().filter_map(Value::as_str).map(bare).collect(), _ => Vec::new() } };
        let criteria: BTreeMap<String, Criterion> = json["criteria"].as_object().into_iter().flatten().map(|(name, c)| {
            let trigger = c["trigger"].as_str().map(bare).unwrap_or_default();
            let asks = &c["conditions"];
            let (mut items, mut entities) = (Vec::new(), Vec::new());
            let mut recipes = Vec::new();
            // Only what Titan can tell is asked; anything more and it is never met by itself.
            let exact = match asks {
                Value::Null => true,
                Value::Object(all) => all.iter().all(|(key, v)| match key.as_str() {
                    "items" => v.as_array().is_some_and(|l| l.iter().all(|i| { items.push(names(&i["items"])); i.as_object().is_some_and(|o| o.keys().all(|k| k == "items")) })),
                    "recipe" | "recipes" => { recipes = names(v); !recipes.iter().any(|r| r.starts_with('#')) }
                    "ingredients" => v.as_array().is_some_and(|l| l.iter().all(|i| { items.push(names(&i["items"])); i.as_object().is_some_and(|o| o.keys().all(|k| k == "items")) })),
                    "item" => { items.push(names(&v["items"])); v.as_object().is_some_and(|o| o.keys().all(|k| k == "items")) }
                    "entity" if v["type"].is_string() || v["type"].is_array() => { entities = names(&v["type"]); v.as_object().is_some_and(|o| o.len() == 1) }
                    _ => false,
                }),
                _ => false,
            };
            (name.clone(), Criterion { trigger, items, entities, direct: Vec::new(), biomes: Vec::new(), structures: Vec::new(), dimensions: Vec::new(), variants: Vec::new(), recipes, blocks: Vec::new(), state: BTreeMap::new(), tables: Vec::new(), at_least: None, effects: Vec::new(), unique: false, baby: None, smokey: false, playable: false, silk_touch: false, ominous_banner: false, arrangement: None, sources: Vec::new(), passengers: Vec::new(), exact })
        }).collect();
        let requirements = json["requirements"].as_array().map(|l| l.iter().map(|g| g.as_array().into_iter().flatten().filter_map(Value::as_str).map(str::to_owned).collect()).collect()).unwrap_or_else(|| criteria.keys().map(|k| vec![k.clone()]).collect());
        Self {
            id: id.to_owned(),
            parent: json["parent"].as_str().map(bare),
            title: text(&shown["title"]),
            description: text(&shown["description"]),
            icon: shown["icon"]["id"].as_str().map(bare).unwrap_or_default(),
            frame: shown["frame"].as_str().unwrap_or("task").to_owned(),
            toast: shown["show_toast"].as_bool().unwrap_or(true),
            chat: shown["announce_to_chat"].as_bool().unwrap_or(true),
            hidden: shown["hidden"].as_bool().unwrap_or(false),
            background: shown["background"].as_str().map(str::to_owned),
            criteria,
            requirements,
            at: (0.0, 0.0),
            pack: true,
            unseen: shown.is_null(),
            reward: (json["rewards"]["function"].as_str().map(str::to_owned), json["rewards"]["experience"].as_u64().unwrap_or(0) as u32),
            teaches: json["rewards"]["recipes"].as_array().into_iter().flatten().filter_map(Value::as_str).map(str::to_owned).collect(),
        }
    }
}

/// An advancement's name in full (those of the game are kept without `minecraft:`).
fn full(id: &str) -> String {
    if id.contains(':') { id.to_owned() } else { format!("minecraft:{id}") }
}

/// Lays each tab's tree out as the game does (a tidy tree: children to the
/// right of their parent, siblings below each other, subtrees kept apart).
fn layout(list: &mut [Advancement]) {
    let index: HashMap<String, usize> = list.iter().enumerate().map(|(i, a)| (a.id.clone(), i)).collect();
    let mut children: Vec<Vec<usize>> = vec![Vec::new(); list.len()];
    for (i, a) in list.iter().enumerate() {
        if let Some(&p) = a.parent.as_ref().and_then(|p| index.get(p)) {
            children[p].push(i);
        }
    }
    let roots: Vec<usize> = (0..list.len()).filter(|&i| list[i].parent.is_none()).collect();
    for root in roots {
        let mut tree = Tree::default();
        let r = tree.add(root, None, None, 1, 0, &children);
        tree.first_walk(r);
        let min = tree.second_walk(r, 0.0, 0, tree.nodes[r].y);
        if min < 0.0 {
            tree.third_walk(r, -min);
        }
        for n in &tree.nodes {
            list[n.item].at = (n.x as f32, n.y);
        }
    }
}

/// `TreeNodePosition`, on indices.
#[derive(Default)]
struct Tree {
    nodes: Vec<Node>,
}

struct Node {
    item: usize,
    parent: Option<usize>,
    previous: Option<usize>,
    child_index: i32,
    children: Vec<usize>,
    ancestor: usize,
    thread: Option<usize>,
    x: i32,
    y: f32,
    modifier: f32,
    change: f32,
    shift: f32,
}

impl Tree {
    fn add(&mut self, item: usize, parent: Option<usize>, previous: Option<usize>, child_index: i32, depth: i32, children: &[Vec<usize>]) -> usize {
        let me = self.nodes.len();
        self.nodes.push(Node { item, parent, previous, child_index, children: Vec::new(), ancestor: me, thread: None, x: depth, y: -1.0, modifier: 0.0, change: 0.0, shift: 0.0 });
        let mut prev = None;
        for &child in &children[item] {
            let index = self.nodes[me].children.len() as i32 + 1;
            let c = self.add(child, Some(me), prev, index, depth + 1, children);
            self.nodes[me].children.push(c);
            prev = Some(c);
        }
        me
    }

    fn first_walk(&mut self, v: usize) {
        if self.nodes[v].children.is_empty() {
            self.nodes[v].y = self.nodes[v].previous.map_or(0.0, |p| self.nodes[p].y + 1.0);
            return;
        }
        let mut default_ancestor: Option<usize> = None;
        for c in self.nodes[v].children.clone() {
            self.first_walk(c);
            default_ancestor = Some(self.apportion(c, default_ancestor.unwrap_or(c)));
        }
        self.execute_shifts(v);
        let kids = &self.nodes[v].children;
        let midpoint = (self.nodes[kids[0]].y + self.nodes[kids[kids.len() - 1]].y) / 2.0;
        match self.nodes[v].previous {
            Some(p) => {
                self.nodes[v].y = self.nodes[p].y + 1.0;
                self.nodes[v].modifier = self.nodes[v].y - midpoint;
            }
            None => self.nodes[v].y = midpoint,
        }
    }

    fn second_walk(&mut self, v: usize, mod_sum: f32, depth: i32, mut min: f32) -> f32 {
        self.nodes[v].y += mod_sum;
        self.nodes[v].x = depth;
        min = min.min(self.nodes[v].y);
        let m = self.nodes[v].modifier;
        for c in self.nodes[v].children.clone() {
            min = self.second_walk(c, mod_sum + m, depth + 1, min);
        }
        min
    }

    fn third_walk(&mut self, v: usize, offset: f32) {
        self.nodes[v].y += offset;
        for c in self.nodes[v].children.clone() {
            self.third_walk(c, offset);
        }
    }

    fn execute_shifts(&mut self, v: usize) {
        let (mut shift, mut change) = (0.0, 0.0);
        for c in self.nodes[v].children.clone().into_iter().rev() {
            self.nodes[c].y += shift;
            self.nodes[c].modifier += shift;
            change += self.nodes[c].change;
            shift += self.nodes[c].shift + change;
        }
    }

    fn previous_or_thread(&self, v: usize) -> Option<usize> {
        self.nodes[v].thread.or_else(|| self.nodes[v].children.first().copied())
    }

    fn next_or_thread(&self, v: usize) -> Option<usize> {
        self.nodes[v].thread.or_else(|| self.nodes[v].children.last().copied())
    }

    fn apportion(&mut self, v: usize, mut default_ancestor: usize) -> usize {
        let Some(previous) = self.nodes[v].previous else { return default_ancestor };
        let parent = self.nodes[v].parent.expect("a sibling has a parent");
        let (mut vir, mut vor, mut vil, mut vol) = (v, v, previous, self.nodes[parent].children[0]);
        let (mut sir, mut sor, mut sil, mut sol) = (self.nodes[v].modifier, self.nodes[v].modifier, self.nodes[vil].modifier, self.nodes[vol].modifier);
        while let (Some(nil), Some(pir)) = (self.next_or_thread(vil), self.previous_or_thread(vir)) {
            vil = nil;
            vir = pir;
            vol = self.previous_or_thread(vol).unwrap_or(vol);
            vor = self.next_or_thread(vor).unwrap_or(vor);
            self.nodes[vor].ancestor = v;
            let shift = self.nodes[vil].y + sil - (self.nodes[vir].y + sir) + 1.0;
            if shift > 0.0 {
                let a = self.ancestor_of(vil, v, default_ancestor);
                self.move_subtree(a, v, shift);
                sir += shift;
                sor += shift;
            }
            sil += self.nodes[vil].modifier;
            sir += self.nodes[vir].modifier;
            sol += self.nodes[vol].modifier;
            sor += self.nodes[vor].modifier;
        }
        if self.next_or_thread(vil).is_some() && self.next_or_thread(vor).is_none() {
            self.nodes[vor].thread = self.next_or_thread(vil);
            self.nodes[vor].modifier += sil - sor;
        } else {
            if self.previous_or_thread(vir).is_some() && self.previous_or_thread(vol).is_none() {
                self.nodes[vol].thread = self.previous_or_thread(vir);
                self.nodes[vol].modifier += sir - sol;
            }
            default_ancestor = v;
        }
        default_ancestor
    }

    fn move_subtree(&mut self, left: usize, right: usize, shift: f32) {
        let subtrees = (self.nodes[right].child_index - self.nodes[left].child_index) as f32;
        if subtrees != 0.0 {
            self.nodes[right].change -= shift / subtrees;
            self.nodes[left].change += shift / subtrees;
        }
        self.nodes[right].shift += shift;
        self.nodes[right].y += shift;
        self.nodes[right].modifier += shift;
    }

    fn ancestor_of(&self, v: usize, other: usize, default_ancestor: usize) -> usize {
        let a = self.nodes[v].ancestor;
        let parent = self.nodes[other].parent.expect("a sibling has a parent");
        if self.nodes[parent].children.contains(&a) { a } else { default_ancestor }
    }
}

/// What happened, for criteria to be checked against.
#[derive(Default)]
pub struct Event<'a> {
    pub item: Option<&'a str>,
    pub entity: Option<&'a str>,
    /// What directly struck, where it was not the player (an arrow, fireball, ...).
    pub direct: Option<&'a str>,
    pub biome: Option<&'a str>,
    pub structure: Option<&'a str>,
    pub dimension: Option<&'a str>,
    /// The variety of the creature (a cat's `tabby`).
    pub variant: Option<&'a str>,
    /// The recipe learnt or made.
    pub recipe: Option<&'a str>,
    /// What the player carries (for `inventory_changed`), or made something with; for
    /// `effects_changed`, the effects they are under.
    pub inventory: &'a [&'a str],
    /// The block it happened to, as it was then.
    pub block: Option<(&'a crate::world::WorldBlocks, u16)>,
    /// The loot table that filled something.
    pub table: Option<&'a str>,
    /// How much of something (a beacon's levels).
    pub amount: Option<f64>,
    /// The amount is a count of distinct kinds, not of one kind.
    pub unique: bool,
    /// Whether the creature was a baby (none where it is not about a creature).
    pub baby: Option<bool>,
    /// A hive under a lit campfire.
    pub smokey: bool,
    /// A jukebox with something to play.
    pub playable: bool,
    /// The tool in hand carries silk touch.
    pub silk_touch: bool,
    /// The victim wore an ominous banner.
    pub ominous_banner: bool,
    /// A named block arrangement.
    pub arrangement: Option<&'a str>,
    /// What an effect came from.
    pub source: Option<&'a str>,
    /// A creature riding along.
    pub passenger: Option<&'a str>,
}

/// Each player's met criteria: advancement, criterion, when (milliseconds).
type Progress = HashMap<String, BTreeMap<String, i64>>;

#[derive(Default)]
pub struct Advancements {
    /// The list with the data packs' in it, where there are any.
    list: std::sync::RwLock<Option<&'static Vec<Advancement>>>,
    folder: Mutex<Option<std::path::PathBuf>>,
    players: Mutex<HashMap<Uuid, Progress>>,
    /// Players whose progress changed since it was last saved.
    dirty: Mutex<std::collections::HashSet<Uuid>>,
    /// Advancements just completed (by whom), for plugins to hear of.
    completed: Mutex<Vec<(Uuid, String)>>,
}

/// Whether an item (by name) is in an item tag of the game's.
fn item_in_tag(item: &str, tag: &str) -> bool {
    static TAGS: OnceLock<HashMap<&'static str, Vec<i32>>> = OnceLock::new();
    let tags = TAGS.get_or_init(|| {
        let text = include_str!("../data/tags.txt");
        let section = text.split("\n[").find(|s| s.starts_with("item]")).unwrap_or("");
        section.lines().skip(1).filter_map(|l| {
            let mut p = l.split(' ');
            let name = p.next()?;
            Some((name, p.filter_map(|v| v.parse().ok()).collect()))
        }).collect()
    });
    let Some(id) = crate::drops::item_named(item) else { return false };
    tags.get(tag.trim_start_matches('#').trim_start_matches("minecraft:")).is_some_and(|ids| ids.contains(&id))
}

fn matches(wanted: &str, got: &str) -> bool {
    match wanted.strip_prefix('#') {
        Some(tag) => item_in_tag(got, tag),
        None => wanted == got,
    }
}

impl Criterion {
    /// Whether this happening meets the criterion.
    fn met(&self, trigger: &str, e: &Event<'_>) -> bool {
        if !self.exact || self.trigger != trigger {
            return false;
        }
        let any = |wanted: &[String], got: Option<&str>| wanted.is_empty() || got.is_some_and(|g| wanted.iter().any(|w| matches(w, g)));
        if trigger == "effects_changed" && !self.effects.is_empty() {
            return self.effects.iter().all(|wanted| e.inventory.contains(&wanted.as_str()));
        }
        if trigger == "inventory_changed" {
            return !self.items.is_empty() && self.items.iter().all(|group| group.is_empty() || e.inventory.iter().any(|have| group.iter().any(|w| matches(w, have))));
        }
        if !any(&self.recipes, e.recipe) {
            return false;
        }
        if trigger == "recipe_crafted" {
            // Each thing it asks for is another of those that went in.
            let mut left = e.inventory.to_vec();
            return self.items.iter().all(|group| left.iter().position(|have| group.iter().any(|w| matches(w, have))).map(|i| left.swap_remove(i)).is_some());
        }
        if !self.blocks.is_empty() || !self.state.is_empty() {
            let Some((blocks, state)) = e.block else { return false };
            let name = blocks.name_of(state);
            let named = self.blocks.is_empty() || self.blocks.iter().any(|w| w.strip_prefix('#').map_or(w == name, |tag| crate::script::packs::in_tag("block", tag, name)));
            if !named || !self.state.iter().all(|(k, v)| blocks.property(state, k) == Some(v.as_str())) {
                return false;
            }
        }
        if !any(&self.tables, e.table) || self.at_least.is_some_and(|least| e.amount.is_none_or(|a| a < least)) {
            return false;
        }
        if self.unique && !e.unique {
            return false;
        }
        let item_ok = self.items.iter().all(|group| any(group, e.item));
        let named = |wanted: &[String], got: Option<&str>| wanted.is_empty() || got.is_some_and(|g| wanted.iter().any(|w| w.strip_prefix('#').map_or(w == g, |tag| crate::script::packs::in_tag("entity_type", tag, g))));
        let entity_ok = named(&self.entities, e.entity);
        let direct_ok = named(&self.direct, e.direct);
        if self.baby.is_some_and(|want| e.baby != Some(want)) {
            return false;
        }
        if (self.smokey && !e.smokey) || (self.playable && !e.playable) || (self.silk_touch && !e.silk_touch) || (self.ominous_banner && !e.ominous_banner) {
            return false;
        }
        if self.arrangement.is_some() && self.arrangement.as_deref() != e.arrangement {
            return false;
        }
        let source_ok = named(&self.sources, e.source);
        let passenger_ok = named(&self.passengers, e.passenger);
        item_ok && entity_ok && direct_ok && source_ok && passenger_ok && any(&self.biomes, e.biome) && any(&self.structures, e.structure) && any(&self.dimensions, e.dimension) && any(&self.variants, e.variant)
    }
}

/// The packet that shows advancements and progress (`ClientboundUpdateAdvancementsPacket`).
struct Update(Vec<u8>);

impl Packet for Update {
    const ID: i32 = 0x86;
}

impl Encode for Update {
    fn encode(&self, out: &mut Vec<u8>) {
        out.extend_from_slice(&self.0);
    }
}

/// A translated text, as the network writes a text component (an unnamed compound).
fn translated(out: &mut Vec<u8>, key: &str) {
    out.push(10);
    out.push(8);
    out.extend_from_slice(&(9u16).to_be_bytes());
    out.extend_from_slice(b"translate");
    out.extend_from_slice(&(key.len() as u16).to_be_bytes());
    out.extend_from_slice(key.as_bytes());
    out.push(0);
}

fn progress_entries(out: &mut Vec<u8>, entries: &[(&str, &BTreeMap<String, i64>, &Advancement)]) {
    out.write_varint(entries.len() as i32);
    for (id, done, a) in entries {
        out.write_string(&full(id));
        out.write_varint(a.criteria.len() as i32);
        for name in a.criteria.keys() {
            out.write_string(name);
            match done.get(name) {
                Some(when) => {
                    out.write_bool(true);
                    out.write_i64(*when);
                }
                None => out.write_bool(false),
            }
        }
    }
}

impl Advancements {
    /// Every advancement there is: the game's and the data packs'.
    fn all(&self) -> &'static Vec<Advancement> {
        self.list.read().unwrap_or_else(|e| e.into_inner()).unwrap_or_else(games)
    }

    /// Takes in the advancements of data packs (over the game's of the same name).
    pub fn set_pack(&self, pack: &[(String, serde_json::Value)]) {
        let list = if pack.is_empty() { None } else {
            let mut all: Vec<Advancement> = serde_json::from_str(include_str!("../data/advancements.json")).unwrap_or_default();
            for (id, json) in pack {
                let id = id.trim_start_matches("minecraft:");
                all.retain(|a| a.id != id);
                all.push(Advancement::of_pack(id, json));
            }
            // One whose parent is not there is a tab of its own.
            let ids: std::collections::HashSet<String> = all.iter().map(|a| a.id.clone()).collect();
            for a in &mut all {
                a.parent = a.parent.take().filter(|p| ids.contains(p));
            }
            layout(&mut all);
            // Kept for good: packs are read again only when an operator says so.
            Some(&*Box::leak(Box::new(all)))
        };
        *self.list.write().unwrap_or_else(|e| e.into_inner()) = list;
    }

    pub fn set_folder(&self, world: &std::path::Path) {
        *self.folder.lock().unwrap_or_else(|e| e.into_inner()) = Some(world.join("players/advancements"));
    }

    fn with_player<R>(&self, player: Uuid, f: impl FnOnce(&mut Progress) -> R) -> R {
        let mut players = self.players.lock().unwrap_or_else(|e| e.into_inner());
        let progress = players.entry(player).or_insert_with(|| self.read(player));
        f(progress)
    }

    fn read(&self, player: Uuid) -> Progress {
        let Some(dir) = self.folder.lock().unwrap_or_else(|e| e.into_inner()).clone() else { return Progress::new() };
        let Ok(text) = std::fs::read_to_string(dir.join(format!("{player}.json"))) else { return Progress::new() };
        let Ok(serde_json::Value::Object(root)) = serde_json::from_str::<serde_json::Value>(&text) else { return Progress::new() };
        root.into_iter()
            .filter(|(id, _)| {
                // (A recipe's own is not kept: see `recipebook::advanced`.)
                let id = id.trim_start_matches("minecraft:");
                id == RECIPES || !id.starts_with("recipes/") || self.known(id)
            })
            .filter_map(|(id, v)| {
                let criteria = v["criteria"].as_object()?.iter().filter_map(|(c, when)| Some((c.clone(), when.as_i64()?))).collect();
                Some((id.trim_start_matches("minecraft:").to_owned(), criteria))
            })
            .collect()
    }

    pub fn save(&self) {
        let Some(dir) = self.folder.lock().unwrap_or_else(|e| e.into_inner()).clone() else { return };
        let dirty = std::mem::take(&mut *self.dirty.lock().unwrap_or_else(|e| e.into_inner()));
        if dirty.is_empty() {
            return;
        }
        let players = self.players.lock().unwrap_or_else(|e| e.into_inner());
        let _ = std::fs::create_dir_all(&dir);
        for (player, progress) in players.iter().filter(|(p, _)| dirty.contains(*p)) {
            let root: serde_json::Map<String, serde_json::Value> = progress
                .iter()
                .map(|(id, criteria)| {
                    let done = id == RECIPES || self.all().iter().find(|a| a.id == *id).is_some_and(|a| done(a, criteria));
                    (full(id), serde_json::json!({ "criteria": criteria, "done": done }))
                })
                .collect();
            if let Err(err) = std::fs::write(dir.join(format!("{player}.json")), serde_json::Value::Object(root).to_string()) {
                tracing::warn!(%err, "could not save advancements");
            }
        }
    }

    fn known(&self, id: &str) -> bool {
        self.all().iter().any(|a| a.id == id)
    }

    /// Whether there is an advancement of this name, the recipes' hidden ones too.
    pub fn there(&self, id: &str) -> bool {
        self.known(id) || id == RECIPES || crate::recipebook::advanced(id).is_some()
    }

    /// An advancement with those before it, after it or both (every one there is, for no name).
    pub fn branch(&self, id: &str, before: bool, after: bool) -> Vec<String> {
        // (Those a data pack has written anew are among the others.)
        let recipes = || std::iter::once(RECIPES.to_owned()).chain(crate::recipebook::advancements()).filter(|r| !self.known(r));
        if id.is_empty() {
            return self.all().iter().map(|a| a.id.clone()).chain(recipes()).collect();
        }
        if !self.known(id) {
            let mut out = vec![id.to_owned()];
            if id == RECIPES && after {
                out.extend(recipes().skip(1));
            } else if id != RECIPES && before {
                out.push(RECIPES.to_owned());
            }
            return out;
        }
        let parent = |id: &str| self.all().iter().find(|a| a.id == id).and_then(|a| a.parent.as_deref());
        let mut out = vec![id.to_owned()];
        let mut up = id;
        while let Some(p) = parent(up).filter(|_| before) {
            out.push(p.to_owned());
            up = p;
        }
        if after {
            let mut at = 0;
            let mut found = vec![id];
            while at < found.len() {
                let of = found[at];
                found.extend(self.all().iter().filter(|a| a.parent.as_deref() == Some(of)).map(|a| a.id.as_str()));
                at += 1;
            }
            out.extend(found.into_iter().skip(1).map(str::to_owned));
        }
        out
    }

    /// Whether a player has an advancement (`None` where there is none of that name).
    pub fn has(&self, shared: &crate::state::Shared, player: Uuid, id: &str) -> Option<bool> {
        let Some(a) = self.all().iter().find(|a| a.id == id) else {
            if id == RECIPES {
                return Some(self.with_player(player, |p| p.contains_key(id)));
            }
            return Some(crate::recipebook::advanced_by(shared, player, &*crate::recipebook::advanced(id)?));
        };
        Some(self.with_player(player, |p| p.get(id).is_some_and(|met| done(a, met))))
    }

    pub fn has_part(&self, shared: &crate::state::Shared, player: Uuid, id: &str, criterion: &str) -> bool {
        if id.starts_with("recipes/") && !self.known(id) {
            return recipe_part(id, criterion) && self.has(shared, player, id) == Some(true);
        }
        self.with_player(player, |p| p.get(id).is_some_and(|met| met.contains_key(criterion)))
    }

    /// Everything, for a player who joins: the whole tree and their progress.
    pub fn join_packet(&self, player: Uuid) -> Vec<u8> {
        let mut body = Vec::new();
        body.write_bool(true); // start afresh
        let list = self.all();
        body.write_varint(list.len() as i32);
        for a in list {
            body.write_string(&full(&a.id));
            body.write_bool(a.parent.is_some());
            if let Some(p) = &a.parent {
                body.write_string(&full(p));
            }
            body.write_bool(!a.unseen);
            if !a.unseen {
                for text in [&a.title, &a.description] {
                    if a.pack {
                        titan_protocol::text::write_component_nbt(&mut body, text, None);
                    } else {
                        translated(&mut body, text);
                    }
                }
                // The icon, as an item template: the item, how many, and no changes to it.
                body.write_varint(crate::drops::item_named(&a.icon).unwrap_or(1));
                body.write_varint(1);
                body.write_varint(0);
                body.write_varint(0);
                body.write_varint(match a.frame.as_str() {
                    "challenge" => 1,
                    "goal" => 2,
                    _ => 0,
                });
                let flags = i32::from(a.background.is_some()) | if a.toast { 2 } else { 0 } | if a.hidden { 4 } else { 0 };
                body.write_i32(flags);
                if let Some(bg) = &a.background {
                    body.write_string(bg);
                }
            }
            body.write_varint(a.requirements.len() as i32);
            for group in &a.requirements {
                body.write_varint(group.len() as i32);
                for c in group {
                    body.write_string(c);
                }
            }
            body.write_bool(false); // no telemetry
            body.write_f32(a.at.0);
            body.write_f32(a.at.1);
        }
        body.write_varint(0); // nothing taken away
        self.with_player(player, |progress| {
            let entries: Vec<(&str, &BTreeMap<String, i64>, &Advancement)> = list.iter().filter_map(|a| Some((a.id.as_str(), progress.get(&a.id)?, a))).collect();
            progress_entries(&mut body, &entries);
        });
        body.write_bool(false); // do not open the screen
        crate::players::frame(&Update(body)).to_vec()
    }

    /// Something happened to a player: any criteria it meets are granted.
    /// Returns the packet telling them, if anything new was met.
    pub fn trigger(&self, player: Uuid, trigger: &str, e: &Event<'_>) -> Option<Vec<u8>> {
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64);
        let changed: Vec<&'static Advancement> = self.with_player(player, |progress| {
            let mut changed = Vec::new();
            for a in self.all() {
                let done = progress.get(&a.id).cloned().unwrap_or_default();
                let mut met = done.clone();
                for (name, c) in &a.criteria {
                    if !met.contains_key(name) && c.met(trigger, e) {
                        met.insert(name.clone(), now);
                    }
                }
                if met.len() != done.len() {
                    let finished = !self::done(a, &done) && self::done(a, &met);
                    progress.insert(a.id.clone(), met);
                    changed.push(a);
                    if finished {
                        self.completed.lock().unwrap_or_else(|e| e.into_inner()).push((player, a.id.clone()));
                    }
                }
            }
            changed
        });
        if changed.is_empty() {
            return None;
        }
        self.dirty.lock().unwrap_or_else(|e| e.into_inner()).insert(player);
        let mut body = Vec::new();
        body.write_bool(false);
        body.write_varint(0);
        body.write_varint(0);
        self.with_player(player, |progress| {
            let entries: Vec<(&str, &BTreeMap<String, i64>, &Advancement)> = changed.iter().filter_map(|a| Some((a.id.as_str(), progress.get(&a.id)?, *a))).collect();
            progress_entries(&mut body, &entries);
        });
        body.write_bool(false);
        Some(crate::players::frame(&Update(body)).to_vec())
    }
}

/// `/advancement`: grants or takes away advancements, or one criterion of them, whatever
/// the player did. Returns how many changed.
pub fn change(shared: &crate::state::Shared, player: Uuid, ids: &[String], criterion: Option<&str>, grant: bool) -> usize {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64);
    // The recipes' hidden ones, which no game is told of.
    let mut hidden = 0;
    if ids.iter().any(|id| id.starts_with("recipes/")) {
        let asked: Vec<&String> = ids.iter().filter(|id| id.starts_with("recipes/") && criterion.is_none_or(|c| recipe_part(id, c)) && !shared.advancements.known(id)).collect();
        let recipes: Vec<_> = asked.iter().filter_map(|id| crate::recipebook::advanced(id)).collect();
        hidden += crate::recipebook::advance(shared, player, &recipes, grant);
        if asked.iter().any(|id| *id == RECIPES) && shared.advancements.has(shared, player, RECIPES) != Some(grant) {
            shared.advancements.with_player(player, |p| if grant { drop(p.insert(RECIPES.to_owned(), BTreeMap::from([("impossible".to_owned(), now)]))) } else { drop(p.remove(RECIPES)) });
            shared.advancements.dirty.lock().unwrap_or_else(|e| e.into_inner()).insert(player);
            hidden += 1;
        }
    }
    let changed: Vec<&'static Advancement> = shared.advancements.with_player(player, |progress| {
        shared.advancements.all().iter().filter(|a| ids.contains(&a.id)).filter(|a| {
            let met = progress.entry(a.id.clone()).or_default();
            let before = met.len();
            let had = done(a, met);
            for name in a.criteria.keys().filter(|n| criterion.is_none_or(|c| c == *n)) {
                if grant {
                    met.entry(name.clone()).or_insert(now);
                } else {
                    met.remove(name);
                }
            }
            if !had && done(a, met) {
                shared.advancements.completed.lock().unwrap_or_else(|e| e.into_inner()).push((player, a.id.clone()));
            }
            met.len() != before
        }).collect()
    });
    completed(shared);
    if changed.is_empty() {
        return hidden;
    }
    shared.advancements.dirty.lock().unwrap_or_else(|e| e.into_inner()).insert(player);
    let mut body = Vec::new();
    body.write_bool(false);
    body.write_varint(0);
    body.write_varint(0);
    shared.advancements.with_player(player, |progress| {
        let entries: Vec<(&str, &BTreeMap<String, i64>, &Advancement)> = changed.iter().filter_map(|a| Some((a.id.as_str(), progress.get(&a.id)?, *a))).collect();
        progress_entries(&mut body, &entries);
    });
    body.write_bool(false);
    if let Some(id) = shared.players.entity_id_of(player) {
        shared.players.send_to(id, crate::players::frame(&Update(body)));
    }
    changed.len() + hidden
}

/// Something happened to a player: grants what it earns and tells them.
pub fn award(shared: &crate::state::Shared, player: Uuid, trigger: &str, e: &Event<'_>) {
    if let Some(frame) = shared.advancements.trigger(player, trigger, e)
        && let Some(id) = shared.players.entity_id_of(player)
    {
        shared.players.send_to(id, frame.into());
    }
    completed(shared);
}

#[cfg(test)]
pub fn announcement_sample() -> Vec<u8> {
    let a = games().iter().find(|a| a.id == "story/mine_stone").unwrap();
    crate::nbt::write_network(&announcement(a, "Amy"))
}

/// "Amy has made the advancement [Stone Age]", with what it is about on the name.
fn announcement(a: &Advancement, name: &str) -> crate::nbt::Tag {
    use crate::nbt::Tag;
    let field = |k: &str, v: Tag| (k.to_owned(), v);
    let say = |s: &str| Tag::String(s.to_owned());
    // The game's own texts are keys each player's game translates; a pack's are as written.
    let text = |s: &str| field(if a.pack { "text" } else { "translate" }, say(s));
    let kind = if matches!(a.frame.as_str(), "challenge" | "goal") { a.frame.as_str() } else { "task" };
    let color = field("color", say(if kind == "challenge" { "dark_purple" } else { "green" }));
    let tip = Tag::Compound(vec![field("text", say("")), field("extra", Tag::List(vec![
        Tag::Compound(vec![text(&a.title), color.clone()]),
        Tag::Compound(vec![field("text", say("\n"))]),
        Tag::Compound(vec![text(&a.description)]),
    ]))]);
    let title = Tag::Compound(vec![text(&a.title), field("hover_event", Tag::Compound(vec![field("action", say("show_text")), field("value", tip)]))]);
    let bracketed = Tag::Compound(vec![field("translate", say("chat.square_brackets")), field("with", Tag::List(vec![title])), color]);
    Tag::Compound(vec![field("translate", say(&format!("chat.type.advancement.{kind}"))), field("with", Tag::List(vec![Tag::Compound(vec![field("text", say(name))]), bracketed]))])
}

/// What follows from advancements just completed: a data pack's rewards, and plugins hearing of them.
fn completed(shared: &crate::state::Shared) {
    // (Recipes, which every player unlocks, are left out.)
    let done: Vec<(Uuid, String)> = std::mem::take(&mut *shared.advancements.completed.lock().unwrap_or_else(|e| e.into_inner()));
    for (who, id) in &done {
        let Some(a) = shared.advancements.all().iter().find(|a| a.id == *id) else { continue };
        if a.reward.1 > 0 {
            shared.players.award_xp(*who, a.reward.1);
        }
        crate::recipebook::learn_named(shared, *who, &a.teaches);
        if a.chat && !a.unseen && !a.title.is_empty() && shared.rules.on(crate::gamerules::rule::SHOW_ADVANCEMENTS) {
            if let Some(name) = shared.players.name_of_uuid(*who) {
                shared.players.broadcast_everywhere(crate::players::frame(&titan_protocol::packets::play::SystemChatNbt { nbt: crate::nbt::write_network(&announcement(a, &name)), overlay: false }));
            }
        }
        if let (Some(function), Some(shared)) = (&a.reward.0, shared.arc()) {
            shared.script.reward(*who, function);
        }
    }
    if shared.plugins.wants("on_advancement") {
        for (who, id) in done {
            if let Some(name) = shared.players.name_of_uuid(who).filter(|_| !id.starts_with("recipes/")) {
                shared.plugins.on_advancement(shared, &name, &id);
            }
        }
    }
}

/// Whether all of an advancement's requirements are met (one criterion of each group).
fn done(a: &Advancement, met: &BTreeMap<String, i64>) -> bool {
    a.requirements.iter().all(|group| group.iter().any(|c| met.contains_key(c)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_tree_is_laid_out_and_criteria_are_met() {
        let list = games();
        assert_eq!(list.len(), 127);
        let root = list.iter().find(|a| a.id == "story/root").unwrap();
        assert_eq!(root.at.0, 0.0);
        let child = list.iter().find(|a| a.id == "story/mine_stone").unwrap();
        assert_eq!(child.at.0, 1.0, "a child is a column to the right");
        // No two in a tab in the same place.
        for a in list {
            for b in list {
                if a.id < b.id && a.id.split('/').next() == b.id.split('/').next() {
                    assert!(a.at != b.at, "{} and {} overlap at {:?}", a.id, b.id, a.at);
                }
            }
        }
        let adv = Advancements::default();
        let p = Uuid::from_u128(1);
        assert!(adv.trigger(p, "inventory_changed", &Event { inventory: &["dirt"], ..Default::default() }).is_none());
        assert!(adv.trigger(p, "inventory_changed", &Event { inventory: &["crafting_table"], ..Default::default() }).is_some(), "the first one");
        assert!(adv.trigger(p, "inventory_changed", &Event { inventory: &["cobblestone"], ..Default::default() }).is_some(), "stone, by its tag");
        assert!(adv.trigger(p, "changed_dimension", &Event { dimension: Some("the_nether"), ..Default::default() }).is_some());
        assert!(!adv.join_packet(p).is_empty());
    }

    #[test]
    fn only_conditions_the_server_checks_are_granted() {
        let adv = Advancements::default();
        let p = Uuid::from_u128(1);
        let kill = |name| Event { entity: Some(name), ..Default::default() };
        assert!(adv.trigger(p, "player_killed_entity", &kill("zombie")).is_some(), "monster hunter");
        assert!(adv.trigger(p, "player_killed_entity", &kill("zombie")).is_none(), "nothing more for a second");
        // A cat counts for its own variety in the catalogue, and for no other.
        adv.trigger(p, "tame_animal", &Event { entity: Some("cat"), variant: Some("tabby"), ..Default::default() });
        adv.with_player(p, |progress| {
            let catalogue = &progress["husbandry/complete_catalogue"];
            assert_eq!(catalogue.keys().collect::<Vec<_>>(), ["minecraft:tabby"]);
            assert!(progress.get("husbandry/tame_an_animal").is_some());
        });
        adv.trigger(p, "tame_animal", &Event { entity: Some("wolf"), variant: Some("rusty"), ..Default::default() });
        adv.with_player(p, |progress| assert_eq!(progress["husbandry/whole_pack"].len(), 1));
        // Breeding a frog does count for that one.
        adv.trigger(p, "bred_animals", &kill("frog"));
        adv.with_player(p, |progress| assert!(progress["husbandry/bred_all_animals"].contains_key("minecraft:frog")));
    }

    #[test]
    fn variant_advancements_require_their_creature() {
        let adv = Advancements::default();
        let p = Uuid::from_u128(44);
        let got = |id: &str| adv.with_player(p, |progress| progress.get(id).is_some_and(|met| !met.is_empty()));
        // A cat's or wolf's variant only counts on that creature, as Java's variant predicates ask.
        adv.trigger(p, "tame_animal", &Event { entity: Some("wolf"), variant: Some("tabby"), ..Default::default() });
        assert!(!got("husbandry/complete_catalogue"));
        adv.trigger(p, "tame_animal", &Event { entity: Some("cat"), variant: Some("ashen"), ..Default::default() });
        assert!(!got("husbandry/whole_pack"));
        adv.trigger(p, "tame_animal", &Event { entity: Some("cat"), variant: Some("tabby"), ..Default::default() });
        assert!(got("husbandry/complete_catalogue"));
        adv.trigger(p, "tame_animal", &Event { entity: Some("wolf"), variant: Some("ashen"), ..Default::default() });
        assert!(got("husbandry/whole_pack"));
    }

    #[test]
    fn what_was_done_to_which_block_with_what_is_checked() {
        let adv = Advancements::default();
        let p = Uuid::from_u128(2);
        let blocks = crate::world::WorldBlocks::load();
        let has = |adv: &Advancements, id: &str| adv.with_player(p, |progress| progress.get(id).is_some_and(|met| !met.is_empty()));
        let on = |spec: &str| blocks.parse_state(spec).unwrap();
        // Planting: wheat counts, a stone does not.
        adv.trigger(p, "placed_block", &Event { block: Some((&blocks, on("stone"))), ..Default::default() });
        assert!(!has(&adv, "husbandry/plant_seed"));
        adv.trigger(p, "placed_block", &Event { block: Some((&blocks, on("wheat"))), ..Default::default() });
        assert!(has(&adv, "husbandry/plant_seed"));
        // The state the block is in matters: a dried ghast only in water.
        adv.trigger(p, "placed_block", &Event { block: Some((&blocks, on("dried_ghast[waterlogged=false]"))), ..Default::default() });
        assert!(!has(&adv, "husbandry/place_dried_ghast_in_water"));
        adv.trigger(p, "placed_block", &Event { block: Some((&blocks, on("dried_ghast[waterlogged=true]"))), ..Default::default() });
        assert!(has(&adv, "husbandry/place_dried_ghast_in_water"));
        // An item on a block: honeycomb on copper waxes it; a stick does nothing; a sign is any sign.
        let used = |item: &'static str, spec: &str| Event { item: Some(item), block: Some((&blocks, on(spec))), ..Default::default() };
        adv.trigger(p, "item_used_on_block", &used("stick", "copper_block"));
        adv.trigger(p, "item_used_on_block", &used("honeycomb", "stone"));
        assert!(!has(&adv, "husbandry/wax_on"));
        adv.trigger(p, "item_used_on_block", &used("honeycomb", "copper_block"));
        assert!(has(&adv, "husbandry/wax_on") && !has(&adv, "husbandry/wax_off"));
        adv.trigger(p, "item_used_on_block", &used("iron_axe", "waxed_copper_block"));
        adv.trigger(p, "item_used_on_block", &used("glow_ink_sac", "birch_wall_sign"));
        adv.trigger(p, "item_used_on_block", &used("glowstone", "respawn_anchor[charges=3]"));
        assert!(has(&adv, "husbandry/wax_off") && has(&adv, "husbandry/make_a_sign_glow") && !has(&adv, "nether/charge_respawn_anchor"));
        adv.trigger(p, "item_used_on_block", &used("glowstone", "respawn_anchor[charges=4]"));
        assert!(has(&adv, "nether/charge_respawn_anchor"));
        // Loot by its table, and a beacon by its levels.
        adv.trigger(p, "player_generates_container_loot", &Event { table: Some("chests/simple_dungeon"), ..Default::default() });
        assert!(!has(&adv, "nether/loot_bastion"));
        adv.trigger(p, "player_generates_container_loot", &Event { table: Some("chests/bastion_treasure"), ..Default::default() });
        adv.trigger(p, "player_generates_container_loot", &Event { table: Some("archaeology/desert_well"), ..Default::default() });
        assert!(has(&adv, "nether/loot_bastion") && has(&adv, "adventure/salvage_sherd"));
        adv.trigger(p, "construct_beacon", &Event { amount: Some(0.0), ..Default::default() });
        assert!(!has(&adv, "nether/create_beacon"));
        adv.trigger(p, "construct_beacon", &Event { amount: Some(2.0), ..Default::default() });
        assert!(has(&adv, "nether/create_beacon") && !has(&adv, "nether/create_full_beacon"));
        adv.trigger(p, "construct_beacon", &Event { amount: Some(4.0), ..Default::default() });
        assert!(has(&adv, "nether/create_full_beacon"));
        // An arrow that hits, by its kind (any arrow, by the tag); the rest by what they are.
        adv.trigger(p, "player_hurt_entity", &Event { entity: Some("trident"), ..Default::default() });
        assert!(has(&adv, "adventure/throw_trident") && !has(&adv, "adventure/shoot_arrow"));
        adv.trigger(p, "player_hurt_entity", &Event { entity: Some("spectral_arrow"), ..Default::default() });
        assert!(has(&adv, "adventure/shoot_arrow"));
        for (trigger, e, id) in [
            ("enchanted_item", Event::default(), "story/enchant_item"),
            ("brewed_potion", Event::default(), "nether/brew_potion"),
            ("fishing_rod_hooked", Event { item: Some("salmon"), ..Default::default() }, "husbandry/fishy_business"),
            ("filled_bucket", Event { item: Some("axolotl_bucket"), ..Default::default() }, "husbandry/axolotl_in_a_bucket"),
            ("shot_crossbow", Event { item: Some("crossbow"), ..Default::default() }, "adventure/ol_betsy"),
            ("player_interacted_with_entity", Event { item: Some("brush"), entity: Some("armadillo"), ..Default::default() }, "adventure/brush_armadillo"),
            ("player_interacted_with_entity", Event { item: Some("lead"), entity: Some("frog"), variant: Some("warm"), ..Default::default() }, "husbandry/leash_all_frog_variants"),
        ] {
            assert!(!has(&adv, id), "{id} before");
            adv.trigger(p, trigger, &e);
            assert!(has(&adv, id), "{id}");
        }
        // Every potion's effect at once, and not one short of it.
        let potions = ["fire_resistance", "freezing", "infested", "invisibility", "jump_boost", "night_vision", "oozing", "poison", "regeneration", "resistance", "slow_falling", "slowness", "speed", "strength", "water_breathing", "weakness", "weaving", "wind_charged"];
        adv.trigger(p, "effects_changed", &Event::default());
        adv.trigger(p, "effects_changed", &Event { inventory: &potions[1..], ..Default::default() });
        assert!(!has(&adv, "nether/all_potions"));
        adv.trigger(p, "effects_changed", &Event { inventory: &potions, ..Default::default() });
        assert!(has(&adv, "nether/all_potions") && !has(&adv, "nether/all_effects"));
        // Those that go by how far or how much.
        for (trigger, short, enough, id) in [("target_hit", 14.0, 15.0, "adventure/bullseye"), ("levitation", 49.0, 50.0, "end/levitate"), ("nether_travel", 6999.0, 7000.0, "nether/fast_travel"), ("fall_from_height", 300.0, 379.0, "adventure/fall_from_world_height")] {
            adv.trigger(p, trigger, &Event { amount: Some(short), ..Default::default() });
            assert!(!has(&adv, id), "{id} too soon");
            adv.trigger(p, trigger, &Event { amount: Some(enough), ..Default::default() });
            assert!(has(&adv, id), "{id}");
        }
        adv.trigger(p, "entity_hurt_player", &Event::default());
        adv.trigger(p, "item_durability_changed", &Event { item: Some("warped_fungus_on_a_stick"), ..Default::default() });
        assert!(has(&adv, "story/deflect_arrow") && has(&adv, "nether/ride_strider"));
        // Channeled lightning frightens only villagers it strikes.
        adv.trigger(p, "channeled_lightning", &Event { entity: Some("zombie"), ..Default::default() });
        assert!(!has(&adv, "adventure/very_very_frightening"));
        adv.trigger(p, "channeled_lightning", &Event { entity: Some("villager"), ..Default::default() });
        assert!(has(&adv, "adventure/very_very_frightening"));
        // Walking quietly near a listening sculk sensor or warden.
        adv.trigger(p, "avoid_vibration", &Event::default());
        assert!(has(&adv, "adventure/avoid_vibration"));
        // A hundred damage in one mace smash earns Overkill, over and over.
        adv.trigger(p, "player_hurt_entity", &Event { amount: Some(99.9), ..Default::default() });
        assert!(!has(&adv, "adventure/overoverkill"));
        adv.trigger(p, "player_hurt_entity", &Event { amount: Some(100.0), ..Default::default() });
        assert!(has(&adv, "adventure/overoverkill"));
        // Looking through a spyglass at the three creatures it asks about.
        adv.trigger(p, "using_item", &Event { item: Some("spyglass"), entity: Some("ghast"), ..Default::default() });
        assert!(has(&adv, "adventure/spyglass_at_ghast") && !has(&adv, "adventure/spyglass_at_parrot"));
        adv.trigger(p, "using_item", &Event { item: Some("stick"), entity: Some("parrot"), ..Default::default() });
        assert!(!has(&adv, "adventure/spyglass_at_parrot"));
        adv.trigger(p, "using_item", &Event { item: Some("spyglass"), entity: Some("parrot"), ..Default::default() });
        adv.trigger(p, "using_item", &Event { item: Some("spyglass"), entity: Some("ender_dragon"), ..Default::default() });
        assert!(has(&adv, "adventure/spyglass_at_parrot") && has(&adv, "adventure/spyglass_at_dragon"));
        // A trade high above the world: at build limit 319, not just below it.
        adv.trigger(p, "villager_trade", &Event { amount: Some(318.0), ..Default::default() });
        assert!(!has(&adv, "adventure/trade_at_world_height"));
        adv.trigger(p, "villager_trade", &Event { amount: Some(319.0), ..Default::default() });
        assert!(has(&adv, "adventure/trade_at_world_height"));
        // A player picking up what an allay threw them.
        adv.trigger(p, "thrown_item_picked_up_by_player", &Event { item: Some("bread"), ..Default::default() });
        assert!(!has(&adv, "husbandry/allay_deliver_item_to_player"));
        adv.trigger(p, "thrown_item_picked_up_by_player", &Event { item: Some("bread"), entity: Some("allay"), ..Default::default() });
        assert!(has(&adv, "husbandry/allay_deliver_item_to_player"));
        // An allay bringing cake to a note block.
        adv.trigger(p, "allay_drop_item_on_block", &Event { item: Some("bread"), block: Some((&blocks, on("note_block"))), ..Default::default() });
        assert!(!has(&adv, "husbandry/allay_deliver_cake_to_note_block"));
        adv.trigger(p, "allay_drop_item_on_block", &Event { item: Some("cake"), block: Some((&blocks, on("stone"))), ..Default::default() });
        assert!(!has(&adv, "husbandry/allay_deliver_cake_to_note_block"));
        adv.trigger(p, "allay_drop_item_on_block", &Event { item: Some("cake"), block: Some((&blocks, on("note_block"))), ..Default::default() });
        assert!(has(&adv, "husbandry/allay_deliver_cake_to_note_block"));
        // Falling seven blocks after a wind charge launched you.
        adv.trigger(p, "fall_after_explosion", &Event { entity: Some("breeze_wind_charge"), amount: Some(8.0), ..Default::default() });
        assert!(!has(&adv, "adventure/who_needs_rockets"));
        adv.trigger(p, "fall_after_explosion", &Event { entity: Some("wind_charge"), amount: Some(6.9), ..Default::default() });
        assert!(!has(&adv, "adventure/who_needs_rockets"));
        adv.trigger(p, "fall_after_explosion", &Event { entity: Some("wind_charge"), amount: Some(7.1), ..Default::default() });
        assert!(has(&adv, "adventure/who_needs_rockets"));
        // Fifty blocks ridden on a strider in overworld lava.
        adv.trigger(p, "ride_entity_in_lava", &Event { amount: Some(49.9), dimension: Some("overworld"), entity: Some("strider"), ..Default::default() });
        assert!(!has(&adv, "nether/ride_strider_in_overworld_lava"));
        adv.trigger(p, "ride_entity_in_lava", &Event { amount: Some(50.1), dimension: Some("the_nether"), entity: Some("strider"), ..Default::default() });
        assert!(!has(&adv, "nether/ride_strider_in_overworld_lava"));
        adv.trigger(p, "ride_entity_in_lava", &Event { amount: Some(50.1), dimension: Some("overworld"), entity: Some("pig"), ..Default::default() });
        assert!(!has(&adv, "nether/ride_strider_in_overworld_lava"));
        adv.trigger(p, "ride_entity_in_lava", &Event { amount: Some(50.1), dimension: Some("overworld"), entity: Some("strider"), ..Default::default() });
        assert!(has(&adv, "nether/ride_strider_in_overworld_lava"));
        // A lightning strike with a villager standing by, and no fire.
        adv.trigger(p, "lightning_strike", &Event { entity: Some("cow"), ..Default::default() });
        assert!(!has(&adv, "adventure/lightning_rod_with_villager_no_fire"));
        adv.trigger(p, "lightning_strike", &Event { entity: Some("villager"), ..Default::default() });
        assert!(has(&adv, "adventure/lightning_rod_with_villager_no_fire"));
        // Powder snow only counts when stepped on in leather boots.
        adv.trigger(p, "location", &Event { item: Some("iron_boots"), block: Some((&blocks, on("powder_snow"))), ..Default::default() });
        assert!(!has(&adv, "adventure/walk_on_powder_snow_with_leather_boots"));
        adv.trigger(p, "location", &Event { item: Some("leather_boots"), block: Some((&blocks, on("powder_snow"))), ..Default::default() });
        assert!(has(&adv, "adventure/walk_on_powder_snow_with_leather_boots"));
        // One crossbow bolt: five kinds killed (not five of one kind) earns Arbalistic,
        // two phantoms earn Two Birds, and a pillager earns Who's the Pillager Now.
        adv.trigger(p, "killed_by_arrow", &Event { item: Some("crossbow"), amount: Some(5.0), ..Default::default() });
        assert!(!has(&adv, "adventure/arbalistic"));
        adv.trigger(p, "killed_by_arrow", &Event { item: Some("crossbow"), amount: Some(5.0), unique: true, ..Default::default() });
        assert!(has(&adv, "adventure/arbalistic"));
        adv.trigger(p, "killed_by_arrow", &Event { item: Some("crossbow"), entity: Some("phantom"), amount: Some(1.0), ..Default::default() });
        assert!(!has(&adv, "adventure/two_birds_one_arrow"));
        adv.trigger(p, "killed_by_arrow", &Event { item: Some("crossbow"), entity: Some("phantom"), amount: Some(2.0), ..Default::default() });
        assert!(has(&adv, "adventure/two_birds_one_arrow"));
        adv.trigger(p, "killed_by_arrow", &Event { item: Some("bow"), entity: Some("pillager"), ..Default::default() });
        assert!(!has(&adv, "adventure/whos_the_pillager_now"));
        adv.trigger(p, "killed_by_arrow", &Event { item: Some("crossbow"), entity: Some("pillager"), ..Default::default() });
        assert!(has(&adv, "adventure/whos_the_pillager_now"));
        // A killing blow by the right projectile, to the right creature, in the right place.
        adv.trigger(p, "player_killed_entity", &Event { entity: Some("breeze"), direct: Some("arrow"), ..Default::default() });
        assert!(!has(&adv, "adventure/blowback"));
        adv.trigger(p, "player_killed_entity", &Event { entity: Some("breeze"), direct: Some("breeze_wind_charge"), ..Default::default() });
        assert!(has(&adv, "adventure/blowback"));
        adv.trigger(p, "player_killed_entity", &Event { entity: Some("ghast"), direct: Some("arrow"), ..Default::default() });
        assert!(!has(&adv, "nether/return_to_sender"));
        adv.trigger(p, "player_killed_entity", &Event { entity: Some("ghast"), direct: Some("fireball"), ..Default::default() });
        assert!(has(&adv, "nether/return_to_sender"));
        adv.trigger(p, "player_killed_entity", &Event { entity: Some("frostbite"), direct: Some("snowball"), ..Default::default() });
        assert!(!has(&adv, "adventure/what_goes_around_comes_around"));
        adv.trigger(p, "player_killed_entity", &Event { entity: Some("frostbite"), direct: Some("ice_ball"), ..Default::default() });
        assert!(has(&adv, "adventure/what_goes_around_comes_around"));
        adv.trigger(p, "player_killed_entity", &Event { entity: Some("ghast"), dimension: Some("the_nether"), ..Default::default() });
        assert!(!has(&adv, "nether/uneasy_alliance"));
        adv.trigger(p, "player_killed_entity", &Event { entity: Some("ghast"), dimension: Some("overworld"), ..Default::default() });
        assert!(has(&adv, "nether/uneasy_alliance"));
        adv.trigger(p, "player_killed_entity", &Event { entity: Some("skeleton"), direct: Some("arrow"), amount: Some(49.9), ..Default::default() });
        assert!(!has(&adv, "adventure/sniper_duel"));
        adv.trigger(p, "player_killed_entity", &Event { entity: Some("skeleton"), direct: Some("arrow"), amount: Some(50.1), ..Default::default() });
        assert!(has(&adv, "adventure/sniper_duel"));
        adv.trigger(p, "spear_mobs", &Event { amount: Some(4.0), ..Default::default() });
        assert!(!has(&adv, "adventure/spear_many_mobs"));
        adv.trigger(p, "spear_mobs", &Event { amount: Some(5.0), ..Default::default() });
        assert!(has(&adv, "adventure/spear_many_mobs"));
        // An effect that did not come from an axolotl does not count.
        adv.trigger(p, "effects_changed", &Event::default());
        assert!(!has(&adv, "husbandry/kill_axolotl_target"));
    }

    #[test]
    fn new_conditions_check_what_they_ask_for() {
        let adv = Advancements::default();
        let blocks = crate::world::WorldBlocks::load();
        let on = |spec: &str| blocks.parse_state(spec).unwrap();
        let has = |p: Uuid, id: &str| adv.with_player(p, |progress| progress.get(id).is_some_and(|met| !met.is_empty()));

        // feed_snifflet: a baby sniffer and its food, not a grown one.
        let p = Uuid::from_u128(30);
        adv.trigger(p, "player_interacted_with_entity", &Event { item: Some("torchflower_seeds"), entity: Some("sniffer"), baby: Some(false), ..Default::default() });
        assert!(!has(p, "husbandry/feed_snifflet"));
        adv.trigger(p, "player_interacted_with_entity", &Event { item: Some("torchflower_seeds"), entity: Some("sniffer"), baby: Some(true), ..Default::default() });
        assert!(has(p, "husbandry/feed_snifflet"));

        // distract_piglin: grown piglins only, by a thrown item or directly.
        let a = Uuid::from_u128(31);
        adv.trigger(a, "thrown_item_picked_up_by_entity", &Event { item: Some("gold_ingot"), entity: Some("piglin"), baby: Some(true), ..Default::default() });
        assert!(!has(a, "nether/distract_piglin"));
        adv.trigger(a, "thrown_item_picked_up_by_entity", &Event { item: Some("gold_ingot"), entity: Some("piglin"), baby: Some(false), ..Default::default() });
        assert!(has(a, "nether/distract_piglin"));
        let a = Uuid::from_u128(32);
        adv.trigger(a, "player_interacted_with_entity", &Event { item: Some("gold_ingot"), entity: Some("piglin"), baby: Some(true), ..Default::default() });
        assert!(!has(a, "nether/distract_piglin"));
        adv.trigger(a, "player_interacted_with_entity", &Event { item: Some("gold_ingot"), entity: Some("piglin"), baby: Some(false), ..Default::default() });
        assert!(has(a, "nether/distract_piglin"));

        // uh_oh: an adult sulfur cube and an explosive.
        let p = Uuid::from_u128(33);
        adv.trigger(p, "player_interacted_with_entity", &Event { item: Some("tnt"), entity: Some("sulfur_cube"), baby: Some(true), ..Default::default() });
        assert!(!has(p, "husbandry/uh_oh"));
        adv.trigger(p, "player_interacted_with_entity", &Event { item: Some("tnt"), entity: Some("sulfur_cube"), baby: Some(false), ..Default::default() });
        assert!(has(p, "husbandry/uh_oh"));
        let p = Uuid::from_u128(34);
        adv.trigger(p, "thrown_item_picked_up_by_entity", &Event { item: Some("tnt"), entity: Some("sulfur_cube"), ..Default::default() });
        assert!(!has(p, "husbandry/uh_oh"));
        adv.trigger(p, "thrown_item_picked_up_by_entity", &Event { item: Some("tnt"), entity: Some("sulfur_cube"), baby: Some(false), ..Default::default() });
        assert!(has(p, "husbandry/uh_oh"));

        // ride_a_boat_with_a_goat: a boat, not a chest boat, carrying a goat.
        let p = Uuid::from_u128(35);
        adv.trigger(p, "started_riding", &Event { entity: Some("oak_chest_boat"), passenger: Some("goat"), ..Default::default() });
        assert!(!has(p, "husbandry/ride_a_boat_with_a_goat"));
        adv.trigger(p, "started_riding", &Event { entity: Some("oak_boat"), ..Default::default() });
        assert!(!has(p, "husbandry/ride_a_boat_with_a_goat"));
        adv.trigger(p, "started_riding", &Event { entity: Some("oak_boat"), passenger: Some("goat"), ..Default::default() });
        assert!(has(p, "husbandry/ride_a_boat_with_a_goat"));

        // safely_harvest_honey: a glass bottle, a hive, and a campfire's smoke.
        let p = Uuid::from_u128(36);
        let harvest = |smokey: bool, item: &'static str| Event { item: Some(item), block: Some((&blocks, on("bee_nest"))), smokey, ..Default::default() };
        adv.trigger(p, "item_used_on_block", &harvest(false, "glass_bottle"));
        assert!(!has(p, "husbandry/safely_harvest_honey"));
        adv.trigger(p, "item_used_on_block", &harvest(true, "stick"));
        assert!(!has(p, "husbandry/safely_harvest_honey"));
        adv.trigger(p, "item_used_on_block", &harvest(true, "glass_bottle"));
        assert!(has(p, "husbandry/safely_harvest_honey"));

        // play_jukebox_in_meadows: a playable record in a jukebox in a meadow.
        let p = Uuid::from_u128(37);
        let play = |biome: &'static str, playable: bool| Event { block: Some((&blocks, on("jukebox"))), biome: Some(biome), playable, ..Default::default() };
        adv.trigger(p, "item_used_on_block", &play("meadow", false));
        assert!(!has(p, "adventure/play_jukebox_in_meadows"));
        adv.trigger(p, "item_used_on_block", &play("plains", true));
        assert!(!has(p, "adventure/play_jukebox_in_meadows"));
        adv.trigger(p, "item_used_on_block", &play("meadow", true));
        assert!(has(p, "adventure/play_jukebox_in_meadows"));

        // silk_touch_nest: three bees, silk touch, and a bee nest (not a beehive).
        let p = Uuid::from_u128(38);
        let nest = |block: &'static str, bees: f64, silk: bool| Event { block: Some((&blocks, on(block))), amount: Some(bees), silk_touch: silk, ..Default::default() };
        adv.trigger(p, "bee_nest_destroyed", &nest("bee_nest", 2.0, true));
        assert!(!has(p, "husbandry/silk_touch_nest"));
        adv.trigger(p, "bee_nest_destroyed", &nest("bee_nest", 3.0, false));
        assert!(!has(p, "husbandry/silk_touch_nest"));
        adv.trigger(p, "bee_nest_destroyed", &nest("beehive", 3.0, true));
        assert!(!has(p, "husbandry/silk_touch_nest"));
        adv.trigger(p, "bee_nest_destroyed", &nest("bee_nest", 3.0, true));
        assert!(has(p, "husbandry/silk_touch_nest"));

        // voluntary_exile: a raider wearing the ominous banner.
        let p = Uuid::from_u128(39);
        adv.trigger(p, "player_killed_entity", &Event { entity: Some("pillager"), ..Default::default() });
        assert!(!has(p, "adventure/voluntary_exile"));
        adv.trigger(p, "player_killed_entity", &Event { entity: Some("pillager"), ominous_banner: true, ..Default::default() });
        assert!(has(p, "adventure/voluntary_exile"));

        // kill_axolotl_target: regeneration from an axolotl.
        let p = Uuid::from_u128(40);
        adv.trigger(p, "effects_changed", &Event { source: Some("zombie"), ..Default::default() });
        assert!(!has(p, "husbandry/kill_axolotl_target"));
        adv.trigger(p, "effects_changed", &Event { source: Some("axolotl"), ..Default::default() });
        assert!(has(p, "husbandry/kill_axolotl_target"));

        // heart_transplanter and read_power_of_chiseled_bookshelf: named arrangements.
        let p = Uuid::from_u128(41);
        let placed = |spec: &str, arrangement: Option<&'static str>| Event { block: Some((&blocks, on(spec))), arrangement, ..Default::default() };
        adv.trigger(p, "placed_block", &placed("pale_oak_log[axis=y]", None));
        assert!(!has(p, "adventure/heart_transplanter"));
        adv.trigger(p, "placed_block", &placed("pale_oak_log[axis=y]", Some("heart_line")));
        assert!(has(p, "adventure/heart_transplanter"));
        let p = Uuid::from_u128(42);
        adv.trigger(p, "placed_block", &placed("chiseled_bookshelf", None));
        assert!(!has(p, "adventure/read_power_of_chiseled_bookshelf"));
        adv.trigger(p, "placed_block", &placed("chiseled_bookshelf", Some("powers_shelf")));
        assert!(has(p, "adventure/read_power_of_chiseled_bookshelf"));

        // repair_wolf_armor: an armadillo scute on a wolf.
        let p = Uuid::from_u128(43);
        adv.trigger(p, "player_interacted_with_entity", &Event { entity: Some("wolf"), item: Some("stick"), ..Default::default() });
        assert!(!has(p, "husbandry/repair_wolf_armor"));
        adv.trigger(p, "player_interacted_with_entity", &Event { entity: Some("wolf"), item: Some("armadillo_scute"), baby: Some(false), ..Default::default() });
        assert!(has(p, "husbandry/repair_wolf_armor"));
    }

    #[test]
    fn progress_is_kept_in_the_world() {
        let dir = std::env::temp_dir().join(format!("titan-adv-{}", std::process::id()));
        let p = Uuid::from_u128(7);
        let adv = Advancements::default();
        adv.set_folder(&dir);
        adv.trigger(p, "slept_in_bed", &Event::default());
        adv.save();
        let again = Advancements::default();
        again.set_folder(&dir);
        again.with_player(p, |progress| assert!(progress.contains_key("adventure/sleep_in_bed")));
        let _ = std::fs::remove_dir_all(dir);
    }
}
