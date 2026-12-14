//! Container windows: the player's own inventory and chests.
//!
//! The client works out what a click does and tells the server which slots
//! changed and what they hold now, as hashes of the item data. The server
//! trusts that (like creative mode does), matching each hash against the stacks
//! it already knows so enchantments, names and the like are kept as they were.

use titan_protocol::packets::play::{ContainerClick, ContainerClose, ContainerSetContent, Hashed, OpenScreen};

use crate::blockentity::{CHEST_SLOTS, EMPTY};
use crate::building::{Hotbar, within_reach};
use crate::players::{PlayerSlot, frame};
use crate::state::Shared;

/// The three- and six-row chests in the menu registry.
const GENERIC_9X3: i32 = 2;
const GENERIC_9X6: i32 = 5;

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

/// A container the player has open.
#[derive(Debug)]
pub struct Window {
    pub id: i32,
    /// The chests in the container, in window order.
    pub parts: Vec<Pos>,
    /// What the cursor holds.
    pub carried: Vec<u8>,
}

/// Which of the player's inventory slots (numbered as in the player's own
/// window) a slot of the open window is.
fn player_slot(window: Option<&Window>, slot: i16) -> Option<u8> {
    let slot = u8::try_from(slot).ok()?;
    match window {
        None => (slot <= 45).then_some(slot),
        Some(w) => {
            let base = (w.parts.len() * CHEST_SLOTS) as u8;
            match slot.checked_sub(base)? {
                n @ 0..=26 => Some(n + 9),
                n @ 27..=35 => Some(n - 27 + 36),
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

fn item_of(raw: &[u8]) -> Option<i32> {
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
    let inventory = slot.inventory();
    let at = |i: u8| inventory.as_ref().map_or_else(|| EMPTY.to_vec(), |inv| inv[usize::from(i)].clone());
    stacks.extend((9..=35).map(at));
    stacks.extend((36..=44).map(at));
    let (menu, title) = if parts.len() == 2 { (GENERIC_9X6, "Large Chest") } else { (GENERIC_9X3, "Chest") };
    shared.players.send_to(slot.entity_id(), frame(&OpenScreen { window: id, menu, title: title.into() }));
    shared.players.send_to(slot.entity_id(), frame(&ContainerSetContent { window: id, state_id: 0, stacks, carried: EMPTY.to_vec() }));
    *hotbar.window.borrow_mut() = Some(Window { id, parts, carried: EMPTY.to_vec() });
}

/// Applies a click the client made in the player's window or an open chest.
pub fn handle_click(shared: &Shared, slot: &PlayerSlot<'_>, hotbar: &mut Hotbar, click: &ContainerClick) {
    let mut guard = hotbar.window.borrow_mut();
    let parts = match guard.as_ref() {
        Some(w) if w.id == click.window => Some(w.parts.clone()),
        _ if click.window == 0 => None,
        _ => return, // a window the server did not open
    };
    // Every half's contents, in window order.
    let mut chest: Option<Vec<Vec<u8>>> = None;
    if let Some(parts) = &parts {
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
    if let Some(inventory) = slot.inventory() {
        known.extend(inventory);
    }
    if let Some(w) = guard.as_ref() {
        known.push(w.carried.clone());
    }
    let window_ref = guard.as_ref();
    let mut changes: Vec<(u8, Vec<u8>)> = Vec::new();
    for (index, hashed) in &click.changed {
        let raw = resolve(*hashed, &known);
        if let (Some(items), Ok(i)) = (chest.as_mut(), usize::try_from(*index)) {
            if i < items.len() {
                items[i] = raw;
                continue;
            }
        }
        if let Some(target) = player_slot(window_ref, *index) {
            changes.push((target, raw));
        }
    }
    if let Some(w) = guard.as_mut() {
        w.carried = resolve(click.carried, &known);
    }
    drop(guard);
    for (target, raw) in changes {
        slot.record_stack(i16::from(target), &raw);
        hotbar.set_creative_slot(i16::from(target), item_of(&raw));
    }
    if let (Some(parts), Some(items)) = (parts, chest) {
        for (part, half) in parts.iter().zip(items.chunks(CHEST_SLOTS)) {
            shared.world.entities().set_chest(*part, half.to_vec());
        }
    }
}

/// The player closed the window.
pub fn handle_close(hotbar: &Hotbar, window: i32) {
    let mut guard = hotbar.window.borrow_mut();
    if guard.as_ref().is_some_and(|w| w.id == window) {
        *guard = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slots_map_between_the_chest_window_and_the_inventory() {
        let w = Window { id: 1, parts: vec![(0, 0, 0)], carried: EMPTY.to_vec() };
        let double = Window { id: 1, parts: vec![(0, 0, 0), (1, 0, 0)], carried: EMPTY.to_vec() };
        assert_eq!(player_slot(Some(&double), 54), Some(9));
        assert_eq!(player_slot(Some(&double), 89), Some(44));
        assert_eq!(player_slot(Some(&double), 53), None);
        assert_eq!(player_slot(Some(&w), 27), Some(9));
        assert_eq!(player_slot(Some(&w), 53), Some(35));
        assert_eq!(player_slot(Some(&w), 54), Some(36));
        assert_eq!(player_slot(Some(&w), 62), Some(44));
        assert_eq!(player_slot(Some(&w), 63), None);
        assert_eq!(player_slot(Some(&w), 5), None, "chest slots are not the player's");
        assert_eq!(player_slot(None, 36), Some(36));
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
}
