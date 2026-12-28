//! What the world is like at this hour (the game's environment attributes, as its timelines
//! set them): whether monsters burn, bees keep to their hives, the creaking wakes and
//! eyeblossoms open, how likely a turtle egg is to hatch and a cat to bring a gift, what
//! villagers are about, whether patrols set out yet, and how the moon favours slimes.
//!
//! The game keeps these in timelines: for each, a clock, how long before it comes round
//! again, and for each attribute the values it takes at set ticks. The game's own four are
//! built in; a data pack's timeline of the same name takes its place, and others are added.

use std::sync::{Arc, OnceLock, RwLock};

use serde_json::Value;

use crate::state::Shared;

/// The game's own timelines, with the tracks a server goes by (those only the game's screen
/// uses, the colours of the sky and the like, each game works out for itself).
const GAME: &str = r#"{
"minecraft:day": {"clock": "minecraft:overworld", "period_ticks": 24000, "tracks": {
  "minecraft:gameplay/bees_stay_in_hive": {"keyframes": [{"ticks": 12542, "value": true}, {"ticks": 23460, "value": false}], "modifier": "or"},
  "minecraft:gameplay/cat_waking_up_gift_chance": {"ease": "constant", "keyframes": [{"ticks": 362, "value": 0.0}, {"ticks": 23667, "value": 0.7}], "modifier": "maximum"},
  "minecraft:gameplay/creaking_active": {"keyframes": [{"ticks": 12600, "value": true}, {"ticks": 23401, "value": false}], "modifier": "or"},
  "minecraft:gameplay/eyeblossom_open": {"keyframes": [{"ticks": 12600, "value": true}, {"ticks": 23401, "value": false}]},
  "minecraft:gameplay/monsters_burn": {"keyframes": [{"ticks": 12542, "value": false}, {"ticks": 23460, "value": true}], "modifier": "or"},
  "minecraft:gameplay/turtle_egg_hatch_chance": {"ease": "constant", "keyframes": [{"ticks": 21062, "value": 1.0}, {"ticks": 21905, "value": 0.002}], "modifier": "maximum"}}},
"minecraft:early_game": {"clock": "minecraft:overworld", "tracks": {
  "minecraft:gameplay/can_pillager_patrol_spawn": {"keyframes": [{"ticks": 0, "value": false}, {"ticks": 120000, "value": true}], "modifier": "and"}}},
"minecraft:moon": {"clock": "minecraft:overworld", "period_ticks": 192000, "tracks": {
  "minecraft:gameplay/surface_slime_spawn_chance": {"ease": "constant", "keyframes": [{"ticks": 0, "value": 0.5}, {"ticks": 24000, "value": 0.375}, {"ticks": 48000, "value": 0.25}, {"ticks": 72000, "value": 0.125}, {"ticks": 96000, "value": 0.0}, {"ticks": 120000, "value": 0.125}, {"ticks": 144000, "value": 0.25}, {"ticks": 168000, "value": 0.375}], "modifier": "maximum"}}},
"minecraft:villager_schedule": {"clock": "minecraft:overworld", "period_ticks": 24000, "tracks": {
  "minecraft:gameplay/baby_villager_activity": {"keyframes": [{"ticks": 10, "value": "minecraft:idle"}, {"ticks": 3000, "value": "minecraft:play"}, {"ticks": 6000, "value": "minecraft:idle"}, {"ticks": 10000, "value": "minecraft:play"}, {"ticks": 12000, "value": "minecraft:rest"}]},
  "minecraft:gameplay/villager_activity": {"keyframes": [{"ticks": 10, "value": "minecraft:idle"}, {"ticks": 2000, "value": "minecraft:work"}, {"ticks": 9000, "value": "minecraft:meet"}, {"ticks": 11000, "value": "minecraft:idle"}, {"ticks": 12000, "value": "minecraft:rest"}]}}}
}"#;

/// The timelines each dimension goes by (the game's `in_overworld`, `in_nether` and `in_end` tags).
fn in_dimension(dim: u8, timeline: &str) -> bool {
    timeline == "minecraft:villager_schedule" || dim == 0 || !matches!(timeline, "minecraft:day" | "minecraft:moon" | "minecraft:early_game") && dim > 2
}

