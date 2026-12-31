//! Books and what holds them: writing and signing one, reading it, lecterns and
//! chiseled bookshelves. The wooden shelves and flower pots, which are filled by
//! hand in the same way, are here too.

use titan_protocol::packets::play::{ContainerSetContent, ContainerSetData, LevelEvent, OpenScreen, SetPlayerInventory, UseItemOn};

use crate::blockentity::EMPTY;
use crate::building::Hotbar;
use crate::container::{Kind, Window};
use crate::menu::Stack;
use crate::nbt::{Tag, compound};
use crate::players::{PlayerSlot, frame, shown_slot};
use crate::state::Shared;

type Pos = (i32, i32, i32);

/// The lectern's window in the menu registry.
const LECTERN_MENU: i32 = 18;
/// The most pages a book has, and the longest page and title the game sends.
const MOST_PAGES: i32 = 100;
const LONGEST_PAGE: usize = 1024;
const LONGEST_TITLE: usize = 32;

fn sound(shared: &Shared, name: &str, at: Pos) {
    crate::farming::play(shared, name, at);
}

fn in_tag(tag: &str, item: i32) -> bool {
    crate::drops::item_name(item).is_some_and(|n| crate::script::packs::in_tag("item", tag, n))
}

fn state_at(shared: &Shared, at: Pos) -> Option<u16> {
    shared.world.block_at(at.0, at.1, at.2)
}

fn set(shared: &Shared, at: Pos, changes: &[(&str, &str)]) {
    if let Some(state) = state_at(shared, at) {
        let _ = shared.edit_block(at, shared.world.blocks().changed(state, changes));
    }
}

/// Shows a player what is in the hand they use.
pub fn show_hand(shared: &Shared, slot: &PlayerSlot<'_>) {
    shared.players.send_to(slot.entity_id(), frame(&SetPlayerInventory { slot: shown_slot(slot.selected_hotbar()), stack: slot.held_stack().to_raw() }));
}

/// Shows a player all they have, after something they did was stopped. Their own game has
/// done it already, and may have put what it gave anywhere: a plant out of its pot goes to the
/// first empty place, a filled bucket beside the rest of its stack.
pub fn show_all(shared: &Shared, slot: &PlayerSlot<'_>) {
    let stacks = slot.inventory().unwrap_or_else(|| vec![vec![0]; 46]);
    shared.players.send_to(slot.entity_id(), frame(&titan_protocol::packets::play::ContainerSetContent { window: 0, state_id: 0, stacks, carried: vec![0] }));
}

/// Takes one of what is in the hand (creative players keep theirs) and returns it.
pub fn take_one(shared: &Shared, slot: &PlayerSlot<'_>) -> Stack {
    let one = Stack { count: 1, ..slot.held_stack() };
    if slot.spends() {
        let _ = slot.use_one(slot.selected_hotbar());
        show_hand(shared, slot);
    }
    one
}

/// Gives a player a stack, or lets it fall where they are.
pub fn hand_over(shared: &Shared, slot: &PlayerSlot<'_>, stack: &Stack) {
    if !stack.is_empty() && !slot.give(&stack.to_raw()) {
        shared.drops.throw(shared, slot, stack.to_raw());
    }
}

// Writing.

/// The `edit_book` packet: which slot, the pages, and the title once it is signed.
pub fn handle_edit(slot: &PlayerSlot<'_>, body: &[u8]) -> titan_protocol::Result<Option<(u8, Stack)>> {
    let mut r = titan_protocol::Reader::new(body);
    let at = r.read_varint()?;
    let count = r.read_varint()?.clamp(0, MOST_PAGES);
    let pages = (0..count).map(|_| r.read_string(LONGEST_PAGE)).collect::<titan_protocol::Result<Vec<_>>>()?;
    let title = if r.read_bool()? { Some(r.read_string(LONGEST_TITLE)?) } else { None };
    let key = match at {
        0..=8 => 36 + at as u8,
        40 => 45,
        _ => return Ok(None),
    };
    let Some(book) = slot.inventory().map(|inv| Stack::from_raw(&inv[usize::from(key)])) else { return Ok(None) };
    Ok(written(&book, pages, title, slot.name()).map(|b| (key, b)))
}

