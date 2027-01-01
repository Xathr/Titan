//! `/data`: reading and changing the NBT of blocks, creatures and storage.

use super::snbt::{self, Path, Reader, entries, place, print};
use super::{Being, Cell, Res, Source, Who, done, loaded_pos, number, take, word};
use crate::nbt::Tag;

/// Something with NBT.
#[derive(Clone)]
pub enum Place {
    Block(u8, Cell),
    Entity(Box<Being>),
    Storage(String),
}

/// A being's NBT as the game would save it, if it is still there.
pub fn being_nbt(src: &Source, b: &Being) -> Option<Tag> {
    let home = b.home(src);
    match b.who {
        Who::Creature => home.mobs.nbt_of(b.id),
        Who::Prop => home.props.nbt_of(b.id),
        Who::Marker => src.shared.script.marker(b.uuid).map(|m| {
            let Tag::Compound(mut f) = m.nbt.clone() else { return m.nbt.clone() };
            common(&mut f, b);
            Tag::Compound(f)
        }),
        Who::Thing => crate::things::nbt_of(&home, b.id),
        Who::Player => {
            let Tag::Compound(mut f) = home.players.data_of(b.uuid)?.to_nbt(b.uuid) else { return None };
            f.retain(|(k, _)| !k.starts_with("Titan") && k != "DataVersion");
            for (_, list) in f.iter_mut().filter(|(k, _)| k == "Inventory") {
                if let Tag::List(items) = list {
                    items.retain(|item| !matches!(item.get("id"), Some(Tag::String(id)) if id.as_str() == "minecraft:air"));
                    for item in items {
                        if let Tag::Compound(i) = item {
                            i.retain(|(k, _)| k != "titan_stack");
                        }
                    }
                }
            }
            let ender = home.world.entities().ender(&b.uuid.to_string()).into_iter().enumerate()
                .filter(|(_, stack)| crate::container::item_of(stack).is_some())
                .filter_map(|(slot, stack)| crate::playerdata::item_tag(slot as i8, &stack))
                .map(|mut item| {
                    if let Tag::Compound(fields) = &mut item {
                        fields.retain(|(k, _)| k != "titan_stack");
                    }
                    item
                })
                .collect();
            snbt::put(&mut f, "EnderItems", Tag::List(ender));
            if let Some(v) = home.players.plugin_view(&b.name) {
                snbt::put(&mut f, "Health", Tag::Float(v.health));
                snbt::put(&mut f, "foodLevel", Tag::Int(v.food));
            }
            if let Some(key) = home.players.held_key(b.uuid) {
                snbt::put(&mut f, "SelectedItemSlot", Tag::Int(i32::from(key) - 36));
                if let Some(Tag::Compound(mut item)) = home.players.slot_of(b.uuid, key).and_then(|s| crate::playerdata::item_tag(0, &s)) {
                    item.retain(|(k, _)| k != "Slot" && k != "titan_stack");
                    snbt::put(&mut f, "SelectedItem", Tag::Compound(item));
                }
            }
            let waiting = home.players.effects_waiting(b.uuid);
            if !waiting.is_empty() {
                let mut now: Vec<crate::effects::Effect> = f.iter().find(|(k, _)| k == "active_effects").and_then(|(_, t)| t.as_list()).unwrap_or(&[]).iter().filter_map(crate::effects::Effect::from_nbt).collect();
                for e in waiting {
                    if e.id == 255 {
                        now.clear();
                    } else if e.ticks == 0 || !now.iter().any(|n| n.id == e.id && n.amplifier > e.amplifier) {
                        now.retain(|n| n.id != e.id);
                        now.extend((e.ticks != 0).then_some(e));
                    }
                }
                snbt::put(&mut f, "active_effects", Tag::List(now.iter().filter_map(|e| e.to_nbt()).collect()));
            }
            if !b.tags.is_empty() {
                snbt::put(&mut f, "Tags", Tag::List(b.tags.iter().cloned().map(Tag::String).collect()));
            }
            Some(Tag::Compound(f))
        }
    }
}

/// The NBT of the entity with this id, in this dimension.
pub fn entity_nbt(shared: &std::sync::Arc<crate::state::Shared>, id: i32) -> Option<Tag> {
    let being = super::select::everyone(shared).into_iter().chain(super::select::others(shared, None)).find(|b| b.id == id)?;
    being_nbt(&Source::server(shared, "Server"), &being)
}

