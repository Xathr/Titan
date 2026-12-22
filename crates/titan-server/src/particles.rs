//! Particles: the ones the server sends (sparks of a critical hit, the
//! hearts of a hit's damage, the smoke of a spawner...) and the `/particle`
//! command, which can show any of the game's particles.
//!
//! Most particles the client makes on its own from what it is told: torches,
//! fire, portals and spawners smoke and flicker because of the blocks, and a
//! block breaking crumbles from its world event.

use titan_protocol::WriteExt;
use titan_protocol::packets::play::LevelParticles;

use crate::players::frame;
use crate::state::Shared;

/// Every particle type, by its id in the `minecraft:particle_type` registry.
pub const NAMES: [&str; 128] = [
    "angry_villager", "block", "block_marker", "bubble", "sulfur_bubbles", "noxious_gas",
    "noxious_gas_cloud", "geyser", "geyser_base", "geyser_poof", "geyser_plume", "cloud",
    "copper_fire_flame", "crit", "damage_indicator", "dragon_breath", "dripping_lava",
    "falling_lava", "landing_lava", "dripping_water", "falling_water", "dust",
    "dust_color_transition", "effect", "elder_guardian", "enchanted_hit", "enchant", "end_rod",
    "entity_effect", "explosion_emitter", "explosion", "freezing", "gust", "small_gust",
    "gust_emitter_large", "gust_emitter_small", "sonic_boom", "falling_dust", "firework", "fishing",
    "flame", "infested", "cherry_leaves", "pale_oak_leaves", "red_poplar_leaves",
    "orange_poplar_leaves", "yellow_poplar_leaves", "tinted_leaves", "sculk_soul", "sculk_charge",
    "sculk_charge_pop", "soul_fire_flame", "soul", "flash", "happy_villager", "composter", "heart",
    "instant_effect", "item", "vibration", "trail", "pause_mob_growth", "reset_mob_growth",
    "item_slime", "item_cobweb", "large_smoke", "lava", "mycelium", "note", "poof", "portal",
    "rain", "smoke", "white_smoke", "sneeze", "spit", "squid_ink", "sweep_attack",
    "totem_of_undying", "underwater", "splash", "witch", "bubble_pop", "current_down",
    "bubble_column_up", "nautilus", "dolphin", "campfire_cosy_smoke", "campfire_signal_smoke",
    "dripping_honey", "falling_honey", "landing_honey", "falling_nectar", "falling_spore_blossom",
    "ash", "crimson_spore", "warped_spore", "spore_blossom_air", "dripping_obsidian_tear",
    "falling_obsidian_tear", "landing_obsidian_tear", "reverse_portal", "white_ash", "small_flame",
    "snowflake", "dripping_dripstone_lava", "falling_dripstone_lava", "dripping_dripstone_water",
    "falling_dripstone_water", "glow_squid_ink", "glow", "wax_on", "wax_off", "electric_spark",
    "scrape", "shriek", "egg_crack", "dust_plume", "trial_spawner_detection",
    "trial_spawner_detection_ominous", "vault_connection", "dust_pillar", "ominous_spawning",
    "raid_omen", "trial_omen", "block_crumble", "firefly", "sulfur_cube_goo",
];

/// The id of a particle type.
pub fn id(name: &str) -> Option<i32> {
    let name = name.strip_prefix("minecraft:").unwrap_or(name);
    NAMES.iter().position(|n| *n == name).map(|i| i as i32)
}

/// Whether a particle is told by its id alone.
pub fn plain(name: &str) -> bool {
    id(name).is_some() && !matches!(name, "block" | "block_marker" | "falling_dust" | "dust_pillar" | "block_crumble" | "dust" | "dust_color_transition" | "entity_effect" | "tinted_leaves" | "flash" | "effect" | "instant_effect" | "dragon_breath" | "sculk_charge" | "shriek" | "item" | "vibration" | "trail" | "geyser" | "geyser_base" | "geyser_poof" | "geyser_plume" | "current_down" | "bubble_column_up")
}

/// What a particle carries after its id, made from the words after its name
/// in `/particle` (or sensible defaults). `None` for the few types whose
/// details cannot be given that way (vibrations, trails and the like).
pub fn options(shared: &Shared, name: &str, words: &[&str]) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    let colour = |w: Option<&&str>| w.and_then(|w| i64::from_str_radix(w.trim_start_matches('#'), 16).ok()).map_or(0xFF_FF_FF_FF_u32 as i32, |c| (c as u32 | 0xFF00_0000) as i32);
    let float = |w: Option<&&str>, or: f32| w.and_then(|w| w.parse().ok()).unwrap_or(or);
    match name {
        "block" | "block_marker" | "falling_dust" | "dust_pillar" | "block_crumble" => {
            let state = words.first().and_then(|w| shared.world.blocks().parse_state(w.strip_prefix("minecraft:").unwrap_or(w)).ok()).or_else(|| shared.world.blocks().state_of("stone"))?;
            out.write_varint(i32::from(state));
        }
        "dust" => {
            out.write_i32(colour(words.first()) & 0xFF_FFFF);
            out.write_f32(float(words.get(1), 1.0).clamp(0.01, 4.0));
        }
        "dust_color_transition" => {
            out.write_i32(colour(words.first()) & 0xFF_FFFF);
            out.write_i32(colour(words.get(1)) & 0xFF_FFFF);
            out.write_f32(float(words.get(2), 1.0).clamp(0.01, 4.0));
        }
        "entity_effect" | "tinted_leaves" | "flash" => out.write_i32(colour(words.first())),
        "effect" | "instant_effect" => {
            out.write_i32(colour(words.first()));
            out.write_f32(float(words.get(1), 1.0));
        }
        "dragon_breath" => out.write_f32(float(words.first(), 1.0)),
        "sculk_charge" => out.write_f32(float(words.first(), 0.0)),
        "shriek" => out.write_varint(words.first().and_then(|w| w.parse().ok()).unwrap_or(0)),
        "item" => {
            let item = words.first().and_then(|w| crate::drops::item_named(w.strip_prefix("minecraft:").unwrap_or(w))).or_else(|| crate::drops::item_named("stone"))?;
            out.extend_from_slice(&crate::drops::stack_of(item, 1));
        }
        "vibration" | "trail" | "geyser" | "geyser_base" | "geyser_poof" | "geyser_plume" | "current_down" | "bubble_column_up" => return None,
        _ => {}
    }
    Some(out)
}

/// Shows `count` particles of a plain kind round `pos` to the players near it.
pub fn show(shared: &Shared, name: &str, pos: (f64, f64, f64), spread: (f32, f32, f32), speed: f32, count: i32) {
    let Some(particle) = id(name) else { return };
    show_with(shared, particle, Vec::new(), pos, spread, speed, count);
}

pub fn show_with(shared: &Shared, particle: i32, options: Vec<u8>, pos: (f64, f64, f64), spread: (f32, f32, f32), speed: f32, count: i32) {
    let packet = LevelParticles { particle, options, pos, spread, speed, count, important: false };
    shared.players.broadcast_near(frame(&packet), pos.0.floor() as i32, pos.2.floor() as i32);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn particle_names_are_the_registry_in_order() {
        assert_eq!(NAMES.len(), 128);
        assert_eq!(id("angry_villager"), Some(0));
        assert_eq!(id("minecraft:crit"), Some(13));
        assert_eq!(id("damage_indicator"), Some(14));
        assert_eq!(id("heart"), Some(56));
        assert_eq!(id("sulfur_cube_goo"), Some(127));
        assert_eq!(id("nope"), None);
    }
}
