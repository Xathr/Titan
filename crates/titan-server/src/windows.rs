//! The windows players have open, as plugins hear of them and ask about them: opened, clicked in,
//! dragged across and closed, and what a grid or workstation is about to make.
//!
//! A window itself belongs to its player's connection alone (`container.rs`). While plugins run,
//! what is in it beside the stores it shows (a grid, the cursor) is noted here too, where the
//! others can see it; what a plugin would have changed of it waits here for the connection.

use std::collections::HashMap;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

use titan_protocol::packets::play::{ContainerClose, ContainerSetData, ContainerSetSlot, SetCursorItem};
use uuid::Uuid;

use crate::blockentity::EMPTY;
use crate::building::Hotbar;
use crate::container::{Kind, Window};
use crate::happen::{Answer, Of};
use crate::menu::{Menu, MenuKind, Stack};
use crate::players::{PlayerSlot, frame};
use crate::state::Shared;
use crate::station::Station;
use crate::trades::Trader;

type Pos = (i32, i32, i32);

/// What a grid is to make instead, while these lie in it.
#[derive(Debug, Clone)]
pub struct Instead {
    pub of: Vec<i32>,
    pub made: Stack,
    pub cost: Option<i32>,
}

/// An open window, as others see it.
#[derive(Debug, Clone, Default)]
struct Seen {
    name: String,
    at: Option<Pos>,
    entity: i32,
    grid: Vec<Vec<u8>>,
    carried: Vec<u8>,
    cost: i32,
    text: String,
    pick: i32,
    /// What a plugin has it make instead.
    made: Option<Vec<u8>>,
    /// What plugins put in its slots, -1 for the cursor and [`RESULT`] for what it makes.
    put: Vec<(i32, Vec<u8>)>,
    /// The numbers beside its slots plugins set (how far a furnace is): which, and to what.
    data: Vec<(i16, i16)>,
    /// The number a plugin that opened it knows it by; 0 for one it did not open.
    token: i64,
    /// What an enchanting table offers: what each costs, the enchantment shown and its level.
    offers: String,
}

/// The slot a plugin puts what a grid or workstation is to make in.
const RESULT: i32 = 99;

/// The number of a window a server's own plugin opens: it has none to know it by.
pub const ANYWHERE: i64 = i64::MAX;

/// What a plugin lays in a window before it is open.
#[derive(Default)]
struct Laid {
    token: i64,
    put: Vec<(i32, Vec<u8>)>,
    data: Vec<(i16, i16)>,
}

static LAID: Mutex<Option<HashMap<Uuid, Laid>>> = Mutex::new(None);

fn laid<R>(with: impl FnOnce(&mut HashMap<Uuid, Laid>) -> R) -> R {
    with(LAID.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(HashMap::new))
}

/// A trader a plugin made: what it offers, and which of its offers give experience.
struct Shop {
    trader: Trader,
    rewards: Vec<bool>,
}

/// These, by numbers no entity has.
static SHOPS: Mutex<Option<HashMap<i32, Shop>>> = Mutex::new(None);

fn shops<R>(with: impl FnOnce(&mut HashMap<i32, Shop>) -> R) -> R {
    with(SHOPS.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(HashMap::new))
}

/// The trader of that number a plugin made.
pub fn shop(id: i32) -> Option<Trader> {
    if id >= -1 { None } else { shops(|all| all.get(&id).map(|s| s.trader.clone())) }
}

/// Offers of a plugin's trader were taken: how many of them give experience.
pub fn sold(id: i32, made: &[usize]) -> usize {
    shops(|all| {
        let Some(shop) = all.get_mut(&id) else { return 0 };
        for i in made {
            if let Some(offer) = shop.trader.offers.get_mut(*i) {
                offer.uses += 1;
            }
        }
        made.iter().filter(|i| shop.rewards.get(**i) == Some(&true)).count()
    })
}

