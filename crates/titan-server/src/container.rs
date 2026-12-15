//! Container windows: the player's own inventory and chests.
//!
//! The client works out what a click does and tells the server which slots
//! changed and what they hold now, as hashes of the item data. The server
//! trusts that (like creative mode does), matching each hash against the stacks
//! it already knows so enchantments, names and the like are kept as they were.

use titan_protocol::packets::play::{ContainerClick, ContainerClose, ContainerSetContent, ContainerSetData, ContainerSetSlot, Hashed, OpenScreen};

use crate::blockentity::{CHEST_SLOTS, EMPTY};
use crate::building::{Hotbar, within_reach};
use crate::players::{PlayerSlot, frame};
use crate::state::Shared;

/// The three- and six-row chests in the menu registry.
const GENERIC_9X3: i32 = 2;
const GENERIC_9X6: i32 = 5;
/// The crafting table in the menu registry.
const CRAFTING_MENU: i32 = 13;
/// The furnace in the menu registry.
const FURNACE_MENU: i32 = 15;

type Pos = (i32, i32, i32);

fn step(facing: &str) -> (i32, i32) {
    match facing {
        "north" => (0, -1),
        "east" => (1, 0),
        "south" => (0, 1),
        _ => (-1, 0),
    }
}

fn clockwise(facing: &str) -> &'static str {
    match facing {
        "north" => "east",
        "east" => "south",
        "south" => "west",
        _ => "north",
    }
}

fn counter_clockwise(facing: &str) -> &'static str {
    match facing {
        "north" => "west",
        "west" => "south",
        "south" => "east",
        _ => "north",
    }
}

fn chest_state(shared: &Shared, pos: Pos) -> Option<(u16, String, String)> {
    let state = shared.world.block_at(pos.0, pos.1, pos.2)?;
    let def = shared.world.blocks().def_of(state)?;
    (def.name == "chest").then(|| (state, def.get(state, "facing").unwrap_or("north").to_owned(), def.get(state, "type").unwrap_or("single").to_owned()))
}

/// The chests that make up the container at `pos`, first half first: one for
/// a single chest, two for a double one.
pub fn chest_parts(shared: &Shared, pos: Pos) -> Option<Vec<Pos>> {
    let (_, facing, kind) = chest_state(shared, pos)?;
    let offset = |dir: &str| {
        let (dx, dz) = step(dir);
        (pos.0 + dx, pos.1, pos.2 + dz)
    };
    match kind.as_str() {
        "right" => Some(vec![pos, offset(counter_clockwise(&facing))]).and_then(|v| check_partner(shared, v, &facing)),
        "left" => Some(vec![offset(clockwise(&facing)), pos]).and_then(|v| check_partner(shared, v, &facing)),
        _ => Some(vec![pos]),
    }
}

fn check_partner(shared: &Shared, parts: Vec<Pos>, facing: &str) -> Option<Vec<Pos>> {
    parts.iter().all(|p| chest_state(shared, *p).is_some_and(|(_, f, _)| f == facing)).then_some(parts)
}

/// When a chest facing `facing` goes down at `pos`: the type it takes and the
/// single chest beside it that it joins, if any.
pub fn join_on_placement(shared: &Shared, pos: Pos, facing: &str) -> Option<(&'static str, Pos)> {
    for (dir, kind) in [(clockwise(facing), "left"), (counter_clockwise(facing), "right")] {
        let (dx, dz) = step(dir);
        let other = (pos.0 + dx, pos.1, pos.2 + dz);
        if chest_state(shared, other).is_some_and(|(_, f, t)| f == facing && t == "single") {
            return Some((kind, other));
        }
    }
    None
}

/// What the neighbour becomes when a chest joins it.
pub fn partner_kind(placed: &str) -> &'static str {
    if placed == "left" { "right" } else { "left" }
}

/// What kind of container window is open.
#[derive(Debug)]
pub enum Kind {
    /// One or two chests, first half first.
    Chest(Vec<Pos>),
    /// A crafting table.
    Table,
    /// A furnace.
    Furnace(Pos),
}

