//! The built-in commands, typed in chat by players or in the server console.

use crate::players::Players;
use titan_protocol::packets::play::{ArgType, Spec};
use crate::world::World;

/// One block change: where, and the new state.
pub type Edit = ((i32, i32, i32), u16);

/// Applies block changes and returns how many changed.
pub type Editor<'a> = dyn Fn(&[Edit]) -> usize + 'a;

/// What a command may look at.
pub struct Context<'a> {
    pub players: &'a Players,
    /// Who ran the command.
    pub name: &'a str,
    pub world: &'a World,
    /// Where the player who ran the command is standing.
    pub position: (f64, f64, f64),
    /// Changes blocks (and tells everyone); returns how many changed.
    pub edit: Option<&'a Editor<'a>>,
    /// How the server is running, when the command runs on a live server.
    pub stats: Option<&'a crate::stats::Stats>,
    /// The keep-alive round trip of whoever ran the command, in milliseconds.
    pub latency: Option<u32>,
    /// The running server, for commands that change it (time, weather).
    pub server: Option<&'a crate::state::Shared>,
    /// Whether whoever ran the command may use every command (an operator, or the console).
    pub op: bool,
}

/// The name the console goes by.
pub const CONSOLE: &str = "Server";

/// `/give <player> <item> [count]`.
fn give(command: &str, ctx: &Context) -> Vec<String> {
    let words: Vec<&str> = command.split_whitespace().collect();
    let (Some(who), Some(item)) = (words.get(1), words.get(2)) else { return vec!["! Usage: /give <player> <item> [count]".to_owned()] };
    let name = item.strip_prefix("minecraft:").unwrap_or(item);
    let Some(id) = crate::drops::item_named(name) else { return vec![format!("! There is no item called {item}")] };
    let count: u32 = match words.get(3).map(|c| c.parse::<u32>()) {
        None => 1,
        Some(Ok(n)) if (1..=2304).contains(&n) => n,
        Some(_) => return vec!["! The count must be between 1 and 2304".to_owned()],
    };
    let Some((uuid, spelt)) = ctx.players.uuid_of(who) else { return vec![crate::lang::tr_with("no_player", &[("name", who)])] };
    let (mut left, size) = (count, crate::iteminfo::max_stack(id));
    while left > 0 {
        let n = left.min(size);
        if !ctx.players.give(uuid, &crate::drops::stack_of(id, n)) {
            return vec![format!("! {spelt} has no room for {left} more {name}")];
        }
        left -= n;
    }
    vec![format!("Gave §a{count}§r §f{name}§r to §f{spelt}")]
}

/// `/xp <player> <points>`.
fn xp(command: &str, ctx: &Context) -> Vec<String> {
    let words: Vec<&str> = command.split_whitespace().collect();
    let (Some(who), Some(points)) = (words.get(1), words.get(2).and_then(|p| p.parse::<u32>().ok().filter(|p| *p <= 1_000_000))) else { return vec!["! Usage: /xp <player> <points up to 1000000>".to_owned()] };
    let Some((uuid, spelt)) = ctx.players.uuid_of(who) else { return vec![crate::lang::tr_with("no_player", &[("name", who)])] };
    ctx.players.award_xp(uuid, points);
    vec![format!("Gave §a{points}§r experience points to §f{spelt}")]
}

/// `/kill [player]`.
fn kill(command: &str, ctx: &Context) -> Vec<String> {
    let who = command.split_whitespace().nth(1).unwrap_or(ctx.name);
    let Some((uuid, spelt)) = ctx.players.uuid_of(who) else { return vec![crate::lang::tr_with("no_player", &[("name", who)])] };
    ctx.players.hurt_player(uuid, 1000.0);
    vec![format!("Killed §f{spelt}")]
}

/// The most blocks one `/fill` may change.
const FILL_LIMIT: i64 = 32_768;