/// Sets what a plugin's trader offers (`Offers`, as the game saves a villager's), or lets go of it.
pub fn set_shop(id: i32, offers: Option<&crate::nbt::Tag>) {
    let made = offers.and_then(|offers| {
        let list = offers.get("Recipes")?.as_list()?;
        let mut trader = Trader::from_game_offers(0, 1, 0, offers)?;
        // (It has no levels to show, as the wandering trader has none.)
        trader.profession = crate::trades::WANDERING;
        for (offer, told) in trader.offers.iter_mut().zip(list) {
            offer.special = told.get("specialPrice").and_then(crate::nbt::Tag::as_int).unwrap_or(0);
        }
        let rewards = list.iter().map(|r| r.get("rewardExp").and_then(crate::nbt::Tag::as_int) != Some(0)).collect();
        Some(Shop { trader, rewards })
    });
    shops(|all| match made {
        Some(shop) => all.insert(id, shop),
        None => all.remove(&id),
    });
}

/// How often each offer of a plugin's trader has been taken.
pub fn shop_uses(id: i32) -> Vec<i32> {
    shops(|all| all.get(&id).map(|s| s.trader.offers.iter().map(|o| o.uses).collect()).unwrap_or_default())
}

static OPEN: Mutex<Option<HashMap<Uuid, Seen>>> = Mutex::new(None);
static ANY_PUT: AtomicBool = AtomicBool::new(false);

fn open<R>(with: impl FnOnce(&mut HashMap<Uuid, Seen>) -> R) -> R {
    with(OPEN.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(HashMap::new))
}

/// What a window is called, and the block or the entity it is of.
fn about(shared: &Shared, kind: Option<&Kind>) -> (String, Option<Pos>, i32) {
    let block = |at: Pos| shared.world.block_at(at.0, at.1, at.2).map_or_else(String::new, |s| shared.world.blocks().name_of(s).to_owned());
    match kind {
        None => ("inventory".to_owned(), None, -1),
        Some(Kind::Chest(parts)) => (parts.first().map(|p| block(*p)).unwrap_or_default(), parts.first().copied(), -1),
        Some(Kind::Table) => ("crafting_table".to_owned(), None, -1),
        Some(Kind::Box(at)) => match shared.vehicles.storing(*at) {
            Some(cart) => ("vehicle".to_owned(), None, cart),
            None => (block(*at), Some(*at), -1),
        },
        Some(Kind::Furnace(at) | Kind::Lectern(at)) => (block(*at), Some(*at), -1),
        Some(Kind::Ender(at)) => ("ender_chest".to_owned(), Some(*at), -1),
        Some(Kind::Bench { station, at, .. }) => {
            let name = match station {
                Station::Anvil => "anvil",
                Station::Grindstone => "grindstone",
                Station::Stonecutter => "stonecutter",
                Station::Smithing => "smithing_table",
                Station::Loom => "loom",
                Station::Cartography => "cartography_table",
                Station::Enchanting => "enchanting_table",
                Station::Beacon => "beacon",
                Station::Merchant => "merchant",
                Station::Plain => "plain",
            };
            (name.to_owned(), Some(*at), -1)
        }
        Some(Kind::Mount(entity)) => ("mount".to_owned(), None, *entity),
        Some(Kind::Merchant { villager, .. }) => ("merchant".to_owned(), None, *villager),
        Some(Kind::Plugin(_)) => ("plugin".to_owned(), None, -1),
    }
}

