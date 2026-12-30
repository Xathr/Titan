//! What hoppers, droppers and crafters may put into and take out of a container
//! (the game's `Container.canPlaceItem` and `WorldlyContainer`): which slots each side
//! reaches, and what each slot takes.

use crate::blockentity::EMPTY;
use crate::container::item_of;
use crate::drops::{count_of, merged, one_less, with_count_one};
use crate::menu::Stack;
use crate::state::Shared;

type Pos = (i32, i32, i32);

/// The side of a container something comes in by or leaves from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Top,
    Bottom,
    Flank,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    /// Any slot takes anything.
    Plain,
    ShulkerBox,
    Furnace,
    BrewingStand,
    /// Slots switched off, by bit.
    Crafter(u32),
    Bookshelf,
    Jukebox,
    /// Its level.
    Composter(u8),
}

/// A container opened to put into or take from; [`save`](Self::save) keeps what changed.
pub struct Store<'s> {
    shared: &'s Shared,
    /// The blocks it is made of (two for a double chest), and how many slots each has.
    parts: Vec<(Pos, usize)>,
    pub slots: Vec<Vec<u8>>,
    kind: Kind,
    changed: bool,
    /// No click changes it while it is open here.
    _held: crate::blockentity::Held<'s>,
}

fn name_of(stack: &[u8]) -> &'static str {
    item_of(stack).and_then(crate::drops::item_name).unwrap_or("")
}

impl<'s> Store<'s> {
    /// The container at a place: a block's, or that of a minecart or boat there.
    pub fn at(shared: &'s Shared, pos: Pos) -> Option<Self> {
        let kept = shared.world.entities();
        let held = kept.hold(&[pos]);
        let whole = |kind: Kind, slots: Vec<Vec<u8>>| Self { shared, parts: vec![(pos, slots.len())], slots, kind, changed: false, _held: held };
        let blocks = shared.world.blocks();
        let state = shared.world.block_at_resident(pos.0, pos.1, pos.2);
        let name = state.map_or("", |s| blocks.name_of(s));
        if name == "composter" {
            let level = state.and_then(|s| blocks.property(s, "level")).and_then(|l| l.parse().ok()).unwrap_or(0);
            let meal = crate::drops::item_named("bone_meal").filter(|_| level == 8).map(|i| crate::drops::stack_of(i, 1));
            return Some(whole(Kind::Composter(level), vec![meal.unwrap_or_else(|| EMPTY.to_vec())]));
        }
        if let Some(furnace) = kept.furnace(pos) {
            return Some(whole(Kind::Furnace, furnace.items.to_vec()));
        }
        if crate::container::is_chest(name) {
            let mut store = whole(Kind::Plain, Vec::new());
            store.parts.clear();
            let parts = crate::container::chest_parts(shared, pos).unwrap_or_else(|| vec![pos]);
            store._held = kept.hold(&parts);
            for part in parts {
                shared.world.fill_loot(shared, part, crate::blockentity::CHEST_SLOTS);
                kept.create_chest(part);
                let slots = kept.chest(part)?;
                store.parts.push((part, slots.len()));
                store.slots.extend(slots);
            }
            return Some(store);
        }
        if name == "lectern" {
            return None;
        }
        if let Some((slots, _, _)) = crate::container::box_of(name).filter(|_| name != "lectern") {
            shared.world.fill_store(shared, pos, slots);
        }
        // (One nobody has touched yet has nothing kept for it.)
        if name == "chiseled_bookshelf" {
            kept.create_box(pos, 6);
        }
        if let Some(slots) = kept.chest(pos) {
            let kind = match name {
                "crafter" => Kind::Crafter(kept.switched_off(pos) as u32),
                "brewing_stand" => Kind::BrewingStand,
                "chiseled_bookshelf" => Kind::Bookshelf,
                "jukebox" => Kind::Jukebox,
                n if n.ends_with("shulker_box") => Kind::ShulkerBox,
                _ => Kind::Plain,
            };
            return Some(whole(kind, slots));
        }
        let cart = shared.vehicles.store_at(pos)?;
        let held = kept.hold(&[cart]);
        let slots = kept.chest(cart)?;
        Some(Self { shared, parts: vec![(cart, slots.len())], slots, kind: Kind::Plain, changed: false, _held: held })
    }

    pub fn is_empty(&self) -> bool {
        self.slots.iter().all(|s| item_of(s).is_none())
    }