/// A container the player has open.
#[derive(Debug)]
pub struct Window {
    pub id: i32,
    pub kind: Kind,
    /// What the cursor holds.
    pub carried: Vec<u8>,
    /// The crafting grid of a crafting table.
    pub grid: Vec<Vec<u8>>,
    /// What a furnace window last showed: its three slots and four progress values.
    pub shown: Option<([Vec<u8>; 3], [i16; 4])>,
}

/// What a slot of a window is.
#[derive(Debug, PartialEq, Eq)]
enum Target {
    Chest(usize),
    Furnace(usize),
    Grid(usize),
    Result,
    /// A slot of the player's own inventory window (9 to 35 the bag, 36 to 44 the hotbar).
    Player(u8),
}

/// Maps a slot of the open window (`None` is the player's own, with its 2x2 grid).
fn target(kind: Option<&Kind>, slot: i16) -> Option<Target> {
    let slot = usize::try_from(slot).ok()?;
    match kind {
        None => match slot {
            0 => Some(Target::Result),
            1..=4 => Some(Target::Grid(slot - 1)),
            5..=45 => Some(Target::Player(slot as u8)),
            _ => None,
        },
        Some(Kind::Table) => match slot {
            0 => Some(Target::Result),
            1..=9 => Some(Target::Grid(slot - 1)),
            10..=36 => Some(Target::Player((slot - 10 + 9) as u8)),
            37..=45 => Some(Target::Player((slot - 37 + 36) as u8)),
            _ => None,
        },
        Some(Kind::Furnace(_)) => match slot {
            0..=2 => Some(Target::Furnace(slot)),
            3..=29 => Some(Target::Player((slot - 3 + 9) as u8)),
            30..=38 => Some(Target::Player((slot - 30 + 36) as u8)),
            _ => None,
        },
        Some(Kind::Chest(parts)) => {
            let n = parts.len() * CHEST_SLOTS;
            match slot.checked_sub(n) {
                None => Some(Target::Chest(slot)),
                Some(r @ 0..=26) => Some(Target::Player((r + 9) as u8)),
                Some(r @ 27..=35) => Some(Target::Player((r - 27 + 36) as u8)),
                _ => None,
            }
        }
    }
}

fn varint(out: &mut Vec<u8>, mut v: u32) {
    while v >= 0x80 {
        out.push((v & 0x7F) as u8 | 0x80);
        v >>= 7;
    }
    out.push(v as u8);
}

fn read_varint(bytes: &[u8]) -> Option<(u32, usize)> {
    let (mut value, mut at) = (0u32, 0);
    loop {
        let b = *bytes.get(at)?;
        value |= u32::from(b & 0x7F) << (7 * at);
        at += 1;
        if b & 0x80 == 0 {
            return Some((value, at));
        }
        if at > 4 {
            return None;
        }
    }
}

/// A stack with no extra data.
fn plain(item: i32, count: i32) -> Vec<u8> {
    let mut out = Vec::new();
    varint(&mut out, count.max(1) as u32);
    varint(&mut out, item as u32);
    out.extend_from_slice(&[0, 0]);
    out
}

/// The same stack with another count.
fn with_count(raw: &[u8], count: i32) -> Option<Vec<u8>> {
    let (_, used) = read_varint(raw)?;
    let mut out = Vec::new();
    varint(&mut out, count.max(1) as u32);
    out.extend_from_slice(&raw[used..]);
    Some(out)
}

pub fn item_of(raw: &[u8]) -> Option<i32> {
    let (count, used) = read_varint(raw)?;
    if count == 0 {
        return None;
    }
    Some(read_varint(&raw[used..])?.0 as i32)
}

/// The stack a click now shows, found among those already known.
fn resolve(hashed: Option<Hashed>, known: &[Vec<u8>]) -> Vec<u8> {
    let Some(h) = hashed else { return EMPTY.to_vec() };
    if h.components > 0 {
        if let Some(found) = known.iter().find(|raw| item_of(raw) == Some(h.item) && raw.len() > 3) {
            if let Some(raw) = with_count(found, h.count) {
                return raw;
            }
        }
    }
    plain(h.item, h.count)
}