/// One attribute's course along a timeline.
struct Track {
    keys: Vec<(i64, Value)>,
    /// Whether it holds each value until the next (else numbers are drawn out between them).
    steps: bool,
    modifier: String,
}

struct Timeline {
    name: String,
    clock: usize,
    period: Option<i64>,
    tracks: Vec<(String, Track)>,
}

fn read(name: &str, json: &Value) -> Option<Timeline> {
    let clock = crate::clock::named(json["clock"].as_str().unwrap_or("minecraft:overworld"))?;
    let tracks = json["tracks"].as_object().into_iter().flatten().filter_map(|(attribute, track)| {
        let mut keys: Vec<(i64, Value)> = track["keyframes"].as_array()?.iter().filter_map(|k| Some((k["ticks"].as_i64()?, k["value"].clone()))).collect();
        keys.sort_by_key(|k| k.0);
        let steps = track["ease"].as_str().is_some_and(|e| e.trim_start_matches("minecraft:") == "constant") || keys.iter().any(|k| !k.1.is_number());
        Some((full(attribute), Track { keys, steps, modifier: track["modifier"].as_str().unwrap_or("override").trim_start_matches("minecraft:").to_owned() }))
    });
    Some(Timeline { name: full(name), clock, period: json["period_ticks"].as_i64().filter(|p| *p > 0), tracks: tracks.collect() })
}

fn full(name: &str) -> String {
    if name.contains(':') { name.to_owned() } else { format!("minecraft:{name}") }
}

impl Track {
    /// What it comes to at a tick of its timeline (which comes round every `period`, if it does).
    fn at(&self, tick: i64, period: Option<i64>) -> Option<Value> {
        let (first, last) = (self.keys.first()?, self.keys.last()?);
        let before = self.keys.iter().rev().find(|k| k.0 <= tick);
        let after = self.keys.iter().find(|k| k.0 > tick);
        // The keyframes either side of now: round the turn of the timeline, where it has one.
        let (from, to, span, gone) = match (before, after, period) {
            (Some(a), Some(b), _) => (a, b, b.0 - a.0, tick - a.0),
            (Some(a), None, Some(period)) => (a, first, first.0 + period - a.0, tick - a.0),
            (None, Some(b), Some(period)) => (last, b, b.0 + period - last.0, tick + period - last.0),
            (Some(a), None, None) => return Some(a.1.clone()),
            (None, Some(b), None) => return Some(b.1.clone()),
            (None, None, _) => return None,
        };
        match (from.1.as_f64(), to.1.as_f64()) {
            (Some(a), Some(b)) if !self.steps && span > 0 => Some(Value::from(a + (b - a) * gone as f64 / span as f64)),
            _ => Some(from.1.clone()),
        }
    }
}

/// A set of packs, and the timelines worked out for it.
type Worked = (Arc<crate::script::packs::Packs>, Arc<Vec<Timeline>>);

/// The timelines in force: the game's, with those of the data packs in use over and beside them.
fn timelines(shared: &Shared) -> Arc<Vec<Timeline>> {
    static GAMES: OnceLock<Vec<(String, Value)>> = OnceLock::new();
    // (Worked out once for each set of packs, which is held on to here so that it is known again.)
    static NOW: RwLock<Option<Worked>> = RwLock::new(None);
    let packs = shared.script.packs();
    if let Some((_, kept)) = NOW.read().unwrap_or_else(|e| e.into_inner()).as_ref().filter(|(of, _)| Arc::ptr_eq(of, &packs)) {
        return kept.clone();
    }
    let game = GAMES.get_or_init(|| serde_json::from_str::<Value>(GAME).ok().and_then(|v| v.as_object().cloned()).into_iter().flatten().collect());
    let theirs: Vec<(String, &Value)> = packs.others.iter().filter(|(kind, ..)| kind == "timeline").map(|(_, name, json)| (full(name), json)).collect();
    let mut all: Vec<Timeline> = game.iter().filter(|(name, _)| !theirs.iter().any(|(n, _)| n == name)).filter_map(|(name, json)| read(name, json)).collect();
    all.extend(theirs.iter().filter_map(|(name, json)| read(name, json)));
    let all = Arc::new(all);
    *NOW.write().unwrap_or_else(|e| e.into_inner()) = Some((packs.clone(), all.clone()));
    all
}