/// The fields every entity has.
fn common(f: &mut Vec<(String, Tag)>, b: &Being) {
    let v = b.uuid.as_u128();
    snbt::put(f, "Pos", Tag::List(vec![Tag::Double(b.pos.0), Tag::Double(b.pos.1), Tag::Double(b.pos.2)]));
    snbt::put(f, "Rotation", Tag::List(vec![Tag::Float(b.rot.0), Tag::Float(b.rot.1)]));
    snbt::put(f, "UUID", Tag::IntArray(vec![(v >> 96) as i32, (v >> 64) as i32, (v >> 32) as i32, v as i32]));
}

impl Place {
    /// `block <x y z>`, `entity <target>` or `storage <id>`, the first word of which was read.
    pub fn read(src: &Source, kind: &str, r: &mut Reader<'_>) -> Res<Self> {
        match kind {
            "block" => {
                let at = loaded_pos(src, r)?;
                let here = Self::Block(src.shared.dim, at);
                here.get(src)?;
                Ok(here)
            }
            "entity" => Ok(Self::Entity(Box::new(super::one(src, r)?))),
            "storage" => Ok(Self::Storage(super::full(word(r, "The storage")?))),
            other => Err(format!("! {other}? Use block, entity or storage")),
        }
    }

    pub fn get(&self, src: &Source) -> Res<Tag> {
        match self {
            Self::Block(dim, at) => {
                let shared = src.shared.dimension(*dim);
                block_nbt(&shared, *at).ok_or_else(|| "! The block there has no data of its own".to_owned())
            }
            Self::Entity(b) => being_nbt(src, b).ok_or_else(|| "! That entity is gone".to_owned()),
            Self::Storage(id) => Ok(src.shared.script.storage(id)),
        }
    }

    /// Looks at what is there. A storage may hold a great deal (a pack keeps its whole
    /// world in one), so nothing of it is copied; `f` must not ask the script's state for anything.
    pub fn look<R>(&self, src: &Source, f: impl FnOnce(&Tag) -> R) -> Res<R> {
        match self {
            Self::Storage(id) => Ok(src.shared.script.look_at_storage(id, f)),
            _ => self.get(src).map(|tag| f(&tag)),
        }
    }

    /// Changes what is there; `f` says how many things it changed. As with [`look`](Self::look), in place.
    pub fn alter(&self, src: &Source, f: impl FnOnce(&mut Tag) -> Res<usize>) -> Res<usize> {
        if let Self::Storage(id) = self {
            return src.shared.script.alter_storage(id, f);
        }
        let mut tag = self.get(src)?;
        let changed = f(&mut tag)?;
        if changed > 0 {
            self.set(src, &tag)?;
        }
        Ok(changed)
    }

    pub fn set(&self, src: &Source, tag: &Tag) -> Res<()> {
        match self {
            Self::Block(dim, at) => {
                let shared = src.shared.dimension(*dim);
                set_block_nbt(&shared, *at, tag);
                Ok(())
            }
            Self::Entity(b) => {
                let gone = || "! That entity is gone".to_owned();
                let tag = &super::deeds::words_of(src, tag)?;
                match b.who {
                    Who::Player => Err("! Unable to modify player data".to_owned()),
                    Who::Creature => b.home(src).mobs.set_nbt(&b.home(src), b.id, tag).then_some(()).ok_or_else(gone),
                    Who::Prop => b.home(src).props.set_nbt(&b.home(src), b.id, tag).then_some(()).ok_or_else(gone),
                    Who::Marker => src.shared.script.change_marker(b.uuid, |m| super::deeds::dress_marker(m, tag)).ok_or_else(gone),
                    Who::Thing => crate::things::set_nbt(&b.home(src), b.id, tag).then_some(()).ok_or_else(gone),
                }
            }
            Self::Storage(id) => {
                src.shared.script.store(id, tag.clone());
                Ok(())
            }
        }
    }

    fn name(&self) -> String {
        match self {
            Self::Block(_, (x, y, z)) => format!("block {x}, {y}, {z}"),
            Self::Entity(b) => b.name.clone(),
            Self::Storage(id) => format!("storage {id}"),
        }
    }
}

/// The NBT of what a block holds, if it holds anything.
pub fn block_nbt(shared: &crate::state::Shared, at: Cell) -> Option<Tag> {
    let name = |p: Cell| shared.world.block_at(p.0, p.1, p.2).map(|s| shared.world.blocks().name_of(s));
    crate::blockuse::settle(shared, at);
    let int = |t: &Tag, k: &str| t.get(k).and_then(Tag::as_int);
    let tag = shared.world.entities().to_game((at.0 >> 4, at.2 >> 4), &name).into_iter().find(|t| int(t, "x") == Some(at.0) && int(t, "y") == Some(at.1) && int(t, "z") == Some(at.2)).or_else(|| shared.world.generated_cage(at)).or_else(|| bare(at, name(at)?))?;
    Some(without_ours(tag))
}

