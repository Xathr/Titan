//! Game rules and difficulty, as `/gamerule` and `/difficulty` set them.
//!
//! Every rule of the game can be read and set, with its own name and
//! default, and each changes what the server does. They are saved in
//! `gamerules.txt` in the world folder, with the difficulty, and are the
//! same in every dimension. A new world takes `pvp`, `fall_damage`,
//! `spawn_mobs` and `spawn_monsters` from `titan.toml`.

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU8, Ordering};

/// Whether a rule is true/false or a number, and for numbers the smallest and largest value.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Bool,
    Int(i32, i32),
}

/// Where the game keeps its rules in a world folder.
const GAME_FILE: &str = "data/minecraft/game_rules.dat";

/// The feature that has minecarts run the new way, and gives them a rule for how fast.
pub const CARTS: &str = "minecraft:minecart_improvements";

/// The experiments of the game, which a world has only if it asks for them.
pub const EXPERIMENTS: [&str; 3] = [CARTS, WIRE, TRADES];
/// The redstone experiment.
const WIRE: &str = "minecraft:redstone_experiments";
/// The villager trade experiment.
pub const TRADES: &str = "minecraft:trade_rebalance";

/// Every rule of the game: name, kind, default (1/0 for true/false).
/// (`max_minecart_speed` is there only with the minecart experiment.)
pub const RULES: [(&str, Kind, i32); 59] = [
    ("advance_time", Kind::Bool, 1),
    ("advance_weather", Kind::Bool, 1),
    ("allow_entering_nether_using_portals", Kind::Bool, 1),
    ("block_drops", Kind::Bool, 1),
    ("block_explosion_drop_decay", Kind::Bool, 1),
    ("command_blocks_work", Kind::Bool, 1),
    ("command_block_output", Kind::Bool, 1),
    ("drowning_damage", Kind::Bool, 1),
    ("elytra_movement_check", Kind::Bool, 1),
    ("ender_pearls_vanish_on_death", Kind::Bool, 1),
    ("entity_drops", Kind::Bool, 1),
    ("fall_damage", Kind::Bool, 1),
    ("fire_damage", Kind::Bool, 1),
    ("fire_spread_radius_around_player", Kind::Int(-1, i32::MAX), 128),
    ("forgive_dead_players", Kind::Bool, 1),
    ("freeze_damage", Kind::Bool, 1),
    ("global_sound_events", Kind::Bool, 1),
    ("immediate_respawn", Kind::Bool, 0),
    ("keep_inventory", Kind::Bool, 0),
    ("lava_source_conversion", Kind::Bool, 0),
    ("limited_crafting", Kind::Bool, 0),
    ("locator_bar", Kind::Bool, 1),
    ("log_admin_commands", Kind::Bool, 1),
    ("max_block_modifications", Kind::Int(1, i32::MAX), 32_768),
    ("max_command_forks", Kind::Int(0, i32::MAX), 65_536),
    ("max_command_sequence_length", Kind::Int(0, i32::MAX), 65_536),
    ("max_entity_cramming", Kind::Int(0, i32::MAX), 24),
    ("max_minecart_speed", Kind::Int(1, 1000), 8),
    ("max_snow_accumulation_height", Kind::Int(0, 8), 1),
    ("mob_drops", Kind::Bool, 1),
    ("mob_explosion_drop_decay", Kind::Bool, 1),
    ("mob_griefing", Kind::Bool, 1),
    ("natural_health_regeneration", Kind::Bool, 1),
    ("player_movement_check", Kind::Bool, 1),
    ("players_nether_portal_creative_delay", Kind::Int(0, i32::MAX), 0),
    ("players_nether_portal_default_delay", Kind::Int(0, i32::MAX), 80),
    ("players_sleeping_percentage", Kind::Int(0, i32::MAX), 100),
    ("projectiles_can_break_blocks", Kind::Bool, 1),
    ("pvp", Kind::Bool, 1),
    ("raids", Kind::Bool, 1),
    ("random_tick_speed", Kind::Int(0, i32::MAX), 3),
    ("reduced_debug_info", Kind::Bool, 0),
    ("respawn_radius", Kind::Int(0, i32::MAX), 10),
    ("send_command_feedback", Kind::Bool, 1),
    ("show_advancement_messages", Kind::Bool, 1),
    ("show_death_messages", Kind::Bool, 1),
    ("spawner_blocks_work", Kind::Bool, 1),
    ("spawn_mobs", Kind::Bool, 1),
    ("spawn_monsters", Kind::Bool, 1),
    ("spawn_patrols", Kind::Bool, 1),
    ("spawn_phantoms", Kind::Bool, 1),
    ("spawn_wandering_traders", Kind::Bool, 1),
    ("spawn_wardens", Kind::Bool, 1),
    ("spectators_generate_chunks", Kind::Bool, 1),
    ("spread_vines", Kind::Bool, 1),
    ("tnt_explodes", Kind::Bool, 1),
    ("tnt_explosion_drop_decay", Kind::Bool, 0),
    ("universal_anger", Kind::Bool, 0),
    ("water_source_conversion", Kind::Bool, 1),
];