/// What a book and quill becomes with these pages: the same with them in it, or a
/// written book once it has a title.
fn written(book: &Stack, pages: Vec<String>, title: Option<String>, author: &str) -> Option<Stack> {
    if book.is_empty() || crate::drops::item_name(book.item) != Some("writable_book") {
        return None;
    }
    let mut parts = crate::components::to_nbt(&book.data);
    parts.retain(|(k, _)| k.trim_start_matches("minecraft:") != "writable_book_content");
    let pages = Tag::List(pages.into_iter().map(Tag::String).collect());
    let (item, kind, content) = match title {
        None => (book.item, "minecraft:writable_book_content", compound([("pages", pages)])),
        Some(title) => (crate::drops::item_named("written_book")?, "minecraft:written_book_content", compound([("title", Tag::String(title)), ("author", Tag::String(author.to_owned())), ("pages", pages), ("resolved", Tag::Byte(1))])),
    };
    parts.push((kind.to_owned(), content));
    Some(Stack { item, count: book.count, data: crate::components::from_nbt(Some(&Tag::Compound(parts))) })
}

/// How many pages a book has.
fn pages_of(book: &Stack) -> i32 {
    crate::components::to_nbt(&book.data)
        .iter()
        .find(|(k, _)| matches!(k.trim_start_matches("minecraft:"), "written_book_content" | "writable_book_content"))
        .and_then(|(_, v)| v.get("pages").map(|p| crate::script::snbt::entries(p).len() as i32))
        .unwrap_or(0)
}

/// Opens the book in a player's hand on their screen (a written one; the player's own game
/// opens one still being written). True if it is a book.
pub fn read(shared: &Shared, slot: &PlayerSlot<'_>, off_hand: bool) -> bool {
    let held = slot.held_stack();
    let name = crate::drops::item_name(held.item).filter(|_| !held.is_empty());
    if name == Some("written_book") {
        shared.players.send_to(slot.entity_id(), frame(&titan_protocol::packets::play::OpenBook { off_hand }));
    }
    matches!(name, Some("written_book" | "writable_book"))
}

// Lecterns.

fn book_on(shared: &Shared, at: Pos) -> Stack {
    shared.world.entities().chest(at).and_then(|s| s.first().map(|s| Stack::from_raw(s))).unwrap_or(Stack::EMPTY)
}

fn page_of(shared: &Shared, at: Pos) -> i32 {
    shared.world.entities().mark(at).unwrap_or(0)
}

fn lectern_used(shared: &Shared, slot: &PlayerSlot<'_>, hotbar: &Hotbar, at: Pos, state: u16) -> bool {
    let off_hand = slot.selected_hotbar() == crate::players::OFF_HAND;
    if shared.world.blocks().property(state, "has_book") == Some("true") {
        // (The other hand has no go at a lectern with a book on it.)
        if !off_hand {
            open_lectern(shared, slot, hotbar, at);
        }
        return !off_hand;
    }
    let held = slot.held_stack();
    if held.is_empty() || !in_tag("lectern_books", held.item) {
        return false;
    }
    if crate::happen::tell(crate::happen::Of::LecternPut, || about![slot.uuid(), at.0, at.1, at.2, crate::java::looks::item(&held.to_raw())]).no() {
        return true;
    }
    let book = take_one(shared, slot);
    put_book(shared, at, &book);
    sound(shared, "item.book.put", at);
    true
}

/// Lays a book on a lectern, open at its first page.
pub fn put_book(shared: &Shared, at: Pos, book: &Stack) {
    let kept = shared.world.entities();
    kept.create_box(at, 1);
    kept.set_chest(at, vec![book.to_raw()]);
    kept.set_mark(at, 0);
    set(shared, at, &[("powered", "false"), ("has_book", if book.is_empty() { "false" } else { "true" })]);
    shared.redstone.changed(at);
}

fn open_lectern(shared: &Shared, slot: &PlayerSlot<'_>, hotbar: &Hotbar, at: Pos) {
    let book = book_on(shared, at);
    let page = page_of(shared, at) as i16;
    let id = hotbar.next_window();
    shared.players.send_to(slot.entity_id(), frame(&OpenScreen { window: id, menu: LECTERN_MENU, title: crate::container::title("Lectern") }));
    shared.players.send_to(slot.entity_id(), frame(&ContainerSetContent { window: id, state_id: 0, stacks: vec![book.to_raw()], carried: EMPTY.to_vec() }));
    shared.players.send_to(slot.entity_id(), frame(&ContainerSetData { window: id, property: 0, value: page }));
    shared.statistics.one(slot.uuid(), "interact_with_lectern");
    crate::windows::show(shared, slot, hotbar, Window { id, kind: Kind::Lectern(at), carried: EMPTY.to_vec(), grid: Vec::new(), shown: None, stand: Some((Vec::new(), [page, 0, 0, 0])), preview: None });
}