fn player_stacks(slot: &PlayerSlot<'_>) -> impl Fn(u8) -> Vec<u8> {
    let inventory = slot.inventory();
    move |i: u8| inventory.as_ref().map_or_else(|| EMPTY.to_vec(), |inv| inv[usize::from(i)].clone())
}

/// Opens the chest at `pos` (with its other half, if it is a double chest).
pub fn open_chest(shared: &Shared, slot: &PlayerSlot<'_>, hotbar: &Hotbar, pos: Pos) {
    let Some(parts) = chest_parts(shared, pos) else { return };
    let mut stacks = Vec::new();
    for part in &parts {
        match shared.world.entities().chest(*part) {
            Some(items) => stacks.extend(items),
            None => return,
        }
    }
    let id = hotbar.next_window();
    let at = player_stacks(slot);
    stacks.extend((9..=35).map(&at));
    stacks.extend((36..=44).map(&at));
    let (menu, title) = if parts.len() == 2 { (GENERIC_9X6, "Large Chest") } else { (GENERIC_9X3, "Chest") };
    shared.players.send_to(slot.entity_id(), frame(&OpenScreen { window: id, menu, title: title.into() }));
    shared.players.send_to(slot.entity_id(), frame(&ContainerSetContent { window: id, state_id: 0, stacks, carried: EMPTY.to_vec() }));
    *hotbar.window.borrow_mut() = Some(Window { id, kind: Kind::Chest(parts), carried: EMPTY.to_vec(), grid: Vec::new(), shown: None });
}

/// Opens a crafting table.
pub fn open_table(shared: &Shared, slot: &PlayerSlot<'_>, hotbar: &Hotbar) {
    let id = hotbar.next_window();
    let at = player_stacks(slot);
    let mut stacks = vec![EMPTY.to_vec(); 10];
    stacks.extend((9..=35).map(&at));
    stacks.extend((36..=44).map(&at));
    shared.players.send_to(slot.entity_id(), frame(&OpenScreen { window: id, menu: CRAFTING_MENU, title: "Crafting".into() }));
    shared.players.send_to(slot.entity_id(), frame(&ContainerSetContent { window: id, state_id: 0, stacks, carried: EMPTY.to_vec() }));
    *hotbar.window.borrow_mut() = Some(Window { id, kind: Kind::Table, carried: EMPTY.to_vec(), grid: vec![EMPTY.to_vec(); 9], shown: None });
}

/// The four progress values of a furnace window.
fn furnace_data(f: &crate::blockentity::Furnace) -> [i16; 4] {
    [f.burn as i16, f.burn_total as i16, f.cook as i16, f.cook_total as i16]
}

/// Opens the furnace at `pos`.
pub fn open_furnace(shared: &Shared, slot: &PlayerSlot<'_>, hotbar: &Hotbar, pos: Pos) {
    let Some(furnace) = shared.world.entities().furnace(pos) else { return };
    let id = hotbar.next_window();
    let at = player_stacks(slot);
    let mut stacks: Vec<Vec<u8>> = furnace.items.to_vec();
    stacks.extend((9..=35).map(&at));
    stacks.extend((36..=44).map(&at));
    shared.players.send_to(slot.entity_id(), frame(&OpenScreen { window: id, menu: FURNACE_MENU, title: "Furnace".into() }));
    shared.players.send_to(slot.entity_id(), frame(&ContainerSetContent { window: id, state_id: 0, stacks, carried: EMPTY.to_vec() }));
    let data = furnace_data(&furnace);
    for (property, value) in data.iter().enumerate() {
        shared.players.send_to(slot.entity_id(), frame(&ContainerSetData { window: id, property: property as i16, value: *value }));
    }
    *hotbar.window.borrow_mut() = Some(Window { id, kind: Kind::Furnace(pos), carried: EMPTY.to_vec(), grid: Vec::new(), shown: Some((furnace.items, data)) });
}

