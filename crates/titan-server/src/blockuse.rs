//! Blocks a player puts things in by hand, with no window: food on a campfire, a record
//! in a jukebox, a stack in a decorated pot. And what those do by themselves: food cooks,
//! records play (and are changed for the next one in a chest standing on the jukebox).

use titan_protocol::packets::play::{BlockEvent, LevelEvent, SetPlayerInventory, Sound, sound_source};

use crate::blockentity::{EMPTY, Jukebox};
use crate::container::item_of;
use crate::menu::Stack;
use crate::nbt::Tag;
use crate::players::{PlayerSlot, frame};
use crate::state::Shared;

type Pos = (i32, i32, i32);

fn sound(shared: &Shared, name: &str, at: Pos, volume: f32, pitch: f32) {
    if let Some(sound) = crate::sounds::id(name) {
        let pos = (f64::from(at.0) + 0.5, f64::from(at.1) + 0.5, f64::from(at.2) + 0.5);
        shared.players.broadcast_near(frame(&Sound { sound, source: sound_source::BLOCKS, pos, volume, pitch }), at.0, at.2);
    }
}

fn event(shared: &Shared, event: i32, pos: Pos, data: i32) {
    shared.players.broadcast_near(frame(&LevelEvent { event, pos, data }), pos.0, pos.2);
}

fn name_at(shared: &Shared, at: Pos) -> &'static str {
    shared.world.block_at_resident(at.0, at.1, at.2).map_or("air", |s| shared.world.blocks().name_of(s))
}

fn set(shared: &Shared, at: Pos, changes: &[(&str, &str)]) {
    if let Some(state) = shared.world.block_at_resident(at.0, at.1, at.2) {
        let new = shared.world.blocks().changed(state, changes);
        if new != state {
            let _ = shared.edit_block(at, new);
        }
    }
}

/// Takes one of what is in hand (creative keeps it), and returns it.
fn spend_one(shared: &Shared, slot: &PlayerSlot<'_>) -> Stack {
    let one = Stack { count: 1, ..slot.held_stack() };
    if slot.spends() {
        let stack = slot.use_one(slot.selected_hotbar()).unwrap_or_else(|| EMPTY.to_vec());
        shared.players.send_to(slot.entity_id(), frame(&SetPlayerInventory { slot: crate::players::shown_slot(slot.selected_hotbar()), stack }));
    }
    one
}

/// Uses what is in hand (or nothing) on a campfire, jukebox or decorated pot.
/// False if it is none of those, or it has no use for that.
pub fn used(shared: &Shared, slot: &PlayerSlot<'_>, at: Pos, name: &str) -> bool {
    match name {
        "campfire" | "soul_campfire" => campfire_used(shared, slot, at),
        "jukebox" => jukebox_used(shared, slot, at),
        "decorated_pot" => {
            pot_used(shared, slot, at);
            true
        }
        "sweet_berry_bush" | "cave_vines" | "cave_vines_plant" => picked(shared, slot, at, name),
        "dragon_egg" => {
            hop(shared, at);
            true
        }
        // A light block, seen by whoever holds one, is a step brighter with each click of an operator in creative.
        "light" => {
            let blocks = shared.world.blocks();
            if crate::script::blocks::may(slot)
                && slot.reaches(at)
                && let Some(level) = shared.world.block_at_resident(at.0, at.1, at.2).and_then(|s| blocks.property(s, "level")?.parse::<u8>().ok())
            {
                set(shared, at, &[("level", &((level + 1) % 16).to_string())]);
            }
            true
        }
        _ => false,
    }
}

/// Picks the berries off a bush or a cave vine, which stays to grow more.
fn picked(shared: &Shared, slot: &PlayerSlot<'_>, at: Pos, name: &str) -> bool {
    let blocks = shared.world.blocks();
    let Some(state) = shared.world.block_at_resident(at.0, at.1, at.2) else { return false };
    let bush = name == "sweet_berry_bush";
    let (table, left, noise) = if bush {
        let age = blocks.property(state, "age").and_then(|a| a.parse::<u8>().ok()).unwrap_or(0);
        // (Bone meal on a bush that is not full grown grows it instead.)
        if age < 2 || age < 3 && slot.held_item().and_then(crate::drops::item_name) == Some("bone_meal") {
            return false;
        }
        ("harvest/sweet_berry_bush", ("age", "1"), "block.sweet_berry_bush.pick_berries")
    } else {
        if blocks.property(state, "berries") != Some("true") {
            return false;
        }
        ("harvest/cave_vine", ("berries", "false"), "block.cave_vines.pick_berries")
    };
    let middle = (f64::from(at.0) + 0.5, f64::from(at.1) + 0.5, f64::from(at.2) + 0.5);
    let berries = crate::script::loot::harvest(shared, table, at, state);
    if crate::happen::tell(crate::happen::Of::Harvest, || about![slot.uuid(), at.0, at.1, at.2, crate::java::looks::item(berries.first().map_or(&[0], |s| s.as_slice()))]).no() {
        return true;
    }
    for stack in berries {
        shared.drops.spawn(&shared.players, shared.next_entity_id(), middle, stack);
    }
    sound(shared, noise, at, 1.0, 0.8 + crate::enchant::chance(400) as f32 / 1000.0);
    set(shared, at, &[left]);
    true
}