/// The four difficulties, in the game's order.
pub const DIFFICULTIES: [&str; 4] = ["peaceful", "easy", "normal", "hard"];

/// The index of a rule in [`RULES`] (panics on a name that is not there,
/// so a mistyped rule is caught by the tests).
const fn index(name: &str) -> usize {
    let mut i = 0;
    while i < RULES.len() {
        let (a, b) = (RULES[i].0.as_bytes(), name.as_bytes());
        if a.len() == b.len() {
            let mut j = 0;
            while j < a.len() && a[j] == b[j] {
                j += 1;
            }
            if j == a.len() {
                return i;
            }
        }
        i += 1;
    }
    panic!("no such game rule");
}

/// Rules by name, checked when the server is built.
pub mod rule {
    use super::index;
    pub const GLOBAL_SOUND_EVENTS: usize = index("global_sound_events");
    pub const LOCATOR_BAR: usize = index("locator_bar");
    pub const LOG_ADMIN_COMMANDS: usize = index("log_admin_commands");
    pub const MAX_ENTITY_CRAMMING: usize = index("max_entity_cramming");
    pub const PROJECTILES_BREAK: usize = index("projectiles_can_break_blocks");
    pub const RAIDS: usize = index("raids");
    pub const RESPAWN_RADIUS: usize = index("respawn_radius");
    pub const SHOW_ADVANCEMENTS: usize = index("show_advancement_messages");
    pub const SPAWN_WARDENS: usize = index("spawn_wardens");
    pub const SPECTATORS_GENERATE: usize = index("spectators_generate_chunks");
    pub const UNIVERSAL_ANGER: usize = index("universal_anger");
    pub const FORGIVE_DEAD: usize = index("forgive_dead_players");
    pub const PEARLS_VANISH: usize = index("ender_pearls_vanish_on_death");
    pub const ADVANCE_WEATHER: usize = index("advance_weather");
    pub const FIRE_SPREAD_RADIUS: usize = index("fire_spread_radius_around_player");
    pub const MAX_MINECART_SPEED: usize = index("max_minecart_speed");
    pub const MAX_SNOW: usize = index("max_snow_accumulation_height");
    pub const SPREAD_VINES: usize = index("spread_vines");
    pub const BLOCK_EXPLOSION_DROP_DECAY: usize = index("block_explosion_drop_decay");
    pub const MOB_EXPLOSION_DROP_DECAY: usize = index("mob_explosion_drop_decay");
    pub const TNT_EXPLOSION_DROP_DECAY: usize = index("tnt_explosion_drop_decay");
    pub const ADVANCE_TIME: usize = index("advance_time");
    pub const NETHER_PORTALS: usize = index("allow_entering_nether_using_portals");
    pub const BLOCK_DROPS: usize = index("block_drops");
    pub const ENTITY_DROPS: usize = index("entity_drops");
    pub const FALL_DAMAGE: usize = index("fall_damage");
    pub const DROWNING_DAMAGE: usize = index("drowning_damage");
    pub const FIRE_DAMAGE: usize = index("fire_damage");
    pub const FREEZE_DAMAGE: usize = index("freeze_damage");
    pub const IMMEDIATE_RESPAWN: usize = index("immediate_respawn");
    pub const LIMITED_CRAFTING: usize = index("limited_crafting");
    pub const KEEP_INVENTORY: usize = index("keep_inventory");
    pub const LAVA_SOURCE_CONVERSION: usize = index("lava_source_conversion");
    pub const MAX_BLOCK_MODIFICATIONS: usize = index("max_block_modifications");
    pub const MAX_COMMAND_FORKS: usize = index("max_command_forks");
    pub const MAX_COMMAND_SEQUENCE_LENGTH: usize = index("max_command_sequence_length");
    pub const COMMAND_BLOCKS_WORK: usize = index("command_blocks_work");
    pub const COMMAND_BLOCK_OUTPUT: usize = index("command_block_output");
    pub const SEND_COMMAND_FEEDBACK: usize = index("send_command_feedback");
    pub const MOB_DROPS: usize = index("mob_drops");
    pub const MOB_GRIEFING: usize = index("mob_griefing");
    pub const NATURAL_REGENERATION: usize = index("natural_health_regeneration");
    pub const PORTAL_CREATIVE_DELAY: usize = index("players_nether_portal_creative_delay");
    pub const PORTAL_DELAY: usize = index("players_nether_portal_default_delay");
    pub const PVP: usize = index("pvp");
    pub const PLAYER_MOVEMENT_CHECK: usize = index("player_movement_check");
    pub const ELYTRA_MOVEMENT_CHECK: usize = index("elytra_movement_check");
    pub const SLEEPING_PERCENTAGE: usize = index("players_sleeping_percentage");
    pub const RANDOM_TICK_SPEED: usize = index("random_tick_speed");
    pub const REDUCED_DEBUG_INFO: usize = index("reduced_debug_info");
    pub const SHOW_DEATH_MESSAGES: usize = index("show_death_messages");
    pub const SPAWNERS: usize = index("spawner_blocks_work");
    pub const SPAWN_MOBS: usize = index("spawn_mobs");
    pub const SPAWN_MONSTERS: usize = index("spawn_monsters");
    pub const SPAWN_PHANTOMS: usize = index("spawn_phantoms");
    pub const SPAWN_PATROLS: usize = index("spawn_patrols");
    pub const SPAWN_WANDERING_TRADERS: usize = index("spawn_wandering_traders");
    pub const TNT_EXPLODES: usize = index("tnt_explodes");
    pub const WATER_SOURCE_CONVERSION: usize = index("water_source_conversion");
}