/// Notes what a window holds now, for plugins that ask.
pub fn note(shared: &Shared, who: Uuid, hotbar: &Hotbar) {
    if !crate::java::running() {
        return;
    }
    let guard = hotbar.window.borrow();
    let (name, at, entity) = about(shared, guard.as_ref().map(|w| &w.kind));
    let made = hotbar.made.borrow().as_ref().map(|m| m.made.to_raw());
    let asks = hotbar.made.borrow().as_ref().and_then(|m| m.cost);
    let mut seen = Seen { name, at, entity, made, ..Seen::default() };
    match guard.as_ref() {
        Some(w) => {
            (seen.grid, seen.carried) = (w.grid.clone(), w.carried.clone());
            match &w.kind {
                Kind::Bench { station, slots, pick, rename, .. } => {
                    (seen.pick, seen.text) = (*pick, rename.clone().unwrap_or_default());
                    if *station == Station::Enchanting && w.grid.first().is_some_and(|s| crate::container::item_of(s).is_some()) {
                        let at = at.unwrap_or_default();
                        let o = crate::enchant::table_offers(hotbar.enchant_seed.get(), &Stack::from_raw(&w.grid[0]), crate::container::bookshelves(shared, at));
                        seen.offers = (0..3).filter_map(|i| Some(format!("{} {} {}", o.costs[i], crate::enchant::get(o.hints[i])?.name, o.levels[i]))).collect::<Vec<_>>().join(",");
                    }
                    if matches!(station, Station::Anvil | Station::Grindstone | Station::Smithing | Station::Stonecutter) {
                        // (What it makes, for whoever asks what is in its last slot.)
                        let laid: Vec<Stack> = w.grid[..slots - 1].iter().map(|s| Stack::from_raw(s)).collect();
                        let (made, cost) = crate::station::result(*station, &laid, *pick, rename.as_deref(), false);
                        seen.cost = asks.unwrap_or(cost);
                        seen.grid[slots - 1] = made.to_raw();
                    }
                }
                Kind::Merchant { pick, .. } => seen.pick = *pick,
                _ => {}
            }
        }
        None => {
            (seen.grid, seen.carried) = (hotbar.inv_grid.borrow().clone(), hotbar.inv_carried.borrow().clone());
            // (Nothing in it: it is as good as shut.)
            if seen.grid.iter().chain([&seen.carried]).all(|s| crate::container::item_of(s).is_none()) {
                open(|all| all.get(&who).is_some_and(|s| s.put.is_empty()).then(|| all.remove(&who)));
                return;
            }
        }
    }
    open(|all| {
        let (put, data, token) = all.get_mut(&who).map(|s| (std::mem::take(&mut s.put), std::mem::take(&mut s.data), s.token)).unwrap_or_default();
        all.insert(who, Seen { put, data, token, ..seen });
    });
}

/// What is said of the window in each thing told of it.
fn place(shared: &Shared, hotbar: &Hotbar) -> (String, String, String, String) {
    let (name, at, _) = about(shared, hotbar.window.borrow().as_ref().map(|w| &w.kind));
    let word = |n: fn(Pos) -> i32| at.map_or_else(String::new, |p| n(p).to_string());
    (name, word(|p| p.0), word(|p| p.1), word(|p| p.2))
}

fn is_plugins(hotbar: &Hotbar) -> bool {
    hotbar.window.borrow().as_ref().is_some_and(|w| matches!(w.kind, Kind::Plugin(_)))
}

/// A window has been opened: it is shut again if a plugin would not have it.
pub fn show(shared: &Shared, slot: &PlayerSlot<'_>, hotbar: &Hotbar, window: Window) {
    let id = window.id;
    *hotbar.window.borrow_mut() = Some(window);
    *hotbar.made.borrow_mut() = None;
    open(|all| all.remove(&slot.uuid()));
    note(shared, slot.uuid(), hotbar);
    // One a plugin has opened: whoever listens has heard, and what it was to hold goes in.
    let token = hotbar.token.take();
    hotbar.anywhere.set(token != 0);
    if token != 0 && token != ANYWHERE {
        let early = laid(|all| all.remove(&slot.uuid())).filter(|l| l.token == token).unwrap_or_default();
        open(|all| {
            if let Some(seen) = all.get_mut(&slot.uuid()) {
                (seen.token, seen.put, seen.data) = (token, early.put, early.data);
            }
        });
        ANY_PUT.store(true, Ordering::Relaxed);
        return;
    }
    if !is_plugins(hotbar) && crate::happen::wanted(Of::WindowOpen) {
        let (name, x, y, z) = place(shared, hotbar);
        if crate::happen::tell(Of::WindowOpen, || about![slot.uuid(), name, x, y, z]).no() {
            shared.players.send_to(slot.entity_id(), frame(&ContainerClose { window: id }));
            // (It was never open, as far as they are concerned: nothing is said of its closing.)
            if let Some(w) = hotbar.window.borrow_mut().as_mut() {
                w.id = 0;
            }
            hotbar.leave();
        }
    }
}