/// What an attribute is here and now, starting from `base` (what it is with no timeline
/// touching it): each timeline that has a track for it changes it its own way.
fn value(shared: &Shared, attribute: &str, base: Value) -> Value {
    let attribute = full(attribute);
    let mut now = base;
    for timeline in timelines(shared).iter().filter(|t| in_dimension(shared.dim, &t.name)) {
        let Some((_, track)) = timeline.tracks.iter().find(|(name, _)| *name == attribute) else { continue };
        let total = shared.clock_total(timeline.clock);
        let Some(theirs) = track.at(timeline.period.map_or(total, |p| total.rem_euclid(p)), timeline.period) else { continue };
        now = match (track.modifier.as_str(), &now, &theirs) {
            ("or", Value::Bool(a), Value::Bool(b)) => Value::Bool(*a || *b),
            ("and", Value::Bool(a), Value::Bool(b)) => Value::Bool(*a && *b),
            ("nand", Value::Bool(a), Value::Bool(b)) => Value::Bool(!(*a && *b)),
            ("nor", Value::Bool(a), Value::Bool(b)) => Value::Bool(!(*a || *b)),
            ("xor", Value::Bool(a), Value::Bool(b)) => Value::Bool(*a != *b),
            (how, a, b) if a.is_number() && b.is_number() => {
                let (a, b) = (a.as_f64().unwrap_or(0.0), b.as_f64().unwrap_or(0.0));
                Value::from(match how {
                    "add" => a + b,
                    "subtract" => a - b,
                    "multiply" => a * b,
                    "minimum" => a.min(b),
                    "maximum" => a.max(b),
                    _ => b,
                })
            }
            _ => theirs,
        };
    }
    now
}

/// A yes-or-no attribute (`gameplay/monsters_burn`), `base` being what it is with no timeline.
pub fn flag(shared: &Shared, attribute: &str, base: bool) -> bool {
    value(shared, attribute, Value::Bool(base)).as_bool().unwrap_or(base)
}

/// A number (`gameplay/turtle_egg_hatch_chance`).
pub fn number(shared: &Shared, attribute: &str, base: f64) -> f64 {
    value(shared, attribute, Value::from(base)).as_f64().unwrap_or(base)
}