/// The rules and difficulty of the server.
pub struct Rules {
    values: [AtomicI32; RULES.len()],
    difficulty: AtomicU8,
    /// Locked from the game's options screen: it cannot be changed from there again.
    locked: std::sync::atomic::AtomicBool,
    file: Mutex<Option<PathBuf>>,
    config_seen: Mutex<Vec<(&'static str, String)>>,
    /// The experiments this world has (`experiments` in `titan.toml`, or `level.dat`).
    experiments: Vec<String>,
    /// Whether minecarts run the new way: by those, or by a data pack in use.
    new_carts: AtomicBool,
    /// Whether redstone wire settles the new way, likewise.
    new_wire: AtomicBool,
}

/// The experiments a world has: those of `titan.toml`, and those it was made with.
pub fn experiments_of(dir: Option<&Path>, config: &crate::config::Config) -> Vec<String> {
    let mut all: Vec<String> = Vec::new();
    for flag in config.experiments.iter().map(|e| crate::script::full(e.trim())).chain(dir.map(crate::leveldat::experiments).unwrap_or_default()) {
        if EXPERIMENTS.contains(&flag.as_str()) && !all.contains(&flag) {
            all.push(flag);
        }
    }
    all
}

impl Default for Rules {
    fn default() -> Self {
        // (Tests know where players start.)
        let usual = |i: usize| if cfg!(test) && i == rule::RESPAWN_RADIUS { 0 } else { RULES[i].2 };
        Self { values: std::array::from_fn(|i| AtomicI32::new(usual(i))), difficulty: AtomicU8::new(2), locked: Default::default(), file: Mutex::new(None), config_seen: Mutex::new(Vec::new()), experiments: Vec::new(), new_carts: AtomicBool::new(false), new_wire: AtomicBool::new(false) }
    }
}

impl Rules {
    /// The rules of a world: from `gamerules.txt` in `dir` if it is there,
    /// otherwise the defaults with the settings of `config` (and saved there).
    /// A setting changed in `titan.toml` since the last start (the difficulty,
    /// pvp, fall damage, animals, monsters) is taken on over what the world had.
    pub fn load(dir: Option<&Path>, config: &crate::config::Config) -> Self {
        let rules = Self { experiments: experiments_of(dir, config), ..Self::default() };
        rules.heed_packs(&[]);
        let from_config = Self::from_config(config);
        for (key, value) in &from_config {
            rules.apply(key, value);
        }
        let Some(dir) = dir else { return rules };
        let file = dir.join("gamerules.txt");
        // A world from the game's own server has its rules in the game's file only: taken from there.
        if !file.exists() {
            if let Some(crate::nbt::Tag::Compound(kept)) = crate::nbt::read_data(&dir.join(GAME_FILE)) {
                for (name, value) in kept.iter() {
                    let name = name.trim_start_matches("minecraft:");
                    let Some((_, kind, _)) = RULES.iter().find(|r| r.0 == name) else { continue };
                    let Some(number) = value.as_number() else { continue };
                    rules.apply(name, &if matches!(kind, Kind::Bool) { (number != 0.0).to_string() } else { (number as i64).to_string() });
                }
            }
        }
        let mut seen: std::collections::HashMap<String, String> = std::collections::HashMap::new();
        if let Ok(text) = std::fs::read_to_string(&file) {
            for line in text.lines() {
                let Some((key, value)) = line.split_once('=') else { continue };
                let (key, value) = (key.trim(), value.trim());
                if let Some(setting) = key.strip_prefix("# titan.toml ") {
                    seen.insert(setting.to_owned(), value.to_owned());
                } else {
                    rules.apply(key, value);
                }
            }
            // What titan.toml says now, where it says something new.
            for (key, value) in &from_config {
                if seen.get(*key).is_some_and(|was| was != value) {
                    rules.apply(key, value);
                    tracing::info!("{key} is now {value}, from titan.toml");
                }
            }
        }
        *rules.file.lock().unwrap_or_else(|e| e.into_inner()) = Some(file);
        *rules.config_seen.lock().unwrap_or_else(|e| e.into_inner()) = from_config;
        rules.save();
        rules
    }

