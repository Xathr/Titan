//! How long blocks take to mine, by the game's own rules: a block's hardness,
//! whether it needs the right tool, and the speed of the tool in hand.
//! The data (`mining.txt`) comes from the game: block hardness and each tool's
//! rules.

use std::collections::{HashMap, HashSet};
use std::sync::OnceLock;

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
pub fn can_harvest(block: &str, tool: Option<&str>) -> bool {
    let Some(&(_, needs_tool)) = data().blocks.get(block) else { return true };
    !needs_tool || tool.and_then(|t| data().tools.get(t)).and_then(|r| r.iter().find(|r| r.correct.is_some() && matches(r, block)).and_then(|r| r.correct)).unwrap_or(false)
}

/// How many ticks mining `block` takes with `tool` (an item name, or `None` for bare hands).
#[cfg(test)]
pub fn break_ticks(block: &str, tool: Option<&str>) -> u32 {
    break_ticks_with(block, tool, 0)
}

/// The same with an efficiency enchantment of this level on the tool, which
/// adds its level squared and one to the speed of a tool that suits the block.
pub fn break_ticks_with(block: &str, tool: Option<&str>, efficiency: i32) -> u32 {
    let Some(&(hardness, needs_tool)) = data().blocks.get(block) else { return 0 };
    if hardness <= 0.0 {
        return 0;
    }
    let rules = tool.and_then(|t| data().tools.get(t));
    let mut speed = rules.and_then(|r| r.iter().find(|r| r.speed.is_some() && matches(r, block)).and_then(|r| r.speed)).unwrap_or(1.0);
    if efficiency > 0 && speed > 1.0 {
        speed += (efficiency * efficiency + 1) as f32;
    }
    let correct = rules.and_then(|r| r.iter().find(|r| r.correct.is_some() && matches(r, block)).and_then(|r| r.correct)).unwrap_or(false);
    let divisor = if !needs_tool || correct { 30.0 } else { 100.0 };
    let progress = speed / hardness / divisor;
    (1.0 / progress).ceil() as u32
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
        assert_eq!(break_ticks_with("stone", Some("diamond_pickaxe"), 5), 2);
        assert_eq!(break_ticks_with("stone", None, 5), 150, "no help to bare hands");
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
        assert!(!can_harvest("stone", None) && can_harvest("stone", Some("wooden_pickaxe")) && can_harvest("dirt", None));
        assert!(!can_harvest("diamond_ore", Some("stone_pickaxe")) && can_harvest("diamond_ore", Some("iron_pickaxe")));
    }
}