/// What changed in an open furnace since it was last shown: the packets to send.
pub fn poll(shared: &Shared, hotbar: &Hotbar) -> Vec<u8> {
    let mut out = Vec::new();
    let mut guard = hotbar.window.borrow_mut();
    let Some(window) = guard.as_mut() else { return out };
    let Kind::Furnace(pos) = window.kind else { return out };
    let (Some(furnace), Some((items, data))) = (shared.world.entities().furnace(pos), window.shown.as_mut()) else { return out };
    for (i, stack) in furnace.items.iter().enumerate() {
        if *stack != items[i] {
            items[i] = stack.clone();
            let _ = titan_protocol::encode_typed(&mut out, &ContainerSetSlot { window: window.id, state_id: 0, slot: i as i16, stack: stack.clone() });
        }
    }
    for (property, value) in furnace_data(&furnace).into_iter().enumerate() {
        if data[property] != value {
            data[property] = value;
            let _ = titan_protocol::encode_typed(&mut out, &ContainerSetData { window: window.id, property: property as i16, value });
        }
    }
    out
}

/// What the grid makes, as a stack to show in the result slot.
fn result_of(grid: &[Vec<u8>], width: usize) -> Vec<u8> {
    let items: Vec<Option<i32>> = grid.iter().map(|s| item_of(s)).collect();
    match crate::crafting::craft(&items, width, width) {
        Some((item, count)) => crate::drops::stack_of(item, count),
        None => EMPTY.to_vec(),
    }
}

/// How many of each item the stacks hold in all.
fn totals<'a>(stacks: impl Iterator<Item = &'a Vec<u8>>) -> std::collections::HashMap<i32, i64> {
    let mut sums = std::collections::HashMap::new();
    for stack in stacks {
        if let (Some(item), Some((count, _))) = (item_of(stack), read_varint(stack)) {
            *sums.entry(item).or_insert(0) += i64::from(count);
        }
    }
    sums
}

/// Writes what a click changed into the open container, grid and furnace, and
/// returns the changes to the player's own slots (by inventory slot).
fn apply_changes(
    kind: Option<&Kind>,
    changed: &[(i16, Option<Hashed>)],
    known: &[Vec<u8>],
    chest: &mut Option<Vec<Vec<u8>>>,
    furnace: &mut Option<&mut [Vec<u8>; 3]>,
    grid: &mut [Vec<u8>],
) -> Vec<(u8, Vec<u8>)> {
    let mut player = Vec::new();
    for (index, hashed) in changed {
        let raw = resolve(*hashed, known);
        match target(kind, *index) {
            Some(Target::Chest(i)) => {
                if let Some(items) = chest.as_mut().filter(|items| i < items.len()) {
                    items[i] = raw;
                }
            }
            Some(Target::Furnace(i)) => {
                if let Some(items) = furnace.as_mut() {
                    items[i] = raw;
                }
            }
            Some(Target::Grid(i)) => {
                if let Some(cell) = grid.get_mut(i) {
                    *cell = raw;
                }
            }
            Some(Target::Player(p)) => player.push((p, raw)),
            // The result slot belongs to the server, and unknown slots are ignored.
            Some(Target::Result) | None => {}
        }
    }
    player
}