/// A name (`gameplay/villager_activity`), without its `minecraft:`.
pub fn word(shared: &Shared, attribute: &str, base: &str) -> String {
    value(shared, attribute, Value::from(base)).as_str().unwrap_or(base).trim_start_matches("minecraft:").to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_hours_are_as_the_games_timelines_have_them() {
        let shared = crate::script::tests::flat(None);
        let at = |time: i64| shared.set_clock_total(crate::clock::OVERWORLD, time);
        // Monsters burn by day and bees keep in by night, to the tick the game turns them.
        for (time, burn, bees) in [(12_541, true, false), (12_542, false, true), (23_459, false, true), (23_460, true, false), (100, true, false)] {
            at(time);
            assert_eq!((flag(&shared, "gameplay/monsters_burn", false), flag(&shared, "gameplay/bees_stay_in_hive", false)), (burn, bees), "at {time}");
        }
        at(12_600);
        assert!(flag(&shared, "gameplay/creaking_active", false) && flag(&shared, "gameplay/eyeblossom_open", false));
        at(23_401);
        assert!(!flag(&shared, "gameplay/creaking_active", false));
        // Held from one keyframe to the next, round the turn of the day.
        for (time, hatch, gift) in [(21_061, 0.002, 0.0), (21_062, 1.0, 0.0), (21_905, 0.002, 0.0), (23_667, 0.002, 0.7), (100, 0.002, 0.7), (362, 0.002, 0.0)] {
            at(time);
            assert_eq!((number(&shared, "gameplay/turtle_egg_hatch_chance", 0.0), number(&shared, "gameplay/cat_waking_up_gift_chance", 0.0)), (hatch, gift), "at {time}");
        }
        // What villagers are about, grown and small.
        for (time, grown, small) in [(5, "rest", "rest"), (10, "idle", "idle"), (2000, "work", "idle"), (3000, "work", "play"), (9000, "meet", "idle"), (11_500, "idle", "play"), (12_000, "rest", "rest"), (24_000 + 2500, "work", "idle")] {
            at(time);
            assert_eq!((word(&shared, "gameplay/villager_activity", "idle"), word(&shared, "gameplay/baby_villager_activity", "idle")), (grown.to_owned(), small.to_owned()), "at {time}");
        }
        // No patrols for the first five days; the moon comes round every eight.
        at(119_999);
        assert!(!flag(&shared, "gameplay/can_pillager_patrol_spawn", true));
        at(120_000);
        assert!(flag(&shared, "gameplay/can_pillager_patrol_spawn", true));
        for (day, chance) in [(0, 0.5), (1, 0.375), (4, 0.0), (7, 0.375), (8, 0.5), (12, 0.0)] {
            at(day * 24_000 + 500);
            assert_eq!(number(&shared, "gameplay/surface_slime_spawn_chance", 0.0), chance, "day {day}");
        }
        // An attribute no timeline touches is what it was.
        assert!(flag(&shared, "gameplay/nothing_of_the_kind", true));
        assert_eq!(number(&shared, "gameplay/nothing_of_the_kind", 4.0), 4.0);
    }

    #[test]
    fn a_data_packs_timelines_are_gone_by() {
        let dir = std::env::temp_dir().join(format!("titan-timelines-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let write = |path: &str, text: &str| {
            let at = dir.join("datapacks/hours").join(path);
            std::fs::create_dir_all(at.parent().unwrap()).unwrap();
            std::fs::write(at, text).unwrap();
        };
        write("pack.mcmeta", "{}");
        // The game's `day` written over: monsters never burn, and bees keep in only for an hour at noon.
        write("data/minecraft/timeline/day.json", r#"{"clock":"minecraft:overworld","period_ticks":24000,"tracks":{"minecraft:gameplay/bees_stay_in_hive":{"keyframes":[{"ticks":6000,"value":true},{"ticks":7000,"value":false}],"modifier":"or"}}}"#);
        // And one of the pack's own, beside the game's: villagers work all day long.
        write("data/hours/timeline/shift.json", r#"{"clock":"minecraft:overworld","period_ticks":24000,"tracks":{"minecraft:gameplay/villager_activity":{"keyframes":[{"ticks":0,"value":"minecraft:work"}]}}}"#);
        let shared = crate::script::tests::flat(Some(&dir));
        let at = |time: i64| shared.set_clock_total(crate::clock::OVERWORLD, time);
        at(6500);
        assert!(flag(&shared, "gameplay/bees_stay_in_hive", false) && !flag(&shared, "gameplay/monsters_burn", false));
        at(18_000);
        assert!(!flag(&shared, "gameplay/bees_stay_in_hive", false) && !flag(&shared, "gameplay/monsters_burn", false));
        // (The game's other timelines stand: the moon still comes round.)
        assert_eq!(number(&shared, "gameplay/surface_slime_spawn_chance", 0.0), 0.5);
        assert_eq!(word(&shared, "gameplay/villager_activity", "idle"), "work");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn numbers_are_drawn_out_between_keyframes_unless_held() {
        let track = |steps: bool| Track { keys: vec![(100, Value::from(0.0)), (200, Value::from(10.0))], steps, modifier: "override".to_owned() };
        assert_eq!(track(false).at(150, Some(1000)), Some(Value::from(5.0)));
        assert_eq!(track(true).at(150, Some(1000)), Some(Value::from(0.0)));
        // Round the turn: from the last keyframe back to the first.
        assert_eq!(track(false).at(650, Some(1000)), Some(Value::from(5.0)));
        assert_eq!(track(false).at(50, Some(1000)), Some(Value::from(10.0 - 10.0 * 850.0 / 900.0)));
        // With no turn, the ends hold.
        assert_eq!((track(false).at(50, None), track(false).at(900, None)), (Some(Value::from(0.0)), Some(Value::from(10.0))));
    }
}