/// A window is being shut: plugins hear, and may still change what lies in its grid.
pub fn shut(shared: &Shared, who: Uuid, window: &mut Window) {
    if !matches!(window.kind, Kind::Plugin(_)) && window.id != 0 {
        let (name, ..) = about(shared, Some(&window.kind));
        crate::happen::tell(Of::WindowClose, || about![who, name]);
    }
    for (i, stack) in open(|all| all.remove(&who)).map(|s| s.put).unwrap_or_default() {
        match usize::try_from(i) {
            Err(_) => window.carried = stack,
            Ok(i) => {
                let result = matches!(window.kind, Kind::Bench { station, slots, .. } if station.makes_something() && i + 1 == slots);
                if let Some(place) = window.grid.get_mut(i).filter(|_| !result) {
                    *place = stack;
                }
            }
        }
    }
}

/// The player shut their own inventory.
pub fn shut_own(who: Uuid) {
    crate::happen::tell(Of::WindowClose, || about![who, "inventory"]);
}

/// Someone has left.
pub fn forget(who: Uuid) {
    open(|all| all.remove(&who));
    laid(|all| all.remove(&who));
}

/// A click by the name plugins have for it.
fn click_name(slot: i32, button: i32, mode: i32) -> &'static str {
    match (mode, button) {
        (0, 0) if slot < 0 => "outside_left",
        (0, _) if slot < 0 => "outside_right",
        (0, 0) => "left",
        (0, _) => "right",
        (1, 0) => "shift_left",
        (1, _) => "shift_right",
        (2, 40) => "swap_offhand",
        (2, _) => "number",
        (3, _) => "middle",
        (4, 0) => "drop",
        (4, _) => "drop_all",
        (6, _) => "double",
        _ => "unknown",
    }
}

/// Before a click is worked out: true if a plugin would have nothing come of it. A drag across
/// slots is told of once, when it ends; one over a single slot is a click there, as it is in the game.
pub fn clicked(shared: &Shared, slot: &PlayerSlot<'_>, hotbar: &Hotbar, at: i32, button: i32, mode: i32) -> bool {
    let plugins = match hotbar.window.borrow().as_ref().map(|w| &w.kind) {
        Some(Kind::Plugin(menu)) => Some(*menu),
        _ => None,
    };
    if plugins.is_none() && !crate::happen::wanted(Of::WindowClick) && !crate::happen::wanted(Of::WindowDrag) {
        return false;
    }
    let mut click = (at, button, mode);
    let mut dragged = None;
    if mode == 5 {
        if button & 3 != 2 {
            return false;
        }
        let (kind, slots) = hotbar.drag.borrow().across();
        match slots.as_slice() {
            [] => return false,
            [one] => click = (*one as i32, i32::from(kind == 1), if kind == 2 { 3 } else { 0 }),
            many => dragged = Some((["left", "right", "middle"][kind.clamp(0, 2) as usize], many.iter().map(ToString::to_string).collect::<Vec<_>>().join(","))),
        }
    }
    note(shared, slot.uuid(), hotbar);
    let no = match (plugins, dragged) {
        (Some(menu), Some((how, slots))) => crate::java::menu_drag(slot.name(), menu, how == "right", &slots),
        (Some(menu), None) => crate::java::menu_click(slot.name(), menu, click.0, click.1, click.2),
        (None, dragged) => {
            let (name, x, y, z) = place(shared, hotbar);
            let carried = hotbar.window.borrow().as_ref().map_or_else(|| hotbar.inv_carried.borrow().clone(), |w| w.carried.clone());
            let carried = crate::java::looks::item(&carried);
            match dragged {
                Some((how, slots)) => crate::happen::tell(Of::WindowDrag, || about![slot.uuid(), name, x, y, z, how, slots, carried]).no(),
                None => crate::happen::tell(Of::WindowClick, || about![slot.uuid(), name, x, y, z, click.0, click_name(click.0, click.1, click.2), click.1, carried]).no(),
            }
        }
    };
    take_put(shared, slot, hotbar);
    if no && mode == 5 {
        *hotbar.drag.borrow_mut() = Default::default();
    }
    no
}

