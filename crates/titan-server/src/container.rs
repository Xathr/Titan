//! Container windows: the player's own inventory and chests.
//!
//! The server works out what each click does by the game's own rules (see
//! [`crate::menu`]). The client sends its own guess with the click; when the two
//! differ, the server shows the client the window as it really is.

use titan_protocol::packets::play::{BlockEvent, Sound, sound_source, ContainerClick, ContainerClose, ContainerSetContent, ContainerSetData, ContainerSetSlot, Hashed, OpenScreen};

use crate::menu::{Menu, MenuKind, Stack};
use crate::nbt::Tag;

use crate::blockentity::{CHEST_SLOTS, EMPTY};
use crate::building::Hotbar;
use crate::players::{PlayerSlot, frame};
use crate::state::Shared;

/// The three- and six-row chests in the menu registry.
const GENERIC_9X3: i32 = 2;
/// A chest that is a jukebox's playlist.
const JUKEBOX_MENU: i32 = 8;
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

/// Whether a block of this name is a chest that two make a double one of (not an ender chest).
pub fn is_chest(name: &str) -> bool {
    matches!(name, "chest" | "trapped_chest") || name.ends_with("copper_chest")
}

fn chest_state(shared: &Shared, pos: Pos) -> Option<(u16, String, String)> {
    let state = shared.world.block_at(pos.0, pos.1, pos.2)?;
    let def = shared.world.blocks().def_of(state)?;
    is_chest(shared.world.blocks().name_of(state)).then(|| (state, def.get(state, "facing").unwrap_or("north").to_owned(), def.get(state, "type").unwrap_or("single").to_owned()))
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
    let name = |p: &Pos| shared.world.block_at(p.0, p.1, p.2).map(|s| shared.world.blocks().name_of(s));
    let same_block = parts.windows(2).all(|pair| name(&pair[0]) == name(&pair[1]));
    (same_block && parts.iter().all(|p| chest_state(shared, *p).is_some_and(|(_, f, _)| f == facing))).then_some(parts)
}

