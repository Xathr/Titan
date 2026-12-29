//! Beacons (`BeaconBlockEntity`, `BeaconMenu`): on a pyramid of the right blocks, with nothing
//! solid between it and the sky, one gives the players round it the powers chosen in its window.

use crate::effects::{Effect, id};
use crate::nbt::Tag;
use crate::state::Shared;

type Pos = (i32, i32, i32);

/// The powers each height of pyramid opens up (`BEACON_EFFECTS`).
const POWERS: [&[u8]; 4] = [&[id::SPEED, id::HASTE], &[id::RESISTANCE, id::JUMP_BOOST], &[id::STRENGTH], &[id::REGENERATION]];
const PRIMARY: &str = "primary_effect";
const SECONDARY: &str = "secondary_effect";

/// How high a pyramid a power needs: 0 for none, and more than there is for what is no power of a beacon's.
fn needs(power: Option<u8>) -> i32 {
    match power {
        None => 0,
        Some(p) => POWERS.iter().position(|tier| tier.contains(&p)).map_or(i32::MAX, |i| i as i32 + 1),
    }
}

/// Whether a beacon of so many levels may give these two (`validateEffects`).
pub fn valid(primary: Option<u8>, secondary: Option<u8>, levels: i32) -> bool {
    if secondary.is_some() && levels < 4 {
        return false;
    }
    let (first, second) = (needs(primary), needs(secondary));
    first <= levels && second <= levels && first < 4 && (second == 0 || second >= 4 || primary == secondary)
}

/// How many layers of pyramid lie under a beacon, at most four (`updateBase`).
fn base(shared: &Shared, at: Pos) -> i32 {
    let blocks = shared.world.blocks();
    let good = |x: i32, y: i32, z: i32| shared.world.block_at(x, y, z).is_some_and(|s| crate::script::packs::in_tag("block", "beacon_base_blocks", blocks.name_of(s)));
    let mut levels = 0;
    for step in 1..=4 {
        let y = at.1 - step;
        if y < shared.limits().0 || !(at.0 - step..=at.0 + step).all(|x| (at.2 - step..=at.2 + step).all(|z| good(x, y, z))) {
            break;
        }
        levels = step;
    }
    levels
}

/// Whether its beam gets out: only what lets light through, or bedrock, may be above it.
fn open_above(shared: &Shared, at: Pos) -> bool {
    let blocks = shared.world.blocks();
    let top = shared.world.top_block(at.0, at.2).map_or(at.1, |(y, _)| y);
    (at.1 + 1..=top).all(|y| shared.world.block_at(at.0, y, at.2).is_none_or(|s| blocks.dampening(s) < 15 || blocks.name_of(s) == "bedrock"))
}

/// The levels a beacon has: those of its pyramid, none if its beam is stopped.
pub fn levels(shared: &Shared, at: Pos) -> i32 {
    if open_above(shared, at) { base(shared, at) } else { 0 }
}

fn power(shared: &Shared, at: Pos, key: &str) -> Option<u8> {
    let name = shared.world.entities().label(at, key)?;
    crate::effects::effect_id(crate::script::bare(name.as_str()?)).filter(|p| needs(Some(*p)) <= 4)
}

/// The two powers a beacon was given.
pub fn chosen(shared: &Shared, at: Pos) -> (Option<u8>, Option<u8>) {
    (power(shared, at, PRIMARY), power(shared, at, SECONDARY))
}

/// Gives a beacon its powers, as the game keeps them.
pub fn choose(shared: &Shared, at: Pos, primary: Option<u8>, secondary: Option<u8>) {
    let named = |p: Option<u8>| p.and_then(crate::effects::effect_name).map(|n| Tag::String(format!("minecraft:{n}")));
    let kept = shared.world.entities();
    kept.set_label(at, PRIMARY, named(primary));
    kept.set_label(at, SECONDARY, named(secondary));
}