/// What each command takes, for tab completion: the client suggests the words
/// and the kind of value that comes next.
pub fn tree(allowed: &dyn Fn(&str) -> bool) -> Vec<Spec> {
    let player = || Spec::arg("player", ArgType::Player, vec![]);
    let modes = || {
        ["creative", "survival", "spectator", "adventure", "c", "s", "sp", "a"]
            .into_iter()
            .map(|m| Spec::word(m, vec![player()]))
            .collect::<Vec<_>>()
    };
    let times = || {
        let mut words: Vec<Spec> = ["day", "noon", "night", "midnight"].into_iter().map(|w| Spec::word(w, vec![])).collect();
        words.push(Spec::arg("ticks", ArgType::Integer, vec![]));
        words
    };
    let speed_kinds = |tail: bool| -> Vec<Spec> {
        let mut next = vec![Spec::word("walk", vec![player()]), Spec::word("fly", vec![player()])];
        if tail {
            next.push(player());
        }
        next
    };
    let position = |name| Spec::arg(name, ArgType::Position, vec![]);
    let simple = |name| Spec::word(name, vec![]);
    let one_player = |name| Spec::word(name, vec![player()]);
    let player_then_text = |name, text| Spec::word_then(name, vec![Spec::arg_then("player", ArgType::Player, vec![Spec::arg(text, ArgType::Text, vec![])])]);
    NAMES
        .iter()
        .filter(|name| allowed(name))
        .map(|&name| match name {
            "op" | "deop" | "pardon" | "unban" => one_player(name),
            "kick" | "ban" => player_then_text(name, "reason"),
            "msg" | "tell" | "w" => player_then_text(name, "message"),
            "r" | "broadcast" | "bc" => Spec::word_then(name, vec![Spec::arg("message", ArgType::Text, vec![])]),
            "whitelist" => Spec::word_then(name, vec![simple("on"), simple("off"), simple("list"), simple("reload"), Spec::word_then("add", vec![player()]), Spec::word_then("remove", vec![player()])]),
            "help" => Spec::word(name, vec![Spec::arg("page", ArgType::Integer, vec![])]),
            "gamemode" | "gm" => Spec::word_then(name, modes()),
            "gmc" | "gms" | "gmsp" | "gma" => Spec::word(name, vec![player()]),
            "time" => Spec::word_then(
                name,
                vec![
                    Spec::word_then("set", times()),
                    Spec::word_then("add", vec![Spec::arg("ticks", ArgType::Integer, vec![])]),
                    Spec::word_then("query", vec![simple("daytime"), simple("gametime")]),
                ],
            ),
            "weather" => Spec::word_then(name, vec![simple("clear"), simple("rain"), simple("thunder")]),
            "gamerule" => Spec::word(
                name,
                crate::gamerules::RULES
                    .iter()
                    .map(|(rule, kind, _)| match kind {
                        crate::gamerules::Kind::Bool => Spec::word(rule, vec![simple("true"), simple("false")]),
                        crate::gamerules::Kind::Int(..) => Spec::word(rule, vec![Spec::arg("value", ArgType::Integer, vec![])]),
                    })
                    .collect(),
            ),
            "difficulty" => Spec::word(name, crate::gamerules::DIFFICULTIES.iter().map(|d| simple(d)).collect()),
            "effect" => Spec::word_then(
                name,
                vec![
                    Spec::word_then("give", vec![Spec::arg_then("player", ArgType::Player, crate::effects::EFFECTS.iter().map(|e| Spec::word(e, vec![Spec::arg_then("seconds", ArgType::Integer, vec![Spec::arg("level", ArgType::Integer, vec![])])])).collect())]),
                    Spec::word_then("clear", vec![Spec::arg_then("player", ArgType::Player, crate::effects::EFFECTS.iter().map(|e| simple(e)).collect())]),
                ],
            ),
            "speed" => Spec::word_then(name, {
                let mut next = speed_kinds(false);
                next.push(Spec::arg("speed", ArgType::Float, speed_kinds(true)));
                next
            }),
            "tp" | "teleport" => Spec::word_then(
                name,
                vec![
                    position("x y z"),
                    Spec::arg("target", ArgType::Player, vec![position("x y z"), Spec::arg("destination", ArgType::Player, vec![])]),
                ],
            ),
            "say" | "me" => Spec::word_then(name, vec![Spec::arg("message", ArgType::Text, vec![])]),
            "setblock" => Spec::word_then(name, vec![Spec::arg_then("pos", ArgType::BlockPos, vec![Spec::arg("block", ArgType::BlockState, vec![])])]),
            "give" => Spec::word_then(name, vec![Spec::arg_then("player", ArgType::Player, vec![Spec::arg_then("item", ArgType::Word, vec![Spec::arg("count", ArgType::Integer, vec![])])])]),
            "kill" => Spec::word(name, vec![player()]),
            "xp" => Spec::word_then(name, vec![Spec::arg_then("player", ArgType::Player, vec![Spec::arg("points", ArgType::Integer, vec![])])]),
            "particle" => Spec::word_then(name, vec![Spec::arg_then("name", ArgType::Word, vec![Spec::arg("where and how many", ArgType::Text, vec![])])]),
            "fill" => Spec::word_then(
                name,
                vec![Spec::arg_then("from", ArgType::BlockPos, vec![Spec::arg_then("to", ArgType::BlockPos, vec![Spec::arg("block", ArgType::BlockState, vec![])])])],
            ),
            "summon" => Spec::word_then(name, vec![Spec::arg_then("creature", ArgType::Word, vec![position("x y z")])]),
            "clear" => Spec::word(name, vec![Spec::arg_then("player", ArgType::Player, vec![Spec::arg_then("item", ArgType::Word, vec![Spec::arg("most", ArgType::Integer, vec![])])])]),
            "enchant" => Spec::word_then(name, vec![Spec::arg_then("player", ArgType::Player, vec![Spec::arg_then("enchantment", ArgType::Word, vec![Spec::arg("level", ArgType::Integer, vec![])])])]),
            "title" => Spec::word_then(
                name,
                vec![Spec::arg_then(
                    "player",
                    ArgType::Player,
                    vec![
                        Spec::word_then("title", vec![Spec::arg("text", ArgType::Text, vec![])]),
                        Spec::word_then("subtitle", vec![Spec::arg("text", ArgType::Text, vec![])]),
                        Spec::word_then("actionbar", vec![Spec::arg("text", ArgType::Text, vec![])]),
                        simple("clear"),
                        simple("reset"),
                        Spec::word_then("times", vec![Spec::arg("fade in, stay, fade out", ArgType::Text, vec![])]),
                    ],
                )],
            ),
            "tellraw" => player_then_text(name, "text"),
            "spawnpoint" => Spec::word(name, vec![Spec::arg("player", ArgType::Player, vec![position("x y z")])]),
            "setworldspawn" => Spec::word(name, vec![position("x y z")]),
            "locate" => Spec::word_then(name, ["village", "stronghold", "monument", "mansion", "fortress", "bastion_remnant", "ancient_city", "trial_chambers", "pillager_outpost", "desert_pyramid", "jungle_pyramid", "swamp_hut", "igloo", "shipwreck", "ocean_ruin", "ruined_portal", "mineshaft", "trail_ruins", "end_city", "buried_treasure"].into_iter().map(simple).collect()),
            "worldborder" => Spec::word_then(
                name,
                vec![
                    simple("get"),
                    Spec::word_then("set", vec![Spec::arg("size [seconds]", ArgType::Text, vec![])]),
                    Spec::word_then("add", vec![Spec::arg("blocks [seconds]", ArgType::Text, vec![])]),
                    Spec::word_then("center", vec![Spec::arg("x z", ArgType::Text, vec![])]),
                    Spec::word_then("damage", vec![Spec::word_then("amount", vec![Spec::arg("per block", ArgType::Float, vec![])]), Spec::word_then("buffer", vec![Spec::arg("blocks", ArgType::Float, vec![])])]),
                    Spec::word_then("warning", vec![Spec::word_then("distance", vec![Spec::arg("blocks", ArgType::Integer, vec![])]), Spec::word_then("time", vec![Spec::arg("seconds", ArgType::Integer, vec![])])]),
                ],
            ),
            "scoreboard" => Spec::word_then(
                name,
                vec![
                    Spec::word_then(
                        "objectives",
                        vec![
                            simple("list"),
                            Spec::word_then("add", vec![Spec::arg_then("name", ArgType::Word, crate::scoreboard::CRITERIA.iter().map(|c| Spec::word(c, vec![Spec::arg("display name", ArgType::Text, vec![])])).collect())]),
                            Spec::word_then("remove", vec![Spec::arg("name", ArgType::Word, vec![])]),
                            Spec::word_then("setdisplay", ["list", "sidebar", "below_name"].into_iter().map(|slot| Spec::word(slot, vec![Spec::arg("objective", ArgType::Word, vec![])])).collect()),
                            Spec::word_then("modify", vec![Spec::arg_then("name", ArgType::Word, vec![Spec::word_then("displayname", vec![Spec::arg("text", ArgType::Text, vec![])]), Spec::word_then("rendertype", vec![simple("integer"), simple("hearts")])])]),
                        ],
                    ),
                    Spec::word_then(
                        "players",
                        vec![
                            Spec::word("list", vec![Spec::arg("holder", ArgType::Word, vec![])]),
                            Spec::word_then("get", vec![Spec::arg_then("holder", ArgType::Word, vec![Spec::arg("objective", ArgType::Word, vec![])])]),
                            Spec::word_then("set", vec![Spec::arg_then("holders", ArgType::Word, vec![Spec::arg_then("objective", ArgType::Word, vec![Spec::arg("score", ArgType::Integer, vec![])])])]),
                            Spec::word_then("add", vec![Spec::arg_then("holders", ArgType::Word, vec![Spec::arg_then("objective", ArgType::Word, vec![Spec::arg("amount", ArgType::Integer, vec![])])])]),
                            Spec::word_then("remove", vec![Spec::arg_then("holders", ArgType::Word, vec![Spec::arg_then("objective", ArgType::Word, vec![Spec::arg("amount", ArgType::Integer, vec![])])])]),
                            Spec::word_then("reset", vec![Spec::arg_then("holders", ArgType::Word, vec![Spec::arg("objective", ArgType::Word, vec![])])]),
                        ],
                    ),
                ],
            ),
            "team" => Spec::word_then(
                name,
                vec![
                    Spec::word("list", vec![Spec::arg("team", ArgType::Word, vec![])]),
                    Spec::word_then("add", vec![Spec::arg_then("team", ArgType::Word, vec![Spec::arg("display name", ArgType::Text, vec![])])]),
                    Spec::word_then("remove", vec![Spec::arg("team", ArgType::Word, vec![])]),
                    Spec::word_then("empty", vec![Spec::arg("team", ArgType::Word, vec![])]),
                    Spec::word_then("join", vec![Spec::arg_then("team", ArgType::Word, vec![Spec::arg("members", ArgType::Text, vec![])])]),
                    Spec::word_then("leave", vec![Spec::arg("members", ArgType::Text, vec![])]),
                    Spec::word_then("modify", vec![Spec::arg_then("team", ArgType::Word, ["displayName", "color", "prefix", "suffix", "friendlyFire", "seeFriendlyInvisibles", "nametagVisibility", "collisionRule"].into_iter().map(|o| Spec::word_then(o, vec![Spec::arg("value", ArgType::Text, vec![])])).collect())]),
                ],
            ),
            "bossbar" => Spec::word_then(
                name,
                vec![
                    simple("list"),
                    Spec::word_then("add", vec![Spec::arg_then("id", ArgType::Word, vec![Spec::arg("name", ArgType::Text, vec![])])]),
                    Spec::word_then("remove", vec![Spec::arg("id", ArgType::Word, vec![])]),
                    Spec::word_then("get", vec![Spec::arg_then("id", ArgType::Word, ["value", "max", "visible", "players"].into_iter().map(simple).collect())]),
                    Spec::word_then("set", vec![Spec::arg_then("id", ArgType::Word, ["name", "color", "style", "value", "max", "visible", "players"].into_iter().map(|f| Spec::word_then(f, vec![Spec::arg("value", ArgType::Text, vec![])])).collect())]),
                ],
            ),
            _ => Spec::word(name, vec![]),
        })
        .collect()
}

/// The commands announced to clients; keep in sync with [`run`].
pub const NAMES: [&str; 72] = ["op", "deop", "kick", "ban", "pardon", "unban", "banlist", "whitelist", "msg", "tell", "w", "r", "broadcast", "bc", "stop", "save-all", "reload", "plugins", "pl", "ops", "xp", "give", "kill", "time", "day", "night", "noon", "midnight", "weather", "sun", "rain", "thunder", "speed", "tp", "teleport", "say", "me", "help", "list", "light", "seed", "tps", "mspt", "lag", "memory", "uptime", "ping", "version", "gamemode", "gm", "gmc", "gms", "gmsp", "gma", "setblock", "fill", "particle", "gamerule", "difficulty", "effect", "summon", "clear", "enchant", "title", "tellraw", "spawnpoint", "setworldspawn", "locate", "worldborder", "bossbar", "scoreboard", "team"];

