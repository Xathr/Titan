//! The recipe book: the green book in crafting and furnace screens. Which
//! recipes each player knows, how they are shown, and putting what a recipe
//! needs in the grid when it is clicked.
//!
//! Recipes are learnt as the game teaches them: by having something they need,
//! by making something with them, from advancements and from `/recipe`.

use std::collections::HashSet;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

use titan_protocol::WriteExt;
use uuid::Uuid;

use crate::crafting::{Kind, Made, Recipe, Table, Takes, Unlock, table};
use crate::menu::Stack;
use crate::nbt::Tag;
use crate::state::Shared;

/// The packets the client is told of recipes with.
const GHOST: i32 = 65;
const ADD: i32 = 76;
const REMOVE: i32 = 77;
const SETTINGS: i32 = 78;
pub const UPDATE_RECIPES: i32 = 137;

/// What a player knows, and how their book is set.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Book {
    pub known: HashSet<Arc<str>>,
    /// Those not looked at yet.
    fresh: HashSet<Arc<str>>,
    /// Those taken away by `/recipe`: having what they need does not bring them back.
    taken: HashSet<Arc<str>>,
    /// Those known whose advancement was taken back by `/advancement`.
    undone: HashSet<Arc<str>>,
    /// Whether some were just taken back, and what they come across counts afresh.
    again: bool,
    /// Whether it is open, and shows only what can be made, in a crafting
    /// screen, a furnace, a blast furnace and a smoker.
    pub settings: [bool; 8],
}

/// The names the game saves those settings under.
const SETTING_NAMES: [&str; 8] = ["isGuiOpen", "isFilteringCraftable", "isFurnaceGuiOpen", "isFurnaceFilteringCraftable", "isBlastingFurnaceGuiOpen", "isBlastingFurnaceFilteringCraftable", "isSmokerGuiOpen", "isSmokerFilteringCraftable"];

impl Book {
    pub fn to_nbt(&self) -> Tag {
        let list = |set: &HashSet<Arc<str>>| {
            let mut names: Vec<&str> = set.iter().map(|n| &**n).collect();
            names.sort_unstable();
            Tag::List(names.into_iter().map(|n| Tag::String(if n.contains(':') { n.to_owned() } else { format!("minecraft:{n}") })).collect())
        };
        let mut out = vec![("recipes".to_owned(), list(&self.known)), ("toBeDisplayed".to_owned(), list(&self.fresh))];
        if !self.taken.is_empty() {
            out.push(("TitanTaken".to_owned(), list(&self.taken)));
        }
        if !self.undone.is_empty() {
            out.push(("TitanUndone".to_owned(), list(&self.undone)));
        }
        out.extend(SETTING_NAMES.iter().zip(self.settings).map(|(name, on)| ((*name).to_owned(), Tag::Byte(i8::from(on)))));
        Tag::Compound(out)
    }

    /// Reads a book, without the recipes there are no more.
    pub fn from_nbt(tag: Option<&Tag>) -> Self {
        let Some(tag) = tag else { return Self::default() };
        let table = table();
        let set = |key: &str| tag.get(key).and_then(Tag::as_list).unwrap_or(&[]).iter().filter_map(|t| Some(table.list[table.named(t.as_str()?)?].id.clone())).collect();
        Self { known: set("recipes"), fresh: set("toBeDisplayed"), taken: set("TitanTaken"), undone: set("TitanUndone"), again: false, settings: std::array::from_fn(|i| tag.get(SETTING_NAMES[i]).and_then(Tag::as_int).is_some_and(|v| v != 0)) }
    }

    /// Whether a recipe's hidden advancement is done.
    fn done(&self, id: &Arc<str>) -> bool {
        (self.known.contains(id) || self.taken.contains(id)) && !self.undone.contains(id)
    }

    /// Learns recipes; those that were new.
    fn learn(&mut self, table: &Table, which: impl IntoIterator<Item = usize>) -> Vec<usize> {
        which
            .into_iter()
            .filter(|i| {
                let r = &table.list[*i];
                let new = !r.special() && self.known.insert(r.id.clone());
                if new {
                    self.taken.remove(&r.id);
                    self.undone.remove(&r.id);
                    self.fresh.insert(r.id.clone());
                }
                new
            })
            .collect()
    }
}