/// What a block that has had nothing done to it keeps: a new spawner its paces, others their kind and place.
fn bare(at: Cell, name: &str) -> Option<Tag> {
    let mut tag = vec![("id".to_owned(), Tag::String(format!("minecraft:{}", crate::blockentity::id_of(name)?.trim_start_matches("minecraft:"))))];
    tag.extend([("x", at.0), ("y", at.1), ("z", at.2)].map(|(k, v)| (k.to_owned(), Tag::Int(v))));
    if name == "spawner" {
        tag.extend([("Delay", 20), ("MinSpawnDelay", 200), ("MaxSpawnDelay", 800), ("SpawnCount", 4), ("MaxNearbyEntities", 6), ("RequiredPlayerRange", 16), ("SpawnRange", 4)].map(|(k, v)| (k.to_owned(), Tag::Short(v))));
        tag.push(("SpawnPotentials".to_owned(), Tag::List(Vec::new())));
    }
    Some(Tag::Compound(tag))
}

/// The same for every block of a box that has any.
pub fn blocks_nbt(shared: &crate::state::Shared, lo: Cell, hi: Cell) -> std::collections::HashMap<Cell, Tag> {
    let mut out = std::collections::HashMap::new();
    for c in super::land::cells(lo, hi) {
        let known = shared.world.block_at(c.0, c.1, c.2).is_some_and(|s| crate::blockentity::kind_of(shared.world.blocks().name_of(s)).is_some());
        if known {
            crate::blockuse::settle(shared, c);
            out.extend(shared.world.generated_cage(c).map(|tag| (c, without_ours(tag))));
        }
    }
    let name = |p: Cell| shared.world.block_at(p.0, p.1, p.2).map(|s| shared.world.blocks().name_of(s));
    for chunk in (lo.0 >> 4..=hi.0 >> 4).flat_map(|x| (lo.2 >> 4..=hi.2 >> 4).map(move |z| (x, z))) {
        for tag in shared.world.entities().to_game(chunk, &name) {
            let int = |k: &str| tag.get(k).and_then(Tag::as_int);
            let (Some(x), Some(y), Some(z)) = (int("x"), int("y"), int("z")) else { continue };
            if (lo.0..=hi.0).contains(&x) && (lo.1..=hi.1).contains(&y) && (lo.2..=hi.2).contains(&z) {
                out.insert((x, y, z), without_ours(tag));
            }
        }
    }
    out
}

/// What a block holds without the notes only Titan's own saves have.
fn without_ours(mut tag: Tag) -> Tag {
    if let Tag::Compound(f) = &mut tag {
        f.retain(|(k, _)| k != "keepPacked");
        for (_, v) in f.iter_mut().filter(|(k, _)| k == "item" || k == "RecordItem") {
            if let Tag::Compound(i) = v {
                i.retain(|(k, _)| k != "titan_stack");
            }
        }
        for (_, v) in f.iter_mut().filter(|(k, _)| k == "Items") {
            if let Tag::List(items) = v {
                items.retain(|i| !matches!(i.get("id"), Some(Tag::String(id)) if id.as_str() == "minecraft:air"));
                for i in items {
                    if let Tag::Compound(i) = i {
                        i.retain(|(k, _)| k != "titan_stack");
                    }
                }
            }
        }
    }
    tag
}

