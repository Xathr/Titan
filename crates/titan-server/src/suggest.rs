//! Tab completion of what a command takes after its name: the player's game asks, and is
//! told the names that fit where they are typing (`ServerGamePacketListenerImpl.handleCustomCommandSuggestions`).

use std::sync::Arc;

use crate::state::Shared;

/// What goes at a place in a command.
#[derive(Debug, PartialEq)]
enum What {
    Items,
    Blocks,
    Entities,
    Effects,
    Enchantments,
    Rules,
    Particles,
    Sounds,
    Biomes,
    Dimensions,
    Functions,
    Tests,
    Dialogs,
    /// `/random`'s sequences.
    Sequences,
    /// A plugin that has added commands.
    Plugins,
    /// Somebody by name, or one of the selectors.
    Who,
    Words(&'static [&'static str]),
    Nothing,
}

const EXECUTE: &[&str] = &["run", "as", "at", "if", "unless", "in", "positioned", "rotated", "facing", "align", "anchored", "on", "store", "summon"];
const SOURCES: &[&str] = &["master", "music", "record", "weather", "block", "hostile", "neutral", "player", "ambient", "voice", "ui"];

/// What the word being typed is, after the words before it (the command's name first).
fn expects(shared: &Shared, words: &[&str]) -> What {
    let Some((command, before)) = words.split_first() else { return What::Nothing };
    let at = before.len() + 1;
    let said = |i: usize| i.checked_sub(1).and_then(|i| before.get(i)).copied().unwrap_or("");
    match (crate::script::bare(command), at) {
        // After `run` comes a command of its own.
        ("execute", _) => match before.iter().rposition(|w| *w == "run") {
            Some(run) if run + 1 < before.len() => expects(shared, &before[run + 1..]),
            Some(_) => What::Nothing,
            None => match said(at - 1) {
                "as" | "at" => What::Who,
                "in" => What::Dimensions,
                "summon" => What::Entities,
                _ => What::Words(EXECUTE),
            },
        },
        ("give" | "clear" | "enchant" | "kill" | "damage" | "ride" | "tag" | "attribute" | "spectate" | "rotate" | "stopsound" | "title" | "tellraw", 1) => What::Who,
        ("tp" | "teleport" | "spectate", 2) => What::Who,
        ("give" | "clear", 2) => What::Items,
        ("enchant", 2) => What::Enchantments,
        ("setblock", 4) | ("fill", 7) => What::Blocks,
        ("fill", 8) => What::Words(&["replace", "keep", "outline", "hollow", "destroy"]),
        ("setblock", 5) => What::Words(&["replace", "keep", "destroy"]),
        ("fillbiome", 7) => What::Biomes,
        ("summon", 1) => What::Entities,
        ("effect", 1) => What::Words(&["give", "clear"]),
        ("effect", 2) => What::Who,
        ("effect", 3) => What::Effects,
        ("gamerule", 1) => What::Rules,
        ("gamerule", 2) if shared.rules.get(crate::script::bare(said(1))).is_some_and(|v| v == "true" || v == "false") => What::Words(&["true", "false"]),
        ("particle", 1) => What::Particles,
        ("playsound", 1) => What::Sounds,
        ("playsound", 2) => What::Words(SOURCES),
        ("playsound", 3) => What::Who,
        ("tag", 2) => What::Words(&["add", "remove", "list"]),
        ("function", 1) => What::Functions,
        ("debug", 2) if said(1) == "function" => What::Functions,
        ("fetchprofile", 2) if said(1) == "entity" => What::Who,
        ("random", 1) => What::Words(&["value", "roll", "reset"]),
        ("random", 2) if said(1) == "reset" => What::Sequences,
        ("random", 3) if said(1) != "reset" => What::Sequences,
        ("schedule", 1) => What::Words(&["function", "clear"]),
        ("schedule", 2) => What::Functions,
        ("locate", 1) => What::Words(&["structure", "biome", "poi"]),
        ("locate", 2) if said(1) == "biome" => What::Biomes,
        ("test", 2) if matches!(said(1), "run" | "runmultiple" | "verify" | "locate") => What::Tests,
        ("xp" | "experience", 1) => What::Words(&["add", "set", "query"]),
        ("xp" | "experience", 2) => What::Who,
        ("xp" | "experience", 4) => What::Words(&["points", "levels"]),
        ("advancement", 1) => What::Words(&["grant", "revoke"]),
        ("recipe", 1) => What::Words(&["give", "take"]),
        ("advancement" | "recipe", 2) => What::Who,
        ("advancement", 3) => What::Words(&["everything", "only", "from", "through", "until"]),
        ("data", 1) => What::Words(&["get", "merge", "modify", "remove"]),
        ("data", 2) => What::Words(&["block", "entity", "storage"]),
        ("data", 3) if said(2) == "entity" => What::Who,
        ("title", 2) => What::Words(&["title", "subtitle", "actionbar", "clear", "reset", "times"]),
        ("help" | "?" | "plugins" | "pl", 1) => What::Plugins,
        ("ban-ip", 1) => What::Who,
        ("dialog", 1) => What::Words(&["show", "clear"]),
        ("dialog", 2) => What::Who,
        ("dialog", 3) if said(1) == "show" => What::Dialogs,
        _ => What::Nothing,
    }
}