/// How many entries a recipe has in the book: none if it is not in it.
pub fn displays(r: &Recipe) -> u8 {
    match &r.kind {
        _ if r.special() => 0,
        Kind::Transmute { min, max, .. } => (max + 1 - min) as u8,
        _ => 1,
    }
}

fn item_named(name: &str) -> i32 {
    crate::drops::item_named(name).unwrap_or(0)
}

/// A set of items: the tag it is, or each of them.
pub fn holders(out: &mut Vec<u8>, what: &Takes) {
    match &what.tag {
        Some(tag) => {
            out.push(0);
            out.write_string(tag);
        }
        None => {
            out.write_varint(what.items.len() as i32 + 1);
            what.items.iter().for_each(|i| out.write_varint(*i));
        }
    }
}

/// Something to show in a slot (`SlotDisplay`): any of the items an ingredient takes.
fn any_of(out: &mut Vec<u8>, what: &Takes) {
    out.push(6);
    holders(out, what);
}

fn maybe(out: &mut Vec<u8>, what: Option<&Arc<Takes>>) {
    match what {
        Some(what) => any_of(out, what),
        None => out.push(0),
    }
}

pub fn stack_shown(out: &mut Vec<u8>, item: i32, count: i32, made: &Made) {
    out.push(5);
    out.write_varint(item);
    out.write_varint(count);
    out.extend(made.data.to_bytes());
}

fn list_shown(out: &mut Vec<u8>, slots: &[Arc<Takes>]) {
    out.write_varint(slots.len() as i32);
    slots.iter().for_each(|s| any_of(out, s));
}

fn station(out: &mut Vec<u8>, name: &str) {
    out.push(4);
    out.write_varint(item_named(name));
}

/// Writes how a recipe is shown (`RecipeDisplay`); `n` is which of its entries.
pub fn write_display(out: &mut Vec<u8>, r: &Recipe, n: u8) {
    let made = &r.made;
    let result = |out: &mut Vec<u8>| stack_shown(out, made.item.unwrap_or(0), made.count, made);
    match &r.kind {
        Kind::Shaped { w, h, cells } => {
            out.extend([1, *w as u8, *h as u8]);
            out.write_varint(cells.len() as i32);
            cells.iter().for_each(|c| maybe(out, c.as_ref()));
            result(out);
            station(out, "crafting_table");
        }
        Kind::Shapeless(cells) => {
            out.push(0);
            list_shown(out, cells);
            result(out);
            station(out, "crafting_table");
        }
        Kind::Transmute { input, material, min, add, .. } => {
            let materials = min + usize::from(n);
            out.push(0);
            out.write_varint(materials as i32 + 1);
            any_of(out, input);
            (0..materials).for_each(|_| any_of(out, material));
            let count = made.count + if *add { materials as i32 } else { 0 };
            match made.item {
                Some(item) => stack_shown(out, item, count, made),
                None => {
                    // Whatever went in.
                    out.push(10);
                    out.write_varint(input.items.len() as i32);
                    input.items.iter().for_each(|i| stack_shown(out, *i, count, made));
                }
            }
            station(out, "crafting_table");
        }
        Kind::Dye { target, dye } => {
            // Only the items that dye, of those the tag has.
            let dyes = |out: &mut Vec<u8>| {
                out.push(3);
                any_of(out, dye);
                out.write_varint(crate::components::names().iter().position(|n| *n == "dye").unwrap_or(0) as i32);
            };
            out.extend([0, 2]);
            any_of(out, target);
            dyes(out);
            out.push(7);
            dyes(out);
            any_of(out, target);
            station(out, "crafting_table");
        }
        Kind::Imbue { source, material } => {
            out.extend([1, 3, 3, 9]);
            for i in 0..9 {
                if i == 4 {
                    out.push(2);
                    any_of(out, source);
                } else {
                    any_of(out, material);
                }
            }
            out.push(2);
            result(out);
            station(out, "crafting_table");
        }
        Kind::Cook { place, from, ticks, xp } => {
            out.push(2);
            any_of(out, from);
            out.push(1);
            result(out);
            station(out, ["furnace", "blast_furnace", "smoker", "campfire"][usize::from(*place)]);
            out.write_varint(*ticks as i32);
            out.extend(xp.to_be_bytes());
        }
        Kind::Cut(from) => {
            out.push(3);
            any_of(out, from);
            result(out);
            station(out, "stonecutter");
        }
        Kind::Upgrade { template, base, addition } => {
            out.push(4);
            maybe(out, template.as_ref());
            any_of(out, base);
            maybe(out, addition.as_ref());
            result(out);
            station(out, "smithing_table");
        }
        Kind::Trim { template, base, addition, pattern } => {
            out.push(4);
            any_of(out, template);
            any_of(out, base);
            any_of(out, addition);
            out.push(8);
            any_of(out, base);
            any_of(out, addition);
            out.write_varint(pattern + 1);
            station(out, "smithing_table");
        }
        // Never in the book.
        _ => {}
    }
}

