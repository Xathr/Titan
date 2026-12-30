//! Brewing stands, as the game's `BrewingStandBlockEntity` runs them.
//!
//! The stand's five slots are kept like any other container's: three
//! bottles, the ingredient on top, and blaze powder for fuel. One blaze
//! powder gives twenty brews. With fuel, an ingredient and a bottle it can
//! change, a brew takes twenty seconds; then each bottle becomes what the
//! game's recipes make of it and one of the ingredient is used up.

use std::collections::HashMap;
use std::sync::Mutex;

use crate::menu::Stack;
use crate::nbt::Tag;
use crate::script::loot::{Case, number};
use crate::script::packs::to_json;
use crate::state::Shared;

type Pos = (i32, i32, i32);

/// Ticks a brew takes, and brews in one blaze powder.
pub const BREW_TICKS: i32 = 400;
const FUEL_PER_POWDER: i32 = 20;
/// What a stand keeps by name where it is not as usual: how long the brew under way takes, how
/// many the fuel in it was for, and how many times as fast that brews.
pub const KEPT: [&str; 3] = ["total_brew_time", "total_fuel", "speed_multiplier"];

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stand {
    /// Ticks left of the brew under way (0: none), and what it began with.
    pub brew: i32,
    pub whole_brew: i32,
    /// Brews left in the fuel, and what it began with.
    pub fuel: i32,
    pub whole_fuel: i32,
    pub speed: f32,
}

impl Default for Stand {
    fn default() -> Self {
        Self { brew: 0, whole_brew: BREW_TICKS, fuel: 0, whole_fuel: FUEL_PER_POWDER, speed: 1.0 }
    }
}

impl Stand {
    /// As it is kept with the stand's block.
    pub fn to_mark(self) -> i32 {
        self.fuel.clamp(0, 0xFFF) | self.brew.clamp(0, 0x7_FFFF) << 12
    }

    pub fn from_mark(mark: i32) -> Self {
        Self { brew: mark >> 12 & 0x7_FFFF, fuel: mark & 0xFFF, ..Self::default() }
    }

    fn of(shared: &Shared, pos: Pos) -> Self {
        let kept = shared.world.entities();
        let [brew, fuel, speed] = KEPT.map(|k| kept.label(pos, k).as_ref().and_then(crate::script::snbt::number));
        let stand = Self::from_mark(kept.mark(pos).unwrap_or(0));
        Self { whole_brew: brew.map_or(BREW_TICKS, |n| n as i32), whole_fuel: fuel.map_or(FUEL_PER_POWDER, |n| n as i32), speed: speed.map_or(1.0, |n| n as f32), ..stand }
    }

    fn keep(&self, shared: &Shared, pos: Pos, before: &Self) {
        let kept = shared.world.entities();
        kept.set_mark(pos, self.to_mark());
        let usual = Self::default();
        if self.whole_brew != before.whole_brew {
            kept.set_label(pos, KEPT[0], (self.whole_brew != usual.whole_brew).then_some(Tag::Int(self.whole_brew)));
        }
        if self.whole_fuel != before.whole_fuel {
            kept.set_label(pos, KEPT[1], (self.whole_fuel != usual.whole_fuel).then_some(Tag::Int(self.whole_fuel)));
        }
        if self.speed != before.speed {
            kept.set_label(pos, KEPT[2], (self.speed != usual.speed).then_some(Tag::Float(self.speed)));
        }
    }
}

/// Whether a stack is fuel for a stand.
pub fn is_fuel(stack: &Stack) -> bool {
    crate::iteminfo::has(stack, "brewing_fuel")
}

/// How many brews a stack is good for, and how many times as fast as usual.
fn fuel(shared: &Shared, pos: Pos, stack: &Stack) -> Option<(i32, f32)> {
    let says = crate::iteminfo::component(stack, "brewing_fuel")?;
    let case = Case { state: shared.world.block_at_resident(pos.0, pos.1, pos.2), ..Case::at(shared, (f64::from(pos.0) + 0.5, f64::from(pos.1) + 0.5, f64::from(pos.2) + 0.5)) };
    let of = |key: &str, or: f64, whole: bool| says.get(key).map_or(or, |t| number(&to_json(t), &case, whole));
    Some((of("uses", 0.0, true) as i32, of("speed_multiplier", 1.0, false) as f32))
}

/// A stand at work: how it stands, and the ingredient the brew was started with (0 where
/// that is not known, after a restart).
#[derive(Clone, Copy)]
struct Working {
    stand: Stand,
    ingredient: i32,
}

#[derive(Default)]
pub struct Brewing {
    stands: Mutex<HashMap<Pos, Working>>,
}

impl Brewing {
    /// How far along a stand is (for its window): brew ticks left and fuel.
    pub fn of(&self, pos: Pos) -> Stand {
        self.stands.lock().unwrap_or_else(|e| e.into_inner()).get(&pos).map(|w| w.stand).unwrap_or_default()
    }
}

/// What a bottle in the stand becomes with this ingredient, if anything.
fn brewed(bottle: &[u8], ingredient: i32) -> Option<Vec<u8>> {
    crate::effects::brew(bottle, ingredient)
}

/// Whether anything is brewed with this item.
pub fn is_ingredient(item: i32) -> bool {
    crate::effects::reagent(item)
}

