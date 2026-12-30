//! What a click in a container window does, worked out by the server the way
//! the game does it (a port of the game's own click rules). The client guesses
//! the same result on its side; where its report differs from this, the server
//! is right and the client is corrected.

use std::collections::HashSet;
use std::sync::Arc;

use crate::crafting::Recipe;

/// An item stack: `count` of `item`, with whatever extra data the client wrote
/// for it (enchantments, damage, names), kept as bytes. Count zero is empty.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Stack {
    pub item: i32,
    pub count: i32,
    /// The component patch as the client wrote it; `[0, 0]` for none.
    pub data: Vec<u8>,
}

fn read_varint(bytes: &[u8]) -> Option<(i32, usize)> {
    let (mut value, mut at) = (0u32, 0);
    loop {
        let b = *bytes.get(at)?;
        value |= u32::from(b & 0x7F) << (7 * at);
        at += 1;
        if b & 0x80 == 0 {
            return Some((value as i32, at));
        }
        if at > 4 {
            return None;
        }
    }
}

fn write_varint(out: &mut Vec<u8>, mut v: u32) {
    while v >= 0x80 {
        out.push((v & 0x7F) as u8 | 0x80);
        v >>= 7;
    }
    out.push(v as u8);
}

impl Stack {
    pub const EMPTY: Stack = Stack { item: 0, count: 0, data: Vec::new() };

    pub fn new(item: i32, count: i32) -> Self {
        Self { item, count, data: vec![0, 0] }
    }

    /// Reads a stack as the client writes it.
    pub fn from_raw(raw: &[u8]) -> Self {
        let Some((count, a)) = read_varint(raw) else { return Self::EMPTY };
        if count <= 0 {
            return Self::EMPTY;
        }
        let Some((item, b)) = read_varint(&raw[a..]) else { return Self::EMPTY };
        Self { item, count, data: raw[a + b..].to_vec() }
    }

    pub fn to_raw(&self) -> Vec<u8> {
        // Nothing, or a count of air (a count put on an empty slot), is an empty slot.
        if self.is_empty() || self.item == 0 {
            return vec![0];
        }
        let mut out = Vec::with_capacity(4 + self.data.len());
        write_varint(&mut out, self.count as u32);
        write_varint(&mut out, self.item as u32);
        if self.data.is_empty() {
            // No data components: the two counts (added, removed) are still written.
            out.extend_from_slice(&[0, 0]);
        } else {
            out.extend_from_slice(&self.data);
        }
        out
    }

    pub fn is_empty(&self) -> bool {
        self.count <= 0
    }

    pub fn max(&self) -> i32 {
        crate::iteminfo::most(self) as i32
    }

    /// Same item with the same extra data, so the two can share a slot.
    pub fn same(&self, other: &Stack) -> bool {
        self.item == other.item && self.data == other.data
    }

    fn with_count(&self, count: i32) -> Stack {
        if count <= 0 { Stack::EMPTY } else { Stack { count, ..self.clone() } }
    }