/// What `/help` lists: the topic, how to type it, what it does, and other names it goes by.
const HELP: [(&str, &str, &str, &str); 52] = [
    ("Chat", "/help [page | topic | command]", "this list, or one topic or command in full", "/?"),
    ("Chat", "/list", "who is online", ""),
    ("Chat", "/msg <player> <message>", "tell one player something privately", "/tell, /w"),
    ("Chat", "/r <message>", "answer whoever last messaged you", ""),
    ("Chat", "/me <action>", "say something about yourself", ""),
    ("Chat", "/say <message>", "tell everyone something, in your name", ""),
    ("Chat", "/broadcast <message>", "announce something to everyone", "/bc"),
    ("Player", "/gamemode <mode> [player]", "creative, survival, spectator or adventure", "/gm, /gmc, /gms, /gmsp, /gma"),
    ("Player", "/tp <x y z | player> [x y z | player]", "teleport yourself or another player (~ means here)", "/teleport"),
    ("Player", "/speed <0-10> [walk|fly] [player]", "how fast a player walks or flies (1 is normal)", ""),
    ("Player", "/give <player> <item> [count]", "put items in a player's inventory", ""),
    ("Player", "/xp <player> <points>", "give a player experience points", ""),
    ("Player", "/effect <give|clear> <player> [effect] [seconds] [level]", "give a player an effect (e.g. speed 60 2), or take them away", ""),
    ("Player", "/kill [player]", "kill a player in survival or adventure", ""),
    ("Player", "/clear [player] [item] [most]", "take items out of a player's inventory", ""),
    ("Player", "/enchant <player> <enchantment> [level]", "enchant what a player holds", ""),
    ("Player", "/spawnpoint [player] [x y z]", "where a player comes back after dying", ""),
    ("Chat", "/title <player> <title|subtitle|actionbar|clear|reset|times> ...", "words across a player's screen", ""),
    ("Chat", "/tellraw <player> <text>", "a message (plain, with & codes, or JSON text)", ""),
    ("World", "/summon <creature> [x y z]", "make a creature, e.g. /summon zombie", ""),
    ("World", "/setworldspawn [x y z]", "where new players appear", ""),
    ("World", "/locate <structure>", "the nearest village, stronghold, monument...", ""),
    ("World", "/worldborder <get|set|add|center|damage|warning> ...", "the edge of the world, e.g. /worldborder set 2000", ""),
    ("World", "/bossbar <add|remove|list|get|set> ...", "bars across the top of the screen", ""),
    ("World", "/scoreboard <objectives|players> ...", "scores, shown in the sidebar, the player list or below names", ""),
    ("World", "/team <list|add|remove|empty|join|leave|modify> ...", "teams: colours, prefixes, friendly fire, name tags", ""),
    ("World", "/time <set|add|query> [value]", "day, noon, night, midnight or a number of ticks", "/day, /noon, /night, /midnight"),
    ("World", "/weather <clear|rain|thunder>", "change the weather", "/sun, /rain, /thunder"),
    ("World", "/setblock <x y z> <block>", "change one block, e.g. oak_stairs[facing=east]", ""),
    ("World", "/fill <x y z> <x y z> <block>", "fill a box with a block (up to 32768)", ""),
    ("World", "/particle <name> [x y z] [dx dy dz] [speed] [count] [details]", "show particles, e.g. /particle dust ~ ~1 ~ 0.5 0.5 0.5 0 40 ff0000", ""),
    ("World", "/gamerule [rule] [value]", "list the game rules, or show or set one, e.g. /gamerule keep_inventory true", ""),
    ("World", "/difficulty [peaceful|easy|normal|hard]", "show or set the difficulty", ""),
    ("World", "/seed", "the number this world was made from", ""),
    ("World", "/light", "the light level where you stand", ""),
    ("Server", "/tps", "ticks per second, last 1, 5 and 15 minutes (20 is perfect)", ""),
    ("Server", "/mspt", "how long ticks take (under 50 ms keeps up)", ""),
    ("Server", "/lag", "tick rate, tick time, memory and uptime together", ""),
    ("Server", "/memory", "memory the server uses", "/mem"),
    ("Server", "/uptime", "how long the server has been running", ""),
    ("Server", "/ping", "your connection delay", ""),
    ("Server", "/version", "the Titan and Minecraft versions", "/about, /ver"),
    ("Server", "/plugins", "plugins loaded (Titan has its features built in)", "/pl"),
    ("Admin", "/op <player>", "make a player an operator (ops.txt)", ""),
    ("Admin", "/deop <player>", "take a player's operator rights away", ""),
    ("Admin", "/ops", "list the operators", ""),
    ("Admin", "/kick <player> [reason]", "send a player off the server", ""),
    ("Admin", "/ban <player> [reason]", "keep a player off (banned.txt)", ""),
    ("Admin", "/pardon <player>", "let a banned player back; /banlist lists them", "/unban"),
    ("Admin", "/whitelist <on|off|add|remove|list|reload>", "who may join while it is on (whitelist.txt)", ""),
    ("Admin", "/save-all", "save the world and players now; /reload reads the lists again", ""),
    ("Admin", "/stop", "save everything and stop the server", ""),
];

/// How many commands one page of `/help` shows in chat.
const HELP_PAGE: usize = 8;

/// The command an entry of [`HELP`] is for.
fn help_name(usage: &str) -> &str {
    usage.trim_start_matches('/').split([' ', ',']).next().unwrap_or_default()
}

/// `/help [page | topic | command]`: the commands whoever asks may use, by topic.
fn help(command: &str, ctx: &Context<'_>) -> Vec<String> {
    // The commands plugins added come last, under their own topic.
    let added: Vec<(String, String)> = ctx.server.map(|s| s.plugins.commands()).unwrap_or_default().into_iter().filter(|c| ctx.op || !c.op_only).map(|c| (format!("/{}", c.name), c.help)).collect();
    let mut shown: Vec<(&str, &str, &str, &str)> = HELP.iter().copied().filter(|e| allowed(help_name(e.1), ctx)).collect();
    shown.extend(added.iter().map(|(usage, what)| ("Plugins", usage.as_str(), what.as_str(), "")));
    let line = |e: &(&str, &str, &str, &str)| format!("§b{} §8- §7{}", e.1, e.2);
    let arg = command.split_whitespace().nth(1).map(|w| w.trim_start_matches('/').to_ascii_lowercase());
    // One command in full, found by any of its names.
    if let Some(word) = arg.as_deref().filter(|w| w.parse::<usize>().is_err()) {
        // A topic first (so "plugins" lists the plugins' commands), then a command.
        let topic: Vec<String> = shown.iter().filter(|e| e.0.eq_ignore_ascii_case(word)).map(&line).collect();
        if !topic.is_empty() {
            let mut lines = vec![format!("# {} commands", shown.iter().find(|e| e.0.eq_ignore_ascii_case(word)).map_or("", |e| e.0))];
            lines.extend(topic);
            return lines;
        }
        if let Some(e) = shown.iter().find(|e| help_name(e.1) == word || e.3.split(", ").any(|alias| alias.trim_start_matches('/') == word)) {
            let mut lines = vec![format!("# {}", e.1), format!("§7{}", e.2)];
            if !e.3.is_empty() {
                lines.push(format!("§8Also: §7{}", e.3));
            }
            lines.push("§8<> is needed, [] is optional.".to_owned());
            return lines;
        }
        return vec![format!("! No command or topic called {word}. Try /help, or /help <command>.")];
    }
    // The console has room for the whole list at once.
    let per_page = if ctx.name == CONSOLE { shown.len().max(1) } else { HELP_PAGE };
    let pages = shown.len().div_ceil(per_page).max(1);
    let page = match arg.as_deref().map(str::parse::<usize>) {
        None => 1,
        Some(Ok(n)) if (1..=pages).contains(&n) => n,
        Some(_) => return vec![format!("! There are pages 1 to {pages}: /help <page>")],
    };
    let mut lines = vec![if pages > 1 { format!("# Titan commands §7(page {page} of {pages})") } else { "# Titan commands".to_owned() }];
    let mut topic = "";
    for e in shown.iter().skip((page - 1) * per_page).take(per_page) {
        if e.0 != topic {
            topic = e.0;
            lines.push(format!("§e{topic}"));
        }
        lines.push(format!(" {}", line(e)));
    }
    let mut topics: Vec<&str> = shown.iter().map(|e| e.0).collect();
    topics.dedup();
    let next = if page < pages { format!("§7/help {}§8 for more, ", page + 1) } else { String::new() };
    lines.push(format!("§8{next}§7/help <command>§8 for one in full, or a topic: §7{}", topics.join(", ").to_lowercase()));
    lines
}

/// `/gamemode <mode> [player]`, `/gm <mode> [player]` and the shortcuts
/// `/gmc`, `/gms`, `/gmsp` and `/gma` (which take just a player).
fn gamemode(command: &str, ctx: &Context<'_>) -> Vec<String> {
    let mut words = command.split_whitespace();
    let used = words.next().unwrap_or_default().to_ascii_lowercase();
    let wanted = match used.as_str() {
        "gmc" => "c",
        "gms" => "s",
        "gmsp" => "sp",
        "gma" => "a",
        _ => match words.next() {
            Some(word) => word,
            None => return vec!["! Usage: /gamemode <creative|survival|spectator|adventure> [player], or /gm c|s|sp|a".to_owned()],
        },
    };
    let (mode, label) = match wanted.to_ascii_lowercase().as_str() {
        "creative" | "c" => (1, "Creative"),
        "survival" | "s" => (0, "Survival"),
        "spectator" | "sp" => (3, "Spectator"),
        "adventure" | "a" => (2, "Adventure"),
        other => return vec![format!("! Unknown game mode: {other} (use creative or c, survival or s, spectator or sp, adventure or a)")],
    };
    let target = words.next().unwrap_or(ctx.name);
    match ctx.players.set_game_mode(target, mode) {
        Some(name) => vec![format!("Set §f{name}§r's game mode to §a{label}§r")],
        None => vec![crate::lang::tr_with("no_player", &[("name", target)])],
    }
}