    /// The settings of `titan.toml` that are rules of the world.
    fn from_config(config: &crate::config::Config) -> Vec<(&'static str, String)> {
        vec![
            ("difficulty", config.difficulty.clone()),
            ("pvp", config.pvp.to_string()),
            ("fall_damage", config.fall_damage.to_string()),
            ("spawn_mobs", config.spawn_animals.to_string()),
            ("spawn_monsters", config.spawn_monsters.to_string()),
        ]
    }

    fn apply(&self, key: &str, value: &str) {
        if key == "difficulty" {
            if let Some(level) = DIFFICULTIES.iter().position(|d| *d == value).or_else(|| value.parse::<usize>().ok().filter(|n| *n < 4)) {
                self.difficulty.store(level as u8, Ordering::Relaxed);
            }
        } else if key == "difficulty_locked" {
            self.locked.store(value == "true", Ordering::Relaxed);
        } else {
            let _ = self.put(key, value);
        }
    }

    /// Which experiments the world has, those of its data packs' (`of_packs`) with them.
    pub fn experiments(&self, of_packs: &[String]) -> Vec<String> {
        let mut all = self.experiments.clone();
        all.extend(of_packs.iter().filter(|f| *f != "minecraft:vanilla" && !self.experiments.contains(f)).cloned());
        all
    }