    /// The slots a side reaches, in the order they are tried.
    fn reached(&self, side: Side) -> Vec<usize> {
        match (self.kind, side) {
            (Kind::Furnace, Side::Top) => vec![0],
            (Kind::Furnace, Side::Bottom) => vec![2, 1],
            (Kind::Furnace, Side::Flank) => vec![1],
            (Kind::BrewingStand, Side::Top) => vec![3],
            (Kind::BrewingStand, Side::Bottom) => vec![0, 1, 2, 3],
            (Kind::BrewingStand, Side::Flank) => vec![0, 1, 2, 4],
            (Kind::Composter(level), Side::Top) if level < 7 => vec![0],
            (Kind::Composter(8), Side::Bottom) => vec![0],
            (Kind::Composter(_), _) => Vec::new(),
            _ => (0..self.slots.len()).collect(),
        }
    }

    /// Whether a slot takes a thing at all.
    fn suits(&self, slot: usize, stack: &[u8]) -> bool {
        let name = name_of(stack);
        match self.kind {
            Kind::Plain => true,
            Kind::ShulkerBox => !name.ends_with("shulker_box"),
            Kind::Furnace => match slot {
                0 => true,
                1 => crate::smelting::is_fuel(&Stack::from_raw(stack)) || name == "bucket" && name_of(&self.slots[1]) != "bucket",
                _ => false,
            },
            Kind::BrewingStand => match slot {
                4 => crate::brewing::is_fuel(&Stack::from_raw(stack)),
                3 => item_of(stack).is_some_and(crate::brewing::is_ingredient),
                _ => matches!(name, "potion" | "splash_potion" | "lingering_potion" | "glass_bottle") && item_of(&self.slots[slot]).is_none(),
            },
            Kind::Crafter(off) => {
                // One goes on the smallest pile of its like, or in an empty slot if there is one.
                if off & 1 << slot != 0 {
                    return false;
                }
                let here = count_of(&self.slots[slot]);
                let alike = |a: &[u8], b: &[u8]| { let (a, b) = (Stack::from_raw(a), Stack::from_raw(b)); a.item == b.item && a.data == b.data };
                item_of(&self.slots[slot]).is_none() || !(slot + 1..self.slots.len()).any(|i| {
                    let other = &self.slots[i];
                    off & 1 << i == 0 && (item_of(other).is_none() || count_of(other) < here && alike(other, &self.slots[slot]))
                })
            }
            Kind::Bookshelf => item_of(&self.slots[slot]).is_none() && crate::script::packs::in_tag("item", "bookshelf_books", name),
            Kind::Jukebox => item_of(&self.slots[slot]).is_none() && crate::blockuse::takes(self.shared, self.parts[0].0, stack),
            Kind::Composter(_) => crate::farming::composts(&Stack::from_raw(stack)),
        }
    }

    /// Whether a hopper below may have what is in a slot.
    fn lets_go(&self, slot: usize) -> bool {
        match (self.kind, slot) {
            (Kind::Furnace, 1) => matches!(name_of(&self.slots[1]), "bucket" | "water_bucket"),
            (Kind::BrewingStand, 3) => name_of(&self.slots[3]) == "glass_bottle",
            _ => true,
        }
    }

    /// Puts one thing in, by a side (`None`: wherever it fits). True if it went in.
    pub fn put(&mut self, one: &[u8], side: Option<Side>) -> bool {
        let order = side.map_or_else(|| (0..self.slots.len()).collect(), |s| self.reached(s));
        for slot in order {
            if !self.suits(slot, one) {
                continue;
            }
            if item_of(&self.slots[slot]).is_none() {
                self.slots[slot] = one.to_vec();
            } else if let Some(joined) = merged(&self.slots[slot], one) {
                self.slots[slot] = joined;
            } else {
                continue;
            }
            self.changed = true;
            return true;
        }
        false
    }

    /// Takes one thing out from below, the first `keep` accepts. True if it did.
    pub fn take(&mut self, mut keep: impl FnMut(&[u8]) -> bool) -> bool {
        for slot in self.reached(Side::Bottom) {
            if item_of(&self.slots[slot]).is_none() || !self.lets_go(slot) {
                continue;
            }
            let Some(one) = with_count_one(&self.slots[slot]) else { continue };
            if keep(&one) {
                self.slots[slot] = one_less(&self.slots[slot]).flatten().unwrap_or_else(|| EMPTY.to_vec());
                self.changed = true;
                return true;
            }
        }
        false
    }