/// Applies a click the client made in the player's window, a chest or a crafting table.
pub fn handle_click(shared: &Shared, slot: &PlayerSlot<'_>, hotbar: &mut Hotbar, click: &ContainerClick) {
    let mut guard = hotbar.window.borrow_mut();
    if guard.as_ref().map_or(click.window != 0, |w| w.id != click.window) {
        return; // a window the server did not open
    }
    // The contents of the container part of the window.
    let mut chest: Option<Vec<Vec<u8>>> = None;
    let mut grid: Vec<Vec<u8>> = match guard.as_ref() {
        Some(w) if matches!(w.kind, Kind::Table) => w.grid.clone(),
        Some(_) => Vec::new(),
        None => hotbar.inv_grid.borrow().clone(),
    };
    let mut furnace: Option<([Vec<u8>; 3], Pos)> = None;
    if let Some(Window { kind: Kind::Furnace(pos), .. }) = guard.as_ref() {
        match shared.world.entities().furnace(*pos) {
            Some(found) if within_reach(slot.position(), *pos) => furnace = Some((found.items, *pos)),
            _ => {
                let id = click.window;
                *guard = None;
                shared.players.send_to(slot.entity_id(), frame(&ContainerClose { window: id }));
                return;
            }
        }
    }
    if let Some(Window { kind: Kind::Chest(parts), .. }) = guard.as_ref() {
        let mut all = Vec::new();
        for part in parts {
            match shared.world.entities().chest(*part) {
                Some(items) if within_reach(slot.position(), *part) => all.extend(items),
                _ => {
                    let id = click.window;
                    *guard = None;
                    shared.players.send_to(slot.entity_id(), frame(&ContainerClose { window: id }));
                    return;
                }
            }
        }
        chest = Some(all);
    }
    let mut known: Vec<Vec<u8>> = chest.clone().unwrap_or_default();
    known.extend(grid.iter().cloned());
    if let Some((items, _)) = &furnace {
        known.extend(items.iter().cloned());
    }
    if let Some(inventory) = slot.inventory() {
        known.extend(inventory);
    }
    // What the cursor held before this click (the player's own window keeps it on the connection).
    let carried_before = guard.as_ref().map_or_else(|| hotbar.inv_carried.borrow().clone(), |w| w.carried.clone());
    known.push(carried_before.clone());
    let kind = guard.as_ref().map(|w| &w.kind);
    let inventory_before = slot.inventory();
    let before = (chest.clone(), furnace.as_ref().map(|f| f.0.clone()), Some(carried_before.clone()));
    let changes = apply_changes(kind, &click.changed, &known, &mut chest, &mut furnace.as_mut().map(|f| &mut f.0), &mut grid);
    let carried = resolve(click.carried, &known);
    // Containers only move items around: a click that makes new ones is refused and the window shown again.
    if slot.game_mode() != 1 && matches!(kind, Some(Kind::Chest(_) | Kind::Furnace(_))) {
        let mut after_inventory = inventory_before.clone().unwrap_or_else(|| vec![EMPTY.to_vec(); 46]);
        for (p, raw) in &changes {
            after_inventory[usize::from(*p)] = raw.clone();
        }
        let before_total = totals(before.0.iter().flatten().chain(before.1.iter().flatten()).chain(inventory_before.iter().flatten()).chain(before.2.iter()));
        let after_total = totals(chest.iter().flatten().chain(furnace.iter().flat_map(|f| f.0.iter())).chain(after_inventory.iter()).chain(std::iter::once(&carried)));
        if after_total.iter().any(|(item, n)| before_total.get(item).is_none_or(|b| n > b)) {
            let id = click.window;
            let mut stacks: Vec<Vec<u8>> = before.0.clone().unwrap_or_default();
            if let Some(items) = &before.1 {
                stacks.extend(items.iter().cloned());
            }
            let at = player_stacks(slot);
            stacks.extend((9..=35).map(&at));
            stacks.extend((36..=44).map(&at));
            shared.players.send_to(slot.entity_id(), frame(&ContainerSetContent { window: id, state_id: click.state_id, stacks, carried: before.2.unwrap_or_else(|| EMPTY.to_vec()) }));
            return;
        }
    }
    let crafts = grid.len() >= 4;
    let width = if grid.len() == 9 { 3 } else { 2 };
    let parts = match kind {
        Some(Kind::Chest(parts)) => Some(parts.clone()),
        _ => None,
    };
    // A click outside the window throws the cursor's item on the ground.
    if click.slot == -999 && click.mode == 0 && item_of(&carried_before).is_some() {
        let thrown = if item_of(&carried).is_none() { Some(carried_before.clone()) } else { crate::drops::with_count_one(&carried_before) };
        if let Some(stack) = thrown {
            let (x, y, z) = slot.position();
            let (yaw, _) = slot.rotation();
            let (dx, dz) = (-(yaw.to_radians().sin()) as f64 * 2.0, yaw.to_radians().cos() as f64 * 2.0);
            shared.drops.spawn_delayed(&shared.players, shared.next_entity_id(), (x + dx, y, z + dz), stack, 40);
        }
    }
    match guard.as_mut() {
        Some(w) => {
            w.carried = carried;
            if matches!(w.kind, Kind::Table) {
                w.grid = grid.clone();
            }
        }
        None => {
            *hotbar.inv_grid.borrow_mut() = grid.clone();
            *hotbar.inv_carried.borrow_mut() = carried;
        }
    }
    drop(guard);
    for (target, raw) in changes {
        slot.record_stack(i16::from(target), &raw);
    }
    if let Some((items, pos)) = furnace {
        shared.world.entities().set_furnace_items(pos, items);
    }
    if let (Some(parts), Some(items)) = (parts, chest) {
        for (part, half) in parts.iter().zip(items.chunks(CHEST_SLOTS)) {
            shared.world.entities().set_chest(*part, half.to_vec());
        }
    }
    if crafts {
        let stack = result_of(&grid, width);
        shared.players.send_to(slot.entity_id(), frame(&ContainerSetSlot { window: click.window, state_id: click.state_id, slot: 0, stack }));
    }
}