/// A dragon egg that is touched is somewhere else nearby (`DragonEggBlock.teleport`).
pub fn hop(shared: &Shared, at: Pos) {
    let blocks = shared.world.blocks();
    let Some(state) = shared.world.block_at_resident(at.0, at.1, at.2).filter(|s| blocks.name_of(*s) == "dragon_egg") else { return };
    let (low, high) = shared.limits();
    let dice = |n: u32| crate::enchant::chance(n) as i32 - crate::enchant::chance(n) as i32;
    for _ in 0..1000 {
        let to = (at.0 + dice(16), at.1 + dice(8), at.2 + dice(16));
        let air = |p: Pos| shared.world.block_at_resident(p.0, p.1, p.2).is_some_and(|s| blocks.is_air(s));
        let inside = shared.border.inside_by((f64::from(to.0) + 0.5, f64::from(to.2) + 0.5), shared.world_ticks()) >= 0.0;
        if !air(to) || air((to.0, to.1 - 1, to.2)) || shared.world.block_at_resident(to.0, to.1 - 1, to.2).is_none() || !inside || !(low..=high).contains(&to.1) {
            continue;
        }
        // (The game shows a trail between the two, told by how far apart they are.)
        let apart = ((to.0 - at.0 + 16) & 0xff) << 16 | ((to.1 - at.1 + 8) & 0xff) << 8 | ((to.2 - at.2 + 16) & 0xff);
        event(shared, 2015, at, apart);
        let _ = shared.edit_block(to, state);
        let _ = shared.edit_block(at, 0);
        return;
    }
}

/// What an item keeps for the block it becomes, as the game would save it with the block
/// (`BlockEntity.applyImplicitComponents`).
pub fn data_of_item(block: &str, stack: &Stack) -> Vec<(String, Tag)> {
    let parts = crate::components::to_nbt(&stack.data);
    let part = |name: &str| parts.iter().find(|(k, _)| k.trim_start_matches("minecraft:") == name).map(|(_, v)| v.clone());
    let pairs: &[(&str, &str)] = match block {
        n if n.ends_with("_banner") => &[("banner_patterns", "patterns"), ("custom_name", "CustomName")],
        "decorated_pot" => &[("pot_decorations", "sherds")],
        n if n.ends_with("_head") || n.ends_with("_skull") => &[("profile", "profile"), ("note_block_sound", "note_block_sound"), ("custom_name", "custom_name")],
        n if crate::container::box_of(n).is_some() || crate::container::is_chest(n) || crate::container::furnace_kind(n).is_some() => &[("custom_name", "CustomName"), ("lock", "lock")],
        "beacon" => &[("custom_name", "CustomName"), ("lock", "lock")],
        "enchanting_table" => &[("custom_name", "CustomName")],
        _ => &[],
    };
    let mut out: Vec<(String, Tag)> = pairs.iter().filter_map(|(from, to)| Some(((*to).to_owned(), part(from)?))).collect();
    // The rest is kept as it is (what kind of banner an ominous one is).
    if !pairs.is_empty() {
        let rest: Vec<(String, Tag)> = parts.iter().filter(|(k, _)| {
            let k = k.trim_start_matches("minecraft:");
            !k.starts_with('!') && !pairs.iter().any(|p| p.0 == k) && !matches!(k, "container" | "block_entity_data" | "block_state")
        }).cloned().collect();
        if !rest.is_empty() {
            out.push(("components".to_owned(), Tag::Compound(rest)));
        }
    }
    // What it holds: a pot one stack, a campfire up to four pieces of food.
    let held: Vec<(i32, Tag)> = part("container").map(|c| crate::script::snbt::entries(&c)).unwrap_or_default().into_iter().filter_map(|e| Some((e.get("slot").and_then(Tag::as_int)?, e.get("item")?.clone()))).collect();
    match block {
        "decorated_pot" => out.extend(held.into_iter().next().map(|(_, item)| ("item".to_owned(), item))),
        "campfire" | "soul_campfire" if !held.is_empty() => out.push((
            "Items".to_owned(),
            Tag::List(held.into_iter().map(|(slot, item)| {
                let mut item = if let Tag::Compound(f) = item { f } else { Vec::new() };
                item.push(("Slot".to_owned(), Tag::Byte(slot as i8)));
                Tag::Compound(item)
            }).collect()),
        )),
        _ => {}
    }
    out
}