/// Runs `/command` (given without the slash) and returns the reply lines.
pub fn run(command: &str, ctx: &Context<'_>) -> Vec<String> {
    // Commands may be typed in any letter case.
    let name = command.split_whitespace().next().unwrap_or_default().to_ascii_lowercase();
    // A plugin may stop any command before it runs.
    if let Some(server) = ctx.server {
        if !name.is_empty() && server.plugins.on_command_any(server, ctx.name, command) {
            return Vec::new();
        }
    }
    match name.as_str() {
        _ if !allowed(&name, ctx) && !name.is_empty() && NAMES.contains(&name.as_str()) => vec![format!("! You may not use /{name}. Ask an operator (operators are listed in ops.txt).")],
        "help" | "?" => help(command, ctx),
        "op" | "deop" => op(command, ctx),
        "ops" => {
            let ops = crate::access::names_on(crate::access::List::Ops);
            if ops.is_empty() {
                return vec!["There are no operators. §7Type \"op <name>\" in the console to make one.".to_owned()];
            }
            vec![format!("There {} §a{}§r operator{}: §f{}", if ops.len() == 1 { "is" } else { "are" }, ops.len(), if ops.len() == 1 { "" } else { "s" }, ops.join("§r, §f"))]
        }
        "kick" => kick(command, ctx),
        "ban" => ban(command, ctx),
        "pardon" | "unban" => pardon(command),
        "banlist" => {
            let banned = crate::access::names_on(crate::access::List::Banned);
            if banned.is_empty() {
                return vec!["There are no bans".to_owned()];
            }
            vec![format!("There {} §a{}§r ban{}: §f{}", if banned.len() == 1 { "is" } else { "are" }, banned.len(), if banned.len() == 1 { "" } else { "s" }, banned.join("§r, §f"))]
        }
        "whitelist" => whitelist(command, ctx),
        "msg" | "tell" | "w" | "r" => message(command, ctx),
        "broadcast" | "bc" => {
            let text = command.split_once(char::is_whitespace).map_or("", |(_, rest)| rest.trim());
            if text.is_empty() {
                return vec!["! Usage: /broadcast <message>".to_owned()];
            }
            tracing::info!("§d[Broadcast]§r {text}");
            ctx.players.broadcast_everywhere(crate::players::frame(&titan_protocol::packets::play::SystemChat::styled(format!("§d[Broadcast]§r {text}"))));
            Vec::new()
        }
        "plugins" | "pl" => {
            let names = ctx.server.map(|s| s.plugins.names()).unwrap_or_default();
            if names.is_empty() {
                vec!["Plugins (0): §7none loaded. WebAssembly plugins (.wasm) go in the plugins folder.".to_owned()]
            } else {
                vec![format!("Plugins ({}): §a{}", names.len(), names.join("§r, §a"))]
            }
        }
        "stop" => match ctx.server {
            Some(server) => {
                server.request_stop();
                if ctx.name == CONSOLE {
                    Vec::new()
                } else {
                    tracing::info!("§7[{}: stopping the server]", ctx.name);
                    vec!["Stopping the server...".to_owned()]
                }
            }
            None => needs_server(),
        },
        "save-all" => match ctx.server {
            Some(server) => {
                server.request_save();
                vec!["Saving the game (this may take a moment!)".to_owned()]
            }
            None => needs_server(),
        },
        "reload" => match crate::access::reload() {
            Ok(()) => {
                if let Some(server) = ctx.server {
                    server.plugins.reload(server);
                }
                vec!["Read ops.txt, banned.txt and whitelist.txt again, and loaded the plugins again. §7(titan.toml is read when the server starts.)".to_owned()]
            }
            Err(err) => vec![format!("! {err}")],
        },
        "list" => {
            let names = ctx.players.names();
            vec![format!(
                "There are §a{}§r of a max of §a{}§r players online: §f{}",
                names.len(),
                ctx.players.max(),
                names.join("§r, §f")
            )]
        }
        "light" => {
            let (x, y, z) = (
                ctx.position.0.floor() as i32,
                ctx.position.1.floor() as i32,
                ctx.position.2.floor() as i32,
            );
            match ctx.world.light_at(x, y, z) {
                Some((sky, block)) => vec![format!(
                    "Light at §f{x} {y} {z}§r as the server computed it: sky §e{sky}§r, block §e{block}§r. \
                     §7Compare with Client Light on the F3 screen."
                )],
                None => vec!["You are outside the world.".to_owned()],
            }
        }
        "tps" => tps(ctx),
        "mspt" => mspt(ctx),
        "lag" => lag(ctx),
        "memory" | "mem" => memory(ctx),
        "uptime" => uptime(ctx),
        "ping" => match ctx.latency {
            Some(ms) => vec![format!("Your ping is {}{ms} ms§r.", if ms < 100 { "§a" } else if ms < 250 { "§e" } else { "§c" })],
            None => vec!["Your ping has not been measured yet; try again in a few seconds.".to_owned()],
        },
        "version" | "about" | "ver" => version(ctx),
        "gamemode" | "gm" | "gmc" | "gms" | "gmsp" | "gma" => gamemode(command, ctx),
        "seed" => vec![format!("Seed: §a{}§r (§7{} world§r)", ctx.world.seed() as i64, ctx.world.kind().name())],
        "setblock" | "fill" => build(command, ctx),
        "particle" => particle(command, ctx),
        "gamerule" => gamerule(command, ctx),
        "difficulty" => difficulty(command, ctx),
        "effect" => effect(command, ctx),
        "give" => give(command, ctx),
        "kill" => kill(command, ctx),
        "xp" => xp(command, ctx),
        "time" => time(command, ctx),
        "day" => time("time set day", ctx),
        "noon" => time("time set noon", ctx),
        "night" => time("time set night", ctx),
        "midnight" => time("time set midnight", ctx),
        "weather" => weather(command, ctx),
        "sun" => weather("weather clear", ctx),
        "rain" => weather("weather rain", ctx),
        "thunder" => weather("weather thunder", ctx),
        "speed" => speed(command, ctx),
        "tp" | "teleport" => teleport(command, ctx),
        "say" | "me" => say(command, ctx),
        "summon" | "clear" | "enchant" | "title" | "tellraw" | "spawnpoint" | "setworldspawn" | "locate" | "worldborder" | "bossbar" | "scoreboard" | "team" => {
            let words: Vec<&str> = command.split_whitespace().collect();
            let done = match name.as_str() {
                "summon" => crate::admin::summon(&words, ctx),
                "clear" => crate::admin::clear(&words, ctx),
                "enchant" => crate::admin::enchant(&words, ctx),
                "title" => crate::admin::title(command, ctx),
                "tellraw" => crate::admin::tellraw(command, ctx),
                "spawnpoint" => crate::admin::spawnpoint(&words, ctx),
                "setworldspawn" => crate::admin::setworldspawn(&words, ctx),
                "locate" => crate::admin::locate(&words, ctx),
                "worldborder" => crate::admin::worldborder(&words, ctx),
                "scoreboard" => crate::scoreboard::command(command, ctx),
                "team" => crate::scoreboard::team_command(command, ctx),
                _ => crate::admin::bossbar(command, ctx),
            };
            match done {
                Ok(line) if line.is_empty() => Vec::new(),
                Ok(line) => vec![line],
                Err(line) => vec![line],
            }
        }
        "" => vec![crate::lang::tr("type_help")],
        other => match ctx.server.and_then(|s| s.plugins.command(s, ctx.name, command, ctx.op)) {
            Some(lines) => lines,
            None => vec![crate::lang::tr_with("unknown_command", &[("name", other)])],
        },
    }
}

/// Whether whoever ran a command may use it.
fn allowed(name: &str, ctx: &Context<'_>) -> bool {
    ctx.op || ctx.server.map_or_else(|| crate::config::PUBLIC_COMMANDS.contains(&name), |s| s.config.is_public(name))
}

/// The commands a player may use, the plugins' among them.
pub fn tree_for(server: &crate::state::Shared, op: bool) -> Vec<Spec> {
    let mut specs = tree(&|command| op || server.config.is_public(command));
    for command in server.plugins.commands().into_iter().filter(|c| op || !c.op_only) {
        specs.push(Spec::word(intern(&command.name), vec![Spec::arg("arguments", ArgType::Text, vec![])]));
    }
    specs
}

/// A command name kept for good, as the command tree takes them (each name is kept once).
fn intern(name: &str) -> &'static str {
    static NAMES: std::sync::Mutex<Vec<&'static str>> = std::sync::Mutex::new(Vec::new());
    let mut names = NAMES.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(found) = names.iter().find(|n| **n == name) {
        return found;
    }
    let kept: &'static str = Box::leak(name.to_owned().into_boxed_str());
    names.push(kept);
    kept
}

/// Sends a player the commands they may use and their operator level (which the F3 debug keys go by).
pub fn send_permissions(server: &crate::state::Shared, name: &str) {
    let Some((entity_id, spelt)) = server.players.entity_of(name) else { return };
    let op = crate::access::is_op(&spelt);
    let tree = tree_for(server, op);
    server.players.send_to(entity_id, crate::players::frame(&titan_protocol::packets::play::Commands { commands: tree }));
    server.players.send_to(entity_id, crate::players::frame(&titan_protocol::packets::play::EntityEvent { entity_id, event: if op { 28 } else { 24 } }));
}

fn op(command: &str, ctx: &Context<'_>) -> Vec<String> {
    let making = command.split_whitespace().next().is_some_and(|w| w.eq_ignore_ascii_case("op"));
    let Some(who) = command.split_whitespace().nth(1) else { return vec![format!("! Usage: /{} <player>", if making { "op" } else { "deop" })] };
    // The name as the player spells it, when they are online.
    let spelt = ctx.players.uuid_of(who).map_or_else(|| who.to_owned(), |(_, s)| s);
    match crate::access::set(crate::access::List::Ops, &spelt, making) {
        Ok(true) => {
            if let Some(server) = ctx.server {
                send_permissions(server, &spelt);
                if let Some((entity_id, _)) = ctx.players.entity_of(&spelt) {
                    let note = if making { "§eYou are now a server operator" } else { "§eYou are no longer a server operator" };
                    ctx.players.send_to(entity_id, crate::players::frame(&titan_protocol::packets::play::SystemChat::styled(note.to_owned())));
                }
            }
            let line = if making { format!("Made §f{spelt}§r a server operator") } else { format!("Made §f{spelt}§r no longer a server operator") };
            if ctx.name != CONSOLE {
                tracing::info!("§7[{}: {}]", ctx.name, line.replace("§f", "").replace("§r", ""));
            }
            vec![line]
        }
        Ok(false) => vec![if making { format!("! {spelt} is already an operator") } else { format!("! {spelt} is not an operator") }],
        Err(err) => vec![format!("! {err}")],
    }
}

/// The text after the first `skip` words.
fn rest_after(command: &str, skip: usize) -> &str {
    let mut rest = command.trim();
    for _ in 0..skip {
        rest = rest.split_once(char::is_whitespace).map_or("", |(_, r)| r.trim_start());
    }
    rest.trim()
}

fn kick(command: &str, ctx: &Context<'_>) -> Vec<String> {
    let Some(who) = command.split_whitespace().nth(1) else { return vec!["! Usage: /kick <player> [reason]".to_owned()] };
    let reason = match rest_after(command, 2) {
        "" => "Kicked by an operator",
        text => text,
    };
    match ctx.players.kick(who, reason) {
        Some(spelt) => vec![format!("Kicked §f{spelt}§r: {reason}")],
        None => vec![crate::lang::tr_with("no_player", &[("name", who)])],
    }
}

