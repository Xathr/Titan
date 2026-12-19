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

/// What a criterion asks, flattened from the game's conditions.
#[derive(Debug, serde::Deserialize)]
struct Criterion {
    trigger: String,
    /// Groups of items, every group needing one of its items (names, or `#tags`).
    items: Vec<Vec<String>>,
    entities: Vec<String>,
    biomes: Vec<String>,
    structures: Vec<String>,
    dimensions: Vec<String>,
    /// Varieties of a creature it asks for (which cat, which wolf); any when empty.
    #[serde(default)]
    variants: Vec<String>,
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
    hidden: bool,
    background: Option<String>,
    criteria: BTreeMap<String, Criterion>,
    requirements: Vec<Vec<String>>,
    /// Where it sits in its tab, worked out once loaded.
    #[serde(skip)]
    at: (f32, f32),
}

fn all() -> &'static Vec<Advancement> {
    static ALL: OnceLock<Vec<Advancement>> = OnceLock::new();
    ALL.get_or_init(|| {
        let mut list: Vec<Advancement> = serde_json::from_str(include_str!("../data/advancements.json")).unwrap_or_default();
        layout(&mut list);
        list
    })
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
    pub biome: Option<&'a str>,
    pub structure: Option<&'a str>,
    pub dimension: Option<&'a str>,
    /// The variety of the creature (a cat's `tabby`).
    pub variant: Option<&'a str>,
    /// What the player carries (for `inventory_changed`).
    pub inventory: &'a [&'a str],
}

/// Each player's met criteria: advancement, criterion, when (milliseconds).
type Progress = HashMap<String, BTreeMap<String, i64>>;

#[derive(Default)]
pub struct Advancements {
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
        if trigger == "inventory_changed" {
            return !self.items.is_empty() && self.items.iter().all(|group| group.is_empty() || e.inventory.iter().any(|have| group.iter().any(|w| matches(w, have))));
        }
        let item_ok = self.items.iter().all(|group| any(group, e.item));
        item_ok && any(&self.entities, e.entity) && any(&self.biomes, e.biome) && any(&self.structures, e.structure) && any(&self.dimensions, e.dimension) && any(&self.variants, e.variant)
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
        out.write_string(&format!("minecraft:{id}"));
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
    pub fn set_folder(&self, world: &std::path::Path) {
        *self.folder.lock().unwrap_or_else(|e| e.into_inner()) = Some(world.join("advancements"));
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
                    let done = all().iter().find(|a| a.id == *id).is_some_and(|a| done(a, criteria));
                    (format!("minecraft:{id}"), serde_json::json!({ "criteria": criteria, "done": done }))
                })
                .collect();
            if let Err(err) = std::fs::write(dir.join(format!("{player}.json")), serde_json::Value::Object(root).to_string()) {
                tracing::warn!(%err, "could not save advancements");
            }
        }
    }

    /// Everything, for a player who joins: the whole tree and their progress.
    pub fn join_packet(&self, player: Uuid) -> Vec<u8> {
        let mut body = Vec::new();
        body.write_bool(true); // start afresh
        let list = all();
        body.write_varint(list.len() as i32);
        for a in list {
            body.write_string(&format!("minecraft:{}", a.id));
            body.write_bool(a.parent.is_some());
            if let Some(p) = &a.parent {
                body.write_string(&format!("minecraft:{p}"));
            }
            body.write_bool(true); // shown
            translated(&mut body, &a.title);
            translated(&mut body, &a.description);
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
            for a in all() {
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

/// Something happened to a player: grants what it earns and tells them.
pub fn award(shared: &crate::state::Shared, player: Uuid, trigger: &str, e: &Event<'_>) {
    if let Some(frame) = shared.advancements.trigger(player, trigger, e)
        && let Some(id) = shared.players.entity_id_of(player)
    {
        shared.players.send_to(id, frame.into());
    }
    // Plugins hear of what was completed (recipes, which every player unlocks, are left out).
    let done: Vec<(Uuid, String)> = std::mem::take(&mut *shared.advancements.completed.lock().unwrap_or_else(|e| e.into_inner()));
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
        let list = all();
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
