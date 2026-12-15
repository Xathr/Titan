//! Sound ids by name, from the game's own list (`sounds.txt`, in id order).

use std::collections::HashMap;
use std::sync::OnceLock;

/// The id of a sound such as `block.chest.open`.
pub fn id(name: &str) -> Option<i32> {
    static IDS: OnceLock<HashMap<&'static str, i32>> = OnceLock::new();
    IDS.get_or_init(|| include_str!("../data/sounds.txt").lines().enumerate().map(|(i, n)| (n, i as i32)).collect()).get(name).copied()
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