fn ban(command: &str, ctx: &Context<'_>) -> Vec<String> {
    let Some(who) = command.split_whitespace().nth(1) else { return vec!["! Usage: /ban <player> [reason]".to_owned()] };
    let spelt = ctx.players.uuid_of(who).map_or_else(|| who.to_owned(), |(_, s)| s);
    let reason = match rest_after(command, 2) {
        "" => crate::lang::tr("banned"),
        text => text.to_owned(),
    };
    match crate::access::set(crate::access::List::Banned, &spelt, true) {
        Ok(changed) => {
            ctx.players.kick(&spelt, &reason);
            vec![if changed { format!("Banned §f{spelt}§r: {reason}") } else { format!("! {spelt} is already banned") }]
        }
        Err(err) => vec![format!("! {err}")],
    }
}

fn pardon(command: &str) -> Vec<String> {
    let Some(who) = command.split_whitespace().nth(1) else { return vec!["! Usage: /pardon <player>".to_owned()] };
    match crate::access::set(crate::access::List::Banned, who, false) {
        Ok(true) => vec![format!("Unbanned §f{who}")],
        Ok(false) => vec![format!("! {who} is not banned")],
        Err(err) => vec![format!("! {err}")],
    }
}

fn whitelist(command: &str, ctx: &Context<'_>) -> Vec<String> {
    use crate::access::List;
    let words: Vec<&str> = command.split_whitespace().skip(1).collect();
    let lower: Vec<String> = words.iter().map(|w| w.to_ascii_lowercase()).collect();
    match lower.iter().map(String::as_str).collect::<Vec<_>>().as_slice() {
        ["on"] => {
            crate::access::set_whitelist(true);
            // Those online who are not on it go, if the server is set to do that.
            if ctx.server.is_none_or(|s| s.config.enforce_whitelist) {
                for name in ctx.players.names() {
                    if !crate::access::is_whitelisted(&name) {
                        ctx.players.kick(&name, &crate::lang::tr("not_whitelisted"));
                    }
                }
            }
            vec!["The whitelist is now §aon§r. §7(Until the server stops; set whitelist = true in titan.toml to keep it on.)".to_owned()]
        }
        ["off"] => {
            crate::access::set_whitelist(false);
            vec!["The whitelist is now §coff§r. §7(Until the server stops; titan.toml decides at the next start.)".to_owned()]
        }
        ["list"] => {
            let names = crate::access::names_on(List::Whitelist);
            vec![format!("The whitelist is {} and has §a{}§r player{}: §f{}", if crate::access::whitelist_on() { "§aon§r" } else { "§coff§r" }, names.len(), if names.len() == 1 { "" } else { "s" }, names.join("§r, §f"))]
        }
        ["reload"] => match crate::access::reload() {
            Ok(()) => vec!["Read whitelist.txt again".to_owned()],
            Err(err) => vec![format!("! {err}")],
        },
        [verb @ ("add" | "remove"), _] => {
            let adding = *verb == "add";
            let who = words[1];
            match crate::access::set(List::Whitelist, who, adding) {
                Ok(true) => vec![if adding { format!("Added §f{who}§r to the whitelist") } else { format!("Removed §f{who}§r from the whitelist") }],
                Ok(false) => vec![if adding { format!("! {who} is already on the whitelist") } else { format!("! {who} is not on the whitelist") }],
                Err(err) => vec![format!("! {err}")],
            }
        }
        _ => vec!["! Usage: /whitelist <on|off|list|reload> or /whitelist <add|remove> <player>".to_owned()],
    }
}

/// Who each player last swapped private messages with, for `/r`.
static LAST_MESSAGED: std::sync::Mutex<Option<std::collections::HashMap<String, String>>> = std::sync::Mutex::new(None);

/// `/msg <player> <message>` and `/r <message>`.
fn message(command: &str, ctx: &Context<'_>) -> Vec<String> {
    let replying = command.split_whitespace().next().is_some_and(|w| w.eq_ignore_ascii_case("r"));
    let (who, text) = if replying {
        let last = LAST_MESSAGED.lock().unwrap_or_else(|e| e.into_inner()).as_ref().and_then(|m| m.get(&ctx.name.to_lowercase()).cloned());
        let Some(who) = last else { return vec!["! Nobody has messaged you yet".to_owned()] };
        (who, rest_after(command, 1))
    } else {
        let Some(who) = command.split_whitespace().nth(1) else { return vec!["! Usage: /msg <player> <message>".to_owned()] };
        (who.to_owned(), rest_after(command, 2))
    };
    if text.is_empty() {
        return vec![if replying { "! Usage: /r <message>".to_owned() } else { "! Usage: /msg <player> <message>".to_owned() }];
    }
    let to_console = who.eq_ignore_ascii_case(CONSOLE);
    let spelt = if to_console {
        CONSOLE.to_owned()
    } else {
        let Some((entity_id, spelt)) = ctx.players.entity_of(&who) else { return vec![crate::lang::tr_with("no_player", &[("name", &who)])] };
        let line = format!("§7§o{} whispers to you: {text}", ctx.name);
        ctx.players.send_to(entity_id, crate::players::frame(&titan_protocol::packets::play::SystemChat::styled(line)));
        spelt
    };
    tracing::info!("§7[{} -> {spelt}] {text}", ctx.name);
    let mut last = LAST_MESSAGED.lock().unwrap_or_else(|e| e.into_inner());
    let map = last.get_or_insert_with(Default::default);
    map.insert(spelt.to_lowercase(), ctx.name.to_owned());
    map.insert(ctx.name.to_lowercase(), spelt.clone());
    vec![format!("§7§oYou whisper to {spelt}: {text}")]
}

const SPEED_USAGE: &str = "! Usage: /speed <0-10> [walk|fly] [player]";

fn time(command: &str, ctx: &Context<'_>) -> Vec<String> {
    let Some(server) = ctx.server else { return needs_server() };
    let words: Vec<&str> = command.split_whitespace().skip(1).collect();
    let number = |w: &str| w.parse::<i64>().ok();
    match words.as_slice() {
        ["set", what] => {
            let ticks = match what.to_ascii_lowercase().as_str() {
                "day" => 1000,
                "noon" => 6000,
                "night" => 13000,
                "midnight" => 18000,
                other => match number(other) {
                    Some(n) => n,
                    None => return vec![format!("! Not a time: {other} (use day, noon, night, midnight or a number of ticks)")],
                },
            };
            server.set_day_time(ticks);
            vec![format!("Set the time to §a{}", server.day_time())]
        }
        ["add", n] => match number(n) {
            Some(n) => {
                server.add_day_time(n);
                vec![format!("Set the time to §a{}", server.day_time())]
            }
            None => vec![format!("! Not a number: {n}")],
        },
        ["query"] | ["query", "daytime"] => vec![format!("The time is §a{}", server.day_time())],
        ["query", "gametime"] => vec![format!("The game time is §a{}", server.world_ticks())],
        _ => vec!["! Usage: /time set <day|noon|night|midnight|ticks>, /time add <ticks>, /time query [daytime|gametime]".to_owned()],
    }
}

fn weather(command: &str, ctx: &Context<'_>) -> Vec<String> {
    let Some(server) = ctx.server else { return needs_server() };
    match command.split_whitespace().nth(1).map(str::to_ascii_lowercase).as_deref() {
        Some("clear" | "sun") => {
            server.set_weather(0);
            vec!["Set the weather to §aclear".to_owned()]
        }
        Some("rain") => {
            server.set_weather(1);
            vec!["Set the weather to §arain".to_owned()]
        }
        Some("thunder") => {
            server.set_weather(2);
            vec!["Set the weather to §athunder".to_owned()]
        }
        _ => vec!["! Usage: /weather <clear|rain|thunder>".to_owned()],
    }
}

fn speed(command: &str, ctx: &Context<'_>) -> Vec<String> {
    let words: Vec<&str> = command.split_whitespace().skip(1).collect();
    let (mut kind, mut value, mut target) = (None, None, None);
    for word in &words {
        match word.to_ascii_lowercase().as_str() {
            "walk" | "fly" => kind = Some(word.to_ascii_lowercase()),
            w if value.is_none() && w.parse::<f32>().is_ok() => value = w.parse::<f32>().ok(),
            _ => target = Some(*word),
        }
    }
    let Some(value) = value else { return vec![SPEED_USAGE.to_owned()] };
    if !(0.0..=10.0).contains(&value) {
        return vec![SPEED_USAGE.to_owned()];
    }
    let target = target.unwrap_or(ctx.name);
    let (walk, fly, either) = match kind.as_deref() {
        Some("walk") => (Some(value), None, None),
        Some("fly") => (None, Some(value), None),
        _ => (None, None, Some(value)),
    };
    match ctx.players.set_speed(target, walk, fly, either) {
        Some(name) => vec![format!("Set §f{name}§r's {} speed to §a{value}§r (§7walk or fly: say which with /speed <n> walk|fly§r)", kind.as_deref().unwrap_or("current"))],
        None => vec![crate::lang::tr_with("no_player", &[("name", target)])],
    }
}