/// A button of the lectern's window: a page on or back, one jumped to, or the book taken.
pub fn lectern_button(shared: &Shared, slot: &PlayerSlot<'_>, at: Pos, button: i32) {
    if slot.game_mode() == 3 || !slot.reaches(at) {
        return;
    }
    let page = page_of(shared, at);
    let turn = |to: i32| {
        let to = to.clamp(0, (pages_of(&book_on(shared, at)) - 1).max(0));
        if to != page
            && let Some(to) = crate::happen::tell(crate::happen::Of::LecternPage, || about![slot.uuid(), at.0, at.1, at.2, page, to]).number(to)
        {
            turn_to(shared, at, to);
        }
    };
    match button {
        1 => turn(page - 1),
        2 => turn(page + 1),
        // (In adventure mode it stays where it is.)
        3 if slot.game_mode() < 2 => {
            let book = book_on(shared, at);
            if !book.is_empty() && !crate::happen::tell(crate::happen::Of::Lectern, || about![slot.uuid(), at.0, at.1, at.2]).no() {
                put_book(shared, at, &Stack::EMPTY);
                hand_over(shared, slot, &book);
            }
        }
        100.. => turn(button - 100),
        _ => {}
    }
}

/// Turns the book on a lectern to a page: it gives a short pulse of power.
fn turn_to(shared: &Shared, at: Pos, page: i32) {
    let page = page.clamp(0, (pages_of(&book_on(shared, at)) - 1).max(0));
    if page == page_of(shared, at) {
        return;
    }
    shared.world.entities().set_mark(at, page);
    set(shared, at, &[("powered", "true")]);
    shared.redstone.changed(at);
    shared.schedule(2, at);
    shared.players.broadcast_near(frame(&LevelEvent { event: 1043, pos: at, data: 0 }), at.0, at.2);
}

/// What an open lectern window should be told since it was last: the page, or `None` when
/// the book is gone and the window with it.
pub fn lectern_page(shared: &Shared, at: Pos) -> Option<i16> {
    (!book_on(shared, at).is_empty()).then(|| page_of(shared, at) as i16)
}

/// What a comparator reads from a lectern: how far through its book it is.
pub fn lectern_signal(shared: &Shared, at: Pos) -> u8 {
    let book = book_on(shared, at);
    if book.is_empty() {
        return 0;
    }
    let pages = pages_of(&book);
    let page = page_of(shared, at);
    let through = if pages > 1 { page as f32 / (pages as f32 - 1.0) } else { 1.0 };
    // `getRedstoneSignal`: the first page gives nothing, so one page alone is not full power.
    (through * 14.0).floor() as u8 + u8::from(page > 0)
}

// Shelves.

/// Which place of a shelf's front was clicked (`SelectableSlotContainer.getHitSlot`).
fn place_hit(click: &UseItemOn, facing: &str, rows: i32, columns: i32) -> Option<usize> {
    if ["down", "up", "north", "south", "west", "east"].get(usize::from(click.face)) != Some(&facing) {
        return None;
    }
    let [x, y, z] = click.cursor;
    let along = match facing {
        "north" => 1.0 - x,
        "south" => x,
        "west" => z,
        "east" => 1.0 - z,
        _ => return None,
    };
    let part = |v: f32, n: i32| ((v * 16.0 / (16.0 / n as f32)).floor() as i32).clamp(0, n - 1);
    Some((part(along, columns) + part(1.0 - y, rows) * columns) as usize)
}

const OCCUPIED: [&str; 6] = ["slot_0_occupied", "slot_1_occupied", "slot_2_occupied", "slot_3_occupied", "slot_4_occupied", "slot_5_occupied"];

/// Puts a book (or nothing) in a place of a chiseled bookshelf, whose look follows.
/// Gives what was in that place.
pub fn put_on_bookshelf(shared: &Shared, at: Pos, place: usize, book: &Stack) -> Stack {
    let kept = shared.world.entities();
    kept.create_box(at, 6);
    let mut was = Stack::EMPTY;
    kept.change_place(at, place, |there| {
        was = Stack::from_raw(there);
        Some(book.to_raw())
    });
    let Some(books) = kept.chest(at).filter(|b| b.len() == 6 && place < 6) else { return Stack::EMPTY };
    let full = books.iter().map(|b| if crate::container::item_of(b).is_some() { "true" } else { "false" });
    let looks: Vec<(&str, &str)> = OCCUPIED.into_iter().zip(full).collect();
    kept.set_mark(at, place as i32 + 1);
    set(shared, at, &looks);
    shared.redstone.changed(at);
    was
}