/// Makes sure a pot, banner or jukebox the land came with keeps what it was generated
/// with (or nothing), before something is done to it.
pub fn settle(shared: &Shared, at: Pos) {
    let kept = shared.world.entities();
    let Some(state) = shared.world.block_at(at.0, at.1, at.2) else { return };
    let name = shared.world.blocks().name_of(state);
    if !(matches!(name, "decorated_pot" | "jukebox") || name.ends_with("_banner")) || kept.shown(at).is_some() || kept.jukebox(at).is_some() {
        return;
    }
    kept.put(at, name, shared.world.generated_look(at).unwrap_or_default());
    if name == "decorated_pot"
        && let Some(loot) = shared.world.generated_loot(shared, at, 1)
    {
        kept.set_chest(at, loot);
    }
}

// Campfires.

fn campfire_used(shared: &Shared, slot: &PlayerSlot<'_>, at: Pos) -> bool {
    let held = slot.held_stack();
    if held.is_empty() {
        return false;
    }
    if let Some(recipe) = crate::crafting::table().cook(held.item, 3).cloned() {
        let fire = shared.world.entities().campfire(at).unwrap_or_default();
        // (A full one still takes the click: `CampfireBlock.useItemOn` consumes it.)
        if fire.items.iter().any(|s| item_of(s).is_none()) {
            let one = spend_one(shared, slot);
            shared.world.entities().lay_on_campfire(at, one.to_raw(), recipe.cook_ticks() as i32);
            shared.statistics.one(slot.uuid(), "interact_with_campfire");
            crate::script::blocks::show(shared, at);
        }
        return true;
    }
    let lit = shared.world.block_at(at.0, at.1, at.2).and_then(|s| shared.world.blocks().property(s, "lit")) == Some("true");
    if lit && crate::drops::item_name(held.item).is_some_and(|n| n.ends_with("_shovel")) {
        event(shared, 1009, at, 0);
        set(shared, at, &[("lit", "false")]);
        if slot.spends() {
            crate::building::wear_held_tool(shared, slot, |_| 1);
        }
        return true;
    }
    false
}

/// Cooks what lies on the campfires for a tick, and drops what is done.
pub fn tick_campfires(shared: &Shared) {
    let blocks = shared.world.blocks();
    let done = shared.world.entities().tick_campfires(|p| {
        let state = shared.world.block_at_resident(p.0, p.1, p.2)?;
        Some(blocks.property(state, "lit") == Some("true"))
    });
    for (at, raw, stack) in done {
        let stack = match crate::happen::tell(crate::happen::Of::CampfireCook, || about![shared.dim, at.0, at.1, at.2, crate::java::looks::item(&raw), crate::java::looks::item(&stack)]) {
            crate::happen::Answer::Yes => stack,
            // (Not to be: it lies there and cooks again.)
            crate::happen::Answer::No => {
                let table = crate::crafting::table();
                let recipe = crate::container::item_of(&raw).and_then(|i| table.cook(i, 3));
                let ticks = recipe.map_or(600, |r| if let crate::crafting::Kind::Cook { ticks, .. } = r.kind { ticks } else { 600 });
                shared.world.entities().lay_on_campfire(at, raw, ticks as i32);
                continue;
            }
            crate::happen::Answer::Instead(other) => crate::java::looks::stack_of(&other),
        };
        let spot = || 0.125 + shared.drops.roll() * 0.75;
        let pos = (f64::from(at.0) + spot(), f64::from(at.1) + spot(), f64::from(at.2) + spot());
        shared.drops.spawn(&shared.players, shared.next_entity_id(), pos, stack);
        crate::script::blocks::show(shared, at);
    }
}

// Decorated pots.

