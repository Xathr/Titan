//! How long blocks take to mine, by the game's own rules: a block's hardness,
//! whether it needs the right tool, and the speed of the tool in hand.
//! The data (`mining.txt`) comes from the game: block hardness and each tool's
//! rules.

use std::collections::{HashMap, HashSet};
use std::sync::OnceLock;

use crate::menu::Stack;
use crate::script::snbt::{entries, number};

struct Rule {
    /// A block tag (`#name` without the hash is stored in `tag`) or a list of block names.
    tag: Option<&'static str>,
    names: Vec<&'static str>,
    speed: Option<f32>,
    correct: Option<bool>,
}

struct Data {
    /// Block name to hardness and whether it needs the right tool to drop anything.
    blocks: HashMap<&'static str, (f32, bool)>,
    /// Block name to how well it stands up to explosions.
    blast: HashMap<&'static str, f32>,
    tools: HashMap<&'static str, Vec<Rule>>,
    tags: HashMap<&'static str, HashSet<&'static str>>,
}

fn data() -> &'static Data {
    static DATA: OnceLock<Data> = OnceLock::new();
    DATA.get_or_init(|| {
        let (mut blocks, mut tools, mut tags) = (HashMap::new(), HashMap::new(), HashMap::new());
        let mut blast = HashMap::new();
        for line in include_str!("../data/mining.txt").lines() {
            let p: Vec<&'static str> = line.splitn(3, ' ').collect();
            match p.as_slice() {
                ["b", name, rest] => {
                    let mut it = rest.split(' ');
                    if let (Some(h), Some(r)) = (it.next().and_then(|h| h.parse().ok()), it.next()) {
                        blocks.insert(*name, (h, r == "1"));
                        if let Some(resistance) = it.next().and_then(|v| v.parse().ok()) {
                            blast.insert(*name, resistance);
                        }
                    }
                }
                ["t", item, rules] => {
                    let parsed = rules
                        .split(';')
                        .filter_map(|r| {
                            let mut f = r.rsplitn(3, ':');
                            let (correct, speed, target) = (f.next()?, f.next()?, f.next()?);
                            let (tag, names) = match target.strip_prefix('#') {
                                Some(t) => (Some(t), Vec::new()),
                                None => (None, target.split(',').collect()),
                            };
                            Some(Rule { tag, names, speed: speed.parse().ok(), correct: match correct { "1" => Some(true), "0" => Some(false), _ => None } })
                        })
                        .collect();
                    tools.insert(*item, parsed);
                }
                ["T", tag, names] => {
                    tags.insert(*tag, names.split(',').filter(|n| !n.is_empty()).collect());
                }
                _ => {}
            }
        }
        Data { blocks, tools, tags, blast }
    })
}

fn matches(rule: &Rule, block: &str) -> bool {
    match rule.tag {
        Some(tag) => data().tags.get(tag).is_some_and(|set| set.contains(block)),
        None => rule.names.contains(&block),
    }
}

/// How well a block stands up to explosions (stone 6, obsidian 1200).
pub fn blast_resistance(block: &str) -> f32 {
    data().blast.get(block).copied().unwrap_or(0.0)
}

/// Whether a block can be mined at all in survival.
pub fn breakable(block: &str) -> bool {
    data().blocks.get(block).is_none_or(|(hardness, _)| *hardness >= 0.0)
}

/// Whether breaking `block` with `tool` drops anything: blocks that need the
/// right tool (stone, ores) drop nothing without it.
pub fn can_harvest(block: &str, tool: &Stack) -> bool {
    let Some(&(_, needs_tool)) = data().blocks.get(block) else { return true };
    !needs_tool || suits(block, tool).1
}

/// Whether a block takes any time at all to break (and so wears the tool).
pub fn takes_time(block: &str) -> bool {
    data().blocks.get(block).is_some_and(|(hardness, _)| *hardness != 0.0)
}