/// What a recipe needs, one for each thing (`PlacementInfo`), and for each
/// place in its grid which of those goes there.
pub fn needs(r: &Recipe) -> (Vec<&Arc<Takes>>, Vec<Option<usize>>) {
    let all: Vec<Option<&Arc<Takes>>> = match &r.kind {
        Kind::Shaped { cells, .. } => cells.iter().map(Option::as_ref).collect(),
        Kind::Shapeless(cells) => cells.iter().map(Some).collect(),
        Kind::Transmute { input, material, max, .. } => std::iter::once(Some(input)).chain((0..*max).map(|_| Some(material))).collect(),
        Kind::Dye { target, dye } => vec![Some(target), Some(dye)],
        Kind::Imbue { source, material } => (0..9).map(|i| Some(if i == 4 { source } else { material })).collect(),
        Kind::Cook { from, .. } | Kind::Cut(from) => vec![Some(from)],
        Kind::Upgrade { template, base, addition } => vec![template.as_ref(), Some(base), addition.as_ref()],
        Kind::Trim { template, base, addition, .. } => vec![Some(template), Some(base), Some(addition)],
        _ => Vec::new(),
    };
    let mut n = 0..;
    let places = all.iter().map(|s| s.and_then(|_| n.next())).collect();
    (all.into_iter().flatten().collect(), places)
}

/// The packet that adds recipes to a client's book, or tells it all of them.
/// Each comes with whether the client is to say so, and mark it as new.
fn add_packet(table: &Table, which: &[(usize, bool, bool)], all: bool) -> Vec<u8> {
    let mut groups: Vec<&str> = table.list.iter().filter_map(|r| r.group.as_deref()).collect();
    groups.sort_unstable();
    groups.dedup();
    let mut out = Vec::new();
    out.write_varint(which.iter().map(|w| i32::from(displays(&table.list[w.0]))).sum());
    for (i, notify, fresh) in which {
        let r = &table.list[*i];
        for n in 0..displays(r) {
            out.write_varint((table.first_show[*i] + usize::from(n)) as i32);
            write_display(&mut out, r, n);
            out.write_varint(r.group.as_deref().and_then(|g| groups.binary_search(&g).ok()).map_or(0, |g| g as i32 + 1));
            out.write_varint(i32::from(r.category));
            out.push(1);
            let (needs, _) = needs(r);
            out.write_varint(needs.len() as i32);
            needs.iter().for_each(|t| holders(&mut out, t));
            out.push(u8::from(*notify) | u8::from(*fresh) << 1);
        }
    }
    out.push(u8::from(all));
    out
}

pub fn framed(id: i32, body: &[u8]) -> crate::players::Frame {
    let mut out = Vec::with_capacity(body.len() + 6);
    let _ = titan_protocol::encode_frame(&mut out, id, body);
    out.into()
}