    /// Keeps what changed.
    pub fn save(self) {
        if !self.changed {
            return;
        }
        let kept = self.shared.world.entities();
        let first = self.parts[0].0;
        match self.kind {
            Kind::Furnace => {
                if let Ok(items) = self.slots.try_into() {
                    kept.set_furnace_items(first, items);
                }
            }
            Kind::Composter(8) => crate::farming::empty_composter(self.shared, first),
            Kind::Composter(_) => {
                crate::farming::fill_composter(self.shared, first, &Stack::from_raw(&self.slots[0]));
            }
            _ => {
                let mut slots = self.slots.into_iter();
                for (part, count) in self.parts {
                    crate::blockuse::store_changed(self.shared, part, slots.by_ref().take(count).collect());
                }
            }
        }
        self.shared.redstone.changed(first);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shared() -> std::sync::Arc<Shared> {
        let config = crate::config::Config { world_dir: std::path::PathBuf::new(), world_type: "flat".to_owned(), online_mode: false, ..Default::default() };
        std::sync::Arc::new(Shared::new(config, Default::default()).unwrap())
    }

    fn put(shared: &Shared, at: Pos, spec: &str) {
        let state = shared.world.blocks().parse_state(spec).unwrap();
        shared.edit_block(at, state).unwrap();
        crate::building::furnish(shared, at, state);
    }

    fn item(name: &str) -> Vec<u8> {
        crate::drops::stack_of(crate::drops::item_named(name).unwrap(), 1)
    }

    #[test]
    fn each_container_takes_what_the_game_lets_it() {
        let shared = shared();
        put(&shared, (0, -50, 0), "brewing_stand");
        let mut stand = Store::at(&shared, (0, -50, 0)).unwrap();
        assert!(!stand.put(&item("dirt"), Some(Side::Top)));
        assert!(stand.put(&item("nether_wart"), Some(Side::Top)));
        assert!(!stand.put(&item("nether_wart"), Some(Side::Flank)));
        assert!(stand.put(&item("blaze_powder"), Some(Side::Flank)));
        assert_eq!((name_of(&stand.slots[3]), name_of(&stand.slots[4])), ("nether_wart", "blaze_powder"));
        put(&shared, (2, -50, 0), "furnace");
        let mut furnace = Store::at(&shared, (2, -50, 0)).unwrap();
        assert!(!furnace.put(&item("stone"), Some(Side::Flank)) && furnace.put(&item("coal"), Some(Side::Flank)) && furnace.put(&item("cod"), Some(Side::Top)));
        assert!(!furnace.take(|_| true), "neither the fuel nor what is to cook");
        put(&shared, (4, -50, 0), "chest[facing=north,type=left]");
        put(&shared, (5, -50, 0), "chest[facing=north,type=right]");
        assert_eq!(Store::at(&shared, (4, -50, 0)).unwrap().slots.len(), 54);
        put(&shared, (6, -50, 3), "red_shulker_box");
        assert!(!Store::at(&shared, (6, -50, 3)).unwrap().put(&item("blue_shulker_box"), None));
        put(&shared, (8, -50, 0), "composter[level=8]");
        let mut composter = Store::at(&shared, (8, -50, 0)).unwrap();
        assert!(!composter.put(&item("cake"), Some(Side::Top)) && composter.take(|s| name_of(s) == "bone_meal"));
        composter.save();
        let mut composter = Store::at(&shared, (8, -50, 0)).unwrap();
        assert!(!composter.put(&item("stone"), Some(Side::Top)) && composter.put(&item("cake"), Some(Side::Top)));
        composter.save();
        let state = shared.world.block_at(8, -50, 0).unwrap();
        assert_eq!(shared.world.blocks().property(state, "level"), Some("1"));
        put(&shared, (10, -50, 0), "crafter");
        shared.world.entities().set_mark((10, -50, 0), 0b1);
        let mut crafter = Store::at(&shared, (10, -50, 0)).unwrap();
        for _ in 0..9 {
            assert!(crafter.put(&item("stone"), Some(Side::Top)));
        }
        assert_eq!(crafter.slots.iter().map(|s| if item_of(s).is_some() { count_of(s) } else { 0 }).collect::<Vec<_>>(), [0, 2, 1, 1, 1, 1, 1, 1, 1]);
    }
}