/// Puts in the window what plugins have put there since.
pub fn take_put(shared: &Shared, slot: &PlayerSlot<'_>, hotbar: &Hotbar) {
    if !ANY_PUT.load(Ordering::Relaxed) {
        return;
    }
    let (put, data) = open(|all| {
        let mine = all.get_mut(&slot.uuid()).map(|s| (std::mem::take(&mut s.put), std::mem::take(&mut s.data))).unwrap_or_default();
        // (Another's may still wait.)
        ANY_PUT.store(all.values().any(|s| !s.put.is_empty() || !s.data.is_empty()), Ordering::Relaxed);
        mine
    });
    if !put.is_empty() {
        lay(shared, slot, hotbar, put);
    }
    // (After what the rules would have shown.)
    if let Some(window) = hotbar.window.borrow().as_ref().map(|w| w.id) {
        for (property, value) in data {
            shared.players.send_to(slot.entity_id(), frame(&ContainerSetData { window, property, value }));
        }
    }
}

/// Lays what a plugin put in the slots of a window there.
fn lay(shared: &Shared, slot: &PlayerSlot<'_>, hotbar: &Hotbar, put: Vec<(i32, Vec<u8>)>) {
    let (mut grid, mut result) = (false, None);
    for (i, stack) in put {
        if i == RESULT {
            result = Some(stack);
            continue;
        }
        let mut guard = hotbar.window.borrow_mut();
        let Ok(i) = usize::try_from(i) else {
            match guard.as_mut() {
                Some(w) => w.carried.clone_from(&stack),
                None => hotbar.inv_carried.borrow_mut().clone_from(&stack),
            }
            shared.players.send_to(slot.entity_id(), frame(&SetCursorItem(stack)));
            continue;
        };
        // (A grid's first slot in its window is what it makes; a workstation's last is.)
        let (window, shown) = match guard.as_mut() {
            None => {
                let mut own = hotbar.inv_grid.borrow_mut();
                let Some(place) = own.get_mut(i) else { continue };
                place.clone_from(&stack);
                (0, i + 1)
            }
            Some(w) => {
                if matches!(w.kind, Kind::Bench { station, slots, .. } if station.makes_something() && i + 1 == slots) {
                    continue;
                }
                let Some(place) = w.grid.get_mut(i) else { continue };
                place.clone_from(&stack);
                (w.id, i + usize::from(matches!(w.kind, Kind::Table)))
            }
        };
        grid = true;
        shared.players.send_to(slot.entity_id(), frame(&ContainerSetSlot { window, state_id: 0, slot: shown as i16, stack }));
    }
    if grid {
        remade(shared, slot, hotbar);
        crate::container::show_numbers(shared, slot, hotbar);
        // (Where no plugin says otherwise, what it makes by the rules.)
        if hotbar.made.borrow().is_none()
            && let Some(menu) = making(shared, slot, hotbar)
            && let Some(r) = menu.result_slot()
        {
            let window = hotbar.window.borrow().as_ref().map_or(0, |w| w.id);
            shared.players.send_to(slot.entity_id(), frame(&ContainerSetSlot { window, state_id: 0, slot: r as i16, stack: menu.slots[r].to_raw() }));
            if menu.cost > 0 {
                shared.players.send_to(slot.entity_id(), frame(&ContainerSetData { window, property: 0, value: menu.cost as i16 }));
            }
        }
    }
    // What it is to make, said outright: so until something else lies in it.
    if let Some(stack) = result
        && let Some(menu) = making(shared, slot, hotbar)
        && let Some(r) = menu.result_slot()
    {
        *hotbar.made.borrow_mut() = Some(Instead { of: menu.makes_of(), made: Stack::from_raw(&stack), cost: None });
        let window = hotbar.window.borrow().as_ref().map_or(0, |w| w.id);
        shared.players.send_to(slot.entity_id(), frame(&ContainerSetSlot { window, state_id: 0, slot: r as i16, stack }));
    }
    note(shared, slot.uuid(), hotbar);
}