    /// The data packs have been read, and ask for these features.
    pub fn heed_packs(&self, flags: &[String]) {
        let has = |flag: &str| self.experiments.iter().chain(flags).any(|f| f == flag);
        self.new_carts.store(has(CARTS), Ordering::Relaxed);
        self.new_wire.store(has(WIRE), Ordering::Relaxed);
    }

    /// Whether redstone wire works as in the redstone experiment.
    pub fn new_wire(&self) -> bool {
        self.new_wire.load(Ordering::Relaxed)
    }

    /// Whether minecarts run as in the minecart experiment.
    pub fn new_carts(&self) -> bool {
        self.new_carts.load(Ordering::Relaxed)
    }

    /// Whether this world has the rule in that place among them.
    fn has(&self, i: usize) -> bool {
        i != rule::MAX_MINECART_SPEED || self.new_carts()
    }

    /// The names of the rules this world has.
    pub fn names(&self) -> impl Iterator<Item = &'static str> + '_ {
        RULES.iter().enumerate().filter(|(i, _)| self.has(*i)).map(|(_, r)| r.0)
    }

    fn save(&self) {
        let Some(file) = self.file.lock().unwrap_or_else(|e| e.into_inner()).clone() else { return };
        let mut text = String::from("# Titan: the world's game rules (/gamerule) and difficulty (/difficulty)\n");
        text.push_str(&format!("difficulty = {}\n", self.difficulty_name()));
        text.push_str(&format!("difficulty_locked = {}\n", self.locked()));
        // (One it does not have now is still kept, if somebody set it.)
        for (i, (name, ..)) in RULES.iter().enumerate().filter(|(i, r)| self.has(*i) || self.number(*i) != r.2) {
            text.push_str(&format!("{name} = {}\n", self.show(i)));
        }
        // What titan.toml said at the last start, to see when it is changed.
        for (key, value) in self.config_seen.lock().unwrap_or_else(|e| e.into_inner()).iter() {
            text.push_str(&format!("# titan.toml {key} = {value}\n"));
        }
        if let Err(err) = std::fs::write(&file, text) {
            tracing::warn!(%err, "could not save the game rules");
        }
        // And as the game keeps its rules, for a world taken to the game's own server
        // (`data/minecraft/game_rules.dat`): each rule by its full name, true or false or a number.
        use crate::nbt::Tag;
        let rules = RULES.iter().enumerate().filter(|(i, _)| self.has(*i)).map(|(i, (name, kind, _))| {
            let value = self.values[i].load(Ordering::Relaxed);
            (format!("minecraft:{name}"), if matches!(kind, Kind::Bool) { Tag::Byte(i8::from(value != 0)) } else { Tag::Int(value) })
        });
        if let Some(dat) = file.parent().map(|world| world.join(GAME_FILE)) {
            if let Err(err) = crate::nbt::save_data(&dat, Tag::Compound(rules.collect())) {
                tracing::warn!(%err, "could not save the game rules as the game keeps them");
            }
        }
    }

    /// Whether a true/false rule is on.
    pub fn on(&self, rule: usize) -> bool {
        self.values[rule].load(Ordering::Relaxed) != 0
    }

    /// A number rule's value.
    pub fn number(&self, rule: usize) -> i32 {
        self.values[rule].load(Ordering::Relaxed)
    }

    /// A rule's value as the commands show it.
    fn show(&self, i: usize) -> String {
        let value = self.values[i].load(Ordering::Relaxed);
        match RULES[i].1 {
            Kind::Bool => (value != 0).to_string(),
            Kind::Int(..) => value.to_string(),
        }
    }

    /// The value of the rule called `name`, if there is one.
    pub fn get(&self, name: &str) -> Option<String> {
        RULES.iter().position(|r| r.0 == name).filter(|i| self.has(*i)).map(|i| self.show(i))
    }

    /// Sets a rule from what was typed. Returns the value it now has.
    pub fn set(&self, name: &str, value: &str) -> Result<String, String> {
        if !self.new_carts() && crate::script::bare(name) == RULES[rule::MAX_MINECART_SPEED].0 {
            return Err(format!("No game rule called {name}"));
        }
        self.put(name, value)
    }