fn bookshelf_used(shared: &Shared, slot: &PlayerSlot<'_>, click: &UseItemOn, state: u16) -> bool {
    let at = click.pos;
    let off_hand = slot.selected_hotbar() == crate::players::OFF_HAND;
    let facing = shared.world.blocks().property(state, "facing").unwrap_or("north");
    let Some(place) = place_hit(click, facing, 2, 3) else { return false };
    let full = shared.world.blocks().property(state, OCCUPIED[place]) == Some("true");
    let kind = |book: &Stack, what: &str| if crate::drops::item_name(book.item) == Some("enchanted_book") { format!("block.chiseled_bookshelf.{what}.enchanted") } else { format!("block.chiseled_bookshelf.{what}") };
    let held = slot.held_stack();
    if !full {
        if held.is_empty() || !in_tag("bookshelf_books", held.item) {
            return !off_hand;
        }
        shared.statistics.item(slot.uuid(), crate::statistics::kind::USED, Some(held.item), 1);
        let book = take_one(shared, slot);
        let was = put_on_bookshelf(shared, at, place, &book);
        sound(shared, &kind(&book, "insert"), at);
        // (Someone was quicker by a moment: they get theirs back.)
        if !was.is_empty() {
            hand_over(shared, slot, &was);
        }
        return true;
    }
    if off_hand {
        return false;
    }
    let book = put_on_bookshelf(shared, at, place, &Stack::EMPTY);
    sound(shared, &kind(&book, "pickup"), at);
    hand_over(shared, slot, &book);
    true
}

/// Wooden shelves joined into a row while they have power, from the left end to the right
/// (`SideChainPartBlock.getAllBlocksConnectedTo`): at most three.
fn row_of(shared: &Shared, at: Pos) -> Vec<Pos> {
    let part = |p: Pos, facing: Option<&str>| {
        let state = shared.world.block_at_resident(p.0, p.1, p.2)?;
        let blocks = shared.world.blocks();
        let joins = is_shelf(blocks.name_of(state)) && blocks.property(state, "powered") == Some("true") && facing.is_none_or(|f| blocks.property(state, "facing") == Some(f));
        if joins { blocks.property(state, "side_chain") } else { None }
    };
    let Some(facing) = state_at(shared, at).filter(|_| part(at, None).is_some()).and_then(|s| shared.world.blocks().property(s, "facing")) else { return Vec::new() };
    let left = left_of(facing);
    let mut row = std::collections::VecDeque::from([at]);
    for (way, end) in [(1, "left"), (-1, "right")] {
        for i in 1..3 {
            let p = (at.0 + left.0 * way * i, at.1, at.2 + left.1 * way * i);
            let Some(joined) = part(p, Some(facing)) else { break };
            if joined == "center" || joined == end {
                if way == 1 { row.push_front(p) } else { row.push_back(p) }
            }
            if joined != "center" {
                break;
            }
        }
    }
    row.into()
}

/// A step to the left of a shelf, as it is looked at (`facing.getClockWise`).
fn left_of(facing: &str) -> (i32, i32) {
    match facing {
        "north" => (1, 0),
        "east" => (0, 1),
        "south" => (-1, 0),
        _ => (0, -1),
    }
}

pub fn is_shelf(name: &str) -> bool {
    name.ends_with("_shelf")
}

/// Power came to a shelf or went from it: it joins the powered ones beside it, or leaves them.
pub fn power_shelf(shared: &Shared, at: Pos, powered: bool) {
    let Some(state) = shared.world.block_at_resident(at.0, at.1, at.2) else { return };
    let blocks = shared.world.blocks();
    let was = blocks.property(state, "powered") == Some("true");
    if was == powered {
        return;
    }
    set(shared, at, &[("powered", if powered { "true" } else { "false" }), ("side_chain", "unconnected")]);
    sound(shared, if powered { "block.shelf.activate" } else { "block.shelf.deactivate" }, at);
    let left = left_of(blocks.property(state, "facing").unwrap_or("north"));
    let (on_left, on_right) = ((at.0 + left.0, at.1, at.2 + left.1), (at.0 - left.0, at.1, at.2 - left.1));
    if powered {
        join_up(shared, at, on_left, on_right);
    } else {
        part_from(shared, state, on_left, on_right);
    }
}