/// Every four seconds: each beacon that stands on its pyramid under open sky gives its powers
/// to the players round it (`applyEffects`).
pub fn tick(shared: &Shared) {
    let blocks = shared.world.blocks();
    let lit: Vec<Pos> = shared.world.entities().labelled(PRIMARY);
    if lit.is_empty() {
        return;
    }
    let players = shared.players.targets_all();
    for at in lit {
        // (One in land nobody is near does nothing, and is not brought into memory for it.)
        if !shared.world.is_resident(at.0 >> 4, at.2 >> 4) || shared.world.block_at_resident(at.0, at.1, at.2).is_none_or(|s| blocks.name_of(s) != "beacon") {
            continue;
        }
        let (Some(primary), secondary) = chosen(shared, at) else { continue };
        let levels = levels(shared, at);
        if levels == 0 {
            continue;
        }
        let reach = f64::from(levels * 10 + 10);
        let ticks = (9 + levels * 2) * 20;
        let both = levels >= 4 && secondary == Some(primary);
        let (x, y, z) = (f64::from(at.0), f64::from(at.1), f64::from(at.2));
        for p in &players {
            let (px, py, pz) = p.1;
            // (As far out as it reaches, and all the way up.)
            if px < x - reach || px > x + 1.0 + reach || pz < z - reach || pz > z + 1.0 + reach || py < y - reach {
                continue;
            }
            // (Close by a working one, they have built it.)
            if (px - x).abs() <= 10.0 && (pz - z).abs() <= 10.0 && (py - y).abs() <= 10.0 {
                crate::advancements::award(shared, p.0, "construct_beacon", &crate::advancements::Event { amount: Some(f64::from(levels)), ..Default::default() });
            }
            shared.players.give_effect(p.0, Effect { id: primary, amplifier: u8::from(both), ticks, how: Effect::AMBIENT });
            if let Some(second) = secondary.filter(|s| levels >= 4 && *s != primary) {
                shared.players.give_effect(p.0, Effect { id: second, amplifier: 0, ticks, how: Effect::AMBIENT });
            }
        }
        crate::sounds::play(shared, "block.beacon.ambient", titan_protocol::packets::play::sound_source::BLOCKS, (x + 0.5, y + 0.5, z + 0.5), 1.0, 1.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::script::tests::{flat, player, say};

    #[test]
    fn a_pyramid_under_open_sky_gives_its_powers() {
        let shared = flat(None);
        let at = (20, -56, 20);
        say(&shared, "fill 16 -60 16 24 -60 24 iron_block").unwrap();
        say(&shared, "fill 17 -59 17 23 -59 23 gold_block").unwrap();
        say(&shared, "fill 18 -58 18 22 -58 22 emerald_block").unwrap();
        say(&shared, "fill 19 -57 19 21 -57 21 diamond_block").unwrap();
        say(&shared, "setblock 20 -56 20 beacon").unwrap();
        assert_eq!(levels(&shared, at), 4);
        // One block of the lowest layer gone leaves three; a stone over it shuts it off.
        say(&shared, "setblock 16 -60 16 stone").unwrap();
        assert_eq!(levels(&shared, at), 3);
        say(&shared, "setblock 20 -50 20 stone").unwrap();
        assert_eq!(levels(&shared, at), 0);
        say(&shared, "setblock 20 -50 20 glass").unwrap();
        say(&shared, "setblock 16 -60 16 netherite_block").unwrap();
        assert_eq!(levels(&shared, at), 4);

        // What a pyramid of each height may give.
        assert!(valid(Some(id::SPEED), None, 1) && !valid(Some(id::RESISTANCE), None, 1) && valid(Some(id::STRENGTH), None, 3));
        assert!(!valid(Some(id::SPEED), Some(id::REGENERATION), 3) && valid(Some(id::SPEED), Some(id::REGENERATION), 4));
        assert!(valid(Some(id::HASTE), Some(id::HASTE), 4) && !valid(Some(id::HASTE), Some(id::SPEED), 4));
        assert!(!valid(Some(id::REGENERATION), None, 4) && !valid(Some(id::POISON), None, 4) && valid(None, None, 0));

        let near = player(&shared, "Near", (30.5, -60.0, 20.5));
        let far = player(&shared, "Far", (90.5, -60.0, 20.5));
        let has = |who, effect: u8| shared.players.effects_waiting(who).iter().rev().find(|e| e.id == effect).map(|e| (e.amplifier, e.ticks));
        tick(&shared);
        assert_eq!(has(near, id::HASTE), None, "nothing chosen yet");
        choose(&shared, at, Some(id::HASTE), Some(id::HASTE));
        assert_eq!(chosen(&shared, at), (Some(id::HASTE), Some(id::HASTE)));
        tick(&shared);
        assert_eq!(has(near, id::HASTE), Some((1, 340)), "the same twice is one level stronger");
        assert_eq!(has(far, id::HASTE), None, "fifty blocks is as far as it reaches");
        choose(&shared, at, Some(id::SPEED), Some(id::REGENERATION));
        tick(&shared);
        assert_eq!((has(near, id::SPEED), has(near, id::REGENERATION)), (Some((0, 340)), Some((0, 340))));
        // It is kept as the game keeps it.
        assert_eq!(shared.world.entities().label(at, PRIMARY), Some(Tag::String("minecraft:speed".to_owned())));
    }
}