/// `/gamerule`: every rule and its value; `/gamerule <rule>`: one;
/// `/gamerule <rule> <value>`: sets it.
fn gamerule(command: &str, ctx: &Context<'_>) -> Vec<String> {
    let Some(server) = ctx.server else { return vec!["! Only on a running server".to_owned()] };
    let rules = &server.rules;
    let words: Vec<&str> = command.split_whitespace().skip(1).collect();
    match words.as_slice() {
        [] => {
            let mut out = vec!["Game rules (§7grey: kept, but not used by Titan yet§r):".to_owned()];
            let listed: Vec<String> = crate::gamerules::RULES
                .iter()
                .map(|(rule, ..)| {
                    let value = rules.get(rule).unwrap_or_default();
                    if crate::gamerules::USED.contains(rule) { format!("{rule}=§a{value}§r") } else { format!("§7{rule}={value}§r") }
                })
                .collect();
            out.extend(listed.chunks(4).map(|c| c.join(", ")));
            out
        }
        [rule] => {
            let rule = rule.strip_prefix("minecraft:").unwrap_or(rule);
            match rules.get(rule) {
                Some(value) => vec![format!("Game rule {rule} is currently set to: §a{value}")],
                None => vec![format!("! No game rule called {rule}")],
            }
        }
        [rule, value] => match rules.set(rule, value) {
            Ok(now) => {
                let rule = rule.strip_prefix("minecraft:").unwrap_or(rule);
                // What the client shows itself follows at once.
                if rule == "immediate_respawn" {
                    server.players.broadcast_everywhere(crate::players::frame(&titan_protocol::packets::play::GameEvent { event: 11, value: if now == "true" { 1.0 } else { 0.0 } }));
                }
                if rule == "advance_time" {
                    server.players.broadcast_everywhere(server.time_frame());
                }
                tracing::info!("§7[{}: set the game rule {rule} to {now}]", ctx.name);
                let note = if crate::gamerules::USED.contains(&rule) { "" } else { " §7(kept, but Titan does not use it yet)" };
                vec![format!("Game rule {rule} is now set to: §a{now}§r{note}")]
            }
            Err(e) => vec![format!("! {e}")],
        },
        _ => vec!["! Usage: /gamerule [rule] [value]".to_owned()],
    }
}

/// `/effect give <player> <effect> [seconds] [level]` and `/effect clear <player> [effect]`.
fn effect(command: &str, ctx: &Context<'_>) -> Vec<String> {
    const USAGE: &str = "! Usage: /effect give <player> <effect> [seconds] [level], or /effect clear <player> [effect]";
    let words: Vec<&str> = command.split_whitespace().skip(1).collect();
    let (action, who) = match words.as_slice() {
        [action, who, ..] => (*action, *who),
        _ => return vec![USAGE.to_owned()],
    };
    let who = if who == "@s" { ctx.name } else { who };
    let Some((uuid, name)) = ctx.players.uuid_of(who) else { return vec![format!("! No player called {who}")] };
    match (action, words.get(2)) {
        ("give", Some(effect)) => {
            let Some(id) = crate::effects::effect_id(effect) else { return vec![format!("! No effect called {effect}")] };
            let seconds: i32 = words.get(3).and_then(|s| s.parse().ok()).unwrap_or(30);
            let level: u8 = words.get(4).and_then(|s| s.parse::<u8>().ok()).unwrap_or(1).clamp(1, 255);
            let ticks = if seconds <= 0 { -1 } else { seconds.saturating_mul(20) };
            ctx.players.give_effect(uuid, crate::effects::Effect { id, amplifier: level - 1, ticks });
            vec![format!("Gave {} {} to {name}", crate::effects::EFFECTS[usize::from(id)], level)]
        }
        ("clear", effect) => {
            let id = match effect {
                Some(e) => match crate::effects::effect_id(e) {
                    Some(id) => id,
                    None => return vec![format!("! No effect called {e}")],
                },
                None => 255,
            };
            ctx.players.give_effect(uuid, crate::effects::Effect { id, amplifier: 0, ticks: 0 });
            vec![format!("Took effects away from {name}")]
        }
        _ => vec![USAGE.to_owned()],
    }
}

/// `/difficulty`: the difficulty; `/difficulty <level>`: sets it.
fn difficulty(command: &str, ctx: &Context<'_>) -> Vec<String> {
    let Some(server) = ctx.server else { return vec!["! Only on a running server".to_owned()] };
    let words: Vec<&str> = command.split_whitespace().skip(1).collect();
    match words.as_slice() {
        [] => vec![format!("The difficulty is §a{}", server.rules.difficulty_name())],
        [level] => {
            let before = server.rules.difficulty_name();
            match server.rules.set_difficulty(level) {
                Ok(now) if now == before => vec![format!("! The difficulty is already {now}")],
                Ok(now) => {
                    server.players.broadcast_everywhere(crate::players::frame(&crate::gamerules::difficulty_packet(&server.rules)));
                    tracing::info!("§7[{}: set the difficulty to {now}]", ctx.name);
                    vec![format!("The difficulty has been set to §a{now}")]
                }
                Err(e) => vec![format!("! {e}")],
            }
        }
        _ => vec!["! Usage: /difficulty [peaceful|easy|normal|hard]".to_owned()],
    }
}

/// `/particle <name> [x y z] [dx dy dz] [speed] [count] [details]`: any of the
/// game's particles, where the player stands unless told otherwise. The
/// details are what some particles need: a block, an item, or a colour
/// (`ff8800`) and size.
fn particle(command: &str, ctx: &Context<'_>) -> Vec<String> {
    const USAGE: &str = "! Usage: /particle <name> [x y z] [dx dy dz] [speed] [count] [details]";
    let Some(server) = ctx.server else { return vec!["! Only on a running server".to_owned()] };
    let words: Vec<&str> = command.split_whitespace().skip(1).collect();
    let Some(name) = words.first().map(|n| n.strip_prefix("minecraft:").unwrap_or(n)) else { return vec![USAGE.to_owned()] };
    let Some(id) = crate::particles::id(name) else { return vec![format!("! No particle called {name}")] };
    let number = |text: &str, at: f64| -> Option<f64> {
        match text.strip_prefix('~') {
            Some("") => Some(at),
            Some(rest) => rest.parse::<f64>().ok().map(|d| at + d),
            None => text.parse().ok(),
        }
    };
    let rest = &words[1..];
    // The numbers come first; whatever follows them is the particle's details.
    let numbers: Vec<&str> = rest.iter().take_while(|w| number(w, 0.0).is_some()).take(8).copied().collect();
    let details = &rest[numbers.len()..];
    let here = ctx.position;
    let pos = match numbers.get(..3) {
        Some(p) => (number(p[0], here.0).unwrap_or(here.0), number(p[1], here.1).unwrap_or(here.1), number(p[2], here.2).unwrap_or(here.2)),
        None if numbers.is_empty() => (here.0, here.1 + 1.0, here.2),
        None => return vec![USAGE.to_owned()],
    };
    let float = |i: usize, or: f64| numbers.get(i).and_then(|w| number(w, 0.0)).unwrap_or(or);
    let spread = (float(3, 0.0) as f32, float(4, 0.0) as f32, float(5, 0.0) as f32);
    let speed = float(6, 0.0) as f32;
    let count = (float(7, 1.0) as i32).clamp(0, 10_000);
    let Some(options) = crate::particles::options(server, name, details) else { return vec![format!("! {name} needs details /particle cannot give")] };
    crate::particles::show_with(server, id, options, pos, spread, speed, count);
    vec![format!("Showing {count} {name}")]
}

fn teleport(command: &str, ctx: &Context<'_>) -> Vec<String> {
    const USAGE: &str = "! Usage: /tp <x> <y> <z>, /tp <player>, /tp <player> <x> <y> <z> or /tp <player> <player>";
    let words: Vec<&str> = command.split_whitespace().skip(1).collect();
    let spot = |args: &[&str], here: (f64, f64, f64)| -> Result<(f64, f64, f64), String> {
        let one = |text: &str, at: f64| -> Result<f64, String> {
            match text.strip_prefix('~') {
                Some("") => Ok(at),
                Some(rest) => rest.parse::<f64>().map(|d| at + d).map_err(|_| format!("! Not a number: {text}")),
                None => text.parse::<f64>().map_err(|_| format!("! Not a number: {text}")),
            }
        };
        Ok((one(args[0], here.0)?, one(args[1], here.1)?, one(args[2], here.2)?))
    };
    let (who, to): (&str, (f64, f64, f64)) = match words.as_slice() {
        [x, y, z] => match spot(&[x, y, z], ctx.position) {
            Ok(p) => (ctx.name, p),
            Err(e) => return vec![e],
        },
        [name] => match ctx.players.position_of(name) {
            Some((_, p)) => (ctx.name, p),
            None => return vec![crate::lang::tr_with("no_player", &[("name", name)])],
        },
        [who, other] => match ctx.players.position_of(other) {
            Some((_, p)) => (*who, p),
            None => return vec![crate::lang::tr_with("no_player", &[("name", other)])],
        },
        [who, x, y, z] => {
            let here = ctx.players.position_of(who).map_or(ctx.position, |p| p.1);
            match spot(&[x, y, z], here) {
                Ok(p) => (*who, p),
                Err(e) => return vec![e],
            }
        }
        _ => return vec![USAGE.to_owned()],
    };
    match ctx.players.teleport(who, to) {
        Some(name) => vec![format!("Teleported §f{name}§r to §a{:.1} {:.1} {:.1}", to.0, to.1, to.2)],
        None => vec![crate::lang::tr_with("no_player", &[("name", who)])],
    }
}

fn say(command: &str, ctx: &Context<'_>) -> Vec<String> {
    let text = command.split_once(char::is_whitespace).map_or("", |(_, rest)| rest.trim());
    if text.is_empty() {
        return vec!["! Usage: /say <message>".to_owned()];
    }
    let used = command.split_whitespace().next().unwrap_or_default().to_ascii_lowercase();
    let line = if used == "me" { format!("* {} {text}", ctx.name) } else { format!("[{}] {text}", ctx.name) };
    tracing::info!("{line}");
    ctx.players.broadcast_everywhere(crate::players::frame(&titan_protocol::packets::play::SystemChat::new(line)));
    Vec::new()
}

