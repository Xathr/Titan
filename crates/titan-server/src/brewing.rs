//! Brewing stands, as the game's `BrewingStandBlockEntity` runs them.
//!
//! The stand's five slots are kept like any other container's: three
//! bottles, the ingredient on top, and blaze powder for fuel. One blaze
//! powder gives twenty brews. With fuel, an ingredient and a bottle it can
//! change, a brew takes twenty seconds; then each bottle becomes what the
//! game's recipes make of it and one of the ingredient is used up.

use std::collections::HashMap;
use std::sync::Mutex;

use crate::state::Shared;

type Pos = (i32, i32, i32);

/// Ticks a brew takes, and brews in one blaze powder.
pub const BREW_TICKS: i16 = 400;
const FUEL_PER_POWDER: i16 = 20;

#[derive(Default, Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stand {
    /// Ticks left of the brew under way (0: none).
    pub brew: i16,
    pub fuel: i16,
    /// The ingredient the brew was started with.
    ingredient: i32,
}

#[derive(Default)]
pub struct Brewing {
    stands: Mutex<HashMap<Pos, Stand>>,
}

impl Brewing {
    /// How far along a stand is (for its window): brew ticks left and fuel.
    pub fn of(&self, pos: Pos) -> Stand {
        self.stands.lock().unwrap_or_else(|e| e.into_inner()).get(&pos).copied().unwrap_or_default()
    }
}

/// What a bottle in the stand becomes with this ingredient, if anything.
fn brewed(bottle: &[u8], ingredient: i32) -> Option<Vec<u8>> {
    crate::effects::brew(bottle, ingredient)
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
        let Some(mut items) = entities.chest(pos) else { continue };
        let stand = stands.entry(pos).or_default();
        let mut changed = false;
        // Out of fuel: a blaze powder is used.
        if stand.fuel <= 0 && crate::container::item_of(&items[4]).and_then(crate::drops::item_name) == Some("blaze_powder") {
            stand.fuel = FUEL_PER_POWDER;
            items[4] = crate::drops::one_less(&items[4]).flatten().unwrap_or_else(|| vec![0]);
            changed = true;
        }
        let ingredient = crate::container::item_of(&items[3]);
        let brewable = ingredient.is_some_and(|i| items[..3].iter().any(|b| brewed(b, i).is_some()));
        if stand.brew > 0 {
            stand.brew -= 1;
            if !brewable || ingredient != Some(stand.ingredient) {
                stand.brew = 0;
            } else if stand.brew == 0 {
                let ingredient = stand.ingredient;
                for bottle in items.iter_mut().take(3) {
                    if let Some(out) = brewed(bottle, ingredient) {
                        *bottle = out;
                    }
                }
                items[3] = crate::drops::one_less(&items[3]).flatten().unwrap_or_else(|| vec![0]);
                changed = true;
                shared.players.broadcast_near(crate::players::frame(&titan_protocol::packets::play::LevelEvent { event: 1035, pos, data: 0 }), pos.0, pos.2);
            }
        } else if brewable && stand.fuel > 0 {
            stand.fuel -= 1;
            stand.brew = BREW_TICKS;
            stand.ingredient = ingredient.unwrap_or(0);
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