fn pot_used(shared: &Shared, slot: &PlayerSlot<'_>, at: Pos) {
    settle(shared, at);
    let kept = shared.world.entities();
    let inside = kept.chest(at).and_then(|s| s.first().map(|s| Stack::from_raw(s))).unwrap_or(Stack::EMPTY);
    let held = slot.held_stack();
    let most = if inside.is_empty() { held.max() } else { inside.max() };
    // (In one go: two players may be at one pot.)
    let fits = !held.is_empty() && (inside.is_empty() || inside.same(&held) && inside.count < most) && {
        let was = inside.to_raw();
        kept.change_place(at, 0, |there| (Stack::from_raw(there) == inside || *there == was).then(|| Stack { count: inside.count.max(0) + 1, ..held.clone() }.to_raw()))
    };
    if fits {
        spend_one(shared, slot);
        sound(shared, "block.decorated_pot.insert", at, 1.0, 0.7 + 0.5 * (inside.count.max(0) + 1) as f32 / most as f32);
        crate::particles::show(shared, "dust_plume", (f64::from(at.0) + 0.5, f64::from(at.1) + 1.2, f64::from(at.2) + 0.5), (0.0, 0.0, 0.0), 0.0, 7);
        shared.redstone.changed(at);
    } else {
        sound(shared, "block.decorated_pot.insert_fail", at, 1.0, 1.0);
    }
    // It wobbles, one way if it took the thing and another if not.
    if let Some(block) = shared.world.block_at(at.0, at.1, at.2).and_then(crate::statistics::block_id) {
        shared.players.broadcast_near(frame(&BlockEvent { pos: at, action: 1, param: u8::from(!fits), block }), at.0, at.2);
    }
}

/// Whether what hits a pot shatters it into its sherds: a tool, but not one with silk touch.
pub fn shatters(tool: &Stack) -> bool {
    let is_tool = crate::drops::item_name(tool.item).is_some_and(|n| ["_sword", "_axe", "_pickaxe", "_shovel", "_hoe"].iter().any(|t| n.ends_with(t)) || matches!(n, "trident" | "mace"));
    !tool.is_empty() && is_tool && crate::enchant::level(tool, "silk_touch") == 0
}

// Jukeboxes.

/// A song: its number, how many ticks it lasts and what a comparator reads while its record is in.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Song {
    pub id: i32,
    ticks: i64,
    pub signal: u8,
}

const SONGS: [(&str, i64, u8); 23] = [
    ("11", 1420, 11), ("13", 3560, 1), ("5", 3560, 15), ("blocks", 6900, 3), ("bounce", 4680, 8), ("cat", 3700, 2), ("chirp", 3700, 4), ("creator", 3520, 12),
    ("creator_music_box", 1460, 11), ("far", 3480, 5), ("flurry", 3080, 7), ("lava_chicken", 2680, 9), ("mall", 3940, 6), ("mellohi", 1920, 7), ("otherside", 3900, 14),
    ("pigstep", 2980, 13), ("precipice", 5980, 13), ("relic", 4360, 14), ("stal", 3000, 8), ("strad", 3760, 9), ("tears", 3500, 10), ("wait", 4760, 12), ("ward", 5020, 10),
];

/// The song an item plays: what its data says (a pack's own record), else what kind of disc it is.
pub fn song_of(stack: &Stack) -> Option<Song> {
    if stack.is_empty() {
        return None;
    }
    let said = if stack.data.len() > 2 { crate::components::to_nbt(&stack.data).into_iter().find(|(k, _)| k.trim_start_matches("minecraft:") == "jukebox_playable").and_then(|(_, v)| v.as_str().map(str::to_owned)) } else { None };
    let name = match &said {
        Some(name) => name.trim_start_matches("minecraft:"),
        None => crate::drops::item_name(stack.item)?.strip_prefix("music_disc_")?,
    };
    let id = crate::config_data::registry_entry_id("jukebox_song", name)?;
    // A pack's songs, and those of the game it changes, come first.
    let own = crate::extras::of("jukebox_song").find(|(n, _)| n.trim_start_matches("minecraft:") == name).map(|(_, song)| ((song["length_in_seconds"].as_f64().unwrap_or(0.0) * 20.0).ceil() as i64, song["comparator_output"].as_u64().unwrap_or(0).min(15) as u8));
    let (ticks, signal) = own.or_else(|| SONGS.iter().find(|s| s.0 == name).map(|s| (s.1, s.2)))?;
    Some(Song { id, ticks, signal })
}

fn record(shared: &Shared, at: Pos) -> Stack {
    shared.world.entities().chest(at).and_then(|s| s.first().map(|s| Stack::from_raw(s))).unwrap_or(Stack::EMPTY)
}