/// All a player's client is told of their book as they join, or once the recipes change.
pub fn whole(book: &Book) -> Vec<crate::players::Frame> {
    let table = table();
    let settings: Vec<u8> = book.settings.iter().map(|b| u8::from(*b)).collect();
    let known: Vec<(usize, bool, bool)> = table.list.iter().enumerate().filter(|(_, r)| book.known.contains(&r.id)).map(|(i, r)| (i, false, book.fresh.contains(&r.id))).collect();
    vec![framed(SETTINGS, &settings), framed(ADD, &add_packet(&table, &known, true))]
}

/// What a player's client is told of recipes: which there are, and their book.
pub fn told(shared: &Shared, player: Uuid) -> Vec<crate::players::Frame> {
    let mut out = vec![framed(UPDATE_RECIPES, &table().packet)];
    out.extend(shared.players.with_book(player, |book| whole(book)).unwrap_or_default());
    out
}

/// Teaches a player recipes. Returns how many entries that put in their book.
pub fn learn(shared: &Shared, player: Uuid, which: impl IntoIterator<Item = usize>) -> usize {
    let table = table();
    let mut which: Vec<usize> = which.into_iter().collect();
    if crate::happen::wanted(crate::happen::Of::Recipe) {
        let known: Vec<bool> = shared.players.with_book(player, |book| which.iter().map(|i| book.known.contains(&table.list[*i].id)).collect()).unwrap_or_default();
        let mut known = known.into_iter();
        which.retain(|i| known.next().unwrap_or(true) || !crate::happen::tell(crate::happen::Of::Recipe, || about![player, table.list[*i].id]).no());
    }
    let new = shared.players.with_book(player, |book| book.learn(&table, which)).unwrap_or_default();
    if new.is_empty() {
        return 0;
    }
    let shown: Vec<(usize, bool, bool)> = new.iter().map(|i| (*i, table.list[*i].notify, true)).collect();
    if let Some(entity) = shared.players.entity_id_of(player) {
        shared.players.send_to(entity, framed(ADD, &add_packet(&table, &shown, false)));
    }
    for i in &new {
        crate::advancements::award(shared, player, "recipe_unlocked", &crate::advancements::Event { recipe: Some(&table.list[*i].id), ..Default::default() });
    }
    new.iter().map(|i| usize::from(displays(&table.list[*i]))).sum()
}

/// Teaches a player recipes by name, as an advancement does.
pub fn learn_named(shared: &Shared, player: Uuid, names: &[String]) {
    let table = table();
    learn(shared, player, names.iter().filter_map(|n| table.named(n)));
}

/// Takes recipes away again. Returns how many entries that was.
pub fn forget(shared: &Shared, player: Uuid, which: &[usize]) -> usize {
    let table = table();
    let gone: Vec<usize> = shared
        .players
        .with_book(player, |book| {
            which
                .iter()
                .copied()
                .filter(|i| {
                    let id = &table.list[*i].id;
                    book.fresh.remove(id);
                    let had = book.known.remove(id);
                    if had && !book.undone.remove(id) {
                        book.taken.insert(id.clone());
                    }
                    had
                })
                .collect()
        })
        .unwrap_or_default();
    let ids: Vec<usize> = gone.iter().flat_map(|i| (0..usize::from(displays(&table.list[*i]))).map(|n| table.first_show[*i] + n).collect::<Vec<_>>()).collect();
    if let (Some(entity), false) = (shared.players.entity_id_of(player), ids.is_empty()) {
        let mut body = Vec::new();
        body.write_varint(ids.len() as i32);
        ids.iter().for_each(|i| body.write_varint(*i as i32));
        shared.players.send_to(entity, framed(REMOVE, &body));
    }
    ids.len()
}

// Each of the game's recipes has a hidden advancement, done when the player has what it asks or
// the recipe itself. So none is kept: what a player knows says which are done.

/// Goes up when any player's are taken back, for all to look again at what is told at once.
static TAKEN_BACK: AtomicU32 = AtomicU32::new(0);

/// The recipe a hidden advancement (`recipes/<folder>/<name>`) is for.
pub fn advanced(id: &str) -> Option<Arc<Recipe>> {
    let (folder, name) = id.strip_prefix("recipes/")?.split_once('/')?;
    let table = table();
    let r = &table.list[table.named(name)?];
    (r.folder.as_deref() == Some(folder)).then(|| r.clone())
}

