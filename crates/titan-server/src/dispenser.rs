//! What dispensers do with what is in them (the game's `dispense_behavior`), and what else
//! lets fly by the same rules.

use crate::menu::Stack;
use crate::state::Shared;
use crate::things::V3;

/// Something that flies: how fast and how far off its line it goes, how far from the middle of
/// a dispenser it starts and how much higher, and the sound of it with its volume and pitch.
pub struct Flight {
    pub power: f64,
    pub off: f64,
    pub from: (f64, f64),
    pub sound: Option<(&'static str, f32, (f64, f64))>,
}

/// How an item flies, if it is one that does.
pub fn flight(name: &str) -> Option<Flight> {
    let (power, off, from, sound) = match name {
        "arrow" | "spectral_arrow" | "tipped_arrow" | "snowball" | "ice_ball" | "egg" | "blue_egg" | "brown_egg" => (1.1, 6.0, (0.7, 0.1), None),
        "splash_potion" | "lingering_potion" | "experience_bottle" => (1.375, 3.0, (0.7, 0.1), None),
        "fire_charge" => (1.0, 6.666_666_5, (1.0, 0.0), Some(("entity.blaze.shoot", 2.0, (0.8, 1.2)))),
        "wind_charge" => (1.0, 6.666_666_5, (1.0, 0.0), Some(("entity.wind_charge.throw", 0.5, (1.0 / 3.0, 0.5)))),
        "firework_rocket" => (0.5, 1.0, (0.500_01, 0.0), Some(("entity.firework_rocket.shoot", 1.0, (1.2, 1.2)))),
        _ => return None,
    };
    Some(Flight { power, off, from, sound })
}

/// Lets one of `stack` fly from `from` the way `dir` goes. False if it is nothing that flies.
pub fn launch(shared: &Shared, stack: &[u8], from: V3, dir: V3) -> bool {
    let one = Stack { count: 1, ..Stack::from_raw(stack) };
    let Some(name) = crate::drops::item_name(one.item) else { return false };
    let Some(how) = flight(name) else { return false };
    let vel = crate::arrows::scattered(shared, dir, how.power, how.off);
    match name {
        "arrow" | "spectral_arrow" | "tipped_arrow" => crate::arrows::send(shared, crate::arrows::Launch { pickup: crate::arrows::Pickup::Anyone, ..crate::arrows::Launch::of(one, from, vel) }),
        "splash_potion" | "lingering_potion" => shared.splashes.hurl(shared, (0, None), from, vel, one.to_raw()),
        "fire_charge" => shared.shots.shoot(shared, crate::shots::Kind::Small, from, vel, one.to_raw()),
        "wind_charge" => shared.shots.throw(shared, (uuid::Uuid::nil(), 0), from, vel),
        "firework_rocket" => shared.rockets.shoot(shared, from, vel, None, &one),
        _ => {
            let Some(kind) = crate::throwables::Kind::of_item(name) else { return false };
            shared.throws.hurl(shared, kind, 0, from, vel, one.to_raw());
        }
    }
    true
}