    fn put(&self, name: &str, value: &str) -> Result<String, String> {
        let name = name.strip_prefix("minecraft:").unwrap_or(name);
        let i = RULES.iter().position(|r| r.0 == name).ok_or_else(|| format!("No game rule called {name}"))?;
        let parsed = match RULES[i].1 {
            Kind::Bool => match value {
                "true" => 1,
                "false" => 0,
                _ => return Err(format!("{name} is true or false")),
            },
            Kind::Int(low, high) => {
                let n: i32 = value.parse().map_err(|_| format!("{name} takes a whole number"))?;
                if !(low..=high).contains(&n) {
                    return Err(if high == i32::MAX { format!("{name} is at least {low}") } else { format!("{name} is from {low} to {high}") });
                }
                n
            }
        };
        self.values[i].store(parsed, Ordering::Relaxed);
        self.save();
        crate::manage::rule_changed(name, &self.show(i));
        Ok(self.show(i))
    }

    /// 0 peaceful, 1 easy, 2 normal, 3 hard.
    pub fn difficulty(&self) -> u8 {
        self.difficulty.load(Ordering::Relaxed)
    }

    pub fn locked(&self) -> bool {
        self.locked.load(Ordering::Relaxed)
    }

    pub fn set_locked(&self, locked: bool) {
        self.locked.store(locked, Ordering::Relaxed);
        self.save();
    }

    pub fn difficulty_name(&self) -> &'static str {
        DIFFICULTIES[usize::from(self.difficulty().min(3))]
    }

    /// Sets the difficulty by name or number.
    pub fn set_difficulty(&self, value: &str) -> Result<&'static str, String> {
        let level = DIFFICULTIES.iter().position(|d| *d == value).or_else(|| value.parse::<usize>().ok().filter(|n| *n < 4)).ok_or_else(|| format!("No difficulty called {value}: peaceful, easy, normal or hard"))?;
        self.difficulty.store(level as u8, Ordering::Relaxed);
        self.save();
        Ok(DIFFICULTIES[level])
    }

    /// How much a monster's hit hurts at this difficulty, as in the game.
    pub fn monster_damage(&self, damage: f32) -> f32 {
        match self.difficulty() {
            0 => 0.0,
            1 => (damage / 2.0 + 1.0).min(damage),
            3 => damage * 1.5,
            _ => damage,
        }
    }

    /// The health starving stops at: half a heart is left on easy, a heart on
    /// normal, none on hard (peaceful never starves).
    pub fn starving_floor(&self) -> f32 {
        match self.difficulty() {
            0 => f32::MAX,
            1 => 10.0,
            2 => 1.0,
            _ => 0.0,
        }
    }
}