/// Gives a block's own data what this says, and shows it.
pub fn set_block_nbt(shared: &crate::state::Shared, at: Cell, tag: &Tag) {
    let mut whole = tag.clone();
    if let Tag::Compound(f) = &mut whole {
        for (k, v) in [("x", at.0), ("y", at.1), ("z", at.2)] {
            snbt::put(f, k, Tag::Int(v));
        }
        // What kind it is goes by the block, not by what is said.
        let named = || shared.world.block_at(at.0, at.1, at.2).and_then(|s| crate::blockentity::id_of(shared.world.blocks().name_of(s))).map(|id| Tag::String(format!("minecraft:{id}")));
        if let Some(id) = block_nbt(shared, at).and_then(|t| t.get("id").cloned()).or_else(named) {
            snbt::put(f, "id", id);
        }
    }
    let kept = shared.world.entities();
    kept.forget_data(at);
    kept.take_in_from_game(std::slice::from_ref(&whole));
    // A container told to hold a table's loot gets it now rather than when it is opened.
    if let Some(Tag::String(table)) = tag.get("LootTable") {
        let name = shared.world.block_at(at.0, at.1, at.2).map_or("", |s| shared.world.blocks().name_of(s));
        let slots = crate::container::slots_of(name);
        let seed = tag.get("LootTableSeed").and_then(|t| if let Tag::Long(n) = t { Some(*n) } else { t.as_int().map(i64::from) }).filter(|s| *s != 0).map_or_else(|| (shared.drops.roll() * u64::MAX as f64) as u64, |s| s as u64);
        if let Some(slots) = slots {
            kept.set_chest(at, super::loot::chest(shared, table, seed, at, slots));
        }
    }
    kept.touch(at);
    crate::mapmaker::follow(shared, at);
    super::blocks::show(shared, at);
    shared.redstone.changed(at);
}

/// `/data <get|merge|modify|remove>`.
pub fn command(src: &Source, r: &mut Reader<'_>) -> Res<(i32, String)> {
    let what = word(r, "get, merge, modify or remove")?;
    let kind = word(r, "block, entity or storage")?;
    let at = Place::read(src, kind, r)?;
    match what {
        "get" => {
            if done(r) {
                return at.look(src, |data| (1, format!("{} has the following data: {}", at.name(), print(data))));
            }
            let path = Path::read(r)?;
            let found: Vec<Tag> = at.look(src, |data| path.get(data))?;
            let [tag] = &found[..] else {
                return Err(if found.is_empty() { "! No elements were found at that path".to_owned() } else { "! That path leads to more than one thing; this takes one".to_owned() });
            };
            if done(r) {
                let value = match tag {
                    Tag::String(s) => s.encode_utf16().count() as i32,
                    Tag::Compound(f) => f.len() as i32,
                    Tag::List(_) | Tag::ByteArray(_) | Tag::IntArray(_) | Tag::LongArray(_) => entries(tag).len() as i32,
                    n => snbt::number(n).unwrap_or(0.0).floor() as i32,
                };
                return Ok((value, format!("{} has the following data: {}", at.name(), print(tag))));
            }
            let scale: f64 = number(r, "The scale")?;
            let n = snbt::number(tag).ok_or("! Only a number can be scaled")?;
            let value = (n * scale).floor() as i32;
            Ok((value, format!("The value at that path of {}, times {scale}, is {value}", at.name())))
        }
        "merge" => {
            let new = r.tag()?;
            super::end(r)?;
            if !matches!(new, Tag::Compound(_)) {
                return Err("! That is not a compound ({...})".to_owned());
            }
            let old = at.get(src)?;
            let mut data = old.clone();
            snbt::merge(&mut data, &new);
            if data == old {
                return Err("! Nothing changed: it has those values already".to_owned());
            }
            at.set(src, &data)?;
            Ok((1, format!("Modified {}'s data", at.name())))
        }
        "remove" => {
            let path = Path::read(r)?;
            let gone = at.alter(src, |data| Ok(path.remove(data)))?;
            if gone == 0 {
                return Err("! Nothing changed: there is nothing at that path".to_owned());
            }
            Ok((gone as i32, format!("Modified {}'s data", at.name())))
        }
        "modify" => {
            let path = Path::read(r)?;
            let how = word(r, "set, merge, append, prepend or insert")?;
            let index: i32 = match how {
                "insert" => number(r, "The place to insert at")?,
                "prepend" => 0,
                _ => -1,
            };
            let values = values(src, r)?;
            let changed = at.alter(src, |data| Ok(match how {
                "set" => path.set(data, values.last().ok_or("! There is nothing to set it to")?),
                "merge" => {
                    let mut all = Tag::Compound(Vec::new());
                    for v in &values {
                        if !matches!(v, Tag::Compound(_)) {
                            return Err(format!("! Only compounds can be merged, not {}", print(v)));
                        }
                        snbt::merge(&mut all, v);
                    }
                    path.edit(data, Some(&Tag::Compound(Vec::new())), &mut |tag| {
                        let before = tag.clone();
                        snbt::merge(tag, &all);
                        *tag != before
                    })
                }
                "append" | "prepend" | "insert" => {
                    let mut wrong = None;
                    let n = path.edit(data, Some(&Tag::List(Vec::new())), &mut |tag| {
                        if !matches!(tag, Tag::List(_) | Tag::ByteArray(_) | Tag::IntArray(_) | Tag::LongArray(_)) {
                            wrong = Some(format!("! That is no list: {}", print(tag)));
                            return false;
                        }
                        let mut all = snbt::take_entries(tag);
                        let at = if index < 0 { all.len() as i64 + i64::from(index) + 1 } else { i64::from(index) };
                        let Some(at) = usize::try_from(at).ok().filter(|i| *i <= all.len()) else {
                            wrong = Some(format!("! There is no place {index} in a list of {}", all.len()));
                            snbt::rebuild(tag, all);
                            return false;
                        };
                        all.splice(at..at, values.iter().cloned());
                        snbt::rebuild(tag, all);
                        !values.is_empty()
                    });
                    if let Some(wrong) = wrong {
                        return Err(wrong);
                    }
                    n
                }
                other => return Err(format!("! {other}? Use set, merge, append, prepend or insert")),
            }))?;
            if changed == 0 {
                return Err("! Nothing changed: it has those values already".to_owned());
            }
            Ok((changed as i32, format!("Modified {}'s data", at.name())))
        }
        other => Err(format!("! {other}? Use get, merge, modify or remove")),
    }
}