/// What the window's grid makes by the game's rules, and what it costs.
fn making(shared: &Shared, slot: &PlayerSlot<'_>, hotbar: &Hotbar) -> Option<Menu> {
    let guard = hotbar.window.borrow();
    let creative = slot.game_mode() == 1;
    let laid = |grid: &[Vec<u8>], lead: bool, all: usize| {
        let mut slots: Vec<Stack> = if lead { vec![Stack::EMPTY] } else { Vec::new() };
        slots.extend(grid.iter().map(|s| Stack::from_raw(s)));
        slots.resize(all, Stack::EMPTY);
        slots
    };
    let (kind, slots, name) = match guard.as_ref() {
        None => (MenuKind::Inventory, laid(&hotbar.inv_grid.borrow(), true, 46), None),
        Some(w) => match &w.kind {
            Kind::Table => (MenuKind::Crafting, laid(&w.grid, true, 46), None),
            Kind::Bench { station, slots, pick, rename, .. } if station.makes_something() => (MenuKind::Station(*station, *slots, *pick), laid(&w.grid, false, slots + 36), rename.clone()),
            _ => return None,
        },
    };
    drop(guard);
    let mut menu = Menu::new(kind, slots, Stack::EMPTY, Stack::EMPTY, creative, Default::default());
    crate::container::crafting_rules(shared, slot, &mut menu);
    menu.rename = name;
    if matches!(kind, MenuKind::Station(Station::Cartography, ..)) {
        menu.maps = shared.maps.about(menu.slots.iter().filter(|s| s.data.len() > 2).filter_map(|s| crate::maps::id_of(&s.to_raw())));
    }
    menu.refresh_result();
    Some(menu)
}

/// What lies in the window's grid has changed: plugins may have it make something else, or nothing.
pub fn remade(shared: &Shared, slot: &PlayerSlot<'_>, hotbar: &Hotbar) {
    if !crate::happen::wanted(Of::Prepare) {
        return;
    }
    let Some(menu) = making(shared, slot, hotbar) else { return };
    let of = menu.makes_of();
    let had = hotbar.made.borrow_mut().take().is_some();
    if of.iter().all(|i| *i == 0) {
        return;
    }
    note(shared, slot.uuid(), hotbar);
    let made = menu.result_slot().map_or(Stack::EMPTY, |r| menu.slots[r].clone());
    let (name, ..) = place(shared, hotbar);
    let (made, cost) = match crate::happen::tell(Of::Prepare, || about![slot.uuid(), name, crate::java::looks::item(&made.to_raw()), menu.cost]) {
        Answer::Yes if had => (made, None),
        Answer::Yes => return,
        Answer::No => (Stack::EMPTY, None),
        // (What it costs may stand before what it is.)
        Answer::Instead(to) => match to.split_once(' ').and_then(|(cost, item)| Some((cost.parse::<i32>().ok()?, item))) {
            Some((cost, item)) => (Stack::from_raw(&crate::java::looks::stack_of(item)), Some(cost.max(0))),
            None => (Stack::from_raw(&crate::java::looks::stack_of(&to)), None),
        },
    };
    let window = hotbar.window.borrow().as_ref().map_or(0, |w| w.id);
    let result = menu.result_slot().unwrap_or(0) as i16;
    *hotbar.made.borrow_mut() = Some(Instead { of, made: made.clone(), cost });
    note(shared, slot.uuid(), hotbar);
    shared.players.send_to(slot.entity_id(), frame(&ContainerSetSlot { window, state_id: 0, slot: result, stack: made.to_raw() }));
    if let Some(cost) = cost {
        shared.players.send_to(slot.entity_id(), frame(&ContainerSetData { window, property: 0, value: cost as i16 }));
    }
}