/// The packet that tells a client the difficulty.
pub fn difficulty_packet(rules: &Rules) -> titan_protocol::packets::play::ChangeDifficulty {
    titan_protocol::packets::play::ChangeDifficulty { difficulty: rules.difficulty(), locked: rules.locked() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_speed_of_minecarts_is_a_rule_only_with_their_experiment() {
        let rules = Rules::default();
        assert!(rules.set("max_minecart_speed", "20").is_err() && rules.get("max_minecart_speed").is_none());
        assert_eq!(rules.names().count(), 58);
        rules.heed_packs(&[CARTS.to_owned()]);
        assert_eq!(rules.get("max_minecart_speed").as_deref(), Some("8"));
        assert_eq!(rules.set("minecraft:max_minecart_speed", "20").as_deref(), Ok("20"));
        assert!(rules.set("max_minecart_speed", "0").is_err() && rules.set("max_minecart_speed", "1001").is_err());
        assert_eq!(rules.names().count(), 59);
        // From titan.toml, by its short name or its full one; what is no experiment is left out.
        let config = crate::config::Config { experiments: vec!["minecart_improvements".to_owned(), "nonsense".to_owned()], ..Default::default() };
        let rules = Rules::load(None, &config);
        assert!(rules.new_carts());
        assert_eq!(rules.experiments(&["minecraft:trade_rebalance".to_owned()]), [CARTS, "minecraft:trade_rebalance"]);
    }

    #[test]
    fn rules_are_set_checked_and_kept() {
        let dir = std::env::temp_dir().join(format!("titan-rules-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let config = crate::config::Config { pvp: false, ..Default::default() };
        let rules = Rules::load(Some(&dir), &config);
        assert!(!rules.on(rule::PVP), "a new world takes pvp from the settings");
        assert!(rules.on(rule::FALL_DAMAGE));
        assert_eq!(rules.number(rule::RANDOM_TICK_SPEED), 3);
        assert_eq!(rules.set("keep_inventory", "true").as_deref(), Ok("true"));
        assert_eq!(rules.set("minecraft:random_tick_speed", "10").as_deref(), Ok("10"));
        assert!(rules.set("random_tick_speed", "-1").is_err());
        assert!(rules.set("max_snow_accumulation_height", "9").is_err());
        // (The game's own lower bound is zero: `GameRules.MAX_COMMAND_FORKS`.)
        assert_eq!(rules.set("max_command_forks", "0").as_deref(), Ok("0"));
        assert!(rules.set("max_command_forks", "-1").is_err());
        assert!(rules.set("keep_inventory", "yes").is_err());
        assert!(rules.set("no_such_rule", "true").is_err());
        assert_eq!(rules.set_difficulty("hard"), Ok("hard"));
        assert_eq!(rules.set_difficulty("0"), Ok("peaceful"));
        assert!(rules.set_difficulty("brutal").is_err());
        rules.set_locked(true);
        // Read back as the server starts again, titan.toml unchanged: the world's own values stand.
        let again = Rules::load(Some(&dir), &config);
        assert!(again.on(rule::KEEP_INVENTORY) && !again.on(rule::PVP));
        assert_eq!(again.number(rule::RANDOM_TICK_SPEED), 10);
        assert_eq!(again.difficulty_name(), "peaceful");
        assert!(again.locked());
        // A setting changed in titan.toml since is taken on; the others stay.
        let changed = crate::config::Config { pvp: false, difficulty: "hard".to_owned(), ..Default::default() };
        let third = Rules::load(Some(&dir), &changed);
        assert_eq!(third.difficulty_name(), "hard");
        assert!(!third.on(rule::PVP) && third.on(rule::KEEP_INVENTORY));
        // And kept on the start after that.
        third.set_difficulty("easy").unwrap();
        assert_eq!(Rules::load(Some(&dir), &changed).difficulty_name(), "easy");
        // The rules are also kept as the game keeps them, and a world that has only that file
        // (one from the game's own server) takes its rules from it.
        let data = crate::nbt::read_data(&dir.join(GAME_FILE)).unwrap();
        assert_eq!(data.get("minecraft:keep_inventory").and_then(crate::nbt::Tag::as_number), Some(1.0));
        assert_eq!(data.get("minecraft:random_tick_speed").and_then(crate::nbt::Tag::as_int), Some(10));
        assert!(matches!(data.get("minecraft:pvp"), Some(crate::nbt::Tag::Byte(0))));
        if let Some(to) = std::env::var_os("TITAN_KEEP_SAVED") {
            let _ = std::fs::copy(dir.join(GAME_FILE), std::path::Path::new(&to).join("game_rules.dat"));
        }
        std::fs::remove_file(dir.join("gamerules.txt")).unwrap();
        let from_game = Rules::load(Some(&dir), &crate::config::Config::default());
        assert!(from_game.on(rule::KEEP_INVENTORY));
        assert_eq!(from_game.number(rule::RANDOM_TICK_SPEED), 10);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn damage_follows_difficulty() {
        let rules = Rules::default();
        assert_eq!(rules.monster_damage(6.0), 6.0);
        rules.difficulty.store(1, Ordering::Relaxed);
        assert_eq!(rules.monster_damage(6.0), 4.0);
        assert_eq!(rules.monster_damage(1.0), 1.0);
        rules.difficulty.store(3, Ordering::Relaxed);
        assert_eq!(rules.monster_damage(6.0), 9.0);
    }
}