/// The names of all of them.
pub fn advancements() -> Vec<String> {
    table().list.iter().filter_map(|r| Some(format!("recipes/{}/{}", r.folder.as_ref()?, r.id))).collect()
}

/// Whether a player has a recipe's advancement.
pub fn advanced_by(shared: &Shared, player: Uuid, r: &Recipe) -> bool {
    shared.players.with_book(player, |book| book.done(&r.id)).unwrap_or(false)
}

/// Gives a player these recipes' advancements, or takes them back. How many that changed.
pub fn advance(shared: &Shared, player: Uuid, which: &[Arc<Recipe>], grant: bool) -> usize {
    let table = table();
    let (changed, new) = shared.players.with_book(player, |book| {
        let changing: Vec<&Arc<Recipe>> = which.iter().filter(|r| book.done(&r.id) != grant).collect();
        let mut new = Vec::new();
        for r in &changing {
            if !grant {
                // (The recipe itself stays known.)
                if !book.taken.remove(&r.id) {
                    book.undone.insert(r.id.clone());
                }
            } else if !book.undone.remove(&r.id) {
                new.extend(table.named(&r.id));
            }
        }
        book.again |= !grant && !changing.is_empty();
        (changing.len(), new)
    }).unwrap_or_default();
    if !grant && changed > 0 {
        TAKEN_BACK.fetch_add(1, Ordering::Relaxed);
    }
    learn(shared, player, new);
    changed
}

/// What a player has come across since they joined, so each thing is looked up once.
#[derive(Default)]
pub struct Found {
    items: HashSet<i32>,
    plenty: bool,
    water: bool,
    began: bool,
    /// The recipes it was looked up in: they are looked up again when a pack changes them.
    version: u32,
    /// [`TAKEN_BACK`] as it was.
    taken_back: u32,
}

/// Teaches a player what comes of what they hold and where they are.
pub fn look(shared: &Shared, slot: &crate::players::PlayerSlot<'_>, found: &mut Found, in_water: bool) {
    let table = table();
    if found.version != table.version {
        *found = Found { version: table.version, ..Found::default() };
    }
    let back = TAKEN_BACK.load(Ordering::Relaxed);
    let (new, places) = slot.new_items(&mut found.items);
    if back != found.taken_back {
        found.taken_back = back;
        if shared.players.with_book(slot.uuid(), |book| std::mem::take(&mut book.again)).unwrap_or(false) {
            // (What they have already counts again only once it comes to them again.)
            found.items.clear();
            slot.new_items(&mut found.items);
        }
    }
    let first = !std::mem::replace(&mut found.began, true);
    let plenty = places >= 10 && !std::mem::replace(&mut found.plenty, places >= 10);
    let water = in_water && !std::mem::replace(&mut found.water, in_water);
    if new.is_empty() && !first && !plenty && !water {
        return;
    }
    let mut which: Vec<usize> = new.iter().filter_map(|i| table.unlocks.get(i)).flatten().copied().collect();
    if first || plenty || water {
        which.extend((0..table.list.len()).filter(|i| table.list[*i].unlock.iter().any(|u| match u {
            Unlock::AtOnce => first,
            Unlock::Slots(n) => plenty && places >= *n,
            Unlock::InWater => water,
            Unlock::Has(_) => false,
        })));
    }
    let gone = shared.players.with_book(slot.uuid(), |book| {
        if !book.undone.is_empty() {
            book.undone.retain(|id| !which.iter().any(|i| table.list[*i].id == *id));
        }
        if book.taken.is_empty() { Vec::new() } else { which.iter().copied().filter(|i| book.taken.contains(&table.list[*i].id)).collect::<Vec<_>>() }
    }).unwrap_or_default();
    which.retain(|i| !gone.contains(i));
    which.sort_unstable();
    which.dedup();
    learn(shared, slot.uuid(), which);
}