/// How fast a tool digs a block (1 as a bare hand), and whether it is right for it.
pub fn suits(block: &str, tool: &Stack) -> (f32, bool) {
    if tool.is_empty() {
        return (1.0, false);
    }
    // A stack may have rules of its own.
    if let Some(own) = crate::components::own(&tool.data, "tool") {
        let Some(own) = own else { return (1.0, false) };
        let rules: Vec<_> = own.get("rules").map(entries).unwrap_or_default().into_iter().filter(|r| r.get("blocks").is_some_and(|set| crate::uses::among(set, "block", block))).collect();
        let first = |key: &str| rules.iter().find_map(|r| number(r.get(key)?));
        let usual = own.get("default_mining_speed").and_then(number).unwrap_or(1.0);
        return (first("speed").unwrap_or(usual) as f32, first("correct_for_drops").is_some_and(|c| c != 0.0));
    }
    let Some(rules) = crate::drops::item_name(tool.item).and_then(|t| data().tools.get(t)) else { return (1.0, false) };
    let speed = rules.iter().find(|r| r.speed.is_some() && matches(r, block)).and_then(|r| r.speed).unwrap_or(1.0);
    (speed, rules.iter().find(|r| r.correct.is_some() && matches(r, block)).and_then(|r| r.correct).unwrap_or(false))
}

/// How many ticks mining `block` takes with `tool` (an item name, or `None` for bare hands).
#[cfg(test)]
pub fn break_ticks(block: &str, tool: Option<&str>) -> u32 {
    ticks(progress(block, &held(tool), 0.0, 1.0))
}

#[cfg(test)]
fn held(tool: Option<&str>) -> Stack {
    tool.and_then(crate::drops::item_named).map_or(Stack::EMPTY, |i| Stack::new(i, 1))
}

/// How many ticks of digging that is.
pub fn ticks(progress: f32) -> u32 {
    if progress >= 1.0 { 0 } else { (1.0 / progress).ceil() as u32 }
}

/// How much of a block goes with each tick of digging (`Player.getDestroySpeed` over its
/// hardness): `efficiency` adds to the speed of a tool that suits the block, and `by` is how
/// much faster the player digs than usual. One or more, and it breaks at once.
pub fn progress(block: &str, tool: &Stack, efficiency: f32, by: f32) -> f32 {
    let Some(&(hardness, needs_tool)) = data().blocks.get(block) else { return f32::INFINITY };
    if hardness <= 0.0 {
        return f32::INFINITY;
    }
    let (mut speed, correct) = suits(block, tool);
    if speed > 1.0 {
        speed += efficiency;
    }
    let divisor = if !needs_tool || correct { 30.0 } else { 100.0 };
    speed * by / hardness / divisor
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_match_the_games() {
        // Stone: 7.5 s by hand (it needs a pickaxe), 0.3 s with a diamond one, 0.6 s with a wooden one.
        assert_eq!(break_ticks("stone", None), 150);
        assert_eq!(break_ticks("stone", Some("diamond_pickaxe")), 6);
        // Efficiency V adds 26 to the pickaxe's speed of 8.
        assert_eq!(ticks(progress("stone", &held(Some("diamond_pickaxe")), 26.0, 1.0)), 2);
        assert_eq!(ticks(progress("stone", &held(None), 26.0, 1.0)), 150, "no help to bare hands");
        assert_eq!(ticks(progress("stone", &held(Some("diamond_pickaxe")), 26.0, 1.4)), 0, "and with haste II at once");
        assert_eq!(break_ticks("stone", Some("wooden_pickaxe")), 23);
        // Dirt by hand is 0.75 s, with a diamond shovel 0.1 s.
        assert_eq!(break_ticks("dirt", None), 15);
        assert_eq!(break_ticks("dirt", Some("diamond_shovel")), 2);
        // Logs by hand 3 s; plants at once.
        assert_eq!(break_ticks("oak_log", None), 60);
        assert_eq!(break_ticks("short_grass", None), 0);
        assert_eq!(break_ticks("torch", None), 0);
    }

    #[test]
    fn the_wrong_tool_is_slow_and_bedrock_cannot_be_mined() {
        // Obsidian with an iron pickaxe is "incorrect": about 41 seconds.
        assert_eq!(break_ticks("obsidian", Some("iron_pickaxe")), 834);
        assert!(break_ticks("obsidian", Some("diamond_pickaxe")) < break_ticks("obsidian", Some("iron_pickaxe")));
        assert!(!breakable("bedrock") && breakable("stone") && breakable("air"));
        assert!(!can_harvest("stone", &held(None)) && can_harvest("stone", &held(Some("wooden_pickaxe"))) && can_harvest("dirt", &held(None)));
        assert!(!can_harvest("diamond_ore", &held(Some("stone_pickaxe"))) && can_harvest("diamond_ore", &held(Some("iron_pickaxe"))));
    }
}