/// What to change it with: `value <nbt>`, `from <where> [path]` or `string <where> [path] [start] [end]`.
fn values(src: &Source, r: &mut Reader<'_>) -> Res<Vec<Tag>> {
    let how = word(r, "value, from or string")?;
    if how == "value" {
        let tag = r.tag()?;
        super::end(r)?;
        return Ok(vec![tag]);
    }
    // A number worked out as loot tables work theirs out: kept as an int, or a float.
    if how == "compute" {
        let (value, whole, _) = super::deeds::computed(src, r)?;
        super::end(r)?;
        return Ok(vec![if whole { Tag::Int(value as i32) } else { Tag::Float(value as f32) }]);
    }
    if !matches!(how, "from" | "string") {
        return Err(format!("! {how}? Use value, from, string or compute"));
    }
    let kind = word(r, "block, entity or storage")?;
    let from = Place::read(src, kind, r)?;
    let found = if done(r) { vec![from.get(src)?] } else {
        let path = Path::read(r)?;
        let found: Vec<Tag> = from.look(src, |tag| path.get(tag))?;
        if found.is_empty() {
            return Err("! No elements were found at that path".to_owned());
        }
        found
    };
    if how == "from" {
        super::end(r)?;
        return Ok(found);
    }
    let start: i32 = super::maybe(r, "The start", 0)?;
    let stop: Option<i32> = if done(r) { None } else { Some(number(r, "The end")?) };
    found
        .iter()
        .map(|t| {
            if matches!(t, Tag::Compound(_) | Tag::List(_)) {
                return Err(format!("! That is not text or a number: {}", print(t)));
            }
            let text: Vec<char> = snbt::bare(t).chars().collect();
            let at = |i: i32| if i < 0 { place(i, text.len()) } else { usize::try_from(i).ok().filter(|i| *i <= text.len()) };
            let (a, b) = (at(start), stop.map_or(Some(text.len()), at));
            match (a, b) {
                (Some(a), Some(b)) if a <= b => Ok(Tag::String(text[a..b].iter().collect())),
                _ => Err(format!("! There is no text from {start} to {}", stop.map_or("the end".to_owned(), |s| s.to_string()))),
            }
        })
        .collect()
}

/// Whether a word names one of the places with NBT.
pub fn next_place(src: &Source, r: &mut Reader<'_>) -> Res<Option<Place>> {
    for kind in ["block", "entity", "storage"] {
        if take(r, kind) {
            return Place::read(src, kind, r).map(Some);
        }
    }
    Ok(None)
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_players_ender_chest_shows_under_ender_items() {
        let shared = crate::script::tests::flat(None);
        let amy = crate::script::tests::player(&shared, "Amy", (0.5, -60.0, 0.5));
        let key = amy.to_string();
        let mut all = shared.world.entities().ender(&key);
        all[3] = crate::drops::stack_of(crate::drops::item_named("stone").unwrap(), 4);
        // An air stack left in a slot must not appear as an item in the ender chest.
        all[4] = crate::drops::stack_of(0, 1);
        shared.world.entities().set_ender(&key, all);
        let say = |line: &str| crate::script::tests::say(&shared, line);
        assert_eq!(say("data get entity Amy EnderItems"), Ok(1));
        assert_eq!(say("data get entity Amy EnderItems[0].count"), Ok(4));
    }
}