fn join_up(shared: &Shared, at: Pos, on_left: Pos, on_right: Pos) {
    let facing = |p: Pos| shared.world.block_at_resident(p.0, p.1, p.2).and_then(|s| shared.world.blocks().property(s, "facing"));
    let row = |p: Pos| if facing(p) == facing(at) { row_of(shared, p).len() } else { 0 };
    let (left, right) = (row(on_left), row(on_right));
    let (mut length, mut to_left, mut to_right) = (1, false, false);
    if left > 0 && length + left <= 3 {
        change_part(shared, on_left, Some(true), None);
        (length, to_left) = (length + left, true);
    }
    if right > 0 && length + right <= 3 {
        change_part(shared, on_right, None, Some(true));
        to_right = true;
    }
    change_part(shared, at, Some(to_right), Some(to_left));
}

/// What a shelf that is gone, or has no power any more, was joined to lets go of it.
pub fn part_from(shared: &Shared, was: u16, on_left: Pos, on_right: Pos) {
    let facing = shared.world.blocks().property(was, "facing");
    let suits = |p: Pos| shared.world.block_at_resident(p.0, p.1, p.2).is_some_and(|s| is_shelf(shared.world.blocks().name_of(s)) && shared.world.blocks().property(s, "powered") == Some("true") && shared.world.blocks().property(s, "facing") == facing);
    if suits(on_left) {
        change_part(shared, on_left, Some(false), None);
    }
    if suits(on_right) {
        change_part(shared, on_right, None, Some(false));
    }
}

/// A shelf broken: its neighbours are no longer joined to it.
pub fn shelf_gone(shared: &Shared, at: Pos, was: u16) {
    let left = left_of(shared.world.blocks().property(was, "facing").unwrap_or("north"));
    part_from(shared, was, (at.0 + left.0, at.1, at.2 + left.1), (at.0 - left.0, at.1, at.2 - left.1));
}

/// Joins a shelf to the one on its right or left, or parts it (`None` leaves that side).
fn change_part(shared: &Shared, at: Pos, to_right: Option<bool>, to_left: Option<bool>) {
    let Some(now) = shared.world.block_at_resident(at.0, at.1, at.2).and_then(|s| shared.world.blocks().property(s, "side_chain")) else { return };
    // (The left end of a row is joined on its right.)
    let right = to_right.unwrap_or(matches!(now, "left" | "center"));
    let left = to_left.unwrap_or(matches!(now, "right" | "center"));
    let part = match (right, left) {
        (true, true) => "center",
        (true, false) => "left",
        (false, true) => "right",
        (false, false) => "unconnected",
    };
    set(shared, at, &[("side_chain", part)]);
}

/// A shelf clicked: what is in hand changes places with what is there, or with power the
/// end of the hotbar does with the whole row.
fn shelf_used(shared: &Shared, slot: &PlayerSlot<'_>, click: &UseItemOn, state: u16) -> bool {
    let at = click.pos;
    if slot.selected_hotbar() == crate::players::OFF_HAND {
        return false;
    }
    let blocks = shared.world.blocks();
    let Some(place) = place_hit(click, blocks.property(state, "facing").unwrap_or("north"), 1, 3) else { return false };
    let kept = shared.world.entities();
    if blocks.property(state, "powered") != Some("true") {
        let held = slot.held_stack();
        let taken = swap(shared, at, place, &held);
        let name = match (taken.is_empty(), held.is_empty()) {
            (true, true) => return false,
            (true, false) => "block.shelf.place_item",
            (false, true) => "block.shelf.take_item",
            (false, false) => "block.shelf.single_swap",
        };
        let now = if slot.game_mode() == 1 && taken.is_empty() { &held } else { &taken };
        if crate::uses::says(now, "use_effects").is_none_or(|t| crate::uses::yes(&t, "interact_vibrations", true)) {
            crate::vibrations::by(shared, slot, "item_interact_finish");
        }
        // (Creative players keep what they put on an empty place.)
        if !(slot.game_mode() == 1 && taken.is_empty()) {
            slot.record_stack(36 + i16::from(slot.selected_hotbar()), &taken.to_raw());
        }
        show_hand(shared, slot);
        sound(shared, name, at);
        crate::script::blocks::show(shared, at);
        return true;
    }
    let row = row_of(shared, at);
    let mut any = false;
    // Only the last three shelves fit the nine hotbar slots; a longer row's earlier shelves have
    // no hotbar slots, and computing keys for them would write into the main inventory.
    for (i, shelf) in row.iter().enumerate().skip(row.len().saturating_sub(3)) {
        kept.create_box(*shelf, 3);
        for place in 0..3 {
            let key = (36 + 9 - (row.len() - i) * 3 + place) as u8;
            let own = shared.players.slot_of(slot.uuid(), key).map_or(Stack::EMPTY, |s| Stack::from_raw(&s));
            let taken = swap(shared, *shelf, place, &own);
            if own.is_empty() && taken.is_empty() {
                continue;
            }
            any = true;
            shared.players.set_slot(slot.uuid(), key, taken.to_raw());
        }
        crate::script::blocks::show(shared, *shelf);
    }
    if any {
        sound(shared, "block.shelf.multi_swap", at);
    }
    true
}