/// One tick of every brewing stand near players.
pub fn tick(shared: &Shared) {
    let entities = shared.world.entities();
    let blocks = shared.world.blocks();
    let positions: Vec<Pos> = entities
        .boxes_of(5)
        .into_iter()
        .filter(|p| shared.world.is_resident(p.0 >> 4, p.2 >> 4) && shared.world.block_at_resident(p.0, p.1, p.2).is_some_and(|s| blocks.name_of(s) == "brewing_stand"))
        .collect();
    let mut stands = shared.brewing.stands.lock().unwrap_or_else(|e| e.into_inner());
    stands.retain(|p, _| positions.contains(p));
    for pos in positions {
        let _held = entities.hold(&[pos]);
        let Some(mut items) = entities.chest(pos) else { continue };
        let Working { stand, ingredient: started } = stands.entry(pos).or_insert_with(|| Working { stand: Stand::of(shared, pos), ingredient: 0 });
        let before = *stand;
        let mut changed = false;
        // Out of fuel: a blaze powder is used, or whatever else says it is fuel.
        if stand.fuel <= 0
            && let Some((uses, speed)) = fuel(shared, pos, &Stack::from_raw(&items[4]))
            && let Some(power) = crate::happen::tell(crate::happen::Of::BrewFuel, || about![shared.dim, pos.0, pos.1, pos.2, crate::java::looks::item(&items[4]), uses]).number(uses)
        {
            (stand.fuel, stand.whole_fuel, stand.speed) = (power, power, speed);
            items[4] = crate::drops::one_less(&items[4]).flatten().unwrap_or_else(|| vec![0]);
            changed = true;
        }
        let ingredient = crate::container::item_of(&items[3]);
        let brewable = ingredient.is_some_and(|i| items[..3].iter().any(|b| brewed(b, i).is_some()));
        if stand.brew > 0 {
            stand.brew -= 1;
            if *started == 0 {
                *started = ingredient.unwrap_or(0);
            }
            if !brewable || ingredient != Some(*started) {
                stand.brew = 0;
            } else if stand.brew == 0 && !crate::happen::tell(crate::happen::Of::Brew, || about![shared.dim, pos.0, pos.1, pos.2, crate::java::looks::item(&items[3])]).no() {
                let ingredient = *started;
                for bottle in items.iter_mut().take(3) {
                    if let Some(out) = brewed(bottle, ingredient) {
                        *bottle = out;
                    }
                }
                // Dragon's breath leaves its bottle.
                let bottle = crate::drops::item_named("glass_bottle").filter(|_| crate::drops::item_name(ingredient) == Some("dragon_breath")).map(|i| crate::drops::stack_of(i, 1));
                match (crate::drops::one_less(&items[3]).flatten(), bottle) {
                    (None, Some(bottle)) => items[3] = bottle,
                    (left, bottle) => {
                        items[3] = left.unwrap_or_else(|| vec![0]);
                        if let Some(bottle) = bottle {
                            shared.drops.spawn(&shared.players, shared.next_entity_id(), (f64::from(pos.0) + 0.5, f64::from(pos.1) + 0.5, f64::from(pos.2) + 0.5), bottle);
                        }
                    }
                }
                changed = true;
                shared.players.broadcast_near(crate::players::frame(&titan_protocol::packets::play::LevelEvent { event: 1035, pos, data: 0 }), pos.0, pos.2);
            }
        } else if brewable && stand.fuel > 0 {
            stand.fuel -= 1;
            stand.brew = (BREW_TICKS as f32 / if stand.speed > 0.0 { stand.speed } else { 1.0 }).ceil() as i32;
            stand.whole_brew = stand.brew;
            *started = ingredient.unwrap_or(0);
        }
        // (Its fuel is kept as it changes, the time left of a brew now and then.)
        if stand.fuel != before.fuel || stand.brew != before.brew && (stand.brew % 100 == 0 || before.brew == 0) {
            stand.keep(shared, pos, &before);
        }
        if changed {
            entities.set_chest(pos, items.clone());
        }
        // The stand shows which of its three places hold a bottle.
        if let Some(state) = shared.world.block_at_resident(pos.0, pos.1, pos.2) {
            let has = |i: usize| if crate::container::item_of(&items[i]).is_some() { "true" } else { "false" };
            let next = blocks.changed(state, &[("has_bottle_0", has(0)), ("has_bottle_1", has(1)), ("has_bottle_2", has(2))]);
            if next != state {
                let _ = shared.edit_block(pos, next);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stand_brews_awkward_potions_with_wart_and_blaze_powder() {
        let config = crate::config::Config { world_dir: std::path::PathBuf::new(), world_type: "flat".to_owned(), online_mode: false, ..Default::default() };
        let shared = Shared::new(config, Default::default()).unwrap();
        let pos = (0, -60, 0);
        shared.edit_block(pos, shared.world.blocks().state_of("brewing_stand").unwrap()).unwrap();
        shared.world.entities().create_box(pos, 5);
        let water = crate::effects::potion_stack("potion", "water", 1).unwrap();
        let item = |n: &str, c: u32| crate::drops::stack_of(crate::drops::item_named(n).unwrap(), c);
        shared.world.entities().set_chest(pos, vec![water.clone(), water, vec![0], item("nether_wart", 2), item("blaze_powder", 1)]);
        for _ in 0..(BREW_TICKS + 5) {
            tick(&shared);
        }
        let items = shared.world.entities().chest(pos).unwrap();
        for bottle in &items[..2] {
            let potion = crate::effects::potion_of(bottle).unwrap().1;
            assert_eq!(crate::effects::POTIONS[potion as usize].0, "awkward");
        }
        assert_eq!(crate::drops::count_of(&items[3]), 1, "one wart used");
        assert_eq!(crate::container::item_of(&items[4]), None, "the powder went into the fuel");
        assert_eq!(shared.brewing.of(pos).fuel, FUEL_PER_POWDER - 1);
        assert!(shared.world.blocks().describe(shared.world.block_at(0, -60, 0).unwrap()).contains("has_bottle_0=true"));
    }
}