/// Every name of a kind there is to choose from.
fn names(shared: &Arc<Shared>, what: &What) -> Vec<String> {
    let own = |all: &[&str]| all.iter().map(|n| (*n).to_owned()).collect::<Vec<_>>();
    match what {
        What::Items => (0..).map_while(crate::drops::item_name).map(str::to_owned).collect(),
        What::Blocks => crate::anvil::States::get().names().map(str::to_owned).collect(),
        What::Entities => crate::mobs::kind_names().into_iter().chain(crate::things::kind_names()).chain(crate::props::kind_names()).map(str::to_owned).collect(),
        What::Effects => own(&crate::effects::EFFECTS),
        What::Enchantments => crate::config_data::registry_names("enchantment").to_vec(),
        What::Dialogs => crate::config_data::registry_names("dialog").to_vec(),
        What::Plugins => shared.plugins.commands().into_iter().map(|c| c.owner).filter(|o| !o.is_empty()).collect(),
        What::Biomes => crate::config_data::registry_names("worldgen/biome").to_vec(),
        What::Rules => shared.rules.names().map(str::to_owned).collect(),
        What::Particles => own(&crate::particles::NAMES),
        What::Sounds => crate::sounds::names().map(str::to_owned).collect(),
        What::Dimensions => ["overworld", "the_nether", "the_end"].into_iter().map(str::to_owned).chain(crate::land::worlds().map(|w| w.1.to_owned())).collect(),
        What::Functions => shared.script.packs().functions.keys().cloned().collect(),
        What::Sequences => shared.script.sequences(|s| s.names()),
        What::Tests => crate::extras::of("test_instance").map(|t| t.0.to_owned()).chain(["always_pass".to_owned()]).collect(),
        What::Who => ["@a", "@p", "@r", "@s", "@e", "@n"].into_iter().map(str::to_owned).chain(shared.players.names()).collect(),
        What::Words(all) => own(all),
        What::Nothing => Vec::new(),
    }
}

/// The names that fit what is being typed: where the word being typed starts, how long it
/// is, and what it may become. `typed` is the line as it stands, slash and all.
pub fn of(shared: &Arc<Shared>, typed: &str) -> Option<(usize, usize, Vec<String>)> {
    let line = typed.strip_prefix('/').unwrap_or(typed);
    let from = line.rfind(char::is_whitespace).map_or(0, |i| i + 1);
    let partial = &line[from..];
    let words: Vec<&str> = line[..from].split_whitespace().collect();
    let what = expects(shared, &words);
    // With or without `minecraft:` before it, in whichever case.
    let wanted = partial.strip_prefix("minecraft:").unwrap_or(partial).to_ascii_lowercase();
    let spaced = partial.starts_with("minecraft:");
    let mut fit: Vec<String> = names(shared, &what).into_iter().filter(|n| crate::script::bare(n).to_ascii_lowercase().starts_with(&wanted)).map(|n| if spaced && !n.contains(':') { format!("minecraft:{n}") } else { n }).collect();
    if fit.is_empty() {
        return None;
    }
    fit.sort();
    fit.dedup();
    fit.truncate(200);
    // (The game counts in the line as it was sent.)
    Some((typed.len() - partial.len(), partial.len(), fit))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::script::tests::{flat, player};

    #[test]
    fn what_is_typed_is_completed_by_where_it_stands() {
        let shared = flat(None);
        player(&shared, "Anna", (0.5, -60.0, 0.5));
        let fit = |typed: &str| of(&shared, typed);
        // An item after the player, counted from the slash.
        let (start, long, all) = fit("/give Anna diamond_s").unwrap();
        assert_eq!((start, long), (11, 9));
        assert_eq!(all, ["diamond_shovel", "diamond_spear", "diamond_sword"]);
        assert_eq!(fit("/give Anna minecraft:diamond_sw").unwrap().2, ["minecraft:diamond_sword"]);
        // Somebody: the selectors and who is here.
        let who = fit("/give ").unwrap();
        assert!(who.0 == 6 && who.1 == 0 && who.2.contains(&"@a".to_owned()) && who.2.contains(&"Anna".to_owned()));
        assert_eq!(fit("/kill an").unwrap().2, ["Anna"]);
        // Blocks where blocks go, rules and what they take, effects.
        assert!(fit("/setblock 1 2 3 oak_pl").unwrap().2.contains(&"oak_planks".to_owned()));
        assert_eq!(fit("/gamerule keep_i").unwrap().2, ["keep_inventory"]);
        assert_eq!(fit("/gamerule keep_inventory ").unwrap().2, ["false", "true"]);
        assert_eq!(fit("/gamerule max_command_sequence_length "), None, "a number is not guessed at");
        assert_eq!(fit("/effect give Anna spe").unwrap().2, ["speed"]);
        assert!(fit("/summon zom").unwrap().2.iter().any(|n| n == "zombie") && fit("/summon arm").unwrap().2 == ["armadillo", "armor_stand"]);
        // After `run` it is a command like any other.
        assert_eq!(fit("/execute as @a run give @s emerald_b").unwrap().2, ["emerald_block"]);
        assert_eq!(fit("/execute in the_n").unwrap().2, ["the_nether"]);
        assert!(fit("/execute ").unwrap().2.contains(&"run".to_owned()));
        assert_eq!(fit("/test run alw").unwrap().2, ["always_pass"]);
        assert_eq!(fit("/say hel"), None);
        assert_eq!(fit("/give Anna zzzz"), None);
    }
}

