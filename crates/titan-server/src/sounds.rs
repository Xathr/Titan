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

/// The sounds of a block (the game's `block_sound_set`), those the server is the one to play.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Set {
    pub step: Option<i32>,
    pub place: Option<i32>,
    pub fall: Option<i32>,
    pub volume: f32,
    pub pitch: f32,
    /// Of wood, as a horse's hooves hear it.
    pub wooden: bool,
}

/// The game's sets with the packs' over them, by block.
fn read_sets(extras: &'static crate::extras::Extras) -> HashMap<&'static str, Set> {
    // (The game's own `sounds_wooden`, and what packs add to it.)
    const WOODEN: [&str; 5] = ["wood", "nether_wood", "stem", "cherry_wood", "bamboo_wood"];
    let theirs = extras.members("block_sound_set", "sounds_wooden");
    let mut all = HashMap::new();
    for line in include_str!("../data/block_sounds.txt").lines().filter(|l| !l.starts_with('#')) {
        let mut words = line.split(' ');
        let (Some(name), Some(volume), Some(pitch)) = (words.next(), words.next(), words.next()) else { continue };
        let mut one = || words.next().and_then(|w| if w.starts_with('.') { id(&format!("block.{name}{w}")) } else { id(w) });
        let number = |n: &str| n.parse().unwrap_or(1.0);
        let mut set = Set { step: one(), place: one(), fall: one(), volume: number(volume), pitch: number(pitch), wooden: WOODEN.contains(&name) || theirs.iter().any(|w| crate::script::bare(w) == name) };
        if let Some((_, theirs)) = extras.entries("block_sound_set").find(|(n, _)| *n == name) {
            let sound = |k: &str| theirs[k].as_str().or_else(|| theirs[k]["sound_id"].as_str()).and_then(|s| id(crate::script::bare(s)));
            let number = |k: &str| theirs[k].as_f64().map_or(1.0, |n| n as f32);
            set = Set { step: sound("step_sound"), place: sound("place_sound"), fall: sound("fall_sound"), volume: number("volume"), pitch: number("pitch"), ..set };
        }
        all.extend(words.map(|block| (block, set)));
    }
    all
}

/// The sounds a block makes, if it makes any.
pub fn of(block: &str) -> Option<&'static Set> {
    static ALL: OnceLock<HashMap<&'static str, Set>> = OnceLock::new();
    ALL.get_or_init(|| read_sets(crate::extras::get())).get(block)
}

/// Plays a sound for those near enough to hear it (sixteen blocks, further if it is loud),
/// but for the one whose own game makes it.
pub fn near(shared: &crate::state::Shared, sound: i32, source: i32, at: (f64, f64, f64), (volume, pitch): (f32, f32), but: Option<i32>) {
    let far = 16.0 * f64::from(volume.max(1.0));
    let mut made = None;
    for ear in shared.players.within(at, far).into_iter().filter(|e| Some(*e) != but) {
        let frame = made.get_or_insert_with(|| crate::players::frame(&titan_protocol::packets::play::Sound { sound, source, pos: at, volume, pitch }));
        shared.players.send_to(ear, frame.clone());
    }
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

    #[test]
    fn blocks_sound_as_their_sets_have_it_and_as_packs_do() {
        let named = |i: Option<i32>| i.and_then(super::name);
        let stone = super::of("stone").unwrap();
        assert_eq!((named(stone.step), named(stone.place), named(stone.fall), stone.wooden), (Some("block.stone.step"), Some("block.stone.place"), Some("block.stone.fall"), false));
        assert_eq!((super::of("iron_block").unwrap().pitch, named(super::of("dirt").unwrap().fall)), (1.0, Some("block.gravel.fall")));
        assert!(super::of("oak_planks").unwrap().wooden && super::of("air").is_none_or(|s| s.step == stone.step));
        let dir = std::env::temp_dir().join(format!("titan-sounds-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let at = dir.join("datapacks/quiet/data/minecraft/block_sound_set");
        std::fs::create_dir_all(&at).unwrap();
        std::fs::write(dir.join("datapacks/quiet/pack.mcmeta"), "{}").unwrap();
        std::fs::write(at.join("stone.json"), r#"{"step_sound":"minecraft:block.wool.step","volume":0.5,"pitch":2.0}"#).unwrap();
        let sets = super::read_sets(Box::leak(Box::new(crate::extras::Extras::read(&dir))));
        let _ = std::fs::remove_dir_all(&dir);
        let stone = sets["stone"];
        assert_eq!((named(stone.step), stone.place, stone.volume, stone.pitch), (Some("block.wool.step"), None, 0.5, 2.0));
    }
}