/// What a comparator reads from the jukebox at a place.
pub fn jukebox_signal(shared: &Shared, at: Pos) -> u8 {
    song_of(&record(shared, at)).map_or(0, |s| s.signal)
}

/// Whether the jukebox at a place is playing (it gives redstone power while it does).
pub fn playing(shared: &Shared, at: Pos) -> bool {
    shared.world.entities().jukebox(at).is_some_and(|j| j.since.is_some())
}

/// Whether a jukebox plays what is in the chest on top of it, one record after another: a single
/// chest, of any kind (`JukeboxBlockEntity.isInPlaylistMode`).
pub fn playlist(shared: &Shared, at: Pos) -> bool {
    let above = (at.0, at.1 + 1, at.2);
    let Some(state) = shared.world.block_at_resident(above.0, above.1, above.2) else { return false };
    crate::container::is_chest(shared.world.blocks().name_of(state)) && shared.world.blocks().property(state, "type") == Some("single")
}

/// Puts a record in a jukebox (or takes it out, `EMPTY`): it starts to play, or stops (`setTheItem`).
pub fn put_record(shared: &Shared, at: Pos, stack: Stack) {
    let kept = shared.world.entities();
    let now = kept.jukebox(at).unwrap_or_default();
    kept.create_box(at, 1);
    kept.set_chest(at, vec![stack.to_raw()]);
    set(shared, at, &[("has_record", if stack.is_empty() { "false" } else { "true" })]);
    let song = song_of(&stack);
    kept.set_jukebox(at, Jukebox { since: song.map(|_| 0), ..now }, true);
    match song {
        Some(song) => {
            crate::vibrations::at_block(shared, "jukebox_play", at, crate::vibrations::Who::Nobody);
            event(shared, 1010, at, song.id);
        }
        None if now.since.is_some() => {
            crate::vibrations::at_block(shared, "jukebox_stop_play", at, crate::vibrations::Who::Nobody);
            event(shared, 1011, at, 0);
        }
        None => {}
    }
    shared.redstone.changed(at);
}

fn jukebox_used(shared: &Shared, slot: &PlayerSlot<'_>, at: Pos) -> bool {
    settle(shared, at);
    if !record(shared, at).is_empty() {
        pop_record(shared, at);
        return true;
    }
    if song_of(&slot.held_stack()).is_none() {
        return false;
    }
    put_record(shared, at, spend_one(shared, slot));
    shared.statistics.one(slot.uuid(), "play_record");
    true
}

/// The record comes out of the top of a jukebox (over the chest, if one stands on it).
fn pop_record(shared: &Shared, at: Pos) {
    let stack = record(shared, at);
    put_record(shared, at, Stack::EMPTY);
    let aside = || (shared.drops.roll() - 0.5) * 0.7;
    let (x, y, z) = (f64::from(at.0) + 0.5, f64::from(at.1), f64::from(at.2) + 0.5);
    let pos = if playlist(shared, at) { (x, y + 2.2, z) } else { (x + aside(), y + 1.01, z + aside()) };
    shared.drops.spawn(&shared.players, shared.next_entity_id(), pos, stack.to_raw());
}

/// The next slot with a record in it after one, going round (`findNextPlaylistPosition`).
fn next_record(chest: &[Vec<u8>], after: i32) -> Option<usize> {
    let n = chest.len() as i32;
    let from = after.clamp(-1, n);
    (1..=n).map(|i| ((from + i) % n) as usize).find(|i| song_of(&Stack::from_raw(&chest[*i])).is_some())
}

/// Changes the record for the next one in the chest on top. With none there the same one plays
/// again, where there is one.
fn next_song(shared: &Shared, at: Pos) {
    let kept = shared.world.entities();
    let above = (at.0, at.1 + 1, at.2);
    shared.world.fill_store(shared, above, crate::blockentity::CHEST_SLOTS);
    let Some(mut chest) = kept.chest(above) else { return };
    let mut now = kept.jukebox(at).unwrap_or_default();
    let next = next_record(&chest, now.playlist.unwrap_or(-1));
    let was = record(shared, at);
    if now.playlist != next.map(|n| n as i32) {
        now.playlist = next.map(|n| n as i32);
        kept.set_jukebox(at, now, true);
    }
    match next {
        Some(slot) => {
            let new = Stack::from_raw(&chest[slot]);
            chest[slot] = was.to_raw();
            kept.set_chest(above, chest);
            shared.redstone.changed(above);
            put_record(shared, at, new);
        }
        None if !was.is_empty() => put_record(shared, at, was),
        None => {}
    }
}