#[cfg(test)]
mod wire {
    /// The whole command list as players are sent it, written out for the game's own code to
    /// read back (by hand, with the scratch harness): `TITAN_COMMANDS_OUT=<file>`.
    #[test]
    fn the_command_list_is_written_for_the_game_to_read() {
        let shared = crate::mobs::tests::flat_with_a_player();
        let mut all = Vec::new();
        for (signed, level) in [(false, 4), (false, 0)] {
            let _ = signed;
            let mut out = Vec::new();
            titan_protocol::Encode::encode(&titan_protocol::packets::play::Commands { commands: crate::commands::tree_for(&shared, level, "") }, &mut out);
            assert!(out.len() > 200);
            // Nothing in it is written as the text older games used.
            assert!(!out.windows(10).any(|w| w == b"ask_server"), "suggestions are named by number");
            all.push(out);
        }
        // The other packets added lately, each by name, for the same reading back.
        if let Ok(path) = std::env::var("TITAN_PACKETS_OUT") {
            use titan_protocol::packets::{configuration as c, play as p};
            use titan_protocol::Encode;
            let hex = |name: &str, body: Vec<u8>| format!("{name} {}\n", body.iter().map(|b| format!("{b:02x}")).collect::<String>());
            let body = |packet: &dyn Fn(&mut Vec<u8>)| {
                let mut out = Vec::new();
                packet(&mut out);
                out
            };
            let mut text = String::new();
            text += &hex("suggestions", body(&|o| p::CommandSuggestions { id: 7, start: 6, length: 3, fit: vec!["armadillo".into(), "armor_stand".into()] }.encode(o)));
            text += &hex("tab", body(&|o| p::TabList { header: "\u{a7}6My Server".into(), footer: "Have fun\nplay fair".into() }.encode(o)));
            text += &hex("crack", body(&|o| p::BlockDestruction { entity_id: 12, pos: (10, -60, -7), stage: 4 }.encode(o)));
            text += &hex("particles", body(&|o| p::LevelParticles { particle: 0, options: Vec::new(), pos: (1.0, 2.0, 3.0), spread: (0.1, 0.2, 0.3), speed: 0.5, count: 7, important: true }.encode(o)));
            text += &hex("event", body(&|o| p::EntityEvent { entity_id: 300, event: 3 }.encode(o)));
            text += &hex("payload", body(&|o| p::PluginMessage { channel: "titan:test".into(), data: vec![1, 2, 3] }.encode(o)));
            text += &hex("latency", body(&|o| p::PlayerLatency { players: vec![(uuid::Uuid::from_u128(7), 202)] }.encode(o)));
            text += &hex("transfer", body(&|o| p::Transfer { host: "play.example.com".into(), port: 25566 }.encode(o)));
            text += &hex("dialog", body(&|o| p::ShowDialog { known: Some(2), written: Vec::new() }.encode(o)));
            text += &hex("pack", body(&|o| c::ResourcePackPush { id: 0x1234_5678_9abc_def0_1234_5678_9abc_def0, url: "https://example.com/p.zip".into(), hash: "a".repeat(40), required: true, prompt: Some("\u{a7}aPlease".into()) }.encode(o)));
            text += &hex("pack_plain", body(&|o| c::ResourcePackPush { id: 1, url: "https://example.com/p.zip".into(), hash: String::new(), required: false, prompt: None }.encode(o)));
            std::fs::write(path, text).unwrap();
        }
        if let Ok(path) = std::env::var("TITAN_COMMANDS_OUT") {
            let text: String = all.iter().map(|p| p.iter().map(|b| format!("{b:02x}")).collect::<String>() + "\n").collect();
            std::fs::write(path, text).unwrap();
        }
    }
}