/// A player opened or closed their book, or set it to show only what they can make.
pub fn handle_settings(shared: &Shared, player: Uuid, kind: i32, open: bool, only_makeable: bool) {
    if let Some(at) = usize::try_from(kind).ok().filter(|k| *k < 4) {
        shared.players.with_book(player, |book| {
            book.settings[at * 2] = open;
            book.settings[at * 2 + 1] = only_makeable;
        });
    }
}

/// A player looked at one that was new.
pub fn handle_seen(shared: &Shared, player: Uuid, shown: i32) {
    let table = table();
    if let Some((i, _)) = usize::try_from(shown).ok().and_then(|i| table.shows.get(i)) {
        shared.players.with_book(player, |book| book.fresh.remove(&table.list[*i].id));
    }
}

/// The packet that shows a recipe's things faintly in the grid.
pub fn ghost(window: i32, r: &Recipe, n: u8) -> crate::players::Frame {
    let mut body = Vec::new();
    body.write_varint(window);
    write_display(&mut body, r, n);
    framed(GHOST, &body)
}

/// A player's own things as recipes are filled from them: the hotbar, then the
/// bag, then the off hand (the game's own order), with which of them is in hand.
pub struct Bag {
    pub slots: Vec<Stack>,
    pub selected: usize,
    /// What did not fit.
    pub dropped: Vec<Stack>,
}

impl Bag {
    fn room_in(&self, i: usize, stack: &Stack) -> bool {
        let max = crate::iteminfo::max_stack(stack.item) as i32;
        !self.slots[i].is_empty() && self.slots[i].same(stack) && self.slots[i].count < max && max > 1
    }

    /// Where a stack would join another like it.
    fn like(&self, stack: &Stack) -> Option<usize> {
        [self.selected, 36].into_iter().chain(0..36).find(|i| self.room_in(*i, stack))
    }

    /// `Inventory.placeItemBackInInventory`.
    pub fn put_back(&mut self, mut stack: Stack) {
        let max = crate::iteminfo::max_stack(stack.item) as i32;
        while !stack.is_empty() {
            let Some(at) = self.like(&stack).or_else(|| (0..36).find(|i| self.slots[*i].is_empty())) else {
                self.dropped.push(stack);
                return;
            };
            let there = if self.slots[at].is_empty() { 0 } else { self.slots[at].count };
            let n = stack.count.min(max - there).max(1);
            self.slots[at] = Stack { count: there + n, ..stack.clone() };
            stack.count -= n;
        }
    }
}

/// Whether a recipe may use a stack: not something worn, enchanted or named.
fn plain(stack: &Stack) -> bool {
    stack.data.len() <= 2 || (crate::enchant::damage(stack) == 0 && crate::enchant::of(stack).is_empty() && crate::enchant::name(stack).is_none())
}

/// Picks an item for each of a recipe's needs, enough to make it `times` times.
fn pick(have: &[(i32, i32)], needs: &[&Arc<Takes>], times: i32) -> Option<Vec<i32>> {
    /// Finds a kind of item for need `n`, moving others to different ones if it must.
    fn settle(n: usize, have: &[(i32, i32)], needs: &[&Arc<Takes>], times: i32, picked: &mut Vec<Option<usize>>, tried: &mut Vec<bool>) -> bool {
        for (k, (item, count)) in have.iter().enumerate() {
            if tried[k] || !needs[n].has(*item) {
                continue;
            }
            tried[k] = true;
            let using: Vec<usize> = (0..needs.len()).filter(|m| picked[*m] == Some(k)).collect();
            if (using.len() as i64 + 1) * i64::from(times) <= i64::from(*count) || using.iter().any(|m| {
                *count >= times && settle(*m, have, needs, times, picked, tried)
            }) {
                picked[n] = Some(k);
                return true;
            }
        }
        false
    }
    let mut picked = vec![None; needs.len()];
    for n in 0..needs.len() {
        if !settle(n, have, needs, times, &mut picked, &mut vec![false; have.len()]) {
            return None;
        }
    }
    picked.into_iter().map(|k| Some(have[k?].0)).collect()
}