/// A tick of every jukebox: songs go on and end, notes rise, and a chest's records are played in turn.
pub fn tick_jukeboxes(shared: &Shared) {
    let kept = shared.world.entities();
    let blocks = shared.world.blocks();
    for (at, now) in kept.all_jukeboxes() {
        let Some(state) = shared.world.block_at_resident(at.0, at.1, at.2).filter(|s| blocks.name_of(*s) == "jukebox") else { continue };
        let list = playlist(shared, at);
        if (blocks.property(state, "playlist_mode") == Some("true")) != list {
            set(shared, at, &[("playlist_mode", if list { "true" } else { "false" })]);
        }
        let Some(since) = now.since else {
            if list {
                next_song(shared, at);
            }
            continue;
        };
        let over = song_of(&record(shared, at)).is_none_or(|s| since >= s.ticks + 20);
        if over {
            kept.set_jukebox(at, Jukebox { since: None, ..now }, true);
            crate::vibrations::at_block(shared, "jukebox_stop_play", at, crate::vibrations::Who::Nobody);
            event(shared, 1011, at, 0);
            shared.redstone.changed(at);
            if list {
                next_song(shared, at);
            }
            continue;
        }
        if since % 20 == 0
            && let Some(note) = crate::particles::id("note")
        {
            let y = if list { 2.2 } else { 1.2 };
            let color = (shared.drops.roll() * 4.0).floor() as f32 / 24.0;
            crate::particles::show_with(shared, note, Vec::new(), (f64::from(at.0) + 0.5, f64::from(at.1) + y, f64::from(at.2) + 0.5), (color, 0.0, 0.0), 1.0, 0);
        }
        kept.set_jukebox(at, Jukebox { since: Some(since + 1), ..now }, false);
    }
}

/// Whether a hopper, dropper or the like may put this in the block at a place (`canPlaceItem`),
/// besides there being room.
pub fn takes(shared: &Shared, at: Pos, stack: &[u8]) -> bool {
    name_at(shared, at) != "jukebox" || record(shared, at).is_empty() && song_of(&Stack::from_raw(stack)).is_some()
}