/// For Java's plugins: a player's open window, as "name x y z entity cost pick text
/// made token offers" (in tabs; offers are an enchanting table's costs, enchantments and levels; token is the number a plugin that opened it gave it, else 0; made is "=" and the item, if a plugin has said what that is), and nothing if it is only their own things they could be looking at.
pub fn asked(who: Uuid) -> Option<String> {
    open(|all| {
        let s = all.get(&who)?;
        let at = s.at.unwrap_or_default();
        Some(about![s.name, at.0, at.1, at.2, s.entity, s.cost, s.pick, s.text, s.made.as_ref().map(|m| format!("={}", crate::java::looks::item(m))).unwrap_or_default(), s.token, s.offers])
    })
}

/// What is in its grid, a line for each slot, and first on the cursor.
pub fn inside(who: Uuid) -> Option<Vec<Vec<u8>>> {
    open(|all| {
        let s = all.get(&who)?;
        let mut out: Vec<Vec<u8>> = std::iter::once(s.carried.clone()).chain(s.grid.iter().cloned()).collect();
        // (What a plugin has put there and the player's connection has yet to take up.)
        for (i, stack) in &s.put {
            if let Some(place) = usize::try_from(i + 1).ok().and_then(|i| out.get_mut(i)) {
                place.clone_from(stack);
            }
        }
        Some(out)
    })
}

/// A plugin puts something in a slot of a player's grid, or (-1) on their cursor.
pub fn put(who: Uuid, slot: i32, stack: Vec<u8>) {
    open(|all| {
        let seen = all.entry(who).or_insert_with(|| Seen { name: "inventory".to_owned(), entity: -1, grid: vec![EMPTY.to_vec(); 4], carried: EMPTY.to_vec(), ..Seen::default() });
        seen.put.retain(|p| p.0 != slot);
        seen.put.push((slot, stack));
    });
    ANY_PUT.store(true, Ordering::Relaxed);
}

/// The same for the window it opened under a number, which may not be open yet.
pub fn put_early(who: Uuid, token: i64, slot: i32, stack: Vec<u8>) {
    if open(|all| all.get(&who).is_some_and(|s| s.token == token)) {
        put(who, slot, stack);
    } else {
        early(who, token, |l| {
            l.put.retain(|p| p.0 != slot);
            l.put.push((slot, stack));
        });
    }
}

fn early(who: Uuid, token: i64, with: impl FnOnce(&mut Laid)) {
    laid(|all| {
        let mine = all.entry(who).or_default();
        if mine.token != token {
            *mine = Laid { token, ..Laid::default() };
        }
        with(mine);
    });
}