fn needs_server() -> Vec<String> {
    vec!["! That is only available on a running server.".to_owned()]
}

/// Colours a rate: 20 is perfect.
fn rate(value: f64) -> String {
    let colour = if value >= 19.0 { "§a" } else if value >= 15.0 { "§e" } else { "§c" };
    format!("{colour}{value:.1}§r")
}

fn tps(ctx: &Context<'_>) -> Vec<String> {
    let Some(stats) = ctx.stats else { return needs_server() };
    use std::time::Duration;
    let [a, b, c] = [60, 300, 900].map(|s| rate(stats.tps(Duration::from_secs(s))));
    vec!["# Ticks per second".to_owned(), format!("§7Last 1m, 5m, 15m:§r {a}, {b}, {c}  §8(20.0 is perfect)")]
}

fn mspt(ctx: &Context<'_>) -> Vec<String> {
    let Some(stats) = ctx.stats else { return needs_server() };
    use std::time::Duration;
    let show = |label: &str, seconds: u64| match stats.tick_times(Duration::from_secs(seconds)) {
        Some(t) => {
            let colour = if t.average <= 35.0 { "§a" } else if t.average <= 50.0 { "§e" } else { "§c" };
            format!("§7{label}:§r {colour}{:.1}§r / §a{:.1}§r / {} ms", t.average, t.min, if t.max <= 50.0 { format!("§a{:.1}§r", t.max) } else { format!("§c{:.1}§r", t.max) })
        }
        None => format!("§7{label}: no ticks yet"),
    };
    vec!["# Tick times (average / shortest / longest)".to_owned(), show("Last 5s", 5), show("Last 10s", 10), show("Last 1m", 60), "§8A tick has 50 ms to finish; slower ticks make the server lag.".to_owned()]
}

fn format_bytes(bytes: u64) -> String {
    format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
}

fn memory(ctx: &Context<'_>) -> Vec<String> {
    let mut lines = match crate::stats::process_memory() {
        Some((now, peak)) => vec!["# Memory".to_owned(), format!("In use: §a{}§r (highest so far §7{}§r)", format_bytes(now), format_bytes(peak))],
        None => vec!["! Memory use cannot be read on this system.".to_owned()],
    };
    // What the world holds of it.
    let (blocks, encoded) = ctx.world.memory_use();
    let (lit, light) = ctx.world.looked_size();
    lines.push(format!("§7Changed chunks:§r {} §8({} of blocks, {} ready to send)", ctx.world.edited_chunks(), format_bytes(blocks as u64), format_bytes(encoded as u64)));
    lines.push(format!("§7Saved regions on disk only:§r {} §8(read when someone comes near)", ctx.world.unloaded_regions()));
    lines.push(format!("§7Light kept for creatures:§r {lit} chunks §8({})", format_bytes(light as u64)));
    lines
}

fn format_duration(d: std::time::Duration) -> String {
    let s = d.as_secs();
    if s >= 86_400 {
        format!("{}d {}h {:02}m", s / 86_400, s / 3600 % 24, s / 60 % 60)
    } else if s >= 3600 {
        format!("{}h {:02}m {:02}s", s / 3600, s / 60 % 60, s % 60)
    } else {
        format!("{}m {:02}s", s / 60, s % 60)
    }
}

/// `/version`: what the server is, what it speaks and how it is set up.
fn version(ctx: &Context<'_>) -> Vec<String> {
    let mut lines = vec![
        format!("# Titan {}", crate::updates::VERSION),
        format!("§7Minecraft:§r §f{}§r §8(protocol {})", titan_protocol::GAME_VERSION, titan_protocol::PROTOCOL_VERSION),
    ];
    if let Some(server) = ctx.server {
        let config = &server.config;
        lines.push(match (config.multiversion, config.allowed_versions.is_empty()) {
            (false, _) => "§7Other versions:§r §cnot accepted".to_owned(),
            (true, true) => "§7Other versions:§r §aaccepted§r §8(older clients are translated)".to_owned(),
            (true, false) => format!("§7Other versions:§r §aaccepted§r: {}", config.allowed_versions.join(", ")),
        });
        lines.push(format!("§7World:§r {} §8(view distance {})", config.world_type, config.view_distance));
        lines.push(format!("§7Players:§r §f{}§r of {} §8({})", ctx.players.online(), config.max_players, if config.online_mode { "online mode" } else { "offline mode" }));
    }
    if let Some(stats) = ctx.stats {
        lines.push(format!("§7Running for:§r §a{}", format_duration(stats.uptime())));
    }
    lines.push(format!("§7Built for:§r {} {} §8({})", std::env::consts::OS, std::env::consts::ARCH, if cfg!(debug_assertions) { "debug build" } else { "release build" }));
    lines.push("§7Made in Rust, under the GPL-3.0.§r §8github.com/Xathr/Titan".to_owned());
    lines
}

fn uptime(ctx: &Context<'_>) -> Vec<String> {
    match ctx.stats {
        Some(stats) => vec![format!("The server has been running for §a{}§r.", format_duration(stats.uptime()))],
        None => needs_server(),
    }
}

fn lag(ctx: &Context<'_>) -> Vec<String> {
    let Some(stats) = ctx.stats else { return needs_server() };
    let mut lines = vec!["# Server health".to_owned()];
    lines.extend(tps(ctx).into_iter().skip(1));
    if let Some(t) = stats.tick_times(std::time::Duration::from_secs(60)) {
        let load = t.average / 50.0 * 100.0;
        let colour = if load <= 70.0 { "§a" } else if load <= 100.0 { "§e" } else { "§c" };
        lines.push(format!("§7Tick time (1m):§r {:.1} ms average, {:.1} ms longest, {colour}{load:.0}%§r of the 50 ms budget", t.average, t.max));
    }
    lines.extend(memory(ctx).into_iter().skip(1));
    lines.push(format!("§7Players online:§r §a{}§r, §7changed chunks kept:§r §a{}§r", ctx.players.online(), ctx.world.edited_chunks()));
    lines.push(format!("§7Uptime:§r §a{}§r", format_duration(stats.uptime())));
    lines
}

/// One coordinate: a number, or `~` / `~n` relative to where the player stands.
fn coordinate(text: &str, here: f64) -> Result<i32, String> {
    let bad = || format!("Not a coordinate: {text}");
    match text.strip_prefix('~') {
        Some("") => Ok(here.floor() as i32),
        Some(offset) => Ok(here.floor() as i32 + offset.parse::<i32>().map_err(|_| bad())?),
        None => text.parse().map_err(|_| bad()),
    }
}

fn corner(args: &[&str], at: (f64, f64, f64)) -> Result<(i32, i32, i32), String> {
    Ok((coordinate(args[0], at.0)?, coordinate(args[1], at.1)?, coordinate(args[2], at.2)?))
}