fn swap(shared: &Shared, at: Pos, place: usize, with: &Stack) -> Stack {
    let kept = shared.world.entities();
    kept.create_box(at, 3);
    // (In one go: two players may be at one shelf.)
    let mut was = None;
    kept.change_place(at, place, |there| {
        was = Some(there.to_vec());
        Some(if with.is_empty() { EMPTY.to_vec() } else { with.to_raw() })
    });
    let Some(was) = was else { return Stack::EMPTY };
    shared.redstone.changed(at);
    Stack::from_raw(&was)
}

/// What a comparator reads behind a shelf: a bit for each place with something on it.
pub fn shelf_signal(shared: &Shared, at: Pos) -> u8 {
    shared.world.entities().chest(at).map_or(0, |t| t.iter().take(3).enumerate().map(|(i, s)| u8::from(crate::container::item_of(s).is_some()) << i).sum())
}

// Flower pots.

/// The potted block of a plant, by its item, and the plant of a potted block.
fn potted(item: &str) -> String {
    match item {
        "azalea" | "flowering_azalea" => format!("potted_{item}_bush"),
        _ => format!("potted_{item}"),
    }
}

pub fn plant_in(name: &str) -> Option<&str> {
    let plant = name.strip_prefix("potted_")?;
    Some(if matches!(plant, "azalea_bush" | "flowering_azalea_bush") { plant.trim_end_matches("_bush") } else { plant })
}

fn flower_pot_used(shared: &Shared, slot: &PlayerSlot<'_>, at: Pos, name: &str) -> bool {
    let off_hand = slot.selected_hotbar() == crate::players::OFF_HAND;
    let held = slot.held_stack();
    let blocks = shared.world.blocks();
    let filled = crate::drops::item_name(held.item).filter(|_| !held.is_empty()).and_then(|n| blocks.state_of(&potted(n)));
    let plant = plant_in(name);
    if let Some(filled) = filled {
        // (One with a plant in it already stays as it is.)
        if plant.is_none() && shared.edit_block(at, filled).is_ok() {
            shared.statistics.one(slot.uuid(), "pot_flower");
            take_one(shared, slot);
        }
        return true;
    }
    if off_hand {
        return false;
    }
    if let Some(item) = plant.and_then(crate::drops::item_named) {
        // (Out of the pot first: of two who take it at once only one gets it.)
        if shared.edit_block(at, blocks.state_of("flower_pot").unwrap_or(0)) == Ok(true) {
            hand_over(shared, slot, &Stack::new(item, 1));
        } else {
            show_all(shared, slot);
        }
    }
    true
}

/// Uses what is in hand (or nothing) on a lectern, a shelf of either kind or a flower pot.
/// False if it is none of those, or it has no use for that.
pub fn used(shared: &Shared, slot: &PlayerSlot<'_>, hotbar: &Hotbar, click: &UseItemOn, state: u16) -> bool {
    match shared.world.blocks().name_of(state) {
        "lectern" => lectern_used(shared, slot, hotbar, click.pos, state),
        "chiseled_bookshelf" => bookshelf_used(shared, slot, click, state),
        n if is_shelf(n) => shelf_used(shared, slot, click, state),
        n if n == "flower_pot" || n.starts_with("potted_") => flower_pot_used(shared, slot, click.pos, n),
        _ => false,
    }
}