/// Something put a thing in or took it out of the store at a place, other than by hand: keeps
/// `slots`, and a jukebox starts or stops.
pub fn store_changed(shared: &Shared, at: Pos, mut slots: Vec<Vec<u8>>) {
    if slots.len() == 1 && name_at(shared, at) == "jukebox" {
        return put_record(shared, at, Stack::from_raw(&slots.remove(0)));
    }
    let name = name_at(shared, at);
    if name == "chiseled_bookshelf" {
        let was = shared.world.entities().chest(at).unwrap_or_default();
        for (i, book) in slots.iter().enumerate().filter(|(i, book)| was.get(*i) != Some(book)) {
            crate::books::put_on_bookshelf(shared, at, i, &Stack::from_raw(book));
        }
        return;
    }
    shared.world.entities().set_chest(at, slots);
    if crate::books::is_shelf(name) {
        crate::script::blocks::show(shared, at);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(name: &str) -> i32 {
        crate::drops::item_named(name).unwrap()
    }

    fn shared() -> std::sync::Arc<Shared> {
        let config = crate::config::Config { world_dir: std::path::PathBuf::new(), world_type: "flat".to_owned(), online_mode: false, ..Default::default() };
        std::sync::Arc::new(Shared::new(config, Default::default()).unwrap())
    }

    fn put(shared: &Shared, at: Pos, spec: &str) {
        let state = shared.world.blocks().parse_state(spec).unwrap();
        shared.edit_block(at, state).unwrap();
        crate::building::furnish(shared, at, state);
    }

    fn state(shared: &Shared, at: Pos, key: &str) -> Option<&'static str> {
        shared.world.blocks().property(shared.world.block_at(at.0, at.1, at.2).unwrap(), key)
    }

    #[test]
    fn food_cooks_on_a_lit_campfire_and_cools_on_one_that_is_out() {
        let shared = shared();
        let at = (1, -60, 1);
        put(&shared, at, "campfire[lit=true]");
        let kept = shared.world.entities();
        let recipe = crate::crafting::table().cook(item("beef"), 3).cloned().unwrap();
        assert_eq!(recipe.cook_ticks(), 600);
        assert!(kept.lay_on_campfire(at, crate::drops::stack_of(item("beef"), 1), 600));
        for _ in 0..599 {
            tick_campfires(&shared);
        }
        assert_eq!(kept.campfire(at).unwrap().cooked[0], 599);
        set(&shared, at, &[("lit", "false")]);
        tick_campfires(&shared);
        assert_eq!(kept.campfire(at).unwrap().cooked[0], 597);
        set(&shared, at, &[("lit", "true")]);
        let done: Vec<_> = (0..3).flat_map(|_| kept.tick_campfires(|_| Some(true))).collect();
        assert_eq!(done, vec![(at, crate::drops::stack_of(item("beef"), 1), crate::drops::stack_of(item("cooked_beef"), 1))]);
        assert!(kept.campfire(at).unwrap().items.iter().all(|s| item_of(s).is_none()));
        // Four pieces and no more.
        for i in 0..5 {
            assert_eq!(kept.lay_on_campfire(at, crate::drops::stack_of(item("beef"), 1), 600), i < 4);
        }
        assert_eq!(kept.contents(at).unwrap().len(), 4);
    }

    #[test]
    fn food_goes_on_a_campfire_only_while_a_slot_is_free() {
        let shared = shared();
        let at = (1, -60, 1);
        put(&shared, at, "campfire[lit=true]");
        let slot = shared.players.reserve(uuid::Uuid::from_u128(9), "Cook", 0).unwrap();
        slot.record_stack(36, &crate::drops::stack_of(item("beef"), 4));
        let kept = shared.world.entities();
        for _ in 0..2 {
            assert!(kept.lay_on_campfire(at, crate::drops::stack_of(item("beef"), 1), 600));
        }
        assert!(used(&shared, &slot, at, "campfire"));
        assert_eq!(slot.held_stack().count, 3);
        assert!(used(&shared, &slot, at, "campfire"));
        assert_eq!(slot.held_stack().count, 2);
        assert!(used(&shared, &slot, at, "campfire"), "a full one takes the click, and nothing else");
        assert_eq!(slot.held_stack().count, 2);
        std::mem::forget(slot);
    }

    #[test]
    fn every_disc_has_its_song() {
        let discs: Vec<&str> = include_str!("../data/items.txt").lines().filter(|n| n.starts_with("music_disc_")).collect();
        assert!(discs.len() >= 21);
        for disc in discs {
            assert!(song_of(&Stack::new(item(disc), 1)).is_some(), "{disc}");
        }
        assert_eq!(song_of(&Stack::new(item("stone"), 1)), None);
    }

    #[test]
    fn a_jukebox_plays_its_record_to_the_end() {
        let shared = shared();
        let at = (1, -60, 1);
        put(&shared, at, "jukebox");
        put_record(&shared, at, Stack::new(item("music_disc_11"), 1));
        assert!(playing(&shared, at));
        assert_eq!((state(&shared, at, "has_record"), jukebox_signal(&shared, at)), (Some("true"), 11));
        // Nothing more goes in while one is there.
        assert!(!takes(&shared, at, &crate::drops::stack_of(item("music_disc_13"), 1)));
        for _ in 0..1440 {
            tick_jukeboxes(&shared);
        }
        assert!(playing(&shared, at));
        tick_jukeboxes(&shared);
        assert!(!playing(&shared, at), "it lasts 71 seconds and one more");
        assert_eq!((state(&shared, at, "has_record"), jukebox_signal(&shared, at)), (Some("true"), 11));
        store_changed(&shared, at, vec![EMPTY.to_vec()]);
        assert_eq!(state(&shared, at, "has_record"), Some("false"));
    }

    #[test]
    fn a_chest_on_a_jukebox_is_its_playlist() {
        let shared = shared();
        let (at, above) = ((1, -60, 1), (1, -59, 1));
        put(&shared, at, "jukebox");
        put(&shared, above, "chest");
        let mut slots = vec![EMPTY.to_vec(); 27];
        slots[3] = crate::drops::stack_of(item("music_disc_11"), 1);
        slots[7] = crate::drops::stack_of(item("music_disc_cat"), 1);
        shared.world.entities().set_chest(above, slots);
        tick_jukeboxes(&shared);
        assert_eq!(state(&shared, at, "playlist_mode"), Some("true"));
        assert_eq!(record(&shared, at).item, item("music_disc_11"));
        for _ in 0..1441 {
            tick_jukeboxes(&shared);
        }
        assert_eq!(record(&shared, at).item, item("music_disc_cat"));
        // The first went where the second was.
        assert_eq!(item_of(&shared.world.entities().chest(above).unwrap()[7]), Some(item("music_disc_11")));
        assert_eq!(shared.world.entities().jukebox(at).unwrap().playlist, Some(7));
    }

    #[test]
    fn pots_and_banners_keep_what_their_items_carry() {
        let shared = shared();
        let at = (1, -60, 1);
        let parts = crate::script::snbt::parse("{pot_decorations:{back:{id:\"minecraft:brick\"},front:{id:\"minecraft:heart_pottery_sherd\"}},container:[{slot:0,item:{id:\"minecraft:diamond\",count:3}}]}").unwrap();
        let pot = Stack { item: item("decorated_pot"), count: 1, data: crate::components::from_nbt(Some(&parts)) };
        let block = shared.world.blocks().state_of("decorated_pot").unwrap();
        shared.edit_block(at, block).unwrap();
        assert!(shared.world.entities().put(at, "decorated_pot", data_of_item("decorated_pot", &pot)));
        assert_eq!(crate::drops::count_of(&shared.world.entities().chest(at).unwrap()[0]), 3);
        // Broken by hand it is the same pot again; hit with a tool, its sherds.
        let kept = crate::script::data::block_nbt(&shared, at);
        let whole = crate::script::loot::block(&shared, at, block, Some(&Stack::EMPTY), kept.clone(), None);
        assert_eq!(whole.len(), 1);
        let same = crate::components::to_nbt(&Stack::from_raw(&whole[0]).data);
        assert!(crate::script::snbt::print(&Tag::Compound(same)).contains("heart_pottery_sherd"));
        let cracked = shared.world.blocks().changed(block, &[("cracked", "true")]);
        let sherds = crate::script::loot::block(&shared, at, cracked, Some(&Stack::EMPTY), kept, None);
        assert_eq!(sherds.iter().filter_map(|s| item_of(s)).collect::<Vec<_>>(), vec![item("brick"), item("heart_pottery_sherd")]);
        assert!(shatters(&Stack::new(item("iron_pickaxe"), 1)) && !shatters(&Stack::new(item("stick"), 1)));
    }

    #[test]
    fn they_are_kept_over_a_restart_and_in_the_games_own_files() {
        let shared = shared();
        let kept = shared.world.entities();
        let tag = |t: &str| if let Tag::Compound(f) = crate::script::snbt::parse(t).unwrap() { f } else { Vec::new() };
        kept.put((1, 5, 1), "decorated_pot", tag("{sherds:{back:{id:\"minecraft:heart_pottery_sherd\"}},item:{id:\"minecraft:stone\",count:5}}"));
        kept.put((2, 5, 1), "red_wall_banner", tag("{patterns:[{pattern:\"minecraft:creeper\",color:\"blue\"}]}"));
        kept.put((3, 5, 1), "campfire", tag("{Items:[{Slot:2b,id:\"minecraft:beef\",count:1}],CookingTimes:[I;0,0,40,0],CookingTotalTimes:[I;0,0,600,0]}"));
        kept.put((4, 5, 1), "jukebox", tag("{RecordItem:{id:\"minecraft:music_disc_cat\",count:1},ticks_since_song_started:77L}"));
        kept.put((5, 5, 1), "player_head", tag("{note_block_sound:\"minecraft:block.bell.use\"}"));
        let look = |b: &crate::blockentity::BlockEntities| {
            let slots = |p| b.chest(p).map(|c| c.iter().map(|s| (item_of(s), crate::drops::count_of(s))).collect::<Vec<_>>());
            (slots((1, 5, 1)), b.shown((1, 5, 1)), b.shown((2, 5, 1)), b.campfire((3, 5, 1)), slots((4, 5, 1)), b.jukebox((4, 5, 1)), b.shown((5, 5, 1)))
        };
        let was = look(kept);
        assert_eq!(was.0, Some(vec![(Some(item("stone")), 5)]));
        assert_eq!(was.3.as_ref().map(|f| (f.cooked[2], item_of(&f.items[2]))), Some((40, Some(item("beef")))));
        assert_eq!(was.5, Some(Jukebox { since: Some(77), playlist: None }));
        let path = std::env::temp_dir().join(format!("titan-kept-{}.json", std::process::id()));
        kept.save(&path).unwrap();
        let again = crate::blockentity::BlockEntities::load(&path);
        let _ = std::fs::remove_file(&path);
        assert_eq!(look(&again), was);
        let names = |p: Pos| Some(["decorated_pot", "red_wall_banner", "campfire", "jukebox", "player_head"][p.0 as usize - 1]);
        let game = kept.to_game((0, 0), &names);
        assert_eq!(game.len(), 5);
        let other = crate::blockentity::BlockEntities::default();
        other.take_in_from_game(&game);
        assert_eq!(look(&other), was);
    }
}