/// `/setblock x y z block` and `/fill x1 y1 z1 x2 y2 z2 block`.
fn build(command: &str, ctx: &Context<'_>) -> Vec<String> {
    let words: Vec<&str> = command.split_whitespace().collect();
    let fill = words[0] == "fill";
    let (usage, count) = if fill {
        ("Usage: /fill <x1> <y1> <z1> <x2> <y2> <z2> <block>", 8)
    } else {
        ("Usage: /setblock <x> <y> <z> <block>", 5)
    };
    if words.len() != count {
        return vec![format!("! {usage}")];
    }
    let Some(edit) = ctx.edit else { return vec!["! Building commands are not available here.".to_owned()] };
    let run = || -> Result<String, String> {
        let from = corner(&words[1..4], ctx.position)?;
        let to = if fill { corner(&words[4..7], ctx.position)? } else { from };
        let state = ctx.world.blocks().parse_state(words[count - 1])?;
        let span = |a: i32, b: i32| (a.min(b), a.max(b));
        let ((x0, x1), (y0, y1), (z0, z1)) = (span(from.0, to.0), span(from.1, to.1), span(from.2, to.2));
        let volume = i64::from(x1 - x0 + 1) * i64::from(y1 - y0 + 1) * i64::from(z1 - z0 + 1);
        let limit = ctx.server.map_or(FILL_LIMIT, |s| i64::from(s.rules.number(crate::gamerules::rule::MAX_BLOCK_MODIFICATIONS)));
        if volume > limit {
            return Err(format!("That is {volume} blocks; the limit is {limit} (the max_block_modifications rule)."));
        }
        let mut cells = Vec::with_capacity(volume as usize);
        for x in x0..=x1 {
            for y in y0..=y1 {
                for z in z0..=z1 {
                    cells.push(((x, y, z), state));
                }
            }
        }
        let changed = edit(&cells);
        Ok(if changed == 0 { "§eNothing changed: those blocks already match.".to_owned() } else { format!("§aChanged §f{changed}§a blocks.") })
    };
    vec![run().unwrap_or_else(|e| format!("! {e}"))]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn players_who_are_not_operators_get_only_the_public_commands() {
        let players = Players::new(4);
        let world = World::new(0, crate::world::WorldBlocks::load());
        let ctx = Context { players: &players, name: "Guest", world: &world, position: (0.5, -60.0, 0.5), edit: None, stats: None, latency: None, server: None, op: false };
        assert!(run("give Guest diamond 64", &ctx)[0].contains("You may not use /give"));
        assert!(run("stop", &ctx)[0].contains("You may not use /stop"));
        assert!(run("list", &ctx)[0].contains("players online"));
        // Help lists only what they may use, and the client is told of only those.
        let help = run("help", &ctx).join("\n");
        assert!(help.contains("/list") && !help.contains("/gamemode"), "{help}");
        let public = tree(&|c| crate::config::PUBLIC_COMMANDS.contains(&c));
        assert_eq!(public.len(), crate::config::PUBLIC_COMMANDS.len());
    }

    #[test]
    fn private_messages_go_to_the_one_player_and_can_be_answered() {
        let players = Players::new(4);
        let world = World::new(0, crate::world::WorldBlocks::load());
        let ctx = Context { players: &players, name: "Amy", world: &world, position: (0.5, -60.0, 0.5), edit: None, stats: None, latency: None, server: None, op: false };
        assert!(run("msg Nobody hi", &ctx)[0].contains("Nobody"));
        assert_eq!(run("msg Server hello there", &ctx), vec!["§7§oYou whisper to Server: hello there".to_owned()]);
        let console = Context { name: CONSOLE, op: true, ..ctx };
        // The console answers Amy, who is not online here.
        assert_eq!(run("r and to you", &console), vec!["! No player called Amy is online".to_owned()]);
    }
    use crate::world::WorldBlocks;
    use uuid::Uuid;

    /// Reply lines without their colour codes.
    fn plain(lines: Vec<String>) -> Vec<String> {
        lines.iter().map(|l| titan_protocol::text::colour_runs(l).into_iter().map(|(t, _)| t).collect()).collect()
    }

    #[test]
    fn list_and_help_and_unknown() {
        let players = Players::new(8);
        let world = World::new(0, WorldBlocks::load());
        let ctx = Context { players: &players, name: "Tester", world: &world, position: (0.5, -60.0, 0.5), edit: None, stats: None, latency: None, server: None, op: true };
        let a = players.reserve(Uuid::from_u128(1), "Zed", 1).unwrap();
        let b = players.reserve(Uuid::from_u128(2), "Amy", 2).unwrap();
        let _rx = players.subscribe();
        a.announce();
        b.announce();
        assert_eq!(plain(run("list", &ctx)), ["There are 2 of a max of 8 players online: Amy, Zed"]);
        assert!(run("help", &ctx)[0].contains("Titan commands") && run("help", &ctx).len() > 4);
        // One command in full, by any of its names, and a topic.
        assert_eq!(run("help gm", &ctx)[0], "# /gamemode <mode> [player]");
        assert!(run("help admin", &ctx).iter().any(|l| l.contains("/ban")));
        assert!(run("help nothing", &ctx)[0].starts_with("! No command"));
        assert!(run("help 99", &ctx)[0].starts_with("! There are pages"));
        assert!(run("help 2", &ctx)[0].contains("page 2"));
        assert!(run("fly now", &ctx)[0].starts_with("! Unknown command: /fly"));
        assert!(run("", &ctx)[0].contains("/help"));
        for name in NAMES {
            assert!(!run(name, &ctx)[0].contains("Unknown command"), "/{name} is announced but unknown");
            assert!(HELP.iter().any(|(_, u, d, also)| u.contains(&format!("/{name}")) || d.contains(&format!("/{name}")) || also.contains(&format!("/{name}"))), "/{name} is missing from /help");
        }
    }

    #[test]
    fn new_commands_check_their_words() {
        let players = Players::new(8);
        let world = World::new(0, WorldBlocks::load());
        let ctx = Context { players: &players, name: "Tester", world: &world, position: (0.5, -60.0, 0.5), edit: None, stats: None, latency: None, server: None, op: true };
        assert!(run("speed", &ctx)[0].starts_with("! Usage"));
        assert!(run("speed 11", &ctx)[0].starts_with("! Usage"));
        assert!(run("speed 2 nobody", &ctx)[0].contains("No player called nobody"));
        assert!(run("tp 1 2 3 4 5", &ctx)[0].starts_with("! Usage"));
        assert!(run("tp a b c", &ctx)[0].contains("Not a number"));
        assert!(run("tp nobody", &ctx)[0].contains("No player called nobody"));
        assert!(run("say", &ctx)[0].starts_with("! Usage"));
        assert!(run("time set day", &ctx)[0].contains("running server") || run("time set day", &ctx)[0].starts_with('!'));
    }

    #[test]
    fn light_reports_the_light_at_the_players_feet() {
        let players = Players::new(8);
        let world = World::new(0, WorldBlocks::load());
        let at = |position| Context { players: &players, name: "Tester", world: &world, position, edit: None, stats: None, latency: None, server: None, op: true };
        let outside = run("light", &at((0.5, -60.0, 0.5)));
        assert!(plain(outside.clone())[0].contains("-60") && plain(outside.clone())[0].contains("sky 15, block 0"), "{outside:?}");
        let buried = run("light", &at((0.5, -62.5, 0.5)));
        assert!(plain(buried.clone())[0].contains("sky 0"), "{buried:?}");
        assert!(run("light", &at((0.5, 900.0, 0.5)))[0].contains("outside the world"));
    }

    #[test]
    fn setblock_and_fill_parse_and_limit() {
        let players = Players::new(8);
        let world = World::new(0, WorldBlocks::load());
        let log = std::cell::RefCell::new(Vec::new());
        let edit = |cells: &[((i32, i32, i32), u16)]| {
            log.borrow_mut().extend_from_slice(cells);
            cells.len()
        };
        let ctx = Context { players: &players, name: "Tester", world: &world, position: (10.5, -60.0, 20.5), edit: Some(&edit), stats: None, latency: None, server: None, op: true };
        assert_eq!(plain(run("setblock ~ ~1 ~-2 stone", &ctx)), ["Changed 1 blocks."]);
        assert_eq!(log.borrow().as_slice(), [((10, -59, 18), 1)]);
        log.borrow_mut().clear();
        assert_eq!(plain(run("fill 0 0 0 1 1 1 minecraft:stone", &ctx)), ["Changed 8 blocks."]);
        assert!(run("fill 0 0 0 100 100 100 stone", &ctx)[0].contains("limit"));
        assert!(run("setblock 0 0 0 nonsense", &ctx)[0].contains("Unknown block"));
        assert!(run("setblock 0 0 x stone", &ctx)[0].contains("Not a coordinate"));
        assert!(run("fill 1 2", &ctx)[0].starts_with("! Usage"));
        let stairs = run("setblock 0 0 0 oak_stairs[facing=east,half=top]", &ctx);
        assert_eq!(plain(stairs), ["Changed 1 blocks."]);
        let state = log.borrow().last().unwrap().1;
        let b = world.blocks();
        assert_eq!(b.def_of(state).unwrap().get(state, "facing"), Some("east"));
        assert!(run("setblock 0 0 0 oak_stairs[facing=up]", &ctx)[0].contains("can be"));
        assert!(run("setblock 0 0 0 stone[a=b]", &ctx)[0].contains("no properties"));
    }

    #[test]
    fn gamemode_checks_its_words() {
        let players = Players::new(2);
        let world = World::new(0, WorldBlocks::load());
        let ctx = Context { players: &players, name: "Tester", world: &world, position: (0.5, -60.0, 0.5), edit: None, stats: None, latency: None, server: None, op: true };
        assert!(run("gamemode", &ctx)[0].starts_with("! Usage"));
        assert!(run("GAMEMODE C", &ctx)[0].contains("No player called Tester"), "any letter case");
        assert!(run("GmSp", &ctx)[0].contains("No player called Tester"));
        assert!(run("HELP", &ctx).len() > 4);
        assert!(run("gm banana", &ctx)[0].starts_with("! Unknown game mode: banana"));
        assert!(run("gm 1", &ctx)[0].starts_with("! Unknown game mode: 1"), "only the names and letters");
        for shortcut in ["gmc", "gms", "gmsp", "gma"] {
            assert!(run(shortcut, &ctx)[0].contains("No player called Tester"), "{shortcut} is a command");
        }
        assert!(run("gamemode creative", &ctx)[0].contains("No player called Tester"), "the runner must be online");
    }

    #[test]
    fn give_fills_the_inventory_by_stack_size_and_checks_its_words() {
        let world = World::new(5, crate::world::WorldBlocks::load());
        let players = Players::new(8);
        let ctx = Context { players: &players, name: "Zed", world: &world, position: (0.5, -60.0, 0.5), edit: None, stats: None, latency: None, server: None, op: true };
        let a = players.reserve(Uuid::from_u128(1), "Zed", 1).unwrap();
        let _rx = players.subscribe();
        a.announce();
        assert!(run("give Zed stone", &ctx)[0].starts_with("Gave"));
        assert!(run("give zed minecraft:ender_pearl 20", &ctx)[0].starts_with("Gave"));
        let inv = a.inventory().unwrap();
        // One stone in the first hotbar slot, then pearls 16 + 4.
        assert_eq!(inv[36], crate::drops::stack_of(crate::drops::item_named("stone").unwrap(), 1));
        assert_eq!(inv[37], crate::drops::stack_of(crate::drops::item_named("ender_pearl").unwrap(), 16));
        assert_eq!(inv[38], crate::drops::stack_of(crate::drops::item_named("ender_pearl").unwrap(), 4));
        assert!(run("give Zed notanitem", &ctx)[0].starts_with("! There is no item"));
        assert!(run("give Zed stone 0", &ctx)[0].starts_with("! The count"));
        assert!(run("give Nobody stone", &ctx)[0].starts_with("! No player"));
        assert!(run("give", &ctx)[0].starts_with("! Usage"));
        assert!(run("give Zed stone 99999", &ctx)[0].starts_with("! The count"));
    }
}