/// When a chest facing `facing` goes down at `pos`: the type it takes and the
/// single chest of the same kind (`name`) beside it that it joins, if any.
pub fn join_on_placement(shared: &Shared, pos: Pos, facing: &str, name: &str) -> Option<(&'static str, Pos)> {
    for (dir, kind) in [(clockwise(facing), "left"), (counter_clockwise(facing), "right")] {
        let (dx, dz) = step(dir);
        let other = (pos.0 + dx, pos.1, pos.2 + dz);
        if chest_state(shared, other).is_some_and(|(s, f, t)| f == facing && t == "single" && shared.world.blocks().name_of(s) == name) {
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
    /// A block that keeps what is put in it: a barrel, shulker box, hopper and so on.
    Box(Pos),
    /// The player's own ender chest, opened at this block.
    Ender(Pos),
    /// A workstation with this many slots; what is left in it comes back when it is closed.
    Bench { station: crate::station::Station, slots: usize, pick: i32, rename: Option<String>, at: Pos },
    /// A book on a lectern.
    Lectern(Pos),
    /// What a mount (its entity id) wears and carries.
    Mount(i32),
    /// A menu a Java plugin made, by its number: what is in it is the plugin's.
    Plugin(i64),
    /// Trading with a villager (its entity id): the offer picked, and the two payments and the result.
    Merchant { villager: i32, pick: i32 },
}

/// Blocks that keep items: how many stacks, which window, and its title.
pub fn box_of(name: &str) -> Option<(usize, i32, &'static str)> {
    Some(match name {
        "barrel" => (27, GENERIC_9X3, "Barrel"),
        "dispenser" => (9, 6, "Dispenser"),
        "dropper" => (9, 6, "Dropper"),
        "hopper" => (5, 17, "Item Hopper"),
        "brewing_stand" => (5, 12, "Brewing Stand"),
        "crafter" => (9, 7, "Crafter"),
        n if n.ends_with("shulker_box") => (27, 21, "Shulker Box"),
        _ => return None,
    })
}

/// Workstations: how many slots, which window, and its title.
pub fn bench_of(name: &str) -> Option<(usize, i32, &'static str)> {
    Some(match name {
        "anvil" | "chipped_anvil" | "damaged_anvil" => (3, 9, "Repair & Name"),
        "grindstone" => (3, 16, "Repair & Disenchant"),
        "stonecutter" => (2, 25, "Stonecutter"),
        "loom" => (4, 19, "Loom"),
        "cartography_table" => (3, 24, "Cartography Table"),
        "smithing_table" => (4, 22, "Upgrade Gear"),
        "enchanting_table" => (2, 14, "Enchant"),
        "beacon" => (1, 10, "Beacon"),
        _ => return None,
    })
}

/// How many stacks a block of this name keeps, if it is one that does (furnaces and campfires aside).
pub fn slots_of(name: &str) -> Option<usize> {
    match name {
        "decorated_pot" | "jukebox" | "lectern" => Some(1),
        "chiseled_bookshelf" => Some(6),
        n if crate::books::is_shelf(n) => Some(3),
        n if is_chest(n) => Some(CHEST_SLOTS),
        n => box_of(n).map(|b| b.0),
    }
}

/// Whether a block of this name keeps items that are lost with it.
pub fn holds_items(name: &str) -> bool {
    slots_of(name).is_some()
}

/// The furnace kind of a block name: 0 furnace, 1 blast furnace, 2 smoker.
pub fn furnace_kind(name: &str) -> Option<u8> {
    match name {
        "furnace" => Some(0),
        "blast_furnace" => Some(1),
        "smoker" => Some(2),
        _ => None,
    }
}

/// A window's title in each player's own language: the game's name for it, or this in English
/// for what it has none for.
pub fn title(english: &str) -> Vec<u8> {
    let key = match english {
        "Barrel" => "barrel",
        "Beacon" => "beacon",
        "Blast Furnace" => "blast_furnace",
        "Brewing Stand" => "brewing",
        "Cartography Table" => "cartography_table",
        "Chest" => "chest",
        "Large Chest" => "chestDouble",
        "Crafter" => "crafter",
        "Crafting" => "crafting",
        "Dispenser" => "dispenser",
        "Dropper" => "dropper",
        "Enchant" => "enchant",
        "Ender Chest" => "enderchest",
        "Furnace" => "furnace",
        "Repair & Disenchant" => "grindstone_title",
        "Item Hopper" => "hopper",
        "Lectern" => "lectern",
        "Loom" => "loom",
        "Repair & Name" => "repair",
        "Shulker Box" => "shulkerBox",
        "Smoker" => "smoker",
        "Stonecutter" => "stonecutter",
        "Upgrade Gear" => "upgrade",
        _ => return crate::nbt::write_network(&Tag::String(english.to_owned())),
    };
    crate::nbt::write_network(&crate::nbt::compound([("translate", Tag::String(format!("container.{key}"))), ("fallback", Tag::String(english.to_owned()))]))
}

/// The title of the window of a block: what it was named, if it was.
fn title_at(shared: &Shared, at: &[Pos], english: &str) -> Vec<u8> {
    let named = at.iter().find_map(|p| shared.world.entities().label(*p, "CustomName")).and_then(|n| crate::script::rich::sound(&n));
    named.map_or_else(|| title(english), |n| crate::nbt::write_network(&n))
}

/// Whether a block is locked to a player, who does not hold what opens it (they are told so).
fn locked(shared: &Shared, slot: &PlayerSlot<'_>, at: &[Pos], english: &str) -> bool {
    if slot.game_mode() == 3 {
        return false;
    }
    let held = shared.players.slot_of(slot.uuid(), 36 + shared.players.selected_of(slot.uuid())).unwrap_or_else(|| EMPTY.to_vec());
    let opens = |lock: &Tag| crate::script::loot::item(&crate::script::packs::to_json(lock), &held, &shared.script.packs());
    let Some(pos) = at.iter().find(|p| shared.world.entities().label(**p, "lock").is_some_and(|lock| !opens(&lock))) else { return false };
    let name = crate::nbt::read_network(&title_at(shared, at, english)).map_or_else(|| Tag::String(english.to_owned()), |n| n.0);
    let text = crate::nbt::compound([("translate", Tag::String("container.isLocked".to_owned())), ("fallback", Tag::String("%s is locked!".to_owned())), ("with", Tag::List(vec![name]))]);
    shared.players.send_to(slot.entity_id(), frame(&titan_protocol::packets::play::SystemChatNbt { nbt: crate::nbt::write_network(&text), overlay: true }));
    crate::sounds::play(shared, "block.chest.locked", sound_source::BLOCKS, (f64::from(pos.0) + 0.5, f64::from(pos.1) + 0.5, f64::from(pos.2) + 0.5), 1.0, 1.0);
    true
}

/// Opens a window of `stacks` followed by the player's bag and hotbar.
const LECTERN_SCREEN: i32 = 18;

fn open_plain(shared: &Shared, slot: &PlayerSlot<'_>, hotbar: &Hotbar, mut stacks: Vec<Vec<u8>>, menu: i32, title: Vec<u8>) -> i32 {
    let id = hotbar.next_window();
    hotbar.screen.set(menu);
    // (A lectern's shows only its book.)
    if menu != LECTERN_SCREEN {
        let at = player_stacks(slot);
        stacks.extend((9..=44).map(&at));
    }
    shared.players.send_to(slot.entity_id(), frame(&OpenScreen { window: id, menu, title }));
    shared.players.send_to(slot.entity_id(), frame(&ContainerSetContent { window: id, state_id: 0, stacks, carried: EMPTY.to_vec() }));
    id
}

/// Which way the lid of a shulker box facing so goes.
fn lid_way(facing: Option<&str>) -> Pos {
    match facing {
        Some("down") => (0, -1, 0),
        Some("north") => (0, 0, -1),
        Some("south") => (0, 0, 1),
        Some("west") => (-1, 0, 0),
        Some("east") => (1, 0, 0),
        _ => (0, 1, 0),
    }
}

/// Whether the lid of a shulker box has the half block it needs to go up (`ShulkerBoxBlock.canOpen`).
fn lid_has_room(shared: &Shared, pos: Pos) -> bool {
    let blocks = shared.world.blocks();
    let facing = shared.world.block_at(pos.0, pos.1, pos.2).and_then(|s| blocks.property(s, "facing"));
    let way = lid_way(facing);
    let side = |b: i32, d: i32| match d {
        1 => (f64::from(b) + 1.0, f64::from(b) + 1.5),
        -1 => (f64::from(b) - 0.5, f64::from(b)),
        _ => (f64::from(b), f64::from(b) + 1.0),
    };
    let (x, y, z) = (side(pos.0, way.0), side(pos.1, way.1), side(pos.2, way.2));
    let room = crate::physics::Aabb { min: [x.0 + 1.0e-6, y.0 + 1.0e-6, z.0 + 1.0e-6], max: [x.1 - 1.0e-6, y.1 - 1.0e-6, z.1 - 1.0e-6] };
    !(crate::physics::World { shared, on_lava: false }).collides(&room)
}

/// Opens a barrel, shulker box, hopper or other block that keeps items.
pub fn open_box(shared: &Shared, slot: &PlayerSlot<'_>, hotbar: &Hotbar, pos: Pos, name: &str) {
    let Some((slots, menu, title)) = box_of(name) else { return };
    if locked(shared, slot, &[pos], title) {
        return;
    }
    if name.ends_with("shulker_box") && !lid_has_room(shared, pos) {
        return;
    }
    crate::building::looted(shared, slot, pos);
    shared.world.fill_loot(shared, pos, slots);
    shared.world.entities().create_box(pos, slots);
    let Some(stacks) = shared.world.entities().chest(pos).filter(|s| s.len() == slots) else { return };
    let id = open_plain(shared, slot, hotbar, stacks, menu, title_at(shared, &[pos], title));
    opened(shared, pos, true);
    // Piglins who see it guard barrels and shulker boxes.
    if name == "barrel" || name.ends_with("shulker_box") {
        shared.mobs.anger_piglins(shared, slot.uuid(), slot.position(), true);
    }
    crate::windows::show(shared, slot, hotbar, Window { id, kind: Kind::Box(pos), carried: EMPTY.to_vec(), grid: Vec::new(), shown: None, stand: None, preview: None });
}

/// Opens the store of a chest or hopper minecart or a chest boat (kept at `pos`, a place no
/// block can be): a window like a barrel's or a hopper's.
pub fn open_cart(shared: &Shared, slot: &PlayerSlot<'_>, hotbar: &Hotbar, pos: Pos, name: &str, title: &str) {
    let Some((slots, menu, _)) = box_of(name) else { return };
    if name != "hopper" {
        shared.mobs.anger_piglins(shared, slot.uuid(), slot.position(), true);
    }
    let Some(stacks) = shared.world.entities().chest(pos).filter(|s| s.len() == slots) else { return };
    let id = open_plain(shared, slot, hotbar, stacks, menu, self::title(title));
    crate::windows::show(shared, slot, hotbar, Window { id, kind: Kind::Box(pos), carried: EMPTY.to_vec(), grid: Vec::new(), shown: None, stand: None, preview: None });
}

/// Opens the window of a horse, donkey, llama, camel or nautilus: its saddle, what it wears and its chest.
pub fn open_mount(shared: &Shared, slot: &PlayerSlot<'_>, hotbar: &Hotbar, entity: i32) {
    let Some(mount) = shared.mobs.mount_store(entity).filter(|m| m.rider.is_none_or(|r| r == slot.uuid())) else { return };
    let id = hotbar.next_window();
    let at = player_stacks(slot);
    let mut stacks = mount.stacks;
    stacks.extend((9..=44).map(&at));
    shared.players.send_to(slot.entity_id(), frame(&titan_protocol::packets::play::OpenMountScreen { window: id, columns: mount.columns as i32, entity }));
    shared.players.send_to(slot.entity_id(), frame(&ContainerSetContent { window: id, state_id: 0, stacks, carried: EMPTY.to_vec() }));
    crate::windows::show(shared, slot, hotbar, Window { id, kind: Kind::Mount(entity), carried: EMPTY.to_vec(), grid: Vec::new(), shown: None, stand: None, preview: None });
}

/// Whether a player is near enough to a mount to go on looking into it.
fn by_mount(slot: &PlayerSlot<'_>, at: (f64, f64, f64)) -> bool {
    let p = slot.position();
    (p.0 - at.0).powi(2) + (p.1 - at.1).powi(2) + (p.2 - at.2).powi(2) < 64.0
}

/// Opens the player's ender chest.
pub fn open_ender(shared: &Shared, slot: &PlayerSlot<'_>, hotbar: &Hotbar, pos: Pos) {
    if held_shut(shared, pos) {
        return;
    }
    opened(shared, pos, true);
    shared.mobs.anger_piglins(shared, slot.uuid(), slot.position(), true);
    let stacks = shared.world.entities().ender(&slot.uuid().to_string());
    let id = open_plain(shared, slot, hotbar, stacks, GENERIC_9X3, title("Ender Chest"));
    crate::windows::show(shared, slot, hotbar, Window { id, kind: Kind::Ender(pos), carried: EMPTY.to_vec(), grid: Vec::new(), shown: None, stand: None, preview: None });
}

/// Opens one of a Java plugin's menus, in the game's window of that number (rows of nine, a
/// hopper's five, an anvil's three): what lies in it is the plugin's, and it makes nothing.
pub fn open_plugin(shared: &Shared, slot: &PlayerSlot<'_>, hotbar: &Hotbar, menu: i64, screen: i32, title: Vec<u8>) {
    let Some(stacks) = crate::java::menu_stacks(menu) else { return };
    // (Whatever was open is shut first, as when one block is opened after another.)
    close_for_plugin(shared, slot, hotbar);
    let id = open_plain(shared, slot, hotbar, stacks, screen, title);
    // (Plugins count their menus and the windows of the game's own they open apart.)
    hotbar.token.set(-menu);
    crate::windows::show(shared, slot, hotbar, Window { id, kind: Kind::Plugin(menu), carried: EMPTY.to_vec(), grid: Vec::new(), shown: None, stand: None, preview: None });
}

/// Opens a workstation or a trader's window for a plugin, wherever the player is. It works as
/// one opened at the block does.
pub fn open_work(shared: &Shared, slot: &PlayerSlot<'_>, hotbar: &Hotbar, token: i64, kind: &str, at: Pos, named: Option<Vec<u8>>) {
    close_for_plugin(shared, slot, hotbar);
    hotbar.token.set(token);
    if let Some(trader) = kind.strip_prefix("merchant ").and_then(|v| v.parse::<i32>().ok()) {
        if let Some(offers) = trader_of(shared, slot, trader) {
            show_trader(shared, slot, hotbar, trader, &offers, named.unwrap_or_else(|| trader_title(shared, trader, &offers)));
        }
    } else if kind == "crafting_table" {
        show_table(shared, slot, hotbar, named.unwrap_or_else(|| title("Crafting")));
    } else if let Some((_, _, usual)) = bench_of(kind) {
        show_bench(shared, slot, hotbar, kind, at, named.unwrap_or_else(|| title(usual)));
    }
    hotbar.token.set(0);
    crate::windows::take_put(shared, slot, hotbar);
}

/// Shows the open window under another title, with all that is in it.
pub fn retitle(shared: &Shared, slot: &PlayerSlot<'_>, hotbar: &Hotbar, title: Vec<u8>) {
    let Some(id) = hotbar.window.borrow().as_ref().map(|w| w.id) else { return };
    shared.players.send_to(slot.entity_id(), frame(&OpenScreen { window: id, menu: hotbar.screen.get(), title }));
    show_again(shared, slot, hotbar);
    show_offers(shared, slot, hotbar);
    if let Some(w) = hotbar.window.borrow_mut().as_mut() {
        show_result(shared, slot, w);
        // (What else it showed is told afresh.)
        w.stand = None;
        if let Some((_, data)) = w.shown.as_mut() {
            *data = [-1; 4];
        }
    }
    show_numbers(shared, slot, hotbar);
    crate::windows::remade(shared, slot, hotbar);
}

/// Sends a trading window's offers again, a plugin having changed them.
pub fn show_offers(shared: &Shared, slot: &PlayerSlot<'_>, hotbar: &Hotbar) {
    let trader = hotbar.window.borrow().as_ref().and_then(|w| if let Kind::Merchant { villager, .. } = w.kind { Some((w.id, villager)) } else { None });
    if let Some((id, offers)) = trader.and_then(|(id, t)| Some((id, trader_of(shared, slot, t)?))) {
        shared.players.send_to(slot.entity_id(), frame(&crate::trades::offers_packet(id, &offers)));
    }
}

/// Shows what an enchanting table offers for what lies in it now, or what a beacon is set to.
pub fn show_numbers(shared: &Shared, slot: &PlayerSlot<'_>, hotbar: &Hotbar) {
    let guard = hotbar.window.borrow();
    let Some(w) = guard.as_ref() else { return };
    show_enchanting(shared, slot, hotbar, w);
    if let Kind::Bench { station: crate::station::Station::Beacon, at, .. } = &w.kind {
        show_beacon(shared, slot, w.id, *at);
    }
}

/// Closes whatever window the player has open, because a Java plugin said to.
pub fn close_for_plugin(shared: &Shared, slot: &PlayerSlot<'_>, hotbar: &Hotbar) {
    let open = hotbar.window.borrow().as_ref().map(|w| w.id);
    if let Some(window) = open {
        shared.players.send_to(slot.entity_id(), frame(&ContainerClose { window }));
        hotbar.leave();
    }
}

/// Opens a workstation's window.
pub fn open_bench(shared: &Shared, slot: &PlayerSlot<'_>, hotbar: &Hotbar, name: &str, at: Pos) {
    let Some((_, _, title)) = bench_of(name) else { return };
    if name == "beacon" && locked(shared, slot, &[at], title) {
        return;
    }
    show_bench(shared, slot, hotbar, name, at, title_at(shared, &[at], title));
}

fn show_bench(shared: &Shared, slot: &PlayerSlot<'_>, hotbar: &Hotbar, name: &str, at: Pos, title: Vec<u8>) {
    let Some((slots, menu, _)) = bench_of(name) else { return };
    let id = open_plain(shared, slot, hotbar, vec![EMPTY.to_vec(); slots], menu, title);
    if name == "beacon" {
        show_beacon(shared, slot, id, at);
    }
    crate::windows::show(shared, slot, hotbar, Window { id, kind: Kind::Bench { station: crate::station::Station::of(name), slots, pick: -1, rename: None, at }, carried: EMPTY.to_vec(), grid: vec![EMPTY.to_vec(); slots], shown: None, stand: None, preview: None });
}

/// Tells an open beacon window how high its pyramid is and which powers it gives (each as
/// its number and one, 0 for none).
fn show_beacon(shared: &Shared, slot: &PlayerSlot<'_>, window: i32, at: Pos) {
    // (Whoever looks into one that stands on its pyramid has built a beacon.)
    crate::advancements::award(shared, slot.uuid(), "construct_beacon", &crate::advancements::Event { amount: Some(f64::from(crate::beacon::levels(shared, at))), ..Default::default() });
    let (primary, secondary) = crate::beacon::chosen(shared, at);
    let number = |p: Option<u8>| p.map_or(0, |p| i16::from(p) + 1);
    for (property, value) in [crate::beacon::levels(shared, at) as i16, number(primary), number(secondary)].into_iter().enumerate() {
        shared.players.send_to(slot.entity_id(), frame(&ContainerSetData { window, property: property as i16, value }));
    }
}

/// The Done button of a beacon's window: it gives these powers from now on, for the ingot or
/// gem laid in it (`BeaconMenu.updateEffects`).
pub fn set_beacon(shared: &Shared, slot: &PlayerSlot<'_>, hotbar: &Hotbar, chosen: &titan_protocol::packets::play::SetBeacon) {
    // (Asked before the window is held: a plugin may shut it.)
    let looks_at = hotbar.window.borrow().as_ref().and_then(|w| if let Kind::Bench { station: crate::station::Station::Beacon, at, .. } = w.kind { Some(at) } else { None });
    let Some(at) = looks_at else { return };
    let named = |p: Option<i32>| p.and_then(|p| crate::effects::effect_name(p as u8)).unwrap_or("-");
    if crate::happen::tell(crate::happen::Of::BeaconSet, || about![slot.uuid(), at.0, at.1, at.2, named(chosen.primary), named(chosen.secondary)]).no() {
        return;
    }
    let mut guard = hotbar.window.borrow_mut();
    let Some(window) = guard.as_mut().filter(|w| matches!(w.kind, Kind::Bench { station: crate::station::Station::Beacon, .. })) else { return };
    let power = |p: Option<i32>| p.and_then(|p| u8::try_from(p).ok());
    let (primary, secondary) = (power(chosen.primary), power(chosen.secondary));
    let paid = crate::container::item_of(&window.grid[0]).is_some();
    let still = shared.world.block_at(at.0, at.1, at.2).is_some_and(|s| shared.world.blocks().name_of(s) == "beacon");
    if !paid || !still || chosen.primary.is_some() != primary.is_some() || !crate::beacon::valid(primary, secondary, crate::beacon::levels(shared, at)) {
        return;
    }
    crate::beacon::choose(shared, at, primary, secondary);
    window.grid[0] = EMPTY.to_vec();
    shared.players.send_to(slot.entity_id(), frame(&ContainerSetSlot { window: window.id, state_id: 0, slot: 0, stack: EMPTY.to_vec() }));
    crate::sounds::play(shared, "block.beacon.power_select", sound_source::BLOCKS, (f64::from(at.0) + 0.5, f64::from(at.1) + 0.5, f64::from(at.2) + 0.5), 1.0, 1.0);
    show_beacon(shared, slot, window.id, at);
}

/// `EnchantingTableBlock.isValidBookShelf`, counted: bookshelves two blocks
/// out round the table, on its level and the one above, with air between.
pub fn bookshelves(shared: &Shared, at: Pos) -> i32 {
    let name = |x: i32, y: i32, z: i32| shared.world.block_at(at.0 + x, at.1 + y, at.2 + z).map_or("air", |s| shared.world.blocks().name_of(s));
    let mut count = 0;
    for dy in 0..=1 {
        for dz in -2i32..=2 {
            for dx in -2i32..=2 {
                if dx.abs() != 2 && dz.abs() != 2 {
                    continue;
                }
                // (Level with the shelf, and anything that gives way counts as open.)
                let tagged = |tag: &str, block: &str| crate::script::packs::in_tag("block", tag, block);
                if tagged("enchantment_power_provider", name(dx, dy, dz)) && tagged("replaceable", name(dx / 2, dy, dz / 2)) {
                    count += 1;
                }
            }
        }
    }
    count
}

/// Shows the three offers of an open enchanting table for what lies in it.
fn show_enchanting(shared: &Shared, slot: &PlayerSlot<'_>, hotbar: &Hotbar, window: &Window) {
    let Kind::Bench { station: crate::station::Station::Enchanting, at, .. } = &window.kind else { return };
    let item = Stack::from_raw(&window.grid[0]);
    let seed = hotbar.enchant_seed.get();
    let offers = crate::enchant::table_offers(seed, &item, bookshelves(shared, *at));
    let values = [offers.costs[0], offers.costs[1], offers.costs[2], seed & -16, offers.hints[0], offers.hints[1], offers.hints[2], offers.levels[0], offers.levels[1], offers.levels[2]];
    for (property, value) in values.into_iter().enumerate() {
        shared.players.send_to(slot.entity_id(), frame(&ContainerSetData { window: window.id, property: property as i16, value: value as i16 }));
    }
}

/// A button of an enchanting table: enchant the item, for lapis and levels.
fn enchant_button(shared: &Shared, slot: &PlayerSlot<'_>, hotbar: &Hotbar, window: &mut Window, button: i32) {
    let Kind::Bench { station: crate::station::Station::Enchanting, at, .. } = &window.kind else { return };
    let Ok(choice) = usize::try_from(button) else { return };
    if choice > 2 {
        return;
    }
    let item = Stack::from_raw(&window.grid[0]);
    let lapis = Stack::from_raw(&window.grid[1]);
    let seed = hotbar.enchant_seed.get();
    let offers = crate::enchant::table_offers(seed, &item, bookshelves(shared, *at));
    let cost = offers.costs[choice];
    let need = choice as i32 + 1;
    let creative = slot.game_mode() == 1;
    let level = slot.xp().level;
    let has_lapis = crate::drops::item_name(lapis.item) == Some("lapis_lazuli") && lapis.count >= need;
    if cost <= 0 || (!creative && (!has_lapis || level < need || level < cost)) {
        return;
    }
    let list = crate::enchant::table_list(seed, &item, choice as i32, cost);
    if list.is_empty() {
        return;
    }
    if crate::happen::tell(crate::happen::Of::Enchant, || about![slot.uuid(), at.0, at.1, at.2, cost, need, crate::java::looks::item(&crate::enchant::apply(&item, &list).to_raw())]).no() {
        return;
    }
    window.grid[0] = crate::enchant::apply(&item, &list).to_raw();
    shared.statistics.one(slot.uuid(), "enchant_item");
    crate::advancements::award(shared, slot.uuid(), "enchanted_item", &Default::default());
    if !creative {
        let left = Stack::new(lapis.item, lapis.count - need);
        window.grid[1] = if left.count > 0 { left.to_raw() } else { EMPTY.to_vec() };
    }
    // (Levels are spent in creative as well.)
    slot.take_levels(need as u32);
    hotbar.enchant_seed.set(slot.new_enchant_seed());
    for i in 0..2 {
        shared.players.send_to(slot.entity_id(), frame(&ContainerSetSlot { window: window.id, state_id: 0, slot: i as i16, stack: window.grid[i].clone() }));
    }
    if let Some(sound) = crate::sounds::id("block.enchantment_table.use") {
        let pos = (f64::from(at.0) + 0.5, f64::from(at.1) + 0.5, f64::from(at.2) + 0.5);
        shared.players.broadcast(frame(&Sound { sound, source: sound_source::BLOCKS, pos, volume: 1.0, pitch: shared.drops.roll() as f32 * 0.1 + 0.9 }));
    }
    show_enchanting(shared, slot, hotbar, window);
}

/// The merchant window in the menu registry.
const MERCHANT_MENU: i32 = 18;

/// Opens a villager's trading window and shows its offers.
pub fn open_merchant(shared: &Shared, slot: &PlayerSlot<'_>, hotbar: &Hotbar, villager: i32, trader: &crate::trades::Trader) {
    shared.statistics.one(slot.uuid(), "talked_to_villager");
    let offers = trader.for_player(shared.mobs.reputation(villager, slot.uuid()), slot.hero());
    show_trader(shared, slot, hotbar, villager, &offers, trader_title(shared, villager, trader));
}

/// A trader as this player finds them (their prices are not everybody's): a creature, or one
/// a plugin made. `None` if there is none of that number, or it has nothing to trade.
fn trader_of(shared: &Shared, slot: &PlayerSlot<'_>, id: i32) -> Option<crate::trades::Trader> {
    if let Some(shop) = crate::windows::shop(id) {
        return Some(shop);
    }
    Some(shared.mobs.trader(id)??.for_player(shared.mobs.reputation(id, slot.uuid()), slot.hero()))
}

/// Its own name, or what it is in the player's language.
fn trader_title(shared: &Shared, villager: i32, trader: &crate::trades::Trader) -> Vec<u8> {
    crate::nbt::write_network(&match shared.mobs.seen_one(villager).and_then(|m| m.name) {
        Some(name) => Tag::String(name),
        None if trader.profession == crate::trades::WANDERING => crate::nbt::compound([("translate", Tag::String("entity.minecraft.wandering_trader".to_owned()))]),
        None => {
            let job = crate::trades::PROFESSIONS[usize::from(trader.profession)];
            crate::nbt::compound([("translate", Tag::String(format!("entity.minecraft.villager.{job}")))])
        }
    })
}

fn show_trader(shared: &Shared, slot: &PlayerSlot<'_>, hotbar: &Hotbar, villager: i32, offers: &crate::trades::Trader, title: Vec<u8>) {
    shared.mobs.serve(villager, slot.uuid(), slot.position(), f64::MAX);
    let id = open_plain(shared, slot, hotbar, vec![EMPTY.to_vec(); 3], MERCHANT_MENU, title);
    shared.players.send_to(slot.entity_id(), frame(&crate::trades::offers_packet(id, offers)));
    crate::windows::show(shared, slot, hotbar, Window { id, kind: Kind::Merchant { villager, pick: 0 }, carried: EMPTY.to_vec(), grid: vec![EMPTY.to_vec(); 3], shown: None, stand: None, preview: None });
}

/// While a trading window is open the villager stays with its customer; the window shuts when it
/// dies or they are out of each other's reach (`AbstractVillager.stillValid`).
pub fn keep_trading(shared: &Shared, slot: &PlayerSlot<'_>, hotbar: &Hotbar) {
    let open = hotbar.window.borrow().as_ref().and_then(|w| if let Kind::Merchant { villager, .. } = w.kind { Some((w.id, villager)) } else { None });
    if let Some((window, villager)) = open
        && crate::windows::shop(villager).is_none()
        && !shared.mobs.serve(villager, slot.uuid(), slot.position(), slot.attribute("entity_interaction_range") + 4.0)
    {
        shared.players.send_to(slot.entity_id(), frame(&ContainerClose { window }));
        handle_close(shared, slot, hotbar, window);
    }
}

/// Whether a player is near enough to a block to go on looking into it: four blocks further than
/// they reach.
fn near(slot: &PlayerSlot<'_>, p: Pos) -> bool {
    let (eyes, reach) = (slot.position(), slot.attribute("block_interaction_range") + 4.0);
    let off = |a: f64, low: i32| (f64::from(low) - a).max(a - f64::from(low) - 1.0).max(0.0);
    off(eyes.0, p.0).powi(2) + off(eyes.1 + 1.62, p.1).powi(2) + off(eyes.2, p.2).powi(2) <= reach * reach
}

/// The same of what a vehicle holds, if that is what is kept there.
fn near_store(shared: &Shared, slot: &PlayerSlot<'_>, p: Pos) -> bool {
    if !crate::vehicles::Vehicles::is_store(p) {
        return near(slot, p);
    }
    let at = slot.position();
    shared.vehicles.store_within(p, (at.0, at.1 + 1.62, at.2), slot.attribute("entity_interaction_range") + 4.0)
}

/// The window of a block shuts when the block goes, or the player does (`stillValid`: four
/// blocks further than they reach). One a plugin opened stays.
pub fn keep_open(shared: &Shared, slot: &PlayerSlot<'_>, hotbar: &Hotbar) {
    let gone = {
        let guard = hotbar.window.borrow();
        let Some(w) = guard.as_ref() else { return };
        type Holds<'a> = &'a dyn Fn(&str) -> bool;
        let (at, holds): (&[Pos], Holds<'_>) = match &w.kind {
            Kind::Chest(parts) => (parts, &is_chest),
            // (What a cart, a chest boat or a mount carries: as long as that is there and near.)
            Kind::Box(at) if crate::vehicles::Vehicles::is_store(*at) => {
                if near_store(shared, slot, *at) {
                    return;
                }
                (&[], &|_| false)
            }
            Kind::Mount(entity) => {
                if shared.mobs.mount_store(*entity).is_some_and(|m| by_mount(slot, m.pos)) {
                    return;
                }
                (&[], &|_| false)
            }
            Kind::Box(at) => (std::slice::from_ref(at), &|n| box_of(n).is_some()),
            Kind::Furnace(at) => (std::slice::from_ref(at), &|n| furnace_kind(n).is_some()),
            Kind::Ender(at) => (std::slice::from_ref(at), &|n| n == "ender_chest"),
            Kind::Bench { station, at, .. } if !hotbar.anywhere.get() => (std::slice::from_ref(at), &|n| bench_of(n).is_some() && crate::station::Station::of(n) == *station),
            _ => return,
        };
        let stands = |p: &Pos| shared.world.block_at_resident(p.0, p.1, p.2).is_some_and(|s| holds(shared.world.blocks().name_of(s)));
        (at.is_empty() || !at.iter().all(|p| near(slot, *p) && stands(p))).then_some(w.id)
    };
    if let Some(window) = gone {
        shared.players.send_to(slot.entity_id(), frame(&ContainerClose { window }));
        hotbar.leave();
    }
}

/// The player picked an offer in a trading window: what lay in the payment
/// slots goes back, and what the offer asks for is brought from their
/// inventory, as `MerchantMenu.tryMoveItems` does.
pub fn handle_select_trade(shared: &Shared, slot: &PlayerSlot<'_>, hotbar: &Hotbar, index: i32) {
    let whose = hotbar.window.borrow().as_ref().and_then(|w| if let Kind::Merchant { villager, .. } = w.kind { Some(villager) } else { None });
    let Some(whose) = whose else { return };
    if crate::happen::tell(crate::happen::Of::TradePick, || about![slot.uuid(), whose, index]).no() {
        return;
    }
    let mut guard = hotbar.window.borrow_mut();
    let Some(w) = guard.as_mut() else { return };
    let Kind::Merchant { villager, pick } = &mut w.kind else { return };
    let villager = *villager;
    let Some(trader) = trader_of(shared, slot, villager) else { return };
    let Some(offer) = usize::try_from(index).ok().and_then(|i| trader.offers.get(i)) else { return };
    *pick = index;
    let returned: Vec<Vec<u8>> = w.grid.drain(..2).collect();
    w.grid.splice(0..0, [EMPTY.to_vec(), EMPTY.to_vec()]);
    let window = w.id;
    let trade = offer.trade.clone();
    let wants = [Some(trade.wants), trade.also];
    drop(guard);
    return_items(shared, slot.uuid(), returned);
    let mut inventory = slot.inventory().unwrap_or_else(|| vec![EMPTY.to_vec(); 46]);
    let mut payments = [Stack::EMPTY, Stack::EMPTY];
    for (k, want) in wants.iter().enumerate() {
        let Some((item, _)) = want else { continue };
        // The bag first, then the hotbar, as the window lists them.
        for (i, raw) in inventory.iter_mut().enumerate().take(45).skip(9) {
            let stack = Stack::from_raw(raw);
            if stack.is_empty() || stack.item != *item || !trade.takes(k, &stack) || !payments[k].is_empty() && payments[k].data != stack.data {
                continue;
            }
            let room = crate::iteminfo::max_stack(*item).min(64) as i32 - payments[k].count;
            let n = room.min(stack.count);
            if n <= 0 {
                break;
            }
            payments[k] = Stack { count: payments[k].count + n, ..stack.clone() };
            let left = Stack { count: stack.count - n, ..stack };
            *raw = if left.count > 0 { left.to_raw() } else { EMPTY.to_vec() };
            slot.record_stack(i as i16, raw);
        }
    }
    let mut guard = hotbar.window.borrow_mut();
    let Some(w) = guard.as_mut().filter(|w| w.id == window) else { return };
    w.grid[0] = payments[0].to_raw();
    w.grid[1] = payments[1].to_raw();
    let mut menu = Menu::new(MenuKind::Station(crate::station::Station::Merchant, 3, index), w.grid.iter().map(|s| Stack::from_raw(s)).collect(), Stack::EMPTY, Stack::EMPTY, false, Default::default());
    menu.offers = trader.offers;
    menu.refresh_result();
    if !payments.iter().all(Stack::is_empty) {
        shared.mobs.answer(shared, villager, Some(!menu.slots[2].is_empty()));
    }
    let mut stacks: Vec<Vec<u8>> = menu.slots.iter().take(3).map(Stack::to_raw).collect();
    let at = player_stacks(slot);
    stacks.extend((9..=35).map(&at));
    stacks.extend((36..=44).map(&at));
    shared.players.send_to(slot.entity_id(), frame(&ContainerSetContent { window, state_id: 0, stacks, carried: w.carried.clone() }));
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
    /// What a brewing stand's window last showed: its five slots, and how far along the brew and its fuel are.
    pub stand: Option<(Vec<Vec<u8>>, [i16; 4])>,
    /// What lay in a crafter when what it would make was last shown.
    pub preview: Option<Vec<Vec<u8>>>,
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

/// The item id of a stack as the client writes it, if it is not empty.
pub fn item_of(raw: &[u8]) -> Option<i32> {
    let (count, used) = read_varint(raw)?;
    if count == 0 {
        return None;
    }
    // A count of air is an empty slot, as `menu::Stack::to_raw` agrees.
    let id = read_varint(&raw[used..])?.0 as i32;
    (id != 0).then_some(id)
}

/// The player's own stacks by inventory slot, as the client writes them.
fn player_stacks(slot: &PlayerSlot<'_>) -> impl Fn(u8) -> Vec<u8> {
    let inventory = slot.inventory();
    move |i: u8| inventory.as_ref().map_or_else(|| EMPTY.to_vec(), |inv| inv[usize::from(i)].clone())
}

/// The id in the `minecraft:block` registry of the blocks whose lids open.
fn lid_block(blocks: &crate::world::WorldBlocks, state: u16) -> Option<i32> {
    let name = blocks.name_of(state);
    (is_chest(name) || name == "ender_chest" || name.ends_with("shulker_box")).then(|| crate::statistics::block_id(state)).flatten()
}

fn sound_at(shared: &Shared, name: &str, at: Pos, volume: f32) {
    if let Some(sound) = crate::sounds::id(name) {
        let pos = (f64::from(at.0) + 0.5, f64::from(at.1) + 0.5, f64::from(at.2) + 0.5);
        shared.players.broadcast_near(frame(&Sound { sound, source: sound_source::BLOCKS, pos, volume, pitch: 1.0 }), at.0, at.2);
    }
}

/// A barrel, shulker box or ender chest was opened or closed: the barrel's
/// lid flips open (its block changes), the others animate, and each makes its sound.
fn opened(shared: &Shared, pos: Pos, open: bool) {
    let blocks = shared.world.blocks();
    let Some(state) = shared.world.block_at(pos.0, pos.1, pos.2) else { return };
    let name = blocks.name_of(state);
    let kind = if name == "barrel" {
        "barrel"
    } else if name == "ender_chest" {
        "ender_chest"
    } else if name.ends_with("shulker_box") {
        "shulker_box"
    } else {
        return;
    };
    // How many look into it now: it opens for the first and shuts after the last.
    let lookers = {
        let mut lids = lids(shared);
        let lookers = lids.entry(pos).or_insert(0);
        *lookers = if open { *lookers + 1 } else { lookers.saturating_sub(1) };
        let now = *lookers;
        if now == 0 {
            lids.remove(&pos);
        }
        now
    };
    if let Some(block) = lid_block(blocks, state) {
        shared.players.broadcast_near(frame(&BlockEvent { pos, action: 1, param: lookers.min(255) as u8, block }), pos.0, pos.2);
    }
    if lookers != u32::from(open) {
        return;
    }
    if kind == "barrel" {
        let _ = shared.edit_block(pos, blocks.changed(state, &[("open", if open { "true" } else { "false" })]));
    } else if kind == "shulker_box" && open {
        crate::redstone::lid_lifts(shared, pos, lid_way(blocks.property(state, "facing")));
    }
    crate::vibrations::at_block(shared, if open { "container_open" } else { "container_close" }, pos, crate::vibrations::Who::Nobody);
    sound_at(shared, &format!("block.{kind}.{}", if open { "open" } else { "close" }), pos, 0.5);
}

/// The chests of a dimension somebody has open, and how many do.
fn lids(shared: &Shared) -> std::sync::MutexGuard<'_, std::collections::HashMap<Pos, u32>> {
    shared.lids.lock().unwrap_or_else(|e| e.into_inner())
}

/// Lifts or shuts the lids of a chest for everyone, with the sound.
pub fn lid(shared: &Shared, parts: &[Pos], open: bool) {
    let blocks = shared.world.blocks();
    // A trapped chest gives power by how many look into it.
    if parts.first().and_then(|p| shared.world.block_at(p.0, p.1, p.2)).is_some_and(|s| blocks.name_of(s) == "trapped_chest") {
        shared.redstone.looked_into(parts, open);
    }
    let mut lids = lids(shared);
    for part in parts {
        let lookers = lids.entry(*part).or_insert(0);
        *lookers = if open { *lookers + 1 } else { lookers.saturating_sub(1) };
        if *lookers == 0 {
            lids.remove(part);
        }
    }
    drop(lids);
    for part in parts {
        if let Some(block) = shared.world.block_at(part.0, part.1, part.2).and_then(|s| lid_block(blocks, s)) {
            shared.players.broadcast(frame(&BlockEvent { pos: *part, action: 1, param: u8::from(open), block }));
        }
    }
    if let Some(at) = parts.first() {
        crate::vibrations::at_block(shared, if open { "container_open" } else { "container_close" }, *at, crate::vibrations::Who::Nobody);
    }
    let copper = parts.first().and_then(|p| shared.world.block_at(p.0, p.1, p.2)).map_or("", |s| blocks.name_of(s)).strip_suffix("copper_chest").map(|n| n.trim_start_matches("waxed_"));
    let kind = match copper {
        Some("weathered_") => "copper_chest_weathered",
        Some("oxidized_") => "copper_chest_oxidized",
        Some(_) => "copper_chest",
        None => "chest",
    };
    let name = &*format!("block.{kind}.{}", if open { "open" } else { "close" });
    if let (Some(sound), Some(at)) = (crate::sounds::id(name), parts.first()) {
        let pos = (f64::from(at.0) + 0.5, f64::from(at.1) + 0.5, f64::from(at.2) + 0.5);
        shared.players.broadcast(frame(&Sound { sound, source: sound_source::BLOCKS, pos, volume: 0.5, pitch: 1.0 }));
    }
}

/// Whether somebody has the chest at a place open.
pub fn looked_into(shared: &Shared, pos: Pos) -> bool {
    lids(shared).contains_key(&pos)
}

/// Opens the chest at `pos` (with its other half, if it is a double chest).
pub fn open_chest(shared: &Shared, slot: &PlayerSlot<'_>, hotbar: &Hotbar, pos: Pos) {
    let Some(parts) = chest_parts(shared, pos) else { return };
    // The lid does not lift under a whole block, or a cat sitting on it.
    if parts.iter().any(|p| held_shut(shared, *p) || shared.mobs.cat_sits(*p)) {
        return;
    }
    if locked(shared, slot, &parts, if parts.len() == 2 { "Large Chest" } else { "Chest" }) {
        return;
    }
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
    let (menu, title) = if parts.len() == 2 { (GENERIC_9X6, "Large Chest") } else if playlist_at(shared, &parts).is_some() { (JUKEBOX_MENU, "Chest") } else { (GENERIC_9X3, "Chest") };
    hotbar.screen.set(menu);
    shared.players.send_to(slot.entity_id(), frame(&OpenScreen { window: id, menu, title: title_at(shared, &parts, title) }));
    shared.players.send_to(slot.entity_id(), frame(&ContainerSetContent { window: id, state_id: 0, stacks, carried: EMPTY.to_vec() }));
    lid(shared, &parts, true);
    // Piglins who see it guard chests.
    shared.mobs.anger_piglins(shared, slot.uuid(), slot.position(), true);
    crate::windows::show(shared, slot, hotbar, Window { id, kind: Kind::Chest(parts), carried: EMPTY.to_vec(), grid: Vec::new(), shown: None, stand: None, preview: None });
}

/// Whether a whole block lies on a chest.
fn held_shut(shared: &Shared, pos: Pos) -> bool {
    crate::redstone::conducts(shared, (pos.0, pos.1 + 1, pos.2))
}

/// Opens a crafting table.
pub fn open_table(shared: &Shared, slot: &PlayerSlot<'_>, hotbar: &Hotbar) {
    show_table(shared, slot, hotbar, title("Crafting"));
}

fn show_table(shared: &Shared, slot: &PlayerSlot<'_>, hotbar: &Hotbar, title: Vec<u8>) {
    let id = open_plain(shared, slot, hotbar, vec![EMPTY.to_vec(); 10], CRAFTING_MENU, title);
    crate::windows::show(shared, slot, hotbar, Window { id, kind: Kind::Table, carried: EMPTY.to_vec(), grid: vec![EMPTY.to_vec(); 9], shown: None, stand: None, preview: None });
}

/// What lies in the store an open window shows.
fn stored(shared: &Shared, kind: &Kind, owner: uuid::Uuid) -> Option<Vec<Vec<u8>>> {
    let kept = shared.world.entities();
    match kind {
        Kind::Chest(parts) => parts.iter().map(|p| kept.chest(*p)).collect::<Option<Vec<_>>>().map(|all| all.concat()),
        Kind::Box(pos) => kept.chest(*pos),
        Kind::Ender(_) => Some(kept.ender(&owner.to_string())),
        Kind::Mount(entity) => shared.mobs.mount_store(*entity).map(|m| m.stacks),
        Kind::Plugin(menu) => crate::java::menu_stacks(*menu),
        _ => None,
    }
}

/// For a chest that is a jukebox's playlist, the slot of the record that plays (-1 for none).
fn playlist_at(shared: &Shared, parts: &[Pos]) -> Option<i16> {
    let [at] = parts else { return None };
    let below = (at.0, at.1 - 1, at.2);
    let state = shared.world.block_at_resident(below.0, below.1, below.2)?;
    (shared.world.blocks().name_of(state) == "jukebox").then(|| shared.world.entities().jukebox(below).and_then(|j| j.playlist).unwrap_or(-1) as i16)
}

/// The four progress values of a furnace window.
fn furnace_data(f: &crate::blockentity::Furnace) -> [i16; 4] {
    [f.burn as i16, f.burn_total as i16, f.cook as i16, f.cook_total as i16]
}

/// Opens the furnace at `pos`.
pub fn open_furnace(shared: &Shared, slot: &PlayerSlot<'_>, hotbar: &Hotbar, pos: Pos) {
    let Some(furnace) = shared.world.entities().furnace(pos) else { return };
    let english = ["Furnace", "Blast Furnace", "Smoker"][usize::from(furnace.kind.min(2))];
    if locked(shared, slot, &[pos], english) {
        return;
    }
    let id = hotbar.next_window();
    let at = player_stacks(slot);
    let mut stacks: Vec<Vec<u8>> = furnace.items.to_vec();
    stacks.extend((9..=35).map(&at));
    stacks.extend((36..=44).map(&at));
    let (menu, title) = match furnace.kind {
        1 => (11, "Blast Furnace"),
        2 => (23, "Smoker"),
        _ => (FURNACE_MENU, "Furnace"),
    };
    hotbar.screen.set(menu);
    shared.players.send_to(slot.entity_id(), frame(&OpenScreen { window: id, menu, title: title_at(shared, &[pos], title) }));
    shared.players.send_to(slot.entity_id(), frame(&ContainerSetContent { window: id, state_id: 0, stacks, carried: EMPTY.to_vec() }));
    let data = furnace_data(&furnace);
    for (property, value) in data.iter().enumerate() {
        shared.players.send_to(slot.entity_id(), frame(&ContainerSetData { window: id, property: property as i16, value: *value }));
    }
    crate::windows::show(shared, slot, hotbar, Window { id, kind: Kind::Furnace(pos), carried: EMPTY.to_vec(), grid: Vec::new(), shown: Some((furnace.items, data)), stand: None, preview: None });
}

/// The slots switched off in the crafter a window looks into, by bit.
fn crafter_at(shared: &Shared, kind: &Kind) -> Option<i16> {
    let Kind::Box(pos) = kind else { return None };
    let crafter = shared.world.block_at_resident(pos.0, pos.1, pos.2).is_some_and(|s| shared.world.blocks().name_of(s) == "crafter");
    crafter.then(|| shared.world.entities().switched_off(*pos) as i16)
}

/// A slot of a crafter is switched on or off (only an empty one).
pub fn handle_slot_state(shared: &Shared, slot: &PlayerSlot<'_>, hotbar: &Hotbar, window: i32, place: i32, on: bool) {
    let guard = hotbar.window.borrow();
    let Some(open) = guard.as_ref().filter(|w| w.id == window && slot.game_mode() != 3) else { return };
    let (Kind::Box(pos), Some(off), Some(i)) = (&open.kind, crafter_at(shared, &open.kind), usize::try_from(place).ok().filter(|i| *i < 9)) else { return };
    let kept = shared.world.entities();
    if kept.chest(*pos).is_some_and(|c| c.get(i).is_some_and(|s| item_of(s).is_none())) {
        kept.set_mark(*pos, i32::from(if on { off & !(1 << i) } else { off | 1 << i }));
        shared.redstone.changed(*pos);
    }
}

/// What changed in an open furnace since it was last shown: the packets to send.
pub fn poll(shared: &Shared, hotbar: &Hotbar, owner: uuid::Uuid) -> Vec<u8> {
    let mut out = Vec::new();
    let mut guard = hotbar.window.borrow_mut();
    let Some(window) = guard.as_mut() else { return out };
    // A brewing stand: bottles change as they brew, and the arrow and fuel move.
    if let Kind::Box(pos) = window.kind
        && shared.world.block_at_resident(pos.0, pos.1, pos.2).is_some_and(|s| shared.world.blocks().name_of(s) == "brewing_stand")
    {
        let Some(items) = shared.world.entities().chest(pos) else { return out };
        let stand = shared.brewing.of(pos);
        let data = [stand.brew, stand.fuel, stand.whole_brew, stand.whole_fuel].map(|n| n.clamp(0, i32::from(i16::MAX)) as i16);
        let (shown_items, shown_data) = window.stand.get_or_insert_with(|| (items.clone(), [-1; 4]));
        for (i, stack) in items.iter().enumerate() {
            if shown_items.get(i) != Some(stack) {
                if let Some(s) = shown_items.get_mut(i) {
                    *s = stack.clone();
                }
                let _ = titan_protocol::encode_typed(&mut out, &ContainerSetSlot { window: window.id, state_id: 0, slot: i as i16, stack: stack.clone() });
            }
        }
        for (property, value) in data.into_iter().enumerate() {
            if shown_data[property] != value {
                shown_data[property] = value;
                let _ = titan_protocol::encode_typed(&mut out, &ContainerSetData { window: window.id, property: property as i16, value });
            }
        }
        return out;
    }
    // A lectern's page, turned by whoever reads it; without its book the window shuts.
    if let Kind::Lectern(at) = window.kind {
        match crate::books::lectern_page(shared, at) {
            Some(page) => {
                let shown = window.stand.get_or_insert_with(|| (Vec::new(), [0; 4]));
                if shown.1[0] != page {
                    shown.1[0] = page;
                    let _ = titan_protocol::encode_typed(&mut out, &ContainerSetData { window: window.id, property: 0, value: page });
                }
            }
            None => {
                let _ = titan_protocol::encode_typed(&mut out, &ContainerClose { window: window.id });
                *guard = None;
            }
        }
        return out;
    }
    // What others, hoppers and jukeboxes put in or take out of an open chest shows at once.
    if matches!(window.kind, Kind::Chest(_) | Kind::Box(_) | Kind::Ender(_) | Kind::Mount(_) | Kind::Plugin(_)) {
        let Some(items) = stored(shared, &window.kind, owner) else {
            // A mount that died or went.
            if matches!(window.kind, Kind::Mount(_)) {
                let _ = titan_protocol::encode_typed(&mut out, &ContainerClose { window: window.id });
                *guard = None;
            }
            return out;
        };
        let song = if let Kind::Chest(parts) = &window.kind { playlist_at(shared, parts) } else { None };
        let (shown_items, shown_data) = window.stand.get_or_insert_with(|| (items.clone(), [-2, -1, 0, 0]));
        for (i, stack) in items.iter().enumerate() {
            if shown_items.get(i) != Some(stack) {
                let _ = titan_protocol::encode_typed(&mut out, &ContainerSetSlot { window: window.id, state_id: 0, slot: i as i16, stack: stack.clone() });
            }
        }
        if *shown_items != items {
            *shown_items = items;
        }
        // A crafter shows what it would make, and whether redstone has set it off.
        if let (Kind::Box(pos), Some(_)) = (&window.kind, crafter_at(shared, &window.kind)) {
            let powered = i16::from(shared.world.block_at_resident(pos.0, pos.1, pos.2).is_some_and(|s| shared.world.blocks().property(s, "triggered") == Some("true")));
            if shown_data[1] != powered {
                shown_data[1] = powered;
                let _ = titan_protocol::encode_typed(&mut out, &ContainerSetData { window: window.id, property: 9, value: powered });
            }
            if window.preview.as_ref() != Some(shown_items) {
                let grid: Vec<Stack> = shown_items.iter().map(|s| Stack::from_raw(s)).collect();
                let full_maps = shared.maps.full(grid.iter().filter(|s| s.data.len() > 2).filter_map(|s| crate::maps::id_of(&s.to_raw())));
                let made = crate::crafting::craft(&grid, 3, &full_maps).map_or(Stack::EMPTY, |c| c.stack);
                let _ = titan_protocol::encode_typed(&mut out, &ContainerSetSlot { window: window.id, state_id: 0, slot: 45, stack: made.to_raw() });
                window.preview = Some(shown_items.clone());
            }
        }
        if let Some(off) = crafter_at(shared, &window.kind).filter(|off| shown_data[0] != *off) {
            shown_data[0] = off;
            for i in 0..9 {
                let _ = titan_protocol::encode_typed(&mut out, &ContainerSetData { window: window.id, property: i, value: off >> i & 1 });
            }
        }
        if let Some(song) = song.filter(|s| shown_data[0] != *s) {
            shown_data[0] = song;
            let _ = titan_protocol::encode_typed(&mut out, &ContainerSetData { window: window.id, property: 0, value: song });
        }
        return out;
    }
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
/// How a slot of the open window maps to the player's own inventory slots
/// (9 to 35 the bag, 36 to 44 the hotbar, 5 to 8 armour, 45 the off hand).
fn player_slot(kind: MenuKind, index: usize) -> Option<u8> {
    let (bag, end) = match kind {
        MenuKind::Inventory => return (5..=45).contains(&index).then_some(index as u8),
        MenuKind::Chest(n) => (n, n + 36),
        MenuKind::Crafting => (10, 46),
        MenuKind::Furnace(_) => (3, 39),
        MenuKind::Station(_, n, _) => (n, n + 36),
    };
    (bag..end).contains(&index).then(|| (index - bag + 9) as u8)
}

/// Whether what the client says a slot holds is what the server worked out.
/// How many slots a client got wrong are put right one by one; past that it is sent the lot.
const MOST_CORRECTED: usize = 8;

fn agrees(reported: Option<Hashed>, actual: &Stack) -> bool {
    match reported {
        None => actual.is_empty(),
        Some(h) => !actual.is_empty() && h.item == actual.item && h.count == actual.count && (h.components > 0) == (actual.data != [0, 0]),
    }
}

/// Works out a click in the player's window, a chest, a crafting table or a
/// furnace, by the game's rules, and corrects the client if it guessed otherwise.
pub fn handle_click(shared: &Shared, slot: &PlayerSlot<'_>, hotbar: &mut Hotbar, click: &ContainerClick) {
    if hotbar.window.borrow().as_ref().map_or(click.window != 0, |w| w.id != click.window) {
        return; // a window the server did not open
    }
    // Spectators only look, and a lectern's book goes by its buttons alone.
    if slot.game_mode() == 3 || hotbar.window.borrow().as_ref().is_some_and(|w| matches!(w.kind, Kind::Lectern(_))) {
        show_again(shared, slot, hotbar);
        return;
    }
    // Plugins hear of the click first, and may have it come to nothing (a menu of buttons does,
    // for every click).
    if crate::windows::clicked(shared, slot, hotbar, i32::from(click.slot), i32::from(click.button), click.mode) {
        show_again(shared, slot, hotbar);
        return;
    }
    // Two may click in one chest at the same moment, or a hopper be at work on it: a click that
    // was worked out from what is no longer there is worked out again.
    for n in 0..200 {
        if click_through(shared, slot, hotbar, click) {
            return;
        }
        if n > 20 {
            std::thread::sleep(std::time::Duration::from_micros(100));
        }
    }
    show_again(shared, slot, hotbar);
}

/// Works a click out and does it; false, with nothing done, if what it was worked out from had
/// changed by then.
fn click_through(shared: &Shared, slot: &PlayerSlot<'_>, hotbar: &mut Hotbar, click: &ContainerClick) -> bool {
    let mut guard = hotbar.window.borrow_mut();
    let close = |guard: &mut Option<Window>| {
        *guard = None;
        shared.players.send_to(slot.entity_id(), frame(&ContainerClose { window: click.window }));
        true
    };
    // What lies in the store it shows (if it shows one), as it is kept.
    let mut kept: Vec<Vec<u8>> = Vec::new();
    let inventory = slot.inventory().unwrap_or_else(|| vec![EMPTY.to_vec(); 46]);
    let own = |range: std::ops::RangeInclusive<usize>| range.map(|i| Stack::from_raw(&inventory[i])).collect::<Vec<_>>();
    let mut mounted = None;
    // Lay the window's slots out as the game numbers them.
    let (kind, mut slots) = match guard.as_ref().map(|w| &w.kind) {
        None => {
            let mut slots = vec![Stack::EMPTY];
            slots.extend(hotbar.inv_grid.borrow().iter().map(|s| Stack::from_raw(s)));
            slots.extend(own(5..=45));
            (MenuKind::Inventory, slots)
        }
        Some(Kind::Table) => {
            let mut slots = vec![Stack::EMPTY];
            slots.extend(guard.as_ref().map(|w| w.grid.clone()).unwrap_or_default().iter().map(|s| Stack::from_raw(s)));
            (MenuKind::Crafting, slots)
        }
        Some(Kind::Furnace(pos)) => match shared.world.entities().furnace(*pos) {
            Some(found) if near(slot, *pos) => {
                kept = found.items.to_vec();
                (MenuKind::Furnace(found.kind), Vec::new())
            }
            _ => return close(&mut guard),
        },
        Some(Kind::Box(pos)) => match shared.world.entities().chest(*pos) {
            Some(items) if near_store(shared, slot, *pos) => {
                kept = items;
                (MenuKind::Chest(kept.len()), Vec::new())
            }
            _ => return close(&mut guard),
        },
        Some(Kind::Lectern(_)) => return true,
        Some(Kind::Mount(entity)) => match shared.mobs.mount_store(*entity) {
            Some(mount) if by_mount(slot, mount.pos) => {
                mounted = Some(crate::menu::Rules::Mount { saddle: mount.saddle, body: mount.body, kind: mount.kind });
                kept = mount.stacks;
                (MenuKind::Chest(kept.len()), Vec::new())
            }
            _ => return close(&mut guard),
        },
        Some(Kind::Plugin(menu)) => match crate::java::menu_stacks(*menu) {
            Some(items) => {
                kept = items;
                (MenuKind::Chest(kept.len()), Vec::new())
            }
            None => return close(&mut guard),
        },
        Some(Kind::Ender(_)) => (MenuKind::Chest(CHEST_SLOTS), shared.world.entities().ender(&slot.uuid().to_string()).iter().map(|s| Stack::from_raw(s)).collect()),
        Some(Kind::Bench { station, slots, pick, .. }) => (MenuKind::Station(*station, *slots, *pick), guard.as_ref().map(|w| w.grid.clone()).unwrap_or_default().iter().map(|s| Stack::from_raw(s)).collect()),
        Some(Kind::Merchant { pick, .. }) => (MenuKind::Station(crate::station::Station::Merchant, 3, *pick), guard.as_ref().map(|w| w.grid.clone()).unwrap_or_default().iter().map(|s| Stack::from_raw(s)).collect()),
        Some(Kind::Chest(parts)) => {
            for part in parts {
                match shared.world.entities().chest(*part) {
                    Some(items) if near(slot, *part) => kept.extend(items),
                    _ => return close(&mut guard),
                }
            }
            (MenuKind::Chest(kept.len()), Vec::new())
        }
    };
    slots.extend(kept.iter().map(|s| Stack::from_raw(s)));
    if kind != MenuKind::Inventory {
        slots.extend(own(9..=35));
        slots.extend(own(36..=44));
    }
    let carried = Stack::from_raw(&guard.as_ref().map_or_else(|| hotbar.inv_carried.borrow().clone(), |w| w.carried.clone()));
    let offhand = Stack::from_raw(&inventory[45]);
    let mut menu = Menu::new(kind, slots, carried, offhand.clone(), slot.game_mode() == 1, hotbar.drag.borrow().clone());
    crafting_rules(shared, slot, &mut menu);
    let chosen = hotbar.bundle.take();
    menu.chosen = chosen;
    // (What a plugin has the grid make instead.)
    menu.instead.clone_from(&hotbar.made.borrow());
    if menu.instead.is_some() {
        menu.refresh_result();
    }
    if let Some(rules) = mounted {
        menu.rules = rules;
    }
    if let Some(Kind::Box(pos)) = guard.as_ref().map(|w| &w.kind) {
        menu.rules = match shared.world.block_at_resident(pos.0, pos.1, pos.2).map_or("", |s| shared.world.blocks().name_of(s)) {
            "brewing_stand" => crate::menu::Rules::Brewing,
            "crafter" => crate::menu::Rules::Crafter(shared.world.entities().switched_off(*pos) as u32),
            n if n.ends_with("shulker_box") => crate::menu::Rules::ShulkerBox,
            _ => crate::menu::Rules::Anything,
        };
    }
    // An anvil's name box, and whether the player can pay for its result.
    let level = slot.xp().level;
    if let Some(Kind::Bench { rename, .. }) = guard.as_ref().map(|w| &w.kind) {
        menu.rename = rename.clone();
        menu.refresh_result();
        // (What costs nothing is not for taking either, `AnvilMenu.mayPickup`.)
        let anvil = matches!(kind, MenuKind::Station(crate::station::Station::Anvil, ..));
        menu.locked = anvil && (menu.cost <= 0 || !menu.creative && menu.cost > level);
    }
    // A villager's offers, as they stand now; it may have gone (or died) since the window opened.
    let villager = match guard.as_ref().map(|w| &w.kind) {
        Some(Kind::Merchant { villager, .. }) => match trader_of(shared, slot, *villager) {
            Some(trader) => {
                menu.offers = trader.offers;
                menu.refresh_result();
                Some(*villager)
            }
            _ => return close(&mut guard),
        },
        _ => None,
    };
    if let MenuKind::Station(crate::station::Station::Cartography, ..) = kind {
        menu.maps = shared.maps.about(menu.slots.iter().chain([&menu.carried]).filter(|s| s.data.len() > 2).filter_map(|s| crate::maps::id_of(&s.to_raw())));
        menu.refresh_result();
    }
    let cost_before = menu.cost;
    let before = menu.slots.clone();
    menu.click(click.slot, click.button, click.mode);
    // A potion taken out of a brewing stand is one they brewed.
    let brewed = matches!(menu.rules, crate::menu::Rules::Brewing) && (0..3).any(|i| menu.slots[i] != before[i] && crate::drops::item_name(before[i].item).is_some_and(|n| n.ends_with("potion")));
    // The store gets what is to be in it, if nothing else came first. (What the click left alone
    // stays as it was to the letter.)
    if !kept.is_empty() {
        let now: Vec<Vec<u8>> = kept.iter().enumerate().map(|(i, was)| if menu.slots[i] == before[i] { was.clone() } else { menu.slots[i].to_raw() }).collect();
        let entities = shared.world.entities();
        let done = match guard.as_ref().map(|w| &w.kind) {
            Some(Kind::Chest(parts)) => entities.exchange(parts, &kept, &now),
            Some(Kind::Box(pos)) => entities.exchange(&[*pos], &kept, &now),
            Some(Kind::Furnace(pos)) => <[Vec<u8>; 3]>::try_from(now).is_ok_and(|now| entities.exchange_furnace(*pos, &kept, now)),
            Some(Kind::Mount(entity)) => shared.mobs.store_mount(shared, *entity, &kept, &now),
            Some(Kind::Plugin(id)) => crate::java::menu_put(*id, &kept, now),
            _ => true,
        };
        if !done {
            hotbar.bundle.set(chosen);
            return false;
        }
    }
    if brewed {
        crate::advancements::award(shared, slot.uuid(), "brewed_potion", &Default::default());
    }
    if menu.took_result && !menu.creative && cost_before > 0 {
        slot.take_levels(cost_before as u32);
    }
    // Taking from an anvil may wear it (chipped, then damaged, then gone); the
    // workstations each make their sound.
    if menu.took_result {
        if let Some(Kind::Bench { station, at, .. }) = guard.as_ref().map(|w| &w.kind) {
            let at = *at;
            let event = match station {
                crate::station::Station::Anvil => {
                    let blocks = shared.world.blocks();
                    let state = shared.world.block_at(at.0, at.1, at.2);
                    let worn = !menu.creative && shared.drops.roll() < 0.12;
                    match (worn, state.map(|s| blocks.name_of(s))) {
                        (true, Some("damaged_anvil")) => {
                            let _ = shared.edit_block(at, 0);
                            1029
                        }
                        (true, Some(name @ ("anvil" | "chipped_anvil"))) => {
                            let next = if name == "anvil" { "chipped_anvil" } else { "damaged_anvil" };
                            if let (Some(state), Some(new)) = (state, blocks.state_of(next)) {
                                let facing = blocks.property(state, "facing").unwrap_or("north");
                                let _ = shared.edit_block(at, blocks.changed(new, &[("facing", facing)]));
                            }
                            1030
                        }
                        _ => 1030,
                    }
                }
                crate::station::Station::Grindstone => {
                    let xp = crate::station::ground_off(&before[..2], shared.drops.roll());
                    shared.orbs.drop_xp(shared, (f64::from(at.0) + 0.5, f64::from(at.1) + 0.5, f64::from(at.2) + 0.5), xp);
                    1042
                }
                crate::station::Station::Smithing => 1044,
                crate::station::Station::Loom | crate::station::Station::Cartography | crate::station::Station::Stonecutter => {
                    let name = match station {
                        crate::station::Station::Loom => "ui.loom.take_result",
                        crate::station::Station::Cartography => "ui.cartography_table.take_result",
                        _ => "ui.stonecutter.take_result",
                    };
                    sound_at(shared, name, at, 1.0);
                    0
                }
                _ => 0,
            };
            if event != 0 {
                shared.players.broadcast_near(frame(&titan_protocol::packets::play::LevelEvent { event, pos: at, data: 0 }), at.0, at.2);
            }
        }
    }
    *hotbar.drag.borrow_mut() = menu.drag_state();
    for sound in std::mem::take(&mut menu.sounds) {
        crate::hands::others_hear(shared, slot, sound, 0.8, 0.8 + shared.drops.roll() as f32 * 0.4);
    }
    // A map made to show more is drawn once it is taken.
    let charted = menu.took_result && matches!(kind, MenuKind::Station(crate::station::Station::Cartography, ..));
    if charted || menu.used.iter().any(|(r, _)| matches!(r.kind, crate::crafting::Kind::MapExtend { .. })) {
        let result = menu.result_slot();
        for s in menu.slots.iter_mut().enumerate().filter(|(i, _)| Some(*i) != result).map(|(_, s)| s).chain([&mut menu.carried, &mut menu.offhand]).chain(menu.dropped.iter_mut()) {
            if crate::crafting::unfinished_map(s) {
                *s = shared.maps.finished(s);
            }
        }
    }

    // Put everything back where it lives.
    let raw = |range: std::ops::Range<usize>| menu.slots[range].iter().map(Stack::to_raw).collect::<Vec<_>>();
    match guard.as_mut() {
        None => {
            *hotbar.inv_grid.borrow_mut() = raw(1..5);
            *hotbar.inv_carried.borrow_mut() = menu.carried.to_raw();
        }
        Some(w) => {
            w.carried = menu.carried.to_raw();
            match &mut w.kind {
                Kind::Lectern(_) => {}
                Kind::Table => w.grid = raw(1..10),
                Kind::Merchant { .. } => {
                    // The result is worked out from the offers, never kept.
                    let mut grid = raw(0..3);
                    grid[2] = EMPTY.to_vec();
                    w.grid = grid;
                }
                Kind::Bench { station, slots, pick, .. } => {
                    let mut grid = raw(0..*slots);
                    if station.makes_something() {
                        // The result is worked out, never kept: it must not come back on closing.
                        grid[*slots - 1] = EMPTY.to_vec();
                        // A different thing to cut clears the choice, as the client does.
                        if *station == crate::station::Station::Stonecutter && menu.slots[0].item != before[0].item {
                            *pick = -1;
                        }
                        // Which pattern is chosen now, for the client to mark.
                        if let MenuKind::Station(crate::station::Station::Loom, _, now) = menu.kind
                            && *pick != now
                        {
                            *pick = now;
                            shared.players.send_to(slot.entity_id(), frame(&ContainerSetData { window: click.window, property: 0, value: now as i16 }));
                        }
                    }
                    w.grid = grid;
                }
                // (Kept already.)
                Kind::Mount(_) | Kind::Plugin(_) | Kind::Box(_) | Kind::Chest(_) => {}
                Kind::Ender(_) => shared.world.entities().set_ender(&slot.uuid().to_string(), raw(0..CHEST_SLOTS)),
                Kind::Furnace(_) => {
                    if let Some((shown, _)) = w.shown.as_mut() {
                        for i in (0..3).filter(|i| menu.slots[*i] != before[*i]) {
                            shown[i] = menu.slots[i].to_raw();
                        }
                    }
                }
            }
        }
    }
    let window = click.window;
    if let Some(w) = guard.as_ref().filter(|w| matches!(w.kind, Kind::Bench { station: crate::station::Station::Enchanting, .. })) {
        show_enchanting(shared, slot, hotbar, w);
    }
    if matches!(kind, MenuKind::Station(crate::station::Station::Smithing, ..)) {
        let lost = crate::station::at_a_loss(&menu.slots, &menu.slots[3]);
        shared.players.send_to(slot.entity_id(), frame(&ContainerSetData { window, property: 0, value: i16::from(lost) }));
    }
    drop(guard);
    made_by(shared, slot, &menu.used);
    if menu.took_result
        && let MenuKind::Furnace(_) = kind
        && let Some(pos) = hotbar.window.borrow().as_ref().and_then(|w| if let Kind::Furnace(pos) = w.kind { Some(pos) } else { None })
    {
        let (was, left) = (&before[2], &menu.slots[2]);
        shared.statistics.item(slot.uuid(), crate::statistics::kind::CRAFTED, Some(was.item), was.count - if left.item == was.item { left.count } else { 0 });
        let taken = was.count - if left.item == was.item { left.count } else { 0 };
        let cooked = furnace_experience(shared, pos, slot.position(), Some((slot.uuid(), was, taken)));
        made_by(shared, slot, &cooked);
    }
    // Trades made: the villager learns from them and the player gains a little experience each.
    let shop = villager.filter(|v| crate::windows::shop(*v).is_some());
    if let (Some(shop), false) = (shop, menu.trades_made.is_empty()) {
        shared.statistics.add(slot.uuid(), crate::statistics::kind::CUSTOM, crate::statistics::custom::TRADED_WITH_VILLAGER, menu.trades_made.len() as i32);
        crate::happen::later(crate::happen::Of::Trade, || about![slot.uuid(), shop, crate::java::looks::item(&before[2].to_raw())]);
        let rewards = crate::windows::sold(shop, &menu.trades_made);
        let xp: u32 = (0..rewards).map(|_| 3 + (shared.next_entity_id().unsigned_abs() % 4)).sum();
        shared.orbs.drop_xp(shared, slot.position(), xp);
        if let Some(now) = crate::windows::shop(shop) {
            shared.players.send_to(slot.entity_id(), frame(&crate::trades::offers_packet(window, &now)));
        }
    }
    let villager = villager.filter(|_| shop.is_none());
    if let (Some(villager), false) = (villager, menu.trades_made.is_empty()) {
        shared.statistics.add(slot.uuid(), crate::statistics::kind::CUSTOM, crate::statistics::custom::TRADED_WITH_VILLAGER, menu.trades_made.len() as i32);
        crate::happen::later(crate::happen::Of::Trade, || about![slot.uuid(), villager, crate::java::looks::item(&before[2].to_raw())]);
        crate::advancements::award(shared, slot.uuid(), "villager_trade", &crate::advancements::Event { amount: Some(slot.position().1), ..Default::default() });
        let mut xp: u32 = menu.trades_made.iter().map(|_| 3 + (shared.next_entity_id().unsigned_abs() % 4)).sum();
        if let Some((trader, levelled)) = shared.mobs.record_trades(shared, slot.uuid(), villager, &menu.trades_made) {
            shared.players.send_to(slot.entity_id(), frame(&crate::trades::offers_packet(window, &trader.for_player(shared.mobs.reputation(villager, slot.uuid()), slot.hero()))));
            // (Five more for each level it rose.)
            xp += 5 * levelled;
        }
        // The villager gives the experience as orbs, by it.
        let at = shared.mobs.position_of(villager).unwrap_or_else(|| slot.position());
        shared.orbs.drop_xp(shared, (at.0, at.1 + 0.5, at.2), xp);
    }
    // Something else was put down to pay with: yes, or no.
    if let Some(villager) = villager.filter(|_| menu.trades_made.is_empty() && menu.slots[..2] != before[..2] && !menu.slots[..2].iter().all(Stack::is_empty)) {
        shared.mobs.answer(shared, villager, Some(!menu.slots[2].is_empty()));
    }
    for (i, stack) in menu.slots.iter().enumerate() {
        if let Some(p) = player_slot(kind, i).filter(|_| *stack != before[i]) {
            slot.record_stack(i16::from(p), &stack.to_raw());
        }
    }
    if kind != MenuKind::Inventory && menu.offhand != offhand {
        slot.record_stack(45, &menu.offhand.to_raw());
    }
    for thrown in &menu.dropped {
        shared.drops.throw(shared, slot, thrown.to_raw());
    }

    // The client guessed what the click would do. If it guessed differently, show it the truth.
    if let Some(w) = hotbar.window.borrow_mut().as_mut()
        && let Some((shown, _)) = w.stand.as_mut()
    {
        // (Only of what it changed: what someone else changed since the player was last shown the
        // chest is still to be told.)
        for (i, s) in shown.iter_mut().enumerate().filter(|(i, _)| menu.slots.get(*i).is_some_and(|now| *now != before[*i])) {
            *s = menu.slots[i].to_raw();
        }
    }
    let result = menu.result_slot();
    let reported = |i: usize| click.changed.iter().find(|(s, _)| usize::try_from(*s) == Ok(i)).map(|(_, h)| *h);
    let wrong: Vec<usize> = menu
        .slots
        .iter()
        .enumerate()
        .filter(|(i, stack)| {
            Some(*i) != result
                && match reported(*i) {
                    Some(h) => !agrees(h, stack),
                    None => **stack != before[*i],
                }
        })
        .map(|(i, _)| i)
        .collect();
    if wrong.len() > MOST_CORRECTED {
        let stacks = menu.slots.iter().map(Stack::to_raw).collect();
        shared.players.send_to(slot.entity_id(), frame(&ContainerSetContent { window, state_id: click.state_id, stacks, carried: menu.carried.to_raw() }));
    } else {
        // (Only the server knows what a grid makes: that is always told.)
        for i in wrong.into_iter().chain(result) {
            shared.players.send_to(slot.entity_id(), frame(&ContainerSetSlot { window, state_id: click.state_id, slot: i as i16, stack: menu.slots[i].to_raw() }));
        }
        if !agrees(click.carried, &menu.carried) {
            shared.players.send_to(slot.entity_id(), frame(&titan_protocol::packets::play::SetCursorItem(menu.carried.to_raw())));
        }
    }
    if result.is_some_and(|r| if r == 0 { menu.slots[1..].iter().zip(&before[1..]).take(9).any(|(a, b)| a != b) } else { menu.slots[..r] != before[..r] }) {
        crate::windows::remade(shared, slot, hotbar);
    }
    crate::windows::note(shared, slot.uuid(), hotbar);
    true
}

/// Shows the open window again as it is, with nothing on the cursor changed.
fn show_again(shared: &Shared, slot: &PlayerSlot<'_>, hotbar: &Hotbar) {
    let guard = hotbar.window.borrow();
    let Some(w) = guard.as_ref() else {
        let inventory = slot.inventory().unwrap_or_else(|| vec![EMPTY.to_vec(); 46]);
        shared.players.send_to(slot.entity_id(), frame(&ContainerSetContent { window: 0, state_id: 0, stacks: inventory, carried: hotbar.inv_carried.borrow().clone() }));
        return;
    };
    let mut stacks = match &w.kind {
        Kind::Lectern(at) => shared.world.entities().chest(*at).unwrap_or_default(),
        Kind::Furnace(at) => shared.world.entities().furnace(*at).map(|f| f.items.to_vec()).unwrap_or_default(),
        kind => stored(shared, kind, slot.uuid()).unwrap_or_else(|| w.grid.clone()),
    };
    if !matches!(w.kind, Kind::Lectern(_)) && !(matches!(w.kind, Kind::Plugin(_)) && hotbar.screen.get() == LECTERN_SCREEN) {
        let at = player_stacks(slot);
        stacks.extend((9..=44).map(&at));
    }
    shared.players.send_to(slot.entity_id(), frame(&ContainerSetContent { window: w.id, state_id: 0, stacks, carried: w.carried.clone() }));
}

/// What a menu that crafts goes by: the maps in it that can show no more, and
/// the only recipes there are for the player, where `limited_crafting` says so.
pub fn crafting_rules(shared: &Shared, slot: &PlayerSlot<'_>, menu: &mut Menu) {
    if !matches!(menu.kind, MenuKind::Inventory | MenuKind::Crafting) {
        return;
    }
    menu.selected = usize::from(slot.selected_hotbar());
    menu.full_maps = shared.maps.full(menu.slots.iter().filter(|s| s.data.len() > 2).filter_map(|s| crate::maps::id_of(&s.to_raw())));
    if shared.rules.on(crate::gamerules::rule::LIMITED_CRAFTING) {
        menu.only = shared.players.with_book(slot.uuid(), |book| book.known.clone());
    }
    menu.refresh_result();
}

/// What a player made, and with what: they know those recipes from now on.
fn made_by(shared: &Shared, slot: &PlayerSlot<'_>, used: &[(std::sync::Arc<crate::crafting::Recipe>, Vec<i32>)]) {
    if used.is_empty() {
        return;
    }
    let table = crate::crafting::table();
    crate::recipebook::learn(shared, slot.uuid(), used.iter().filter_map(|(r, _)| table.named(&r.id)));
    for (r, with) in used {
        // (A furnace's are counted by what is taken out.)
        if !matches!(r.kind, crate::crafting::Kind::Cook { .. }) {
            shared.statistics.item(slot.uuid(), crate::statistics::kind::CRAFTED, r.made.item, r.made.count.max(1));
        }
        if !matches!(r.kind, crate::crafting::Kind::Cook { .. }) {
            crate::happen::later(crate::happen::Of::Craft, || about![slot.uuid(), crate::java::looks::item(&r.made.stack().to_raw())]);
        }
        let names: Vec<&str> = with.iter().filter_map(|i| crate::drops::item_name(*i)).collect();
        crate::advancements::award(shared, slot.uuid(), "recipe_crafted", &crate::advancements::Event { recipe: Some(&r.id), inventory: &names, ..Default::default() });
    }
}

/// Lets out the experience of what a furnace cooked since this was last asked,
/// at a place. `by` is who takes what is in it, and how many. Returns the recipes it cooked.
pub fn furnace_experience(shared: &Shared, pos: Pos, at: (f64, f64, f64), by: Option<(uuid::Uuid, &Stack, i32)>) -> Vec<(std::sync::Arc<crate::crafting::Recipe>, Vec<i32>)> {
    let table = crate::crafting::table();
    let mut out = Vec::new();
    for (id, times) in shared.world.entities().take_furnace_used(pos) {
        let Some(r) = table.named(&id).map(|i| table.list[i].clone()) else { continue };
        if let crate::crafting::Kind::Cook { xp, .. } = r.kind {
            // A part of a point is a chance of one.
            let points = times as f32 * xp;
            let more = u32::from(shared.drops.roll() < f64::from(points.fract()));
            let points = points as u32 + more;
            let points = by.map_or(points, |(who, was, taken)| crate::happen::tell(crate::happen::Of::Extract, || about![who, pos.0, pos.1, pos.2, crate::java::looks::item(&was.to_raw()), taken, points]).number(points).unwrap_or(0));
            shared.orbs.drop_xp(shared, at, points);
        }
        out.push((r, Vec::new()));
    }
    out
}

/// A recipe was clicked in the recipe book: what it needs goes in the grid.
pub fn handle_place_recipe(shared: &Shared, slot: &PlayerSlot<'_>, hotbar: &Hotbar, window: i32, shown: i32, most: bool) {
    if slot.game_mode() == 3 || hotbar.window.borrow().as_ref().map_or(window != 0, |w| w.id != window) {
        return;
    }
    let table = crate::crafting::table();
    let Some(&(i, n)) = usize::try_from(shown).ok().and_then(|i| table.shows.get(i)) else { return };
    let recipe = &table.list[i];
    if !shared.players.with_book(slot.uuid(), |book| book.known.contains(&recipe.id)).unwrap_or(false) {
        return;
    }
    if crate::happen::tell(crate::happen::Of::RecipeClick, || about![slot.uuid(), recipe.id, most]).no() {
        return;
    }
    let mut guard = hotbar.window.borrow_mut();
    let furnace = match guard.as_ref().map(|w| &w.kind) {
        Some(Kind::Furnace(pos)) if near(slot, *pos) => match shared.world.entities().furnace(*pos) {
            Some(f) => Some((*pos, f)),
            None => return,
        },
        None | Some(Kind::Table) => None,
        _ => return,
    };
    let inventory = slot.inventory().unwrap_or_else(|| vec![EMPTY.to_vec(); 46]);
    let own: Vec<usize> = (36..45).chain(9..36).chain([45]).collect();
    let mut bag = crate::recipebook::Bag { slots: own.iter().map(|i| Stack::from_raw(&inventory[*i])).collect(), selected: usize::from(slot.selected_hotbar()), dropped: Vec::new() };
    let creative = slot.game_mode() == 1;
    let (ghost, mut slots, kind) = if let Some((pos, f)) = furnace {
        // Not what this kind of furnace cooks.
        if !matches!(recipe.kind, crate::crafting::Kind::Cook { place, .. } if place == f.kind) {
            return;
        }
        let mut grid = [Stack::from_raw(&f.items[0])];
        let mut result = Stack::from_raw(&f.items[2]);
        let ghost = crate::recipebook::place(&mut bag, &mut grid, 1, Some(&mut result), recipe, most, creative);
        let items = [grid[0].to_raw(), f.items[1].clone(), result.to_raw()];
        if let Some((shown, _)) = guard.as_mut().and_then(|w| w.shown.as_mut()) {
            *shown = items.clone();
        }
        shared.world.entities().set_furnace_items(pos, items.clone());
        (ghost, items.iter().map(|s| Stack::from_raw(s)).collect::<Vec<_>>(), MenuKind::Furnace(f.kind))
    } else {
        let wide = if guard.is_some() { 3 } else { 2 };
        let kept = guard.as_ref().map_or_else(|| hotbar.inv_grid.borrow().clone(), |w| w.grid.clone());
        let mut grid: Vec<Stack> = kept.iter().map(|s| Stack::from_raw(s)).collect();
        // (Too big for the grid: the client offers none of those, and nothing would fit.)
        let too_big = match &recipe.kind {
            crate::crafting::Kind::Shaped { w, h, .. } => *w > wide || *h > wide,
            crate::crafting::Kind::Cook { .. } | crate::crafting::Kind::Cut(_) | crate::crafting::Kind::Upgrade { .. } | crate::crafting::Kind::Trim { .. } => true,
            _ => false,
        };
        if too_big {
            return;
        }
        let ghost = crate::recipebook::place(&mut bag, &mut grid, wide, None, recipe, most, creative);
        let raw = grid.iter().map(Stack::to_raw).collect();
        match guard.as_mut() {
            Some(w) => w.grid = raw,
            None => *hotbar.inv_grid.borrow_mut() = raw,
        }
        grid.insert(0, Stack::EMPTY);
        (ghost, grid, if wide == 3 { MenuKind::Crafting } else { MenuKind::Inventory })
    };
    for (stack, i) in bag.slots.iter().zip(&own) {
        let raw = stack.to_raw();
        if raw != inventory[*i] {
            slot.record_stack(*i as i16, &raw);
        }
    }
    for thrown in &bag.dropped {
        shared.drops.throw(shared, slot, thrown.to_raw());
    }
    // The window as it is now.
    let carried = guard.as_ref().map_or_else(|| hotbar.inv_carried.borrow().clone(), |w| w.carried.clone());
    drop(guard);
    let now = slot.inventory().unwrap_or_else(|| vec![EMPTY.to_vec(); 46]);
    slots.extend(now[if kind == MenuKind::Inventory { 5..46 } else { 9..45 }].iter().map(|s| Stack::from_raw(s)));
    let mut menu = Menu::new(kind, slots, Stack::EMPTY, Stack::EMPTY, creative, Default::default());
    crafting_rules(shared, slot, &mut menu);
    shared.players.send_to(slot.entity_id(), frame(&ContainerSetContent { window, state_id: 0, stacks: menu.slots.iter().map(Stack::to_raw).collect(), carried }));
    if ghost {
        shared.players.send_to(slot.entity_id(), crate::recipebook::ghost(window, recipe, n));
    }
    crate::windows::remade(shared, slot, hotbar);
}

/// The result slot of the open workstation, sent to the player along with
/// an anvil's cost.
fn show_result(shared: &Shared, slot: &PlayerSlot<'_>, window: &Window) {
    let Kind::Bench { station, slots, pick, rename, .. } = &window.kind else { return };
    if !station.makes_something() {
        return;
    }
    let inputs: Vec<Stack> = window.grid[..slots - 1].iter().map(|s| Stack::from_raw(s)).collect();
    let (made, cost) = crate::station::result(*station, &inputs, *pick, rename.as_deref(), slot.game_mode() == 1);
    // (Shown even to who cannot pay for it.)
    shared.players.send_to(slot.entity_id(), frame(&ContainerSetSlot { window: window.id, state_id: 0, slot: (slots - 1) as i16, stack: made.to_raw() }));
    if *station == crate::station::Station::Anvil {
        shared.players.send_to(slot.entity_id(), frame(&ContainerSetData { window: window.id, property: 0, value: cost as i16 }));
    }
    if *station == crate::station::Station::Smithing {
        shared.players.send_to(slot.entity_id(), frame(&ContainerSetData { window: window.id, property: 0, value: i16::from(crate::station::at_a_loss(&inputs, &made)) }));
    }
}

/// A button in the open window was pressed: the stonecutter's choice.
pub fn handle_button(shared: &Shared, slot: &PlayerSlot<'_>, hotbar: &Hotbar, window: i32, button: i32) {
    let mut guard = hotbar.window.borrow_mut();
    let Some(w) = guard.as_mut().filter(|w| w.id == window) else { return };
    if let Kind::Lectern(at) = w.kind {
        drop(guard);
        return crate::books::lectern_button(shared, slot, at, button);
    }
    if let Kind::Bench { station: crate::station::Station::Stonecutter, pick, .. } = &mut w.kind {
        *pick = button;
        show_result(shared, slot, w);
        drop(guard);
        crate::windows::remade(shared, slot, hotbar);
    } else if let Kind::Bench { station: crate::station::Station::Loom, pick, .. } = &mut w.kind {
        let [banner, dye, pattern] = [0, 1, 2].map(|i| Stack::from_raw(&w.grid[i]));
        if !banner.is_empty() && !dye.is_empty() && usize::try_from(button).is_ok_and(|b| b < crate::station::patterns_for(&pattern).len()) {
            *pick = button;
            shared.players.send_to(slot.entity_id(), frame(&ContainerSetData { window, property: 0, value: button as i16 }));
            show_result(shared, slot, w);
            drop(guard);
            crate::windows::remade(shared, slot, hotbar);
        }
    } else {
        enchant_button(shared, slot, hotbar, w, button);
    }
}

/// The text in an anvil's name box changed.
pub fn handle_rename(shared: &Shared, slot: &PlayerSlot<'_>, hotbar: &Hotbar, text: &str) {
    let mut guard = hotbar.window.borrow_mut();
    let Some(w) = guard.as_mut() else { return };
    if let Kind::Bench { station: crate::station::Station::Anvil, rename, .. } = &mut w.kind {
        // (`StringUtil.filterText`; a name too long is no name.)
        let text: String = text.chars().filter(|c| *c >= ' ' && !matches!(c, '\u{7f}' | '§')).collect();
        if text.encode_utf16().count() > 50 {
            return;
        }
        *rename = Some(text);
        show_result(shared, slot, w);
        drop(guard);
        crate::windows::remade(shared, slot, hotbar);
    }
}

pub fn return_items(shared: &Shared, who: uuid::Uuid, items: Vec<Vec<u8>>) {
    for stack in items.into_iter().filter(|s| item_of(s).is_some()) {
        // (As much as there is room for; the rest falls at their feet.)
        let left = shared.players.put_back(who, &stack);
        if let (Some(rest), Some(at)) = (crate::drops::with_count(&stack, left).filter(|_| left > 0), shared.players.target_of(who)) {
            shared.drops.spawn(&shared.players, shared.next_entity_id(), at, rest);
        }
    }
}

/// A window is no longer looked into: lids fall shut, and what lay in a crafting grid or on
/// the cursor goes back to the player.
pub fn shut(shared: &Shared, who: uuid::Uuid, window: Window) {
    return_items(shared, who, shut_down(shared, who, window));
}

/// A window is shut. What lay in it that is the player's own.
fn shut_down(shared: &Shared, who: uuid::Uuid, mut window: Window) -> Vec<Vec<u8>> {
    crate::windows::shut(shared, who, &mut window);
    match &window.kind {
        Kind::Chest(parts) => lid(shared, parts, false),
        Kind::Box(pos) | Kind::Ender(pos) => opened(shared, *pos, false),
        // (The plugin is told its menu was closed.)
        Kind::Plugin(menu) => {
            if let Some(name) = shared.players.name_of_uuid(who) {
                crate::java::menu_closed(&name, *menu);
            }
        }
        _ => {}
    }
    let mut items = window.grid;
    items.push(window.carried);
    items
}

/// Someone who died comes back: what they had on the cursor and in a grid then falls where they
/// lay (`AbstractContainerMenu.dropOrPlaceInInventory`, for a player who is removed).
pub fn fall_out(shared: &Shared, slot: &PlayerSlot<'_>, hotbar: &Hotbar) {
    let window = hotbar.window.borrow_mut().take();
    if window.is_none() {
        crate::windows::take_put(shared, slot, hotbar);
    }
    let mut items = std::mem::replace(&mut *hotbar.inv_grid.borrow_mut(), vec![EMPTY.to_vec(); 4]);
    items.push(std::mem::replace(&mut *hotbar.inv_carried.borrow_mut(), EMPTY.to_vec()));
    items.extend(window.into_iter().flat_map(|w| shut_down(shared, slot.uuid(), w)));
    crate::windows::forget(slot.uuid());
    for stack in items.into_iter().filter(|s| item_of(s).is_some()) {
        shared.drops.scatter(&shared.players, shared.next_entity_id(), slot.position(), stack);
    }
}

/// The player closed the window: what lay in a crafting grid or on the cursor goes back to them.
pub fn handle_close(shared: &Shared, slot: &PlayerSlot<'_>, hotbar: &Hotbar, window: i32) {
    let leftovers = {
        let guard = hotbar.window.borrow();
        match guard.as_ref() {
            Some(w) if w.id == window => {
                drop(guard);
                return hotbar.leave();
            }
            Some(_) => return,
            None if window == 0 => {
                drop(guard);
                crate::windows::shut_own(slot.uuid());
                crate::windows::take_put(shared, slot, hotbar);
                let mut items = std::mem::replace(&mut *hotbar.inv_grid.borrow_mut(), vec![EMPTY.to_vec(); 4]);
                items.push(std::mem::replace(&mut *hotbar.inv_carried.borrow_mut(), EMPTY.to_vec()));
                items
            }
            None => return,
        }
    };
    crate::windows::forget(slot.uuid());
    return_items(shared, slot.uuid(), leftovers);
}

#[cfg(test)]
mod tests {
    #[test]
    fn merchant_menu_is_vanilla_id() {
        assert_eq!(super::MERCHANT_MENU, 18);
    }
    use super::*;

    #[test]
    fn a_shulker_box_opens_only_with_room_for_its_lid() {
        let shared = crate::mobs::tests::flat_with_a_player();
        let blocks = shared.world.blocks();
        let put = |p: Pos, name: &str| shared.edit_block(p, blocks.parse_state(name).unwrap()).unwrap();
        put((4, -60, 4), "shulker_box[facing=up]");
        assert!(lid_has_room(&shared, (4, -60, 4)));
        put((4, -59, 4), "stone_slab[type=top]");
        assert!(lid_has_room(&shared, (4, -60, 4)));
        put((4, -59, 4), "stone");
        assert!(!lid_has_room(&shared, (4, -60, 4)));
        put((4, -60, 4), "shulker_box[facing=down]");
        assert!(!lid_has_room(&shared, (4, -60, 4)), "the ground is in its way");
    }

    #[test]
    fn slots_map_between_each_window_and_the_inventory() {
        assert_eq!(player_slot(MenuKind::Chest(27), 5), None);
        assert_eq!(player_slot(MenuKind::Chest(27), 27), Some(9));
        assert_eq!(player_slot(MenuKind::Chest(27), 62), Some(44));
        assert_eq!(player_slot(MenuKind::Chest(27), 63), None);
        assert_eq!(player_slot(MenuKind::Chest(54), 54), Some(9));
        assert_eq!(player_slot(MenuKind::Chest(54), 89), Some(44));
        assert_eq!(player_slot(MenuKind::Crafting, 9), None);
        assert_eq!(player_slot(MenuKind::Crafting, 10), Some(9));
        assert_eq!(player_slot(MenuKind::Crafting, 45), Some(44));
        assert_eq!(player_slot(MenuKind::Furnace(0), 2), None);
        assert_eq!(player_slot(MenuKind::Furnace(0), 3), Some(9));
        assert_eq!(player_slot(MenuKind::Furnace(0), 38), Some(44));
        assert_eq!(player_slot(MenuKind::Inventory, 4), None);
        assert_eq!(player_slot(MenuKind::Inventory, 5), Some(5));
        assert_eq!(player_slot(MenuKind::Inventory, 45), Some(45));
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
    fn the_clients_report_is_checked_by_item_count_and_whether_there_is_extra_data() {
        let plain = Stack::new(5, 3);
        assert!(agrees(Some(Hashed { item: 5, count: 3, components: 0 }), &plain));
        assert!(!agrees(Some(Hashed { item: 5, count: 2, components: 0 }), &plain));
        assert!(!agrees(Some(Hashed { item: 6, count: 3, components: 0 }), &plain));
        assert!(!agrees(Some(Hashed { item: 5, count: 3, components: 1 }), &plain));
        assert!(!agrees(None, &plain));
        assert!(agrees(None, &Stack::EMPTY));
    }

    #[test]
    fn a_chest_minecart_is_clicked_in_while_it_is_near() {
        let shared = crate::script::tests::flat(None);
        let slot = shared.players.reserve(uuid::Uuid::from_u128(2), "Amy", 99).unwrap();
        let _ = slot.announce();
        shared.players.set_game_mode("Amy", 0);
        let go = |x: f64| slot.apply_move(&titan_protocol::packets::play::PlayerMove { position: Some((x, -60.0, 0.5)), rotation: None, on_ground: true });
        go(0.5);
        crate::script::tests::say(&shared, "setblock 2 -60 0 rail").unwrap();
        assert!(shared.vehicles.place(&shared, "chest_minecart", None, (2, -60, 0)));
        let store = shared.vehicles.store_at((2, -60, 0)).unwrap();
        let mut hotbar = Hotbar::default();
        open_cart(&shared, &slot, &hotbar, store, "barrel", "Minecart with Chest");
        shared.players.set_slot(slot.uuid(), 36, crate::drops::stack_of(1, 5));
        let window = hotbar.window.borrow().as_ref().unwrap().id;
        // Shift on the first hotbar slot: into the cart.
        handle_click(&shared, &slot, &mut hotbar, &ContainerClick { window, state_id: 0, slot: 27 + 27, button: 0, mode: 1, changed: Vec::new(), carried: None });
        assert!(hotbar.window.borrow().is_some(), "still open");
        assert_eq!(shared.world.entities().chest(store).unwrap()[0], crate::drops::stack_of(1, 5));
        keep_open(&shared, &slot, &hotbar);
        assert!(hotbar.window.borrow().is_some());
        go(20.0);
        keep_open(&shared, &slot, &hotbar);
        assert!(hotbar.window.borrow().is_none(), "too far away");
    }

    #[test]
    fn bookshelves_count_on_both_rows_through_anything_that_gives_way() {
        let shared = crate::script::tests::flat(None);
        let put = |x: i32, y: i32, z: i32, name: &str| {
            let _ = shared.world.block_at(x, y, z);
            shared.edit_block((x, y, z), shared.world.blocks().parse_state(name).unwrap()).unwrap();
        };
        let at = (4, -60, 4);
        put(6, -60, 4, "bookshelf");
        put(6, -59, 4, "bookshelf");
        assert_eq!(bookshelves(&shared, at), 2);
        // A block before the upper one hides only that.
        put(5, -59, 4, "stone");
        assert_eq!(bookshelves(&shared, at), 1);
        put(5, -59, 4, "air");
        put(5, -60, 4, "stone");
        assert_eq!(bookshelves(&shared, at), 1);
        put(5, -60, 4, "water");
        assert_eq!(bookshelves(&shared, at), 2);
    }

    #[test]
    fn a_crafter_shows_what_it_would_make() {
        let shared = crate::script::tests::flat(None);
        let slot = shared.players.reserve(uuid::Uuid::from_u128(2), "Amy", 99).unwrap();
        let at = (2, -60, 0);
        crate::script::tests::say(&shared, "setblock 2 -60 0 crafter{Items:[{Slot:0b,id:\"oak_log\",count:2}]}").unwrap();
        slot.apply_move(&titan_protocol::packets::play::PlayerMove { position: Some((0.5, -60.0, 0.5)), rotation: None, on_ground: true });
        let hotbar = Hotbar::default();
        open_box(&shared, &slot, &hotbar, at, "crafter");
        let window = hotbar.window.borrow().as_ref().unwrap().id;
        let planks = frame(&ContainerSetSlot { window, state_id: 0, slot: 45, stack: crate::drops::stack_of(crate::drops::item_named("oak_planks").unwrap(), 4) });
        let told = poll(&shared, &hotbar, slot.uuid());
        assert!(told.windows(planks.len()).any(|w| *w == *planks));
        assert!(poll(&shared, &hotbar, slot.uuid()).is_empty(), "told once");
    }

    #[test]
    fn what_the_dead_held_on_the_cursor_falls_where_they_lay() {
        let shared = crate::mobs::tests::flat_with_a_player();
        let slot = shared.players.reserve(uuid::Uuid::from_u128(2), "Amy", 99).unwrap();
        let hotbar = Hotbar::default();
        let stone = crate::drops::item_named("stone").unwrap();
        *hotbar.inv_carried.borrow_mut() = crate::drops::stack_of(stone, 3);
        hotbar.inv_grid.borrow_mut()[2] = crate::drops::stack_of(stone, 5);
        fall_out(&shared, &slot, &hotbar);
        let mut lying: Vec<u32> = shared.drops.seen().iter().filter_map(|d| shared.drops.stack(d.0)).map(|s| crate::drops::count_of(&s)).collect();
        lying.sort_unstable();
        assert_eq!(lying, [3, 5]);
        // Empty hands, in the way a window's packets have them.
        assert_eq!((hotbar.inv_carried.borrow().clone(), hotbar.inv_grid.borrow().clone()), (EMPTY.to_vec(), vec![EMPTY.to_vec(); 4]));
        fall_out(&shared, &slot, &hotbar);
        assert_eq!(shared.drops.seen().len(), 2, "nothing more to fall");
    }

    #[test]
    fn a_count_of_air_is_an_empty_slot() {
        let air = crate::drops::stack_of(0, 1);
        assert_eq!(item_of(&air), None, "replacing a slot with air leaves nothing");
        assert_eq!(item_of(&EMPTY), None);
        let stone = crate::drops::item_named("stone").unwrap();
        assert_eq!(item_of(&crate::drops::stack_of(stone, 3)), Some(stone));
    }
}
