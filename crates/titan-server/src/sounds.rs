//! Sound ids by name, from the game's own list (`sounds.txt`, in id order).

use std::collections::HashMap;
use std::sync::OnceLock;

/// The id of a sound such as `block.chest.open`.
pub fn id(name: &str) -> Option<i32> {
    static IDS: OnceLock<HashMap<&'static str, i32>> = OnceLock::new();
    IDS.get_or_init(|| include_str!("../data/sounds.txt").lines().enumerate().map(|(i, n)| (n, i as i32)).collect()).get(name).copied()
}

/// Every sound's name.
pub fn names() -> impl Iterator<Item = &'static str> {
    include_str!("../data/sounds.txt").lines()
}

/// The name of a sound, by its number.
pub fn name(id: i32) -> Option<&'static str> {
    static NAMES: OnceLock<Vec<&'static str>> = OnceLock::new();
    NAMES.get_or_init(|| include_str!("../data/sounds.txt").lines().collect()).get(usize::try_from(id).ok()?).copied()
}

/// Plays a sound at a spot, for the players near it.
pub fn play(shared: &crate::state::Shared, name: &str, source: i32, at: (f64, f64, f64), volume: f32, pitch: f32) {
    if let Some(sound) = id(name) {
        shared.players.broadcast_near(crate::players::frame(&titan_protocol::packets::play::Sound { sound, source, pos: at, volume, pitch }), at.0.floor() as i32, at.2.floor() as i32);
    }
}

/// The sound a block makes when something lands on it hard (its sound set's
/// fall sound, from `data/block_fall_sounds.txt`); empty for blocks with none.
pub fn fall_of(block: &str) -> &'static str {
    static TABLE: std::sync::OnceLock<std::collections::HashMap<&'static str, &'static str>> = std::sync::OnceLock::new();
    let table = TABLE.get_or_init(|| {
        include_str!("../data/block_fall_sounds.txt").lines().filter(|l| !l.starts_with('#')).filter_map(|l| l.split_once(' ')).map(|(block, sound)| (block, if sound == "-" { "" } else { sound })).collect()
    });
    table.get(block).copied().unwrap_or("block.stone.fall")
}

#[cfg(test)]
mod tests {
    #[test]
    fn sound_ids_match_the_games_registry() {
        assert_eq!(super::id("block.chest.open"), Some(248));
        assert_eq!(super::id("entity.pig.ambient"), Some(893));
        assert_eq!(super::id("entity.player.burp"), Some(935));
        assert_eq!(super::id("no.such.sound"), None);
    }
}