    /// Takes up to `n` off this stack.
    pub fn split(&mut self, n: i32) -> Stack {
        let n = n.min(self.count).max(0);
        let taken = self.with_count(n);
        self.count -= n;
        if self.count <= 0 {
            *self = Stack::EMPTY;
        }
        taken
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MenuKind {
    /// The player's own window: result, 2x2 grid, armour, bag, hotbar, off hand.
    Inventory,
    /// A chest of this many slots, then the bag and hotbar.
    Chest(usize),
    /// Result, 3x3 grid, bag, hotbar.
    Crafting,
    /// Ingredient, fuel, result, bag, hotbar: 0 a furnace, 1 a blast furnace, 2 a smoker.
    Furnace(u8),
    /// A workstation: its slots (the result last, if it makes something),
    /// then bag and hotbar. The number is the stonecutter's chosen option.
    Station(crate::station::Station, usize, i32),
}

/// What the slots of a block's window take.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Rules {
    Anything,
    /// Three bottles, what is brewed with them, and the fuel.
    Brewing,
    /// All but another shulker box.
    ShulkerBox,
    /// Any slot not switched off (by bit).
    Crafter(u32),
    /// A saddle, if it takes one, what goes on the body if it wears anything there, and its
    /// chest; and what kind of creature it is.
    Mount { saddle: bool, body: bool, kind: &'static str },
}

#[derive(Debug, Default)]
struct Drag {
    status: i32,
    kind: i32,
    slots: Vec<usize>,
}

/// A window's slots while a click is worked out.
#[derive(Debug)]
pub struct Menu {
    pub kind: MenuKind,
    pub slots: Vec<Stack>,
    pub carried: Stack,
    /// The off hand, for windows that do not show it.
    pub offhand: Stack,
    /// Items thrown out of the window by this click.
    pub dropped: Vec<Stack>,
    pub creative: bool,
    /// What is typed in an anvil's name box.
    pub rename: Option<String>,
    /// What an anvil's result costs in levels.
    pub cost: i32,
    /// Set when the player cannot afford an anvil's result: it is shown, and stays where it is.
    pub locked: bool,
    /// Whether this click took a workstation's result.
    pub took_result: bool,
    /// The recipe the result is made by, and those made by this click with the items each used.
    making: Option<Arc<Recipe>>,
    pub used: Vec<(Arc<Recipe>, Vec<i32>)>,
    /// The maps in the window that show as much as a map can.
    pub full_maps: Vec<i32>,
    /// The maps on a cartography table: the number of each, its scale and whether it is locked.
    pub maps: Vec<(i32, u8, bool)>,
    /// The patterns a loom offered before this.
    offered: Vec<i32>,
    /// The only recipes that may be made, where a game rule says so.
    pub only: Option<HashSet<Arc<str>>>,
    /// Which hotbar slot is in hand.
    pub selected: usize,
    /// A villager's offers, in its trading window.
    pub offers: Vec<crate::trades::Offer>,
    /// The offers taken by this click, one entry each time.
    pub trades_made: Vec<usize>,
    /// What the slots of a block's window take, where that is not anything.
    pub rules: Rules,
    /// What a plugin has it make instead, while the same things lie in it.
    pub instead: Option<crate::windows::Instead>,
    /// The slot of a bundle whose player has chosen what to take out of it, and which that is.
    pub chosen: Option<(usize, i32)>,
    /// Sounds this click makes, for those near the player.
    pub sounds: Vec<&'static str>,
    /// The offer the payments match, and whether they lie the other way round.
    active: Option<(usize, bool)>,
    drag: Drag,
}

/// The dragging state kept between the packets of one drag.
#[derive(Debug, Default, Clone)]
pub struct DragState {
    status: i32,
    kind: i32,
    slots: Vec<usize>,
}

impl DragState {
    /// How what is held is shared out (0 evenly, 1 one each, 2 filling each), and over which slots.
    pub fn across(&self) -> (i32, Vec<usize>) {
        (self.kind, if self.status == 1 { self.slots.clone() } else { Vec::new() })
    }
}

impl Menu {
    pub fn new(kind: MenuKind, slots: Vec<Stack>, carried: Stack, offhand: Stack, creative: bool, drag: DragState) -> Self {
        let mut menu = Self { kind, slots, carried, offhand, dropped: Vec::new(), creative, rename: None, cost: 0, locked: false, took_result: false, making: None, used: Vec::new(), full_maps: Vec::new(), maps: Vec::new(), offered: Vec::new(), only: None, selected: 0, offers: Vec::new(), trades_made: Vec::new(), rules: Rules::Anything, instead: None, chosen: None, sounds: Vec::new(), active: None, drag: Drag { status: drag.status, kind: drag.kind, slots: drag.slots } };
        if let MenuKind::Station(crate::station::Station::Loom, ..) = kind {
            menu.offered = crate::station::patterns_for(&menu.slots[2]);
        }
        menu.refresh_result();
        menu
    }

    pub fn drag_state(&self) -> DragState {
        DragState { status: self.drag.status, kind: self.drag.kind, slots: self.drag.slots.clone() }
    }

    /// The result slot, for windows that craft.
    pub fn result_slot(&self) -> Option<usize> {
        match self.kind {
            MenuKind::Inventory | MenuKind::Crafting => Some(0),
            MenuKind::Station(station, n, _) if station.makes_something() => Some(n - 1),
            _ => None,
        }
    }

    fn grid(&self) -> Option<(std::ops::Range<usize>, usize)> {
        match self.kind {
            MenuKind::Inventory => Some((1..5, 2)),
            MenuKind::Crafting => Some((1..10, 3)),
            _ => None,
        }
    }

    /// Where the nine hotbar slots start in this window.
    fn hotbar(&self) -> usize {
        match self.kind {
            MenuKind::Inventory => 36,
            MenuKind::Chest(n) => n + 27,
            MenuKind::Crafting => 37,
            MenuKind::Furnace(_) => 30,
            MenuKind::Station(_, n, _) => n + 27,
        }
    }

    /// Slots whose contents the player cannot add to: results.
    fn is_output(&self, i: usize) -> bool {
        match self.kind {
            MenuKind::Inventory | MenuKind::Crafting => i == 0,
            MenuKind::Furnace(_) => i == 2,
            MenuKind::Chest(_) => false,
            MenuKind::Station(..) => self.result_slot() == Some(i),
        }
    }

    fn may_place(&self, i: usize, stack: &Stack) -> bool {
        if self.is_output(i) {
            return false;
        }
        let name = || crate::drops::item_name(stack.item).unwrap_or("");
        match (self.rules, i) {
            (Rules::Brewing, 0..=2) => return matches!(name(), "potion" | "splash_potion" | "lingering_potion" | "glass_bottle"),
            (Rules::Brewing, 3) => return crate::brewing::is_ingredient(stack.item),
            (Rules::Brewing, 4) => return crate::brewing::is_fuel(stack),
            (Rules::ShulkerBox, 0..27) => return !name().ends_with("shulker_box"),
            (Rules::Mount { saddle, kind, .. }, 0) => return saddle && crate::mobs::touch::made_for(kind, stack, "saddle"),
            (Rules::Mount { body, kind, .. }, 1) => return body && crate::mobs::touch::made_for(kind, stack, "body"),
            (Rules::Crafter(off), 0..9) => return off & 1 << i == 0,
            _ => {}
        }
        match self.kind {
            MenuKind::Inventory if (5..9).contains(&i) => crate::uses::worn_at(stack).is_some_and(|(key, _)| usize::from(key) == i),
            MenuKind::Furnace(_) if i == 1 => crate::smelting::is_fuel(stack) || crate::drops::item_name(stack.item) == Some("bucket"),
            // An enchanting table: the item to enchant, and lapis beside it.
            MenuKind::Station(crate::station::Station::Enchanting, ..) if i == 1 => crate::drops::item_name(stack.item) == Some("lapis_lazuli"),
            // A beacon is paid with an ingot or a gem.
            MenuKind::Station(crate::station::Station::Beacon, ..) if i == 0 => crate::drops::item_name(stack.item).is_some_and(|n| crate::script::packs::in_tag("item", "beacon_payment_items", n)),
            // A grindstone takes what wears or is enchanted.
            MenuKind::Station(crate::station::Station::Grindstone, ..) if i < 2 => crate::iteminfo::uses(stack).is_some() || !crate::enchant::of(stack).is_empty(),
            MenuKind::Station(station @ (crate::station::Station::Loom | crate::station::Station::Cartography | crate::station::Station::Smithing), n, _) if i < n => crate::station::fits(station, i, stack),
            _ => true,
        }
    }

    fn slot_max(&self, i: usize, stack: &Stack) -> i32 {
        let enchanting = matches!(self.kind, MenuKind::Station(crate::station::Station::Enchanting | crate::station::Station::Beacon, ..)) && i == 0;
        if (self.kind == MenuKind::Inventory && (5..9).contains(&i)) || enchanting || self.rules == Rules::Brewing && i < 3 || matches!(self.rules, Rules::Mount { .. }) && i < 2 || matches!(self.kind, MenuKind::Furnace(_)) && i == 1 && crate::drops::item_name(stack.item) == Some("bucket") { 1 } else { stack.max() }
    }

    /// Sets the result slot from what is in the grid.
    pub fn refresh_result(&mut self) {
        self.work_out();
        if let (Some(instead), Some(r)) = (&self.instead, self.result_slot())
            && instead.of == self.makes_of()
        {
            self.cost = instead.cost.unwrap_or(self.cost);
            self.slots[r] = instead.made.clone();
        }
    }

    /// Which things lie in the slots the result is made of.
    pub fn makes_of(&self) -> Vec<i32> {
        let from = match (self.grid(), self.result_slot()) {
            (Some((range, _)), _) => range,
            (None, Some(r)) => 0..r,
            (None, None) => 0..0,
        };
        self.slots[from].iter().map(|s| if s.is_empty() { 0 } else { s.item }).collect()
    }

    fn work_out(&mut self) {
        if let MenuKind::Station(crate::station::Station::Merchant, _, pick) = self.kind {
            self.active = self.matching_offer(pick);
            self.slots[2] = match self.active {
                Some((i, _)) => self.offers[i].result(),
                None => Stack::EMPTY,
            };
            return;
        }
        if let MenuKind::Station(crate::station::Station::Cartography, ..) = self.kind {
            self.slots[2] = crate::station::charted(&self.slots[0], &self.slots[1], &self.maps);
            return;
        }
        if let MenuKind::Station(station @ crate::station::Station::Loom, n, pick) = self.kind {
            self.kind = MenuKind::Station(station, n, self.pattern(pick));
        }
        if let MenuKind::Station(station, n, pick) = self.kind {
            if let Some(r) = self.result_slot() {
                let (made, cost) = crate::station::result(station, &self.slots[..n - 1], pick, self.rename.as_deref(), self.creative);
                self.cost = cost;
                self.slots[r] = made;
            }
            return;
        }
        let Some((range, width)) = self.grid() else { return };
        let made = crate::crafting::craft(&self.slots[range], width, &self.full_maps).filter(|c| c.recipe.special() || self.only.as_ref().is_none_or(|known| known.contains(&c.recipe.id)));
        (self.making, self.slots[0]) = made.map_or((None, Stack::EMPTY), |c| (Some(c.recipe), c.stack));
    }

    /// Which of the patterns a loom offers is chosen, now that something in it may have changed
    /// (`LoomMenu.slotsChanged`): the same as before if it is still there, the only one if there is but one.
    fn pattern(&mut self, pick: i32) -> i32 {
        if self.slots[0].is_empty() || self.slots[1].is_empty() {
            self.offered.clear();
            return -1;
        }
        let was = usize::try_from(pick).ok().and_then(|p| self.offered.get(p).copied());
        self.offered = crate::station::patterns_for(&self.slots[2]);
        if self.offered.len() == 1 {
            return 0;
        }
        was.and_then(|p| self.offered.iter().position(|o| *o == p)).map_or(-1, |p| p as i32)
    }

    /// Puts something back with the player's things (`Inventory.add`): with others like it, else
    /// where there is nothing, else it is thrown.
    fn hand_back(&mut self, mut stack: Stack) {
        let hotbar = self.hotbar();
        let order: Vec<usize> = std::iter::once(hotbar + self.selected).chain(hotbar..hotbar + 9).chain(hotbar - 27..hotbar).collect();
        // (What the other hand holds comes after the one in hand, and never when it is empty.)
        let own = self.kind == MenuKind::Inventory;
        let hands = [if own { self.slots[45].clone() } else { self.offhand.clone() }, self.slots[hotbar + self.selected].clone()];
        if hands[0].same(&stack) && !hands[0].is_empty() && !(hands[1].same(&stack) && hands[1].count + stack.count <= stack.max()) {
            let first = if hands[1].same(&stack) { (stack.max() - hands[1].count).max(0) } else { 0 };
            self.slots[hotbar + self.selected].count += first.min(stack.count);
            stack.split(first);
            let other = if own { &mut self.slots[45] } else { &mut self.offhand };
            let n = (stack.max() - other.count).clamp(0, stack.count);
            other.count += n;
            stack.split(n);
        }
        for joining in [true, false] {
            // (The one in hand comes first only where something like it is.)
            for &i in &order[usize::from(!joining)..] {
                let there = &mut self.slots[i];
                let max = stack.max();
                if stack.is_empty() || (joining && (there.is_empty() || !there.same(&stack))) || (!joining && !there.is_empty()) {
                    continue;
                }
                let n = stack.count.min(max - there.count.max(0));
                if n > 0 {
                    *there = Stack { count: there.count.max(0) + n, ..stack.clone() };
                    stack.split(n);
                }
            }
        }
        if !stack.is_empty() {
            self.dropped.push(stack);
        }
    }

    /// `MerchantContainer.updateSellItem`: the offer the two payments buy,
    /// the chosen one first, then either way round.
    fn matching_offer(&self, pick: i32) -> Option<(usize, bool)> {
        let (a, b) = (&self.slots[0], &self.slots[1]);
        if a.is_empty() && b.is_empty() {
            return None;
        }
        let find = |a: &Stack, b: &Stack| -> Option<usize> {
            match usize::try_from(pick).ok().filter(|p| *p > 0 && *p < self.offers.len()) {
                Some(p) => self.offers[p].paid_by(a, b).then_some(p),
                None => self.offers.iter().position(|o| o.paid_by(a, b)),
            }
        };
        match find(a, b) {
            Some(i) if !self.offers[i].out_of_stock() => Some((i, false)),
            _ => find(b, a).filter(|i| !self.offers[*i].out_of_stock()).map(|i| (i, true)),
        }
    }

    /// The player took what was in slot `i`.
    fn on_take(&mut self, i: usize) {
        if let (MenuKind::Station(crate::station::Station::Merchant, ..), Some(2), Some((offer, swapped))) = (self.kind, Some(i), self.active) {
            // The payments are taken and the offer counts one more use.
            let (first, second) = if swapped { (1, 0) } else { (0, 1) };
            let trade = self.offers[offer].trade.clone();
            self.slots[first].split(self.offers[offer].price().1);
            if let Some((_, count)) = trade.also {
                self.slots[second].split(count);
            }
            self.offers[offer].uses += 1;
            self.trades_made.push(offer);
            self.took_result = true;
            self.refresh_result();
            return;
        }
        if matches!(self.kind, MenuKind::Furnace(_)) && i == 2 {
            self.took_result = true;
        }
        if self.result_slot() == Some(i) {
            if let MenuKind::Station(station, n, pick) = self.kind {
                if let Some((recipe, _)) = crate::station::recipe(station, &self.slots[..n - 1], pick) {
                    let with = self.slots[..n - 1].iter().filter(|s| !s.is_empty()).map(|s| s.item).collect();
                    self.used.push((recipe, with));
                }
                crate::station::take(station, &mut self.slots[..n - 1], self.rename.as_deref(), self.creative);
                self.took_result = true;
            }
            if let Some((range, _)) = self.grid() {
                let left = self.making.as_ref().map(|r| r.leaves(&self.slots[range.clone()]));
                if let Some(recipe) = self.making.clone() {
                    self.used.push((recipe, self.slots[range.clone()].iter().filter(|s| !s.is_empty()).map(|s| s.item).collect()));
                }
                // (No recipe, where a plugin has said what it makes: one of each is used.)
                let left = left.unwrap_or_else(|| vec![Stack::EMPTY; range.len()]);
                for (i, left) in range.zip(left) {
                    self.slots[i].split(1);
                    if left.is_empty() {
                        continue;
                    }
                    let there = &mut self.slots[i];
                    if there.is_empty() {
                        *there = left;
                    } else if there.same(&left) {
                        there.count += left.count;
                    } else {
                        self.hand_back(left);
                    }
                }
            }
            self.refresh_result();
        }
    }

    /// Puts up to `amount` of `carried` into slot `i`; returns what is left of it.
    fn safe_insert(&mut self, i: usize, mut carried: Stack, amount: i32) -> Stack {
        if carried.is_empty() || !self.may_place(i, &carried) {
            return carried;
        }
        let room = self.slot_max(i, &carried) - self.slots[i].count;
        let n = amount.min(carried.count).min(room);
        if n <= 0 {
            return carried;
        }
        if self.slots[i].is_empty() {
            self.slots[i] = carried.split(n);
        } else if self.slots[i].same(&carried) {
            carried.split(n);
            self.slots[i].count += n;
        }
        carried
    }

    /// Takes up to `amount` (but no more than `limit`) out of slot `i`.
    fn try_remove(&mut self, i: usize, amount: i32, limit: i32) -> Option<Stack> {
        // A result is taken whole or not at all.
        if self.is_output(i) && self.result_slot() == Some(i) && limit < self.slots[i].count {
            return None;
        }
        // (However little of it is asked for: a right click takes it all.)
        let amount = if self.result_slot() == Some(i) { self.slots[i].count } else { amount };
        let taken = self.slots[i].split(amount.min(limit));
        (!taken.is_empty()).then_some(taken)
    }

    fn safe_take(&mut self, i: usize, amount: i32, limit: i32) -> Stack {
        match self.try_remove(i, amount, limit) {
            Some(taken) => {
                self.on_take(i);
                taken
            }
            None => Stack::EMPTY,
        }
    }

    /// Whether `carried` could go on top of what is in slot `i`.
    fn can_quick_replace(&self, i: usize, carried: &Stack, ignore_size: bool) -> bool {
        let slot = &self.slots[i];
        slot.is_empty() || (slot.same(carried) && slot.count + if ignore_size { 0 } else { carried.count } <= carried.max())
    }

    /// Moves `stack` into the slots `start..end`: onto like stacks first, then into an empty slot.
    fn move_to(&mut self, stack: &mut Stack, start: usize, end: usize, backwards: bool) -> bool {
        let order: Vec<usize> = if backwards { (start..end).rev().collect() } else { (start..end).collect() };
        let mut changed = false;
        if stack.max() > 1 {
            for &i in &order {
                if stack.is_empty() {
                    break;
                }
                if !self.slots[i].is_empty() && self.slots[i].same(stack) {
                    let max = self.slot_max(i, stack);
                    let n = (max - self.slots[i].count).min(stack.count);
                    if n > 0 {
                        self.slots[i].count += n;
                        stack.split(n);
                        changed = true;
                    }
                }
            }
        }
        if !stack.is_empty() {
            for &i in &order {
                if self.slots[i].is_empty() && self.may_place(i, stack) {
                    let n = stack.count.min(self.slot_max(i, stack));
                    self.slots[i] = stack.split(n);
                    changed = true;
                    break;
                }
            }
        }
        changed
    }

    /// Shift-click: sends the stack in slot `i` to the other part of the window.
    /// Returns what was there before if anything moved.
    fn quick_move(&mut self, i: usize) -> Stack {
        let original = self.slots[i].clone();
        if original.is_empty() {
            return Stack::EMPTY;
        }
        let mut moving = original.clone();
        let output = self.is_output(i);
        let before = self.slots.clone();
        let moved = match self.kind {
            MenuKind::Chest(n) if self.rules == Rules::Brewing && i >= n => {
                if self.may_place(4, &moving) && self.move_to(&mut moving, 4, 5, false) {
                    // (What the fuel has no room for stays where it was.)
                    self.slots[i] = moving;
                    return Stack::EMPTY;
                } else if self.may_place(3, &moving) {
                    self.move_to(&mut moving, 3, 4, false)
                } else if self.may_place(0, &moving) {
                    self.move_to(&mut moving, 0, 3, false)
                } else if i < n + 27 {
                    self.move_to(&mut moving, n + 27, n + 36, false)
                } else {
                    self.move_to(&mut moving, n, n + 27, false)
                }
            }
            MenuKind::Chest(n) if matches!(self.rules, Rules::Mount { .. }) && i >= n => {
                if let Some(own) = [1, 0].into_iter().find(|s| self.may_place(*s, &moving) && self.slots[*s].is_empty()) {
                    self.move_to(&mut moving, own, own + 1, false)
                } else if n > 2 && self.move_to(&mut moving, 2, n, false) {
                    true
                } else if i < n + 27 {
                    self.move_to(&mut moving, n + 27, n + 36, false)
                } else {
                    self.move_to(&mut moving, n, n + 27, false)
                }
            }
            MenuKind::Chest(n) => {
                if i < n { self.move_to(&mut moving, n, n + 36, true) } else { self.move_to(&mut moving, 0, n, false) }
            }
            MenuKind::Inventory => match i {
                0 => self.move_to(&mut moving, 9, 45, true),
                1..=8 => self.move_to(&mut moving, 9, 45, false),
                _ => {
                    // What is worn goes where it is worn, a shield to the other hand.
                    let worn = crate::uses::worn_at(&moving).map(|(key, _)| usize::from(key)).filter(|a| self.slots[*a].is_empty());
                    match worn {
                        Some(a) => self.move_to(&mut moving, a, a + 1, false),
                        None if i == 45 => self.move_to(&mut moving, 9, 45, false),
                        None if i < 36 => self.move_to(&mut moving, 36, 45, false),
                        None => self.move_to(&mut moving, 9, 36, false),
                    }
                }
            },
            MenuKind::Crafting => match i {
                0 => self.move_to(&mut moving, 10, 46, true),
                1..=9 => self.move_to(&mut moving, 10, 46, false),
                _ => self.move_to(&mut moving, 1, 10, false) || if i < 37 { self.move_to(&mut moving, 37, 46, false) } else { self.move_to(&mut moving, 10, 37, false) },
            },
            // A loom and a cartography table have a slot for each kind of thing.
            MenuKind::Station(station @ (crate::station::Station::Loom | crate::station::Station::Cartography), n, _) if i >= n => {
                match (0..n - 1).find(|s| crate::station::fits(station, *s, &moving)) {
                    Some(own) => self.move_to(&mut moving, own, own + 1, false),
                    None if i < n + 27 => self.move_to(&mut moving, n + 27, n + 36, false),
                    None => self.move_to(&mut moving, n, n + 27, false),
                }
            }
            MenuKind::Station(station, n, _) => {
                use crate::station::Station;
                let inputs = if station.makes_something() { n - 1 } else { n };
                let filled = |m: &Self, s: usize| !m.slots[s].is_empty();
                // Whether it goes in the station at all; what doesn't goes between the hotbar and the rest.
                let goes_in = match station {
                    Station::Merchant => false,
                    Station::Grindstone => !(filled(self, 0) && filled(self, 1)),
                    Station::Smithing => (0..inputs).any(|s| !filled(self, s) && self.may_place(s, &moving)),
                    Station::Stonecutter => crate::station::fits(station, 0, &moving),
                    Station::Beacon => !filled(self, 0) && moving.count == 1 && self.may_place(0, &moving),
                    _ => true,
                };
                if i < n {
                    self.move_to(&mut moving, n, n + 36, i >= inputs || matches!(station, Station::Enchanting | Station::Beacon))
                } else if station == Station::Enchanting {
                    // Lapis goes beside the item to enchant, and anything else one at a time.
                    if self.may_place(1, &moving) {
                        self.move_to(&mut moving, 1, 2, true)
                    } else if filled(self, 0) {
                        false
                    } else {
                        self.slots[0] = moving.split(1);
                        true
                    }
                } else if goes_in {
                    self.move_to(&mut moving, 0, inputs, false)
                } else if i < n + 27 {
                    self.move_to(&mut moving, n + 27, n + 36, false)
                } else {
                    self.move_to(&mut moving, n, n + 27, false)
                }
            }
            MenuKind::Furnace(place) => match i {
                2 => self.move_to(&mut moving, 3, 39, true),
                0 | 1 => self.move_to(&mut moving, 3, 39, false),
                _ => {
                    if crate::smelting::cooks(moving.item, place) {
                        self.move_to(&mut moving, 0, 1, false)
                    } else if crate::smelting::is_fuel(&moving) {
                        self.move_to(&mut moving, 1, 2, false)
                    } else if i < 30 {
                        self.move_to(&mut moving, 30, 39, false)
                    } else {
                        self.move_to(&mut moving, 3, 30, false)
                    }
                }
            },
        };
        // Of what was crafted or cut, what there is no room for is thrown down.
        if moved && !moving.is_empty() && self.result_slot() == Some(i) && matches!(self.kind, MenuKind::Inventory | MenuKind::Crafting | MenuKind::Station(crate::station::Station::Stonecutter, ..)) {
            self.dropped.push(std::mem::take(&mut moving));
        }
        // Another result goes whole or not at all.
        if !moved || (output && self.result_slot() == Some(i) && !moving.is_empty()) {
            self.slots = before;
            return Stack::EMPTY;
        }
        self.slots[i] = moving;
        self.on_take(i);
        original
    }

    /// Works out one click. `slot` is -999 outside the window.
    pub fn click(&mut self, slot: i16, button: i8, mode: i32) {
        let n = self.slots.len();
        let index = usize::try_from(slot).ok().filter(|i| *i < n);
        if slot != -999 && index.is_none() {
            return;
        }
        if mode == 5 {
            self.drag(index, i32::from(button));
            self.refresh_result();
            return;
        }
        if self.drag.status != 0 {
            self.drag = Drag::default();
            return;
        }
        if self.locked && mode != 3 && index.is_some() && index == self.result_slot() {
            return;
        }
        // What is worn under a curse of binding stays on (outside creative).
        if self.kind == MenuKind::Inventory && !self.creative && index.is_some_and(|i| (5..9).contains(&i) && crate::powers::has(&self.slots[i], "prevent_armor_change")) {
            return;
        }
        match mode {
            0 | 1 if button == 0 || button == 1 => {
                let primary = button == 0;
                let Some(i) = index else {
                    // Outside the window: throw the cursor's stack, or one of it.
                    if !self.carried.is_empty() {
                        let n = if primary { self.carried.count } else { 1 };
                        let thrown = self.carried.split(n);
                        self.dropped.push(thrown);
                    }
                    return;
                };
                if mode == 1 {
                    let mut clicked = self.quick_move(i);
                    while !clicked.is_empty() && self.slots[i].item == clicked.item && !self.slots[i].is_empty() {
                        clicked = self.quick_move(i);
                    }
                } else {
                    self.pickup(i, primary);
                }
            }
            2 if (0..9).contains(&button) || button == 40 => {
                if let Some(i) = index {
                    self.swap(i, button);
                }
            }
            3 => {
                if let Some(i) = index.filter(|_| self.creative && self.carried.is_empty()) {
                    if !self.slots[i].is_empty() {
                        self.carried = self.slots[i].with_count(self.slots[i].max());
                    }
                }
            }
            4 => {
                if let Some(i) = index.filter(|_| self.carried.is_empty()) {
                    let amount = if button == 0 { 1 } else { self.slots[i].count };
                    let mut thrown = self.safe_take(i, amount, i32::MAX);
                    // (All of it: of a result, as often as it can be made.)
                    while !thrown.is_empty() {
                        let again = button == 1 && self.slots[i].item == thrown.item && !self.slots[i].is_empty();
                        self.dropped.push(thrown);
                        thrown = if again { self.safe_take(i, amount, i32::MAX) } else { Stack::EMPTY };
                    }
                }
            }
            6 => {
                if let Some(i) = index {
                    self.pickup_all(i, button == 0);
                }
            }
            _ => {}
        }
        self.refresh_result();
    }

    /// A click that puts something in a bundle or takes it out. False if it is not one.
    fn bundled(&mut self, i: usize, primary: bool) -> bool {
        // With a bundle on the cursor: a left click takes in what is in the slot, a right
        // click puts one stack into an empty slot.
        if crate::bundle::is(&self.carried) {
            if primary && !self.slots[i].is_empty() {
                let room = crate::bundle::takes(&self.carried, &self.slots[i]);
                let count = self.slots[i].count;
                let mut taken = if room > 0 { self.safe_take(i, count, room) } else { Stack::EMPTY };
                let went = crate::bundle::put(&mut self.carried, &mut taken);
                self.sounds.push(if went > 0 { "item.bundle.insert" } else { "item.bundle.insert_fail" });
                return true;
            }
            if !primary && self.slots[i].is_empty() {
                if let Some(out) = crate::bundle::take(&mut self.carried, -1) {
                    let count = out.count;
                    let mut left = self.safe_insert(i, out, count);
                    if left.is_empty() {
                        self.sounds.push("item.bundle.remove_one");
                    } else {
                        crate::bundle::put(&mut self.carried, &mut left);
                    }
                }
                return true;
            }
        }
        // On a bundle in a slot: a left click puts in what is on the cursor, a right click
        // takes out what was chosen.
        if crate::bundle::is(&self.slots[i]) && !self.is_output(i) {
            let chosen = self.chosen.filter(|c| c.0 == i).map_or(-1, |c| c.1);
            if primary && !self.carried.is_empty() {
                let mut carried = std::mem::take(&mut self.carried);
                let went = crate::bundle::put(&mut self.slots[i], &mut carried);
                self.carried = carried;
                self.sounds.push(if went > 0 { "item.bundle.insert" } else { "item.bundle.insert_fail" });
                return true;
            }
            if !primary && self.carried.is_empty() {
                if let Some(out) = crate::bundle::take(&mut self.slots[i], chosen) {
                    self.carried = out;
                    self.sounds.push("item.bundle.remove_one");
                }
                return true;
            }
        }
        false
    }

    /// An ordinary left or right click on slot `i`.
    fn pickup(&mut self, i: usize, primary: bool) {
        let clicked = self.slots[i].clone();
        let carried = self.carried.clone();
        if self.bundled(i, primary) {
            return;
        }
        if clicked.is_empty() {
            if !carried.is_empty() {
                let amount = if primary { carried.count } else { 1 };
                self.carried = self.safe_insert(i, carried, amount);
            }
        } else if carried.is_empty() {
            let amount = if primary { clicked.count } else { (clicked.count + 1) / 2 };
            if let Some(taken) = self.try_remove(i, amount, i32::MAX) {
                self.carried = taken;
                self.on_take(i);
            }
        } else if self.may_place(i, &carried) {
            if clicked.same(&carried) {
                let amount = if primary { carried.count } else { 1 };
                self.carried = self.safe_insert(i, carried, amount);
            } else if carried.count <= self.slot_max(i, &carried) {
                self.carried = clicked;
                self.slots[i] = carried;
            }
        } else if clicked.same(&carried) {
            // A result of the same kind as the cursor's stack joins it, if it all fits.
            if let Some(taken) = self.try_remove(i, clicked.count, carried.max() - carried.count) {
                self.carried.count += taken.count;
                self.on_take(i);
            }
        }
    }

    /// A number key (or F) pressed over slot `i`: swaps with that hotbar slot (or the off hand).
    fn swap(&mut self, i: usize, button: i8) {
        let source_index = if button == 40 { None } else { Some(self.hotbar() + button as usize) };
        if source_index == Some(i) {
            return;
        }
        let source = match source_index {
            Some(s) => self.slots[s].clone(),
            None if self.kind == MenuKind::Inventory => self.slots[45].clone(),
            None => self.offhand.clone(),
        };
        let target = self.slots[i].clone();
        if source.is_empty() && target.is_empty() {
            return;
        }
        let mut new_source = source.clone();
        if source.is_empty() {
            new_source = target.clone();
            self.slots[i] = Stack::EMPTY;
            self.set_source(source_index, new_source);
            self.on_take(i);
            return;
        }
        if !self.may_place(i, &source) {
            return;
        }
        let max = self.slot_max(i, &source);
        if target.is_empty() {
            if source.count > max {
                self.slots[i] = new_source.split(max);
                self.set_source(source_index, new_source);
            } else {
                self.set_source(source_index, Stack::EMPTY);
                self.slots[i] = source;
            }
            return;
        }
        if source.count > max {
            // Only what fits goes in, and what was there goes wherever there is room.
            self.slots[i] = new_source.split(max);
            self.set_source(source_index, new_source);
            self.on_take(i);
            self.hand_back(target);
            return;
        }
        self.set_source(source_index, target);
        self.slots[i] = source;
        self.on_take(i);
    }

    fn set_source(&mut self, index: Option<usize>, stack: Stack) {
        match index {
            Some(s) => self.slots[s] = stack,
            None if self.kind == MenuKind::Inventory => self.slots[45] = stack,
            None => self.offhand = stack,
        }
    }

    /// A double click: gathers stacks like the cursor's onto the cursor.
    fn pickup_all(&mut self, i: usize, forwards: bool) {
        use crate::station::Station;
        if self.carried.is_empty() || !self.slots[i].is_empty() || matches!(self.kind, MenuKind::Station(Station::Merchant, ..)) {
            return;
        }
        // What is made is not gathered, but for a few windows that do not say so.
        let made = self.result_slot().filter(|_| self.locked || !matches!(self.kind, MenuKind::Station(Station::Anvil | Station::Grindstone | Station::Loom, ..)));
        let n = self.slots.len();
        let order: Vec<usize> = if forwards { (0..n).collect() } else { (0..n).rev().collect() };
        for pass in 0..2 {
            for &t in &order {
                if self.carried.count >= self.carried.max() {
                    return;
                }
                let target = &self.slots[t];
                if target.is_empty() || !target.same(&self.carried) || made == Some(t) {
                    continue;
                }
                if pass == 0 && target.count == target.max() {
                    continue;
                }
                let room = self.carried.max() - self.carried.count;
                let count = target.count;
                let taken = self.safe_take(t, count, room);
                self.carried.count += taken.count;
            }
        }
    }

    /// Dragging the cursor's stack across slots: three kinds of packet (start, add a slot, end).
    fn drag(&mut self, index: Option<usize>, button: i32) {
        let expected = self.drag.status;
        self.drag.status = button & 3;
        let kind = (button >> 2) & 3;
        if !(expected == 1 && self.drag.status == 2 || expected == self.drag.status) || self.carried.is_empty() {
            self.drag = Drag::default();
            return;
        }
        match self.drag.status {
            0 => {
                // 0 spreads evenly, 1 puts one in each, 2 (creative only) fills each.
                if kind == 0 || kind == 1 || (kind == 2 && self.creative) {
                    self.drag = Drag { status: 1, kind, slots: Vec::new() };
                } else {
                    self.drag = Drag::default();
                }
            }
            1 => {
                if let Some(i) = index {
                    let fits = self.can_quick_replace(i, &self.carried, true) && self.may_place(i, &self.carried) && (self.drag.kind == 2 || self.carried.count > self.drag.slots.len() as i32);
                    if fits && !self.drag.slots.contains(&i) {
                        self.drag.slots.push(i);
                    }
                }
            }
            2 => {
                let slots = std::mem::take(&mut self.drag.slots);
                let kind = self.drag.kind;
                self.drag = Drag::default();
                if slots.len() == 1 {
                    if kind < 2 {
                        self.pickup(slots[0], kind == 0);
                    }
                    return;
                }
                if slots.is_empty() {
                    return;
                }
                let source = self.carried.clone();
                let mut remaining = source.count;
                for &i in &slots {
                    if !self.can_quick_replace(i, &source, true) || !self.may_place(i, &source) || !(kind == 2 || source.count >= slots.len() as i32) {
                        continue;
                    }
                    let held = self.slots[i].count;
                    let max = self.slot_max(i, &source);
                    let each = match kind {
                        0 => source.count / slots.len() as i32,
                        1 => 1,
                        _ => source.max(),
                    };
                    let new_count = (each + held).min(max);
                    remaining -= new_count - held;
                    self.slots[i] = source.with_count(new_count);
                }
                self.carried = source.with_count(remaining);
            }
            _ => self.drag = Drag::default(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(name: &str) -> i32 {
        crate::drops::item_named(name).unwrap()
    }

    #[test]
    fn a_mount_wears_only_what_fits_it() {
        let mut slots = vec![Stack::EMPTY; 17 + 36];
        slots[17] = Stack::new(item("saddle"), 1);
        slots[18] = Stack::new(item("white_carpet"), 5);
        slots[19] = Stack::new(item("stone"), 64);
        let mut menu = Menu::new(MenuKind::Chest(17), slots, Stack::EMPTY, Stack::EMPTY, false, DragState::default());
        menu.rules = Rules::Mount { saddle: false, body: true, kind: "llama" };
        for from in 17..20 {
            menu.click(from, 0, 1);
        }
        // The saddle goes in the chest (a llama wears none), one carpet on it, the rest after.
        assert!(menu.slots[0].is_empty());
        assert_eq!((menu.slots[1].count, menu.slots[2].item, menu.slots[3].count, menu.slots[4].item), (1, item("saddle"), 4, item("stone")));
        menu.click(1, 0, 1);
        assert!(menu.slots[1].is_empty());
    }

    #[test]
    fn trading_takes_the_price_and_stops_when_the_offer_runs_out() {
        use crate::trades::{Offer, Trade};
        let (emerald, bread) = (item("emerald"), item("bread"));
        let offer = Offer { trade: Trade { name: "farmer/1/emerald_bread".into(), wants: (emerald, 1), gives: (bread, 6), max_uses: 3, xp: 1, discount: 0.05, ..Default::default() }, uses: 0, demand: 0, special: 0, result: Stack::new(bread, 6), extra: 0 };
        let mut slots = vec![Stack::new(emerald, 10), Stack::EMPTY, Stack::EMPTY];
        slots.extend(vec![Stack::EMPTY; 36]);
        let mut menu = Menu::new(MenuKind::Station(crate::station::Station::Merchant, 3, 0), slots, Stack::EMPTY, Stack::EMPTY, false, DragState::default());
        menu.offers = vec![offer];
        menu.refresh_result();
        assert_eq!(menu.slots[2], Stack::new(bread, 6));
        // Taking it pays one emerald.
        menu.click(2, 0, 0);
        assert_eq!((menu.carried.clone(), menu.slots[0].count, menu.trades_made.clone()), (Stack::new(bread, 6), 9, vec![0]));
        // Shift-clicking buys until the villager has none left to sell.
        menu.carried = Stack::EMPTY;
        menu.click(2, 0, 1);
        assert_eq!((menu.slots[0].count, menu.trades_made.len()), (7, 3));
        assert!(menu.slots[2].is_empty() && menu.offers[0].out_of_stock());
    }

    fn bench(station: crate::station::Station, n: usize, first: &[Stack]) -> Menu {
        let mut slots = first.to_vec();
        slots.resize(n + 36, Stack::EMPTY);
        Menu::new(MenuKind::Station(station, n, -1), slots, Stack::EMPTY, Stack::EMPTY, false, DragState::default())
    }

    #[test]
    fn a_loom_puts_patterns_on_a_banner() {
        use crate::station::Station::Loom;
        let mut menu = bench(Loom, 4, &[Stack::new(item("white_banner"), 9), Stack::new(item("red_dye"), 9)]);
        assert!(menu.slots[3].is_empty(), "nothing is chosen yet");
        for layer in 1..=6 {
            menu.kind = MenuKind::Station(Loom, 4, 3);
            menu.refresh_result();
            menu.click(3, 0, 0);
            assert_eq!(menu.kind, MenuKind::Station(Loom, 4, 3), "the pattern stays chosen");
            let made = std::mem::take(&mut menu.carried);
            assert_eq!(made.count, 1);
            let parts = crate::script::snbt::print(&crate::nbt::Tag::Compound(crate::components::to_nbt(&made.data)));
            assert_eq!(parts.matches("color").count(), layer, "{parts}");
            // On with the one just made.
            menu.slots[0] = Stack { count: 2, ..made };
            menu.refresh_result();
        }
        assert!(menu.slots[3].is_empty(), "six and no more");
        assert_eq!(menu.slots[1].count, 3);
        // With a pattern to go by there is only that one, and it is not used up.
        let mut menu = bench(Loom, 4, &[Stack::new(item("white_banner"), 1), Stack::new(item("red_dye"), 1), Stack::new(item("creeper_banner_pattern"), 1)]);
        assert_eq!(menu.kind, MenuKind::Station(Loom, 4, 0));
        menu.click(3, 0, 0);
        assert_eq!((menu.slots[0].count, menu.slots[1].count, menu.slots[2].count, menu.kind), (0, 0, 1, MenuKind::Station(Loom, 4, -1)));
        // Each kind of thing goes to its own place.
        let mut menu = bench(Loom, 4, &[]);
        for (i, name) in ["creeper_banner_pattern", "stone", "blue_dye", "red_banner"].iter().enumerate() {
            menu.slots[4 + i] = Stack::new(item(name), 1);
            menu.click(4 + i as i16, 0, 1);
        }
        assert_eq!([0, 1, 2, 31].map(|i| menu.slots[i].item), ["red_banner", "blue_dye", "creeper_banner_pattern", "stone"].map(item));
    }

    #[test]
    fn a_cartography_table_zooms_locks_and_copies() {
        use crate::station::{Station::Cartography, charted};
        let map = Stack::from_raw(&crate::maps::filled_map(5).unwrap());
        let with = |name: &str| Stack::new(item(name), 3);
        let how = |s: &Stack| crate::crafting::how_unfinished(s);
        let plain = [(5, 1, false)];
        assert_eq!(how(&charted(&map, &with("paper"), &plain)), Some(1));
        assert_eq!(how(&charted(&map, &with("glass_pane"), &plain)), Some(0));
        assert_eq!(charted(&map, &with("map"), &plain).count, 2);
        for maps in [[(5, 4, false)], [(5, 1, true)]] {
            assert!(charted(&map, &with("paper"), &maps).is_empty());
            assert_eq!(charted(&map, &with("map"), &maps).count, 2);
        }
        assert!(charted(&map, &with("glass_pane"), &[(5, 1, true)]).is_empty());
        assert!(charted(&map, &with("map"), &[]).is_empty(), "a map nobody drew");
        let mut menu = bench(Cartography, 3, &[map.clone(), with("map")]);
        menu.maps = plain.to_vec();
        menu.refresh_result();
        menu.click(2, 0, 0);
        assert_eq!((menu.carried.count, menu.slots[0].count, menu.slots[1].count), (2, 0, 2));
    }

    fn chest() -> Menu {
        Menu::new(MenuKind::Chest(27), vec![Stack::EMPTY; 63], Stack::EMPTY, Stack::EMPTY, false, DragState::default())
    }

    #[test]
    fn stacks_read_and_write_as_the_client_does() {
        let raw = vec![5, 0xB2, 0x01, 1, 0, 3, 9];
        let s = Stack::from_raw(&raw);
        assert_eq!((s.item, s.count, s.data.clone()), (178, 5, vec![1, 0, 3, 9]));
        assert_eq!(s.to_raw(), raw);
        assert!(Stack::from_raw(&[0]).is_empty());
        assert_eq!(Stack::EMPTY.to_raw(), [0]);
    }

    #[test]
    fn left_click_picks_up_and_puts_down_and_right_click_halves_and_places_one() {
        let mut m = chest();
        m.slots[3] = Stack::new(1, 9);
        m.click(3, 1, 0); // right click: take the larger half
        assert_eq!((m.carried.count, m.slots[3].count), (5, 4));
        m.click(4, 1, 0); // right click on an empty slot: place one
        assert_eq!((m.carried.count, m.slots[4].count), (4, 1));
        m.click(4, 0, 0); // left click on a like stack: add the rest
        assert_eq!((m.carried.is_empty(), m.slots[4].count), (true, 5));
        m.slots[5] = Stack::new(2, 1);
        m.click(4, 0, 0);
        m.click(5, 0, 0); // left click on another kind: swap
        assert_eq!((m.carried.item, m.slots[5].item, m.slots[5].count), (2, 1, 5));
    }

    #[test]
    fn stacks_never_grow_past_their_size_and_unlike_data_does_not_mix() {
        let mut m = chest();
        m.slots[0] = Stack::new(1, 60);
        m.carried = Stack::new(1, 10);
        m.click(0, 0, 0);
        assert_eq!((m.slots[0].count, m.carried.count), (64, 6));
        let mut named = Stack::new(1, 3);
        named.data = vec![1, 0, 9, 1, 65];
        m.carried = named.clone();
        m.click(0, 0, 0); // different data: swap, not merge
        assert_eq!((m.slots[0].clone(), m.carried.count), (named, 64));
    }

    #[test]
    fn shift_click_moves_between_chest_and_inventory_and_stacks_onto_like_items() {
        let mut m = chest();
        m.slots[0] = Stack::new(1, 40);
        m.slots[62] = Stack::new(1, 30); // last hotbar slot
        m.click(0, 0, 1);
        // Shift-clicking out of a chest fills the hotbar from the far end: 30 + 34, the rest beside it.
        assert_eq!((m.slots[0].is_empty(), m.slots[62].count, m.slots[61].count), (true, 64, 6));
        m.click(61, 0, 1);
        assert_eq!((m.slots[61].is_empty(), m.slots[0].count), (true, 6));
    }

    #[test]
    fn clicking_outside_throws_and_q_over_a_slot_throws_from_it() {
        let mut m = chest();
        m.carried = Stack::new(1, 5);
        m.click(-999, 1, 0);
        assert_eq!((m.dropped[0].count, m.carried.count), (1, 4));
        m.click(-999, 0, 0);
        assert!(m.carried.is_empty() && m.dropped[1].count == 4);
        m.slots[2] = Stack::new(2, 8);
        m.click(2, 0, 4);
        m.click(2, 1, 4);
        assert_eq!((m.dropped[2].count, m.dropped[3].count, m.slots[2].is_empty()), (1, 7, true));
    }

    #[test]
    fn number_keys_swap_with_the_hotbar_and_double_click_gathers() {
        let mut m = chest();
        m.slots[0] = Stack::new(1, 3);
        m.click(0, 2, 2); // key 3: hotbar slot 2 is window slot 27 + 27 + 2
        assert_eq!((m.slots[0].is_empty(), m.slots[56].count), (true, 3));
        m.slots[1] = Stack::new(1, 10);
        m.slots[30] = Stack::new(1, 20);
        m.carried = Stack::new(1, 1);
        m.click(5, 0, 6);
        assert_eq!(m.carried.count, 34);
        assert!(m.slots[1].is_empty() && m.slots[30].is_empty() && m.slots[56].is_empty());
    }

    #[test]
    fn dragging_spreads_the_stack_evenly_or_one_each() {
        let mut m = chest();
        m.carried = Stack::new(1, 10);
        m.click(-999, 0, 5); // start a left drag
        for s in [0, 1, 2] {
            m.click(s, 1, 5);
        }
        m.click(-999, 2, 5);
        assert_eq!((m.slots[0].count, m.slots[1].count, m.slots[2].count, m.carried.count), (3, 3, 3, 1));
        m.carried = Stack::new(2, 5);
        m.click(-999, 4, 5); // start a right drag
        for s in [10, 11] {
            m.click(s, 5, 5);
        }
        m.click(-999, 6, 5);
        assert_eq!((m.slots[10].count, m.slots[11].count, m.carried.count), (1, 1, 3));
    }

    #[test]
    fn crafting_shows_the_result_takes_the_ingredients_and_shift_click_crafts_everything() {
        let (log, planks) = (item("oak_log"), item("oak_planks"));
        let mut m = Menu::new(MenuKind::Crafting, vec![Stack::EMPTY; 46], Stack::new(log, 3), Stack::EMPTY, false, DragState::default());
        m.click(1, 0, 0);
        assert_eq!((m.slots[0].item, m.slots[0].count), (planks, 4), "the result follows the grid");
        m.click(0, 0, 0);
        assert_eq!((m.carried.item, m.carried.count, m.slots[1].count), (planks, 4, 2), "one log used");
        m.click(0, 0, 0);
        assert_eq!((m.carried.count, m.slots[1].count), (8, 1), "a second lot joins the cursor");
        m.click(10, 0, 0);
        m.slots[1] = Stack::new(log, 5);
        m.click(0, 0, 0); // refresh after the direct edit
        m.click(11, 0, 0);
        m.click(0, 0, 1); // shift-click: craft all that is left
        let total: i32 = m.slots[10..46].iter().filter(|s| s.item == planks).map(|s| s.count).sum();
        assert_eq!((m.slots[1].is_empty(), m.slots[0].is_empty(), total), (true, true, 8 + 20));
        // Nothing can be put into the result slot.
        m.carried = Stack::new(planks, 1);
        m.click(0, 0, 0);
        assert!(m.slots[0].is_empty() && m.carried.count == 1);
    }

    #[test]
    fn a_bucket_comes_back_empty_from_a_cake() {
        let mut slots = vec![Stack::EMPTY; 46];
        let row = |slots: &mut Vec<Stack>, at: usize, names: [&str; 3]| names.iter().enumerate().for_each(|(i, n)| slots[at + i] = Stack::new(item(n), 1));
        row(&mut slots, 1, ["milk_bucket"; 3]);
        row(&mut slots, 4, ["sugar", "egg", "sugar"]);
        row(&mut slots, 7, ["wheat"; 3]);
        let mut m = Menu::new(MenuKind::Crafting, slots, Stack::EMPTY, Stack::EMPTY, false, DragState::default());
        m.refresh_result();
        m.click(0, 0, 0);
        assert_eq!(m.carried.item, item("cake"));
        assert!(m.slots[1..4].iter().all(|s| *s == Stack::new(item("bucket"), 1)) && m.slots[4..10].iter().all(Stack::is_empty));
        assert_eq!((m.used.len(), &*m.used[0].0.id, m.used[0].1.len()), (1, "cake", 9));
        // Where more lies in the slot than was used, the bottle goes with the player's own things.
        let mut slots = vec![Stack::EMPTY; 46];
        slots[1] = Stack::new(item("honey_bottle"), 2);
        slots[40] = Stack::new(item("glass_bottle"), 3);
        let mut m = Menu::new(MenuKind::Crafting, slots, Stack::EMPTY, Stack::EMPTY, false, DragState::default());
        m.refresh_result();
        assert_eq!(m.slots[0], Stack::new(item("sugar"), 3));
        m.click(0, 0, 0);
        assert_eq!((m.slots[1].count, m.slots[40].count), (1, 4));
    }

    #[test]
    fn limited_crafting_makes_only_what_is_known() {
        let mut slots = vec![Stack::EMPTY; 46];
        slots[1] = Stack::new(item("oak_log"), 1);
        let mut m = Menu::new(MenuKind::Crafting, slots, Stack::EMPTY, Stack::EMPTY, false, DragState::default());
        m.only = Some(HashSet::new());
        m.refresh_result();
        assert!(m.slots[0].is_empty());
        m.only = Some(HashSet::from(["oak_planks".into()]));
        m.refresh_result();
        assert_eq!(m.slots[0].item, item("oak_planks"));
        // Those that are in no book can always be made.
        m.only = Some(HashSet::new());
        (m.slots[1], m.slots[2]) = (Stack::new(item("paper"), 1), Stack::new(item("gunpowder"), 1));
        m.refresh_result();
        assert_eq!(m.slots[0].item, item("firework_rocket"));
    }

    #[test]
    fn a_furnace_takes_only_fuel_below_and_shift_click_sorts_items() {
        let (coal, iron, stone) = (item("coal"), item("raw_iron"), item("stone"));
        let mut m = Menu::new(MenuKind::Furnace(0), vec![Stack::EMPTY; 39], Stack::new(stone, 1), Stack::EMPTY, false, DragState::default());
        m.click(1, 0, 0);
        assert!(m.slots[1].is_empty(), "stone is not fuel");
        m.carried = Stack::EMPTY;
        m.slots[3] = Stack::new(coal, 4);
        m.slots[4] = Stack::new(iron, 2);
        m.slots[5] = Stack::new(item("dirt"), 1);
        m.click(3, 0, 1);
        m.click(4, 0, 1);
        m.click(5, 0, 1);
        assert_eq!((m.slots[1].item, m.slots[0].item), (coal, iron));
        assert_eq!(m.slots[30].item, item("dirt"), "anything else goes to the hotbar");
        m.slots[2] = Stack::new(item("iron_ingot"), 2);
        m.carried = Stack::new(stone, 1);
        m.click(2, 0, 0);
        assert_eq!(m.slots[2].count, 2, "nothing goes into the result");
    }

    #[test]
    fn armour_goes_to_its_own_slot_and_nothing_else_fits_there() {
        let mut m = Menu::new(MenuKind::Inventory, vec![Stack::EMPTY; 46], Stack::EMPTY, Stack::EMPTY, false, DragState::default());
        m.slots[9] = Stack::new(item("iron_helmet"), 1);
        m.click(9, 0, 1);
        assert_eq!(m.slots[5].item, item("iron_helmet"));
        m.carried = Stack::new(1, 1);
        m.click(6, 0, 0);
        assert!(m.slots[6].is_empty(), "stone is not a chestplate");
        // A 2x2 recipe in the player's own grid.
        m.carried = Stack::new(item("oak_log"), 1);
        m.click(1, 0, 0);
        assert_eq!(m.slots[0].item, item("oak_planks"));
    }

    #[test]
    fn a_shift_click_goes_where_the_game_puts_it() {
        use crate::station::Station;
        let open = |station, slots: usize, first: Stack| {
            let mut all = vec![Stack::EMPTY; slots + 36];
            all[slots] = first;
            Menu::new(MenuKind::Station(station, slots, 0), all, Stack::EMPTY, Stack::EMPTY, false, DragState::default())
        };
        // A villager's payment is never filled in: it goes between the bag and the hotbar.
        let mut menu = open(Station::Merchant, 3, Stack::new(item("emerald"), 9));
        menu.click(3, 0, 1);
        assert!(menu.slots[0].is_empty() && menu.slots[3].is_empty());
        assert!(menu.slots[30..39].iter().any(|s| s.item == item("emerald") && s.count == 9));
        // Lapis goes to its own place on an enchanting table, and one sword to the other.
        let mut menu = open(Station::Enchanting, 2, Stack::new(item("lapis_lazuli"), 9));
        menu.click(2, 0, 1);
        assert_eq!((menu.slots[0].is_empty(), menu.slots[1].count), (true, 9));
        // A shield goes to the off hand of the player's own window.
        let mut slots = vec![Stack::EMPTY; 46];
        slots[9] = Stack::new(item("shield"), 1);
        slots[10] = Stack::new(item("iron_helmet"), 1);
        let mut menu = Menu::new(MenuKind::Inventory, slots, Stack::EMPTY, Stack::EMPTY, false, DragState::default());
        menu.click(9, 0, 1);
        menu.click(10, 0, 1);
        assert_eq!((menu.slots[45].item, menu.slots[5].item), (item("shield"), item("iron_helmet")));
    }

    #[test]
    fn a_result_is_taken_whole_and_thrown_till_there_is_no_more() {
        let (log, planks) = (item("oak_log"), item("oak_planks"));
        let table = |logs: i32| {
            let mut slots = vec![Stack::EMPTY; 46];
            slots[1] = Stack::new(log, logs);
            let mut m = Menu::new(MenuKind::Crafting, slots, Stack::EMPTY, Stack::EMPTY, false, DragState::default());
            m.refresh_result();
            m
        };
        let mut m = table(3);
        m.click(0, 1, 0); // a right click takes all four too
        assert_eq!((m.carried.count, m.slots[1].count, m.slots[0].count), (4, 2, 4));
        let mut m = table(3);
        m.click(0, 0, 4); // Q: one time over
        assert_eq!((m.dropped.iter().map(|s| s.count).collect::<Vec<_>>(), m.slots[1].count), (vec![4], 2));
        m.click(0, 1, 4); // Ctrl+Q: as often as it can be made
        assert_eq!((m.dropped.len(), m.slots[1].is_empty()), (3, true));
        // Shift-click with room for three of four: the fourth is thrown down.
        let mut m = table(2);
        m.slots[10..46].fill(Stack::new(item("dirt"), 64));
        m.slots[20] = Stack::new(planks, 61);
        m.click(0, 0, 1);
        assert_eq!((m.slots[20].count, m.dropped.iter().map(|s| s.count).sum::<i32>(), m.slots[1].count), (64, 1, 1));
        m.click(0, 0, 1);
        assert_eq!((m.dropped.len(), m.slots[1].count), (1, 1), "no room at all: nothing is made");
    }

    #[test]
    fn a_number_key_puts_in_what_fits_and_makes_room_for_the_rest() {
        let mut slots = vec![Stack::EMPTY; 46];
        slots[5] = Stack::new(item("iron_helmet"), 1);
        slots[36] = Stack::new(item("carved_pumpkin"), 5);
        let mut m = Menu::new(MenuKind::Inventory, slots, Stack::EMPTY, Stack::EMPTY, false, DragState::default());
        m.click(5, 0, 2);
        assert_eq!((m.slots[5].clone(), m.slots[36].count, m.slots[37].clone()), (Stack::new(item("carved_pumpkin"), 1), 4, Stack::new(item("iron_helmet"), 1)));
        // What is handed back joins the like in the other hand.
        m.slots[45] = Stack::new(item("dirt"), 60);
        m.hand_back(Stack::new(item("dirt"), 6));
        assert_eq!((m.slots[45].count, m.slots[38].count), (64, 2));
        // Shift on something to wear in the other hand puts it on.
        m.slots[45] = Stack::new(item("iron_boots"), 1);
        m.click(45, 0, 1);
        assert_eq!((m.slots[8].item, m.slots[45].is_empty()), (item("iron_boots"), true));
    }

    #[test]
    fn a_double_click_gathers_from_a_furnace_but_not_at_a_villager() {
        let mut slots = vec![Stack::EMPTY; 39];
        slots[2] = Stack::new(item("iron_ingot"), 7);
        slots[10] = Stack::new(item("iron_ingot"), 3);
        let mut m = Menu::new(MenuKind::Furnace(0), slots, Stack::new(item("iron_ingot"), 1), Stack::EMPTY, false, DragState::default());
        m.click(20, 0, 6);
        assert_eq!((m.carried.count, m.took_result), (11, true));
        // One bucket at a time where the fuel goes.
        m.carried = Stack::new(item("bucket"), 5);
        m.click(1, 0, 0);
        assert_eq!((m.slots[1].count, m.carried.count), (1, 4));
        let mut slots = vec![Stack::EMPTY; 39];
        slots[10] = Stack::new(item("emerald"), 3);
        let mut m = Menu::new(MenuKind::Station(crate::station::Station::Merchant, 3, 0), slots, Stack::new(item("emerald"), 1), Stack::EMPTY, false, DragState::default());
        m.click(20, 0, 6);
        assert_eq!(m.carried.count, 1);
    }
}