/// A plugin sets one of the numbers beside a window's slots (token 0: of whichever is open).
pub fn set_data(who: Uuid, token: i64, property: i16, value: i16) {
    let there = open(|all| match all.get_mut(&who).filter(|s| token == 0 || s.token == token) {
        Some(seen) => {
            seen.data.push((property, value));
            true
        }
        None => false,
    });
    if there {
        ANY_PUT.store(true, Ordering::Relaxed);
    } else if token != 0 {
        early(who, token, |l| l.data.push((property, value)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What a plugin says a grid makes is what is taken from it, and one of each thing in it is
    /// used up even where the game has no recipe for them.
    #[test]
    fn a_grid_makes_what_a_plugin_says_while_the_same_things_lie_in_it() {
        let item = |name: &str, n: i32| Stack::new(crate::drops::item_named(name).unwrap(), n);
        let mut slots = vec![Stack::EMPTY; 46];
        (slots[1], slots[2]) = (item("dirt", 2), item("bedrock", 2));
        let mut menu = Menu::new(MenuKind::Crafting, slots, Stack::EMPTY, Stack::EMPTY, false, Default::default());
        assert!(menu.slots[0].is_empty(), "the game makes nothing of these");
        menu.instead = Some(Instead { of: menu.makes_of(), made: item("diamond", 3), cost: None });
        menu.refresh_result();
        assert_eq!(menu.slots[0], item("diamond", 3));
        menu.click(0, 0, 0);
        assert_eq!((menu.carried.count, menu.slots[1].count, menu.slots[2].count), (3, 1, 1));
        menu.click(0, 0, 0);
        assert_eq!((menu.carried.count, menu.slots[1].is_empty(), menu.slots[0].is_empty()), (6, true, true), "with nothing left it makes nothing");
    }

    /// A trader a plugin made keeps its offers, counts what is taken and gives experience where told.
    #[test]
    fn a_plugins_trader_offers_what_it_was_told() {
        let told = crate::script::snbt::parse(r#"{Recipes:[{buy:{id:"minecraft:paper",count:1},sell:{id:"minecraft:emerald",count:2},maxUses:3,rewardExp:1b,specialPrice:2},{buy:{id:"minecraft:dirt",count:2},sell:{id:"minecraft:apple",count:1},maxUses:9,rewardExp:0b}]}"#).unwrap();
        let id = -7171;
        set_shop(id, Some(&told));
        let trader = shop(id).unwrap();
        assert_eq!((trader.offers.len(), trader.offers[0].special, trader.shows_progress()), (2, 2, false));
        assert_eq!(sold(id, &[0, 1, 0]), 2, "only the first gives experience");
        assert_eq!(shop_uses(id), [2, 1]);
        set_shop(id, None);
        assert!(shop(id).is_none());
        assert!(shop(-1).is_none(), "no number at all is no trader");
    }

    /// What a plugin lays in a window it is only about to open waits for that window, and no other.
    #[test]
    fn what_is_laid_early_waits_for_its_window() {
        let who = Uuid::from_u128(0x7172);
        put_early(who, 5, 0, vec![1]);
        put_early(who, 5, 0, vec![2]);
        set_data(who, 5, 2, 50);
        assert_eq!(asked(who), None, "nothing is open yet");
        assert_eq!(laid(|all| all.get(&who).map(|l| (l.token, l.put.clone(), l.data.clone()))), Some((5, vec![(0, vec![2])], vec![(2, 50)])));
        put_early(who, 6, 1, vec![3]);
        assert_eq!(laid(|all| all.get(&who).map(|l| (l.token, l.put.len(), l.data.len()))), Some((6, 1, 0)));
        forget(who);
        assert!(laid(|all| !all.contains_key(&who)));
    }

    #[test]
    fn what_plugins_put_in_a_window_is_seen_at_once() {
        let who = Uuid::from_u128(0x7171);
        assert_eq!(asked(who), None);
        put(who, -1, vec![3, 1, 0, 0]);
        put(who, 1, vec![4, 1, 0, 0]);
        let inside = inside(who).unwrap();
        assert_eq!((inside[0].as_slice(), inside[1].as_slice(), inside[2].as_slice()), (&[3, 1, 0, 0][..], &[0][..], &[4, 1, 0, 0][..]));
        assert!(asked(who).unwrap().starts_with("inventory\t"));
        forget(who);
        assert_eq!(asked(who), None);
    }
}