/// Gives items back to the player, or leaves them on the ground if the bag is full.
fn return_items(shared: &Shared, slot: &PlayerSlot<'_>, items: Vec<Vec<u8>>) {
    for stack in items.into_iter().filter(|s| item_of(s).is_some()) {
        if !slot.give(&stack) {
            let (x, y, z) = slot.position();
            shared.drops.spawn(&shared.players, shared.next_entity_id(), (x, y, z), stack);
        }
    }
}

/// The player closed the window: what lay in a crafting grid or on the cursor goes back to them.
pub fn handle_close(shared: &Shared, slot: &PlayerSlot<'_>, hotbar: &Hotbar, window: i32) {
    let leftovers = {
        let mut guard = hotbar.window.borrow_mut();
        match guard.as_ref() {
            Some(w) if w.id == window => guard
                .take()
                .map(|w| {
                    let mut items = w.grid;
                    items.push(w.carried);
                    items
                })
                .unwrap_or_default(),
            Some(_) => return,
            None if window == 0 => {
                let mut items = std::mem::replace(&mut *hotbar.inv_grid.borrow_mut(), vec![EMPTY.to_vec(); 4]);
                items.push(std::mem::replace(&mut *hotbar.inv_carried.borrow_mut(), EMPTY.to_vec()));
                items
            }
            None => return,
        }
    };
    return_items(shared, slot, leftovers);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slots_map_between_each_window_and_the_inventory() {
        let single = Kind::Chest(vec![(0, 0, 0)]);
        let double = Kind::Chest(vec![(0, 0, 0), (1, 0, 0)]);
        assert_eq!(target(Some(&single), 5), Some(Target::Chest(5)));
        assert_eq!(target(Some(&single), 27), Some(Target::Player(9)));
        assert_eq!(target(Some(&single), 53), Some(Target::Player(35)));
        assert_eq!(target(Some(&single), 54), Some(Target::Player(36)));
        assert_eq!(target(Some(&single), 62), Some(Target::Player(44)));
        assert_eq!(target(Some(&single), 63), None);
        assert_eq!(target(Some(&double), 53), Some(Target::Chest(53)));
        assert_eq!(target(Some(&double), 54), Some(Target::Player(9)));
        assert_eq!(target(Some(&double), 89), Some(Target::Player(44)));
        assert_eq!(target(Some(&Kind::Table), 0), Some(Target::Result));
        assert_eq!(target(Some(&Kind::Table), 9), Some(Target::Grid(8)));
        assert_eq!(target(Some(&Kind::Table), 10), Some(Target::Player(9)));
        assert_eq!(target(Some(&Kind::Table), 45), Some(Target::Player(44)));
        assert_eq!(target(None, 0), Some(Target::Result));
        assert_eq!(target(None, 4), Some(Target::Grid(3)));
        assert_eq!(target(None, 5), Some(Target::Player(5)));
        assert_eq!(target(None, 36), Some(Target::Player(36)));
        assert_eq!(target(None, 46), None);
    }

    #[test]
    fn double_chest_directions_follow_the_game() {
        // A left half looks clockwise for its partner; a right half counter-clockwise.
        assert_eq!((clockwise("north"), counter_clockwise("north")), ("east", "west"));
        assert_eq!((clockwise("east"), counter_clockwise("east")), ("south", "north"));
        assert_eq!((clockwise("south"), counter_clockwise("south")), ("west", "east"));
        assert_eq!((clockwise("west"), counter_clockwise("west")), ("north", "south"));
        assert_eq!((partner_kind("left"), partner_kind("right")), ("right", "left"));
    }

    #[test]
    fn a_hash_with_extra_data_reuses_the_known_stack() {
        let enchanted = vec![1, 0x05, 1, 0, 0xAA, 0xBB]; // one item, id 5, odd tail
        let known = vec![EMPTY.to_vec(), enchanted.clone()];
        let moved = resolve(Some(Hashed { item: 5, count: 3, components: 1 }), &known);
        assert_eq!(moved, [3, 0x05, 1, 0, 0xAA, 0xBB]);
        assert_eq!(resolve(Some(Hashed { item: 9, count: 2, components: 0 }), &known), plain(9, 2));
        assert_eq!(resolve(None, &known), EMPTY.to_vec());
    }

    fn h(item: i32, count: i32) -> Option<Hashed> {
        Some(Hashed { item, count, components: 0 })
    }

    #[test]
    fn moving_an_item_into_a_chest_changes_the_chest_and_the_players_slot() {
        let kind = Kind::Chest(vec![(0, 0, 0)]);
        let mut chest = Some(vec![EMPTY.to_vec(); CHEST_SLOTS]);
        // Chest slot 3 now holds 5 of item 9; the player's first hotbar slot (window slot 54) is emptied.
        let player = apply_changes(Some(&kind), &[(3, h(9, 5)), (54, None)], &[], &mut chest, &mut None, &mut []);
        assert_eq!(chest.unwrap()[3], plain(9, 5));
        assert_eq!(player, vec![(36, EMPTY.to_vec())]);
    }

    #[test]
    fn the_crafting_grid_and_furnace_take_changes_but_the_result_slot_is_the_servers() {
        let mut grid = vec![EMPTY.to_vec(); 9];
        let mut items: [Vec<u8>; 3] = std::array::from_fn(|_| EMPTY.to_vec());
        apply_changes(Some(&Kind::Table), &[(1, h(4, 1)), (9, h(5, 2)), (0, h(8, 8))], &[], &mut None, &mut None, &mut grid);
        assert_eq!((grid[0].clone(), grid[8].clone()), (plain(4, 1), plain(5, 2)));
        assert!(grid[1..8].iter().all(|c| *c == EMPTY.to_vec()), "the result slot did not land in the grid");
        let furnace_kind = Kind::Furnace((0, 0, 0));
        let player = apply_changes(Some(&furnace_kind), &[(0, h(6, 3)), (1, h(7, 1)), (2, None), (3, h(2, 1))], &[], &mut None, &mut Some(&mut items), &mut []);
        assert_eq!(items, [plain(6, 3), plain(7, 1), EMPTY.to_vec()]);
        assert_eq!(player, vec![(9, plain(2, 1))]);
    }

    #[test]
    fn slots_outside_the_window_are_ignored() {
        let mut chest = Some(vec![EMPTY.to_vec(); CHEST_SLOTS]);
        let before = chest.clone();
        let player = apply_changes(Some(&Kind::Chest(vec![(0, 0, 0)])), &[(-1, h(1, 1)), (200, h(1, 1))], &[], &mut chest, &mut None, &mut []);
        assert!(player.is_empty() && chest == before);
    }

    #[test]
    fn a_filled_grid_makes_the_expected_result_stack() {
        let planks = crate::drops::item_named("oak_planks").unwrap();
        let mut grid = vec![EMPTY.to_vec(); 4];
        grid[0] = plain(planks, 1);
        grid[2] = plain(planks, 1);
        let stick = crate::drops::item_named("stick").unwrap();
        assert_eq!(result_of(&grid, 2), crate::drops::stack_of(stick, 4));
        assert_eq!(result_of(&[EMPTY.to_vec(), EMPTY.to_vec(), EMPTY.to_vec(), EMPTY.to_vec()], 2), EMPTY.to_vec());
    }

    #[test]
    fn item_totals_count_every_stack() {
        let stacks = [plain(1, 3), plain(1, 4), plain(2, 1), EMPTY.to_vec()];
        let t = totals(stacks.iter());
        assert_eq!((t.get(&1), t.get(&2), t.len()), (Some(&7), Some(&1), 2));
    }
}