/// Where a recipe's things go in a grid (`PlaceRecipeHelper`): each place of the grid, in the recipe's order.
fn places(grid: (usize, usize), recipe: (usize, usize), entries: usize) -> Vec<usize> {
    let ((gw, gh), (rw, rh)) = (grid, recipe);
    let mut out = Vec::new();
    let (mut index, mut y) = (0, 0);
    // What is small beside the grid goes in its middle.
    let centred = |r: usize, g: usize| r * 2 < g;
    while y < gh {
        if centred(rh, gh) && (gh - rh) / 2 > y {
            index += gw;
            y += 1;
        }
        let start = if centred(rw, gw) { (gw - rw) / 2 } else { 0 };
        for x in 0..gw {
            if out.len() == entries {
                return out;
            }
            if (start..start + rw).contains(&x) {
                out.push(index);
            } else if start + rw == x {
                index += gw - x;
                break;
            }
            index += 1;
        }
        y += 1;
    }
    out
}

/// Fills a grid with what a recipe needs from a player's bag (`ServerPlaceRecipe`):
/// once more each time, or as often as it can be made. Returns whether it is only
/// to be shown there, there not being enough.
pub fn place(bag: &mut Bag, grid: &mut [Stack], wide: usize, also_clear: Option<&mut Stack>, recipe: &Recipe, most: bool, creative: bool) -> bool {
    // Where what is in the grid has nowhere to go, nothing happens.
    if !creative {
        let free = bag.slots[..36].iter().filter(|s| s.is_empty()).count();
        let mut loose: Vec<Stack> = Vec::new();
        for stack in grid.iter().filter(|s| !s.is_empty()) {
            if bag.like(stack).is_some() {
                continue;
            }
            let max = crate::iteminfo::max_stack(stack.item) as i32;
            match loose.iter().position(|l| l.item == stack.item && l.count + stack.count <= max) {
                Some(i) => loose[i].count += stack.count,
                None if loose.len() < free => loose.push(stack.clone()),
                None => return false,
            }
        }
    }
    let mut have: Vec<(i32, i32)> = Vec::new();
    for s in bag.slots[..36].iter().chain(grid.iter()).filter(|s| !s.is_empty() && plain(s)) {
        match have.iter_mut().find(|h| h.0 == s.item) {
            Some(h) => h.1 = h.1.saturating_add(s.count),
            None => have.push((s.item, s.count)),
        }
    }
    let (needs, order) = needs(recipe);
    let clear = |bag: &mut Bag, grid: &mut [Stack]| {
        for s in grid.iter_mut() {
            bag.put_back(std::mem::replace(s, Stack::EMPTY));
        }
    };
    let mut also = also_clear;
    if needs.is_empty() || pick(&have, &needs, 1).is_none() {
        clear(bag, grid);
        if let Some(s) = also.take() {
            bag.put_back(std::mem::replace(s, Stack::EMPTY));
        }
        return true;
    }
    // How often it could be made, found by halving.
    let (mut can, mut cannot) = (1, have.iter().map(|h| h.1).max().unwrap_or(0) + 1);
    while cannot - can > 1 {
        let mid = (can + cannot) / 2;
        if pick(&have, &needs, mid).is_some() { can = mid } else { cannot = mid }
    }
    let there = match &recipe.kind {
        Kind::Cook { from, .. } => grid.first().is_some_and(|s| !s.is_empty() && from.has(s.item)),
        _ => recipe.fits(grid, wide),
    };
    let max_of = |item: i32| crate::iteminfo::max_stack(item) as i32;
    if there && grid.iter().any(|s| !s.is_empty() && can.min(max_of(s.item)) < s.count + 1) {
        return false; // as much as there can be
    }
    let times = if most {
        can
    } else if there {
        grid.iter().filter(|s| !s.is_empty()).map(|s| s.count).min().map_or(1, |n| n + 1)
    } else {
        1
    };
    let Some(mut picked) = pick(&have, &needs, times) else { return false };
    let fewer = picked.iter().map(|i| max_of(*i)).fold(times, i32::min);
    if fewer != times {
        let Some(again) = pick(&have, &needs, fewer) else { return false };
        picked = again;
    }
    clear(bag, grid);
    if let Some(s) = also.take() {
        bag.put_back(std::mem::replace(s, Stack::EMPTY));
    }
    let high = grid.len() / wide;
    let shape = match &recipe.kind {
        Kind::Shaped { w, h, .. } => (*w, *h),
        _ => (wide, high),
    };
    for (at, need) in places((wide, high), shape, order.len()).into_iter().zip(&order) {
        let Some(need) = need else { continue };
        let Some(target) = grid.get_mut(at) else { continue };
        let mut left = fewer;
        while left > 0 {
            let found = bag.slots[..36].iter_mut().find(|s| !s.is_empty() && s.item == picked[*need] && plain(s) && (target.is_empty() || target.same(s)));
            let Some(from) = found else { break };
            let n = left.min(from.count);
            *target = Stack { count: if target.is_empty() { n } else { target.count + n }, ..from.clone() };
            from.count -= n;
            if from.count <= 0 {
                *from = Stack::EMPTY;
            }
            left -= n;
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_book_is_kept_and_learnt_from() {
        let table = table();
        let mut book = Book::default();
        let (planks, copying) = (table.named("oak_planks").unwrap(), table.named("minecraft:book_cloning").unwrap());
        assert_eq!(book.learn(&table, [planks, copying]), [planks], "special recipes are not in the book");
        assert!(book.learn(&table, [planks]).is_empty());
        book.settings[0] = true;
        assert_eq!(Book::from_nbt(Some(&book.to_nbt())), book);
        assert_eq!(Book::from_nbt(None), Book::default());
    }

    /// Every packet of recipes, as hex for the game's own decoder and as a stream for
    /// the translators' replay: `TITAN_PACKETS_OUT=<file> cargo test recipe_packets -- --ignored`.
    #[test]
    #[ignore = "needs a file to write to"]
    fn recipe_packets_for_the_game_to_read() {
        let table = table();
        let mut book = Book::default();
        book.learn(&table, 0..table.list.len());
        let all: Vec<(usize, bool, bool)> = (0..table.list.len()).filter(|i| displays(&table.list[*i]) > 0).map(|i| (i, true, true)).collect();
        let mut packets = vec![(UPDATE_RECIPES, table.packet.clone()), (SETTINGS, vec![1, 0, 0, 0, 0, 0, 0, 1]), (ADD, add_packet(&table, &all, true)), (ADD, add_packet(&table, &all[..3], false)), (REMOVE, vec![2, 1, 2])];
        for i in ["oak_planks", "black_bed", "tipped_arrow", "leather_boots_dyed", "iron_ingot_from_blasting_iron_ore", "stone_slab_from_stone_stonecutting", "netherite_axe_smithing", "furnace"] {
            let mut body = vec![0];
            write_display(&mut body, &table.list[table.named(i).unwrap_or_else(|| panic!("{i}"))], 0);
            packets.push((GHOST, body));
        }
        let out = std::env::var("TITAN_PACKETS_OUT").unwrap();
        let (mut lines, mut stream) = (Vec::new(), Vec::new());
        // (The tags an ingredient may name come before, as they do when joining.)
        let config = crate::config_data::ConfigData::load().unwrap();
        let mut r = titan_protocol::Reader::new(config.tags());
        let len = r.read_varint().unwrap() as usize;
        let body = &config.tags()[config.tags().len() - len..];
        stream.push(0);
        stream.extend(titan_protocol::packets::configuration::UPDATE_TAGS_ID.to_be_bytes());
        stream.extend((body.len() as i32 - 1).to_be_bytes());
        stream.extend(&body[1..]);
        for (id, body) in packets {
            let mut raw = Vec::new();
            raw.write_varint(id);
            raw.extend(&body);
            lines.push(raw.iter().map(|b| format!("{b:02x}")).collect::<String>());
            stream.push(1);
            stream.extend(id.to_be_bytes());
            stream.extend((body.len() as i32).to_be_bytes());
            stream.extend(body);
        }
        std::fs::write(&out, lines.join("\n")).unwrap();
        std::fs::write(format!("{out}.bin"), stream).unwrap();
    }
}
