//! The built-in commands, typed in chat by players or in the server console.

use crate::players::Players;
use titan_protocol::packets::play::{ArgType, Spec};
use crate::world::World;

/// What a command may look at.
pub struct Context<'a> {
    pub players: &'a Players,
    /// Who ran the command.
    pub name: &'a str,
    pub world: &'a World,
    /// Where the player who ran the command is standing.
    pub position: (f64, f64, f64),
    /// How the server is running, when the command runs on a live server.
    pub stats: Option<&'a crate::stats::Stats>,
    /// The keep-alive round trip of whoever ran the command, in milliseconds.
    pub latency: Option<u32>,
    /// The running server, for commands that change it (time, weather).
    pub server: Option<&'a crate::state::Shared>,
    /// Whether whoever ran the command may use every command (an operator, or the console).
    pub op: bool,
    /// Who runs it, from where, where a command block, a function or `/execute` does.
    pub source: Option<&'a crate::script::Source>,
}

/// The name the console goes by.
pub const CONSOLE: &str = "Server";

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
        // (A number of ticks, or one with a letter after it: 30s, 2d.)
        words.push(Spec::arg("time", ArgType::Word, vec![]));
        words
    };
    // How a scoreboard number shows: not at all, as fixed words, or in a style.
    let formats = || vec![Spec::word("blank", vec![]), Spec::word_then("fixed", vec![Spec::arg("words", ArgType::Text, vec![])]), Spec::word_then("styled", vec![Spec::arg("style", ArgType::Text, vec![])])];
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
    let rest = || vec![Spec::arg("...", ArgType::Text, vec![])];
    let then = |name| Spec::word_then(name, rest());
    let player_then_text = |name, text| Spec::word_then(name, vec![Spec::arg_then("player", ArgType::Player, vec![Spec::arg(text, ArgType::Text, vec![])])]);
    NAMES
        .iter()
        .filter(|name| allowed(name))
        .map(|&name| match name {
            "op" | "deop" | "pardon" | "unban" => one_player(name),
            "kick" | "ban" => player_then_text(name, "reason"),
            "ban-ip" => Spec::word_then(name, vec![Spec::arg_then("target", ArgType::Word, vec![Spec::arg("reason", ArgType::Text, vec![])])]),
            "pardon-ip" => Spec::word_then(name, vec![Spec::arg("address", ArgType::Word, vec![])]),
            "defaultgamemode" => Spec::word_then(name, ["survival", "creative", "adventure", "spectator"].into_iter().map(simple).collect()),
            "setidletimeout" => Spec::word_then(name, vec![Spec::arg("minutes", ArgType::Integer, vec![])]),
            "teammsg" | "tm" => Spec::word_then(name, vec![Spec::arg("message", ArgType::Text, vec![])]),
            "transfer" => Spec::word_then(name, rest()),
            "dialog" => Spec::word_then(name, vec![then("show"), then("clear")]),
            "msg" | "tell" | "w" => player_then_text(name, "message"),
            "r" | "broadcast" | "bc" => Spec::word_then(name, vec![Spec::arg("message", ArgType::Text, vec![])]),
            "whitelist" => Spec::word_then(name, vec![simple("on"), simple("off"), simple("list"), simple("reload"), Spec::word_then("add", vec![player()]), Spec::word_then("remove", vec![player()])]),
            // A page, a topic, a command or a plugin (whose names the server offers), and a page of that.
            "help" | "?" | "plugins" | "pl" => Spec::word(name, vec![Spec::arg("topic", ArgType::Word, vec![Spec::arg("page", ArgType::Integer, vec![])])]),
            // `/list uuids`, and `/save-all flush` (Titan writes everything at once either way).
            "list" => Spec::word(name, vec![simple("uuids")]),
            "save-all" => Spec::word(name, vec![simple("flush")]),
            "gamemode" | "gm" => Spec::word_then(name, modes()),
            "gmc" | "gms" | "gmsp" | "gma" => Spec::word(name, vec![player()]),
            "time" => Spec::word_then(
                name,
                {
                    // What may be done to a clock; `/time of <clock>` takes the same.
                    let timelines = || ["day", "moon", "early_game", "villager_schedule"].into_iter().map(|t| Spec::word(t, vec![simple("repetition")]));
                    let of_clock = |with_game_time: bool| {
                        let mut query = vec![simple("time")];
                        query.extend(with_game_time.then(|| simple("gametime")));
                        query.extend(timelines());
                        vec![
                            Spec::word_then("set", times()),
                            Spec::word_then("add", vec![Spec::arg("time", ArgType::Word, vec![])]),
                            Spec::word_then("query", query),
                            simple("pause"),
                            simple("resume"),
                            Spec::word_then("rate", vec![Spec::arg("rate", ArgType::Float, vec![])]),
                        ]
                    };
                    let mut all = of_clock(true);
                    all.push(Spec::word_then("of", crate::clock::names().iter().map(|clock| Spec::word_then(clock, of_clock(false))).collect()));
                    all
                },
            ),
            "weather" => Spec::word_then(name, vec![simple("clear"), simple("rain"), simple("thunder")]),
            "gamerule" => Spec::word(
                name,
                crate::gamerules::RULES
                    .iter()
                    .filter(|r| r.0 != "max_minecart_speed" || allowed(crate::gamerules::CARTS))
                    .map(|(rule, kind, _)| match kind {
                        crate::gamerules::Kind::Bool => Spec::word(rule, vec![simple("true"), simple("false")]),
                        crate::gamerules::Kind::Int(..) => Spec::word(rule, vec![Spec::arg("value", ArgType::Integer, vec![])]),
                    })
                    .collect(),
            ),
            "difficulty" => Spec::word(name, crate::gamerules::DIFFICULTIES.iter().map(|d| simple(d)).collect()),
            "effect" => Spec::word_then(name, {
                let amplifier = || vec![Spec::arg("amplifier", ArgType::Integer, vec![simple("true"), simple("false")])];
                vec![
                    Spec::word_then("give", vec![Spec::arg_then("player", ArgType::Player, crate::effects::EFFECTS.iter().map(|e| Spec::word(e, vec![Spec::arg_then("seconds", ArgType::Integer, amplifier()), Spec::word_then("infinite", amplifier())])).collect())]),
                    Spec::word_then("clear", vec![Spec::arg_then("player", ArgType::Player, crate::effects::EFFECTS.iter().map(|e| simple(e)).collect())]),
                ]
            }),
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
            "summon" => Spec::word_then(name, vec![Spec::arg_then("entity", ArgType::Word, vec![Spec::arg_then("x y z", ArgType::Position, vec![Spec::arg("nbt", ArgType::Text, vec![])])])]),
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
            "locate" => {
                let mut next = vec![Spec::word_then("biome", crate::config_data::registry_names("worldgen/biome").iter().map(|b| simple(b)).collect()), Spec::word_then("structure", vec![Spec::arg("name", ArgType::Text, vec![])])];
                next.extend(["village", "stronghold", "monument", "mansion", "fortress", "bastion_remnant", "ancient_city", "trial_chambers", "pillager_outpost", "desert_pyramid", "jungle_pyramid", "swamp_hut", "igloo", "shipwreck", "ocean_ruin", "ruined_portal", "mineshaft", "trail_ruins", "end_city", "buried_treasure"].into_iter().map(simple));
                Spec::word_then(name, next)
            }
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
                            Spec::word_then("modify", vec![Spec::arg_then("name", ArgType::Word, vec![Spec::word_then("displayname", vec![Spec::arg("text", ArgType::Text, vec![])]), Spec::word_then("rendertype", vec![simple("integer"), simple("hearts")]), Spec::word("numberformat", formats()), Spec::word_then("displayautoupdate", vec![simple("true"), simple("false")])])]),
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
                            Spec::word_then(
                                "display",
                                vec![
                                    Spec::word_then("name", vec![Spec::arg_then("holders", ArgType::Word, vec![Spec::arg("objective", ArgType::Word, vec![Spec::arg("name", ArgType::Text, vec![])])])]),
                                    Spec::word_then("numberformat", vec![Spec::arg_then("holders", ArgType::Word, vec![Spec::arg("objective", ArgType::Word, formats())])]),
                                ],
                            ),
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
                    Spec::word_then("modify", vec![Spec::arg_then("team", ArgType::Word, ["displayName", "color", "prefix", "suffix", "friendlyFire", "seeFriendlyInvisibles", "nametagVisibility", "deathMessageVisibility", "collisionRule"].into_iter().map(|o| Spec::word_then(o, vec![Spec::arg("value", ArgType::Text, vec![])])).collect())]),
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
            // Those with a grammar of their own: the first words, then the rest as text.
            "execute" => Spec::word_then(name, ["run", "if", "unless", "as", "at", "store", "positioned", "rotated", "facing", "align", "anchored", "in", "on", "summon"].into_iter().map(then).collect()),
            "data" => Spec::word_then(name, ["get", "merge", "modify", "remove"].into_iter().map(then).collect()),
            "schedule" => Spec::word_then(name, ["function", "clear"].into_iter().map(then).collect()),
            "return" => Spec::word_then(name, vec![Spec::arg("value", ArgType::Integer, vec![]), simple("fail"), then("run")]),
            "tick" => Spec::word_then(name, vec![simple("query"), simple("freeze"), simple("unfreeze"), then("rate"), Spec::word("step", rest()), Spec::word_then("sprint", rest())]),
            "random" => Spec::word_then(name, ["value", "roll", "reset"].into_iter().map(then).collect()),
            "forceload" => Spec::word_then(name, vec![then("add"), then("remove"), Spec::word("query", rest())]),
            "loot" => Spec::word_then(name, ["give", "insert", "spawn", "replace"].into_iter().map(then).collect()),
            "advancement" => Spec::word_then(name, ["grant", "revoke"].into_iter().map(then).collect()),
            "recipe" => Spec::word_then(name, ["give", "take"].into_iter().map(then).collect()),
            "place" => Spec::word_then(name, ["feature", "jigsaw", "structure", "template"].into_iter().map(then).collect()),
            "test" => Spec::word_then(
                name,
                ["run", "runmultiple", "verify", "locate", "create"].into_iter().map(then).chain(["runthese", "runclosest", "runthat", "runfailed", "clearall"].into_iter().map(|w| Spec::word(w, rest()))).chain(["resetclosest", "resetthese", "resetthat", "clearthat", "clearthese", "stop"].into_iter().map(simple)).chain([Spec::word("pos", vec![Spec::arg("var", ArgType::Word, vec![])])]).collect(),
            ),
            "stopwatch" => Spec::word_then(name, ["create", "query", "restart", "remove"].into_iter().map(then).collect()),
            "posteffect" => Spec::word_then(name, ["add", "remove", "clear", "list"].into_iter().map(then).collect()),
            "compute" => Spec::word_then(name, ["default", "block", "entity"].into_iter().map(then).collect()),
            "unpublish" => simple(name),
            "perf" => Spec::word(name, vec![simple("start"), simple("stop")]),
            "jfr" => Spec::word_then(name, vec![simple("start"), simple("stop")]),
            "debug" => Spec::word_then(name, vec![simple("start"), simple("stop"), simple("report"), Spec::word_then("function", vec![Spec::arg("name", ArgType::Text, vec![])])]),
            "publish" => Spec::word(name, vec![Spec::word("true", vec![Spec::arg("port", ArgType::Integer, vec![])]), Spec::word("false", vec![Spec::arg("port", ArgType::Integer, vec![])])]),
            "fetchprofile" => Spec::word_then(name, vec![Spec::word_then("name", vec![Spec::arg("name", ArgType::Text, vec![])]), Spec::word_then("id", vec![Spec::arg("id", ArgType::Word, vec![])]), then("entity")]),
            "waypoint" => Spec::word_then(name, vec![simple("list"), then("modify")]),
            "item" => Spec::word_then(name, ["replace", "fill", "override", "modify"].into_iter().map(then).collect()),
            "datapack" => Spec::word_then(name, vec![simple("list"), then("enable"), then("disable"), then("create")]),
            "experience" => Spec::word_then(name, ["add", "set", "query"].into_iter().map(then).collect()),
            "clone" | "fillbiome" | "tag" | "damage" | "ride" | "rotate" | "playsound" | "stopsound" | "trigger" | "attribute" | "function" | "spreadplayers" => Spec::word_then(name, rest()),
            "spectate" | "swing" => Spec::word(name, rest()),
            _ => Spec::word(name, vec![]),
        })
        .collect()
}

/// The commands announced to clients; keep in sync with [`run`].
pub const NAMES: [&str; 121] = ["posteffect", "compute", "unpublish", "waypoint", "op", "deop", "kick", "ban", "pardon", "unban", "banlist", "whitelist", "msg", "tell", "w", "r", "broadcast", "bc", "stop", "save-all", "reload", "plugins", "pl", "ops", "xp", "give", "kill", "time", "day", "night", "noon", "midnight", "weather", "sun", "rain", "thunder", "speed", "tp", "teleport", "say", "me", "help", "list", "light", "seed", "tps", "mspt", "lag", "memory", "uptime", "ping", "version", "perf", "publish", "debug", "jfr", "fetchprofile", "gamemode", "gm", "gmc", "gms", "gmsp", "gma", "setblock", "fill", "particle", "gamerule", "difficulty", "effect", "summon", "clear", "enchant", "title", "tellraw", "spawnpoint", "setworldspawn", "locate", "worldborder", "bossbar", "scoreboard", "team", "execute", "data", "function", "schedule", "return", "tag", "damage", "tick", "random", "ride", "rotate", "clone", "playsound", "stopsound", "forceload", "loot", "trigger", "attribute", "advancement", "recipe", "spectate", "fillbiome", "place", "swing", "stopwatch", "spreadplayers", "item", "datapack", "experience", "test", "ban-ip", "pardon-ip", "defaultgamemode", "save-off", "save-on", "setidletimeout", "teammsg", "tm", "transfer", "dialog"];

/// What `/help` lists: the topic, how to type it, what it does, and other names it goes by.
const HELP: [(&str, &str, &str, &str); 97] = [
    ("Player", "/dialog <show|clear> <players> [dialog]", "put one of the game's screens before players, e.g. /dialog show @a server_links", ""),
    ("Admin", "/ban-ip <address|player> [reason]", "let nobody join from an address", "/pardon-ip <address>, /banlist ips"),
    ("Admin", "/setidletimeout <minutes>", "kick players who do nothing for that long (0 = never)", ""),
    ("Admin", "/transfer <host> [port] [player]", "send players on to another server", ""),
    ("Server", "/defaultgamemode <mode>", "the game mode new players start in", ""),
    ("Server", "/save-off", "stop the world being saved by itself, until /save-on", "/save-on"),
    ("Chat", "/teammsg <message>", "say something to your team only", "/tm"),
    ("Chat", "/help [page | topic | command | plugin]", "this list, or one topic, command or plugin's commands in full", "/?"),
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
    ("Player", "/xp <add|set|query> <player> <amount> [points|levels]", "give a player experience, or ask how much they have", "/experience"),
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
    ("World", "/weather <clear|rain|thunder> [time]", "change the weather", "/sun, /rain, /thunder"),
    ("World", "/setblock <x y z> <block>", "change one block, e.g. oak_stairs[facing=east]", ""),
    ("World", "/fill <x y z> <x y z> <block>", "fill a box with a block (up to 32768)", ""),
    ("World", "/particle <name> [x y z] [dx dy dz] [speed] [count] [details]", "show particles, e.g. /particle dust ~ ~1 ~ 0.5 0.5 0.5 0 40 ff0000", ""),
    ("World", "/gamerule [rule] [value]", "list the game rules, or show or set one, e.g. /gamerule keep_inventory true", ""),
    ("World", "/difficulty [peaceful|easy|normal|hard]", "show or set the difficulty", ""),
    ("World", "/seed", "the number this world was made from", ""),
    ("World", "/light", "the light level where you stand", ""),
    ("World", "/clone <from> <to> <destination> [masked|filtered <block>] [force|move]", "copy a box of blocks, with what they hold", ""),
    ("World", "/fillbiome <from> <to> <biome> [replace <biome>]", "change the biome of a box", ""),
    ("World", "/place <feature|structure|jigsaw|template> <name> [x y z]", "put down a tree, a village... e.g. /place structure igloo", ""),
    ("World", "/test <run|runthese|runclosest|runthat|runfailed|verify|locate|create|stop|...> [tests]", "run a data pack's game tests, e.g. /test run *", "/test clearall, /test resetthese, /test pos"),
    ("World", "/forceload <add|remove|query> [x z] [x z]", "keep chunks loaded with nobody near", ""),
    ("World", "/loot <give|insert|spawn|replace> ... <loot|kill|mine|fish> ...", "drop or give what a loot table gives", ""),
    ("Player", "/tag <targets> <add|remove|list> [tag]", "mark players and creatures, for selectors (@e[tag=...])", ""),
    ("Player", "/damage <target> <amount> [type]", "hurt a player or a creature", ""),
    ("Player", "/attribute <target> <attribute> <get|base|modifier> ...", "speed, scale, gravity and such", ""),
    ("Player", "/advancement <grant|revoke> <targets> <only|everything|...> ...", "give or take advancements", ""),
    ("Player", "/item <replace|fill|override|modify> <block|entity> ... <slots> ...", "put items in slots, or change what is there", ""),
    ("Player", "/ride <target> <mount|dismount> [vehicle]", "seat a player or a creature on another", ""),
    ("Player", "/rotate <target> <rotation | facing ...>", "turn a player or a creature", ""),
    ("Player", "/spectate [target] [player]", "see with another's eyes (spectators)", ""),
    ("Player", "/spreadplayers <x z> <apart> <range> <teams together> <targets>", "scatter players or creatures", ""),
    ("Player", "/swing [targets] [hand]", "swing an arm", ""),
    ("Player", "/recipe <give|take> <players> <recipe|*>", "Put recipes in players' recipe books, or take them out", ""),
    ("Chat", "/playsound <sound> [source] [players] [x y z] [volume] [pitch]", "play a sound", ""),
    ("Chat", "/stopsound <players> [source] [sound]", "stop sounds", ""),
    ("Chat", "/trigger <objective> [add|set <value>]", "change a trigger score of your own", ""),
    ("Scripts", "/execute <as|at|if|store|...> ... run <command>", "run a command as, at or if something", ""),
    ("Scripts", "/data <get|merge|modify|remove> <block|entity|storage> ...", "read and change NBT", ""),
    ("Scripts", "/function <name> [arguments]", "run a data pack's function", ""),
    ("Scripts", "/schedule <function|clear> <name> [time]", "run a function later", ""),
    ("Scripts", "/return <value|fail|run ...>", "end a function", ""),
    ("Scripts", "/datapack <list|enable|disable|create> [name]", "the data packs of this world", ""),
    ("Scripts", "/random <value|roll> <range>", "a random number, e.g. /random value 1..6", ""),
    ("Scripts", "/waypoint <list|modify <player> <color|style>>", "how players show on the locator bar", ""),
    ("Scripts", "/stopwatch <create|query|restart|remove> <id>", "time things", ""),
    ("Scripts", "/posteffect <add|remove|clear|list> <players> [effect]", "screen effects a player's game draws with", ""),
    ("Scripts", "/compute <default|block <pos>|entity <who>> <integer|float> <number> [scale]", "work a number out, as loot tables do", ""),
    ("Server", "/tick <query|rate|freeze|unfreeze|step|sprint> ...", "slow, stop or speed up the world", ""),
    ("Server", "/tps", "ticks per second, last 1, 5 and 15 minutes (20 is perfect)", ""),
    ("Server", "/mspt", "how long ticks take (under 50 ms keeps up)", ""),
    ("Server", "/lag", "tick rate, tick time, memory and uptime together", ""),
    ("Server", "/memory", "memory the server uses", "/mem"),
    ("Server", "/uptime", "how long the server has been running", ""),
    ("Server", "/ping", "your connection delay", ""),
    ("Server", "/perf [start|stop]", "measure the server for ten seconds and write a report; by itself, its health figures", ""),
    ("Server", "/debug <start|stop|report|function <name>>", "the server's own diagnostics, or a function run and written down", ""),
    ("Server", "/jfr <start|stop>", "Java's own recorder, which a server without Java has none of", ""),
    ("Server", "/unpublish", "close a player's game to the network, which a server is not", ""),
    ("Server", "/fetchprofile <name|id|entity> <whose>", "an account's name, id and skin, and its head or a mannequin of it", ""),
    ("Server", "/publish", "open a player's game to the network, which a server already is", ""),
    ("Server", "/version", "the Titan and Minecraft versions", "/about, /ver"),
    ("Server", "/plugins [plugin]", "plugins loaded, or one plugin's commands", "/pl"),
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

/// What the box over a Java plugin's name in `/plugins` says: its version, whether it runs,
/// what it says of itself, who made it and how many commands it added.
fn plugin_hover(plugin: &crate::java::About, commands: usize) -> String {
    let mut lines = vec![format!("§b{} §7{}", plugin.name, plugin.version), if plugin.on { "§aRunning".to_owned() } else { "§cWould not start §7(the log says why)".to_owned() }];
    if !plugin.description.is_empty() {
        lines.push(format!("§f{}", plugin.description));
    }
    if !plugin.authors.is_empty() {
        lines.push(format!("§7By: §f{}", plugin.authors));
    }
    if !plugin.website.is_empty() {
        lines.push(format!("§7Site: §f{}", plugin.website));
    }
    lines.push(format!("§7A Java plugin · Commands: §f{commands}"));
    // (The marks that open and close the box are not for the plugin's own words to use.)
    lines.join("\n").replace("§<", "").replace("§>", "")
}

fn may_use(ctx: &Context<'_>, command: &crate::plugins::PluginCommand) -> bool {
    ctx.server.is_some_and(|s| s.plugins.may_use(s, command, ctx.name, ctx.op))
}

/// The commands of one plugin, by its name (whatever the case), a page at a time for a player.
/// `None` if no plugin of that name has added any.
fn plugin_commands(ctx: &Context<'_>, plugin: &str, page: Option<&str>) -> Option<Vec<String>> {
    let all = ctx.server.map(|s| s.plugins.commands()).unwrap_or_default();
    let name = all.iter().find(|c| c.owner.eq_ignore_ascii_case(plugin)).map(|c| c.owner.clone())?;
    let mut mine: Vec<&crate::plugins::PluginCommand> = all.iter().filter(|c| c.owner == name && c.stands_for.is_none() && may_use(ctx, c)).collect();
    mine.sort_by(|a, b| a.name.cmp(&b.name));
    let per_page = if ctx.name == CONSOLE { mine.len().max(1) } else { HELP_PAGE };
    let pages = mine.len().div_ceil(per_page).max(1);
    let page = match page.map(str::parse::<usize>) {
        None => 1,
        Some(Ok(n)) if (1..=pages).contains(&n) => n,
        Some(_) => return Some(vec![format!("! There are pages 1 to {pages}: /help {name} <page>")]),
    };
    let mut lines = vec![if pages > 1 { format!("# {name} commands §7({}, page {page} of {pages})", mine.len()) } else { format!("# {name} commands §7({})", mine.len()) }];
    lines.extend(mine.iter().skip((page - 1) * per_page).take(per_page).map(|c| if c.help.is_empty() { format!("§b/{}", c.name) } else { format!("§b/{} §8- §7{}", c.name, c.help) }));
    if page < pages {
        lines.push(format!("§8More: /help {name} {}", page + 1));
    }
    Some(lines)
}

/// `/help [page | topic | command | plugin]`: the commands whoever asks may use, by topic.
fn help(command: &str, ctx: &Context<'_>) -> Vec<String> {
    // The commands plugins added come last, under their own topic.
    let added: Vec<(String, String)> = ctx.server.map(|s| s.plugins.commands()).unwrap_or_default().into_iter().filter(|c| c.stands_for.is_none() && may_use(ctx, c)).map(|c| (format!("/{}", c.name), c.help)).collect();
    let mut shown: Vec<(&str, &str, &str, &str)> = HELP.iter().copied().filter(|e| allowed(help_name(e.1), ctx)).collect();
    shown.extend(added.iter().map(|(usage, what)| ("Plugins", usage.as_str(), what.as_str(), "")));
    let line = |e: &(&str, &str, &str, &str)| format!("§b{} §8- §7{}", e.1, e.2);
    let arg = command.split_whitespace().nth(1).map(|w| w.trim_start_matches('/').to_ascii_lowercase());
    // One command in full, found by any of its names.
    if let Some(word) = arg.as_deref().filter(|w| w.parse::<usize>().is_err()) {
        // A plugin's name lists that plugin's commands (`/help WorldEdit`, and a page after it for a long list).
        if let Some(lines) = plugin_commands(ctx, word, command.split_whitespace().nth(2)) {
            return lines;
        }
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

/// Commands of the game that change something, which other operators hear of.
const TOLD: [&str; 47] = ["advancement", "ban", "bossbar", "clear", "clone", "damage", "data", "datapack", "deop", "difficulty", "effect", "enchant", "experience", "xp", "fill", "fillbiome", "forceload", "gamemode", "gamerule", "give", "item", "kick", "kill", "op", "pardon", "place", "playsound", "recipe", "reload", "ride", "save-all", "schedule", "scoreboard", "setblock", "setworldspawn", "spawnpoint", "spreadplayers", "stopsound", "summon", "tag", "team", "teleport", "tp", "tick", "time", "weather", "whitelist"];

/// What a command that changes something says it did, in plain letters: what operators hear of.
fn deed(command: &str, lines: &[String]) -> Option<String> {
    let mut words = command.trim_start_matches('/').split_whitespace().map(str::to_ascii_lowercase);
    let first = words.next()?;
    let first = crate::script::bare(&first);
    let second = words.next();
    // Only asking changes nothing.
    let asks = matches!(second.as_deref(), Some("query" | "list" | "get")) || matches!(first, "gamerule" | "difficulty") && words.next().is_none() && (first == "gamerule" || second.is_none());
    if !TOLD.contains(&first) || asks {
        return None;
    }
    lines.iter().find(|l| !l.is_empty() && !l.starts_with("! ") && !l.starts_with("# ")).map(|l| titan_protocol::text::strip_codes(l))
}

/// Tells the operators what a command of the console, or of a remote one, did, where `wanted`.
pub fn told(shared: &crate::state::Shared, name: &str, command: &str, lines: &[String], wanted: bool) {
    if wanted && shared.rules.on(crate::gamerules::rule::SEND_COMMAND_FEEDBACK) && let Some(line) = deed(command, lines) {
        tell_operators(shared, name, &line, None);
    }
}

/// Tells the other operators, and the console with the `log_admin_commands` rule on, what a
/// player's command did. Returns what the player is to see: nothing of success, with the
/// `send_command_feedback` rule off.
pub fn tell_admins(shared: &crate::state::Shared, name: &str, command: &str, lines: Vec<String>) -> Vec<String> {
    use crate::gamerules::rule;
    let feedback = shared.rules.on(rule::SEND_COMMAND_FEEDBACK);
    if let Some(line) = deed(command, &lines) {
        if feedback {
            tell_operators(shared, name, &line, Some(name));
        }
        if shared.rules.on(rule::LOG_ADMIN_COMMANDS) {
            tracing::info!("§7[{name}: {line}]");
        }
    }
    let first = command.trim_start_matches('/').split_whitespace().next().unwrap_or_default().to_ascii_lowercase();
    let first = crate::script::bare(&first);
    if feedback || !(TOLD.contains(&first) || crate::script::NAMES.contains(&first)) {
        return lines;
    }
    lines.into_iter().filter(|l| l.starts_with("! ")).collect()
}

/// `[Amy: Set the time to 1000]`, in grey, to every operator but `except`.
pub fn tell_operators(shared: &crate::state::Shared, name: &str, line: &str, except: Option<&str>) {
    for player in shared.players.names().into_iter().filter(|n| except != Some(n.as_str()) && crate::access::is_op(n)) {
        if let Some((id, _)) = shared.players.entity_of(&player) {
            shared.players.send_to(id, crate::players::frame(&titan_protocol::packets::play::SystemChat::styled(format!("§7§o[{name}: {line}]"))));
        }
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
    // `/minecraft:give` is `/give`, for who may use it too.
    let long = name.strip_prefix("minecraft:").filter(|short| NAMES.contains(short)).map(str::to_owned);
    let (command, name) = match long {
        Some(short) => (command.trim_start().get("minecraft:".len()..).unwrap_or(command), short),
        None => (command, name),
    };
    match name.as_str() {
        // (`/?`, `/mem` and `/ver` go by the name they are short for.)
        _ if [name.as_str(), permission_name(&name)].into_iter().find(|n| NAMES.contains(n)).is_some_and(|own| !allowed(own, ctx)) => vec![format!("! You may not use /{name}. Ask an operator (operators are listed in ops.txt).")],
        // Those that work with one another, for whatever runs them.
        used if ctx.source.is_none() && (crate::script::NAMES.contains(&crate::script::bare(used)) || used == "scoreboard") => match crate::script::Source::of(ctx) {
            Some(src) => crate::script::run(&src, command).lines,
            None => needs_server(),
        },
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
        "ban-ip" => ban_ip(command, ctx),
        "pardon-ip" => {
            let Some(ip) = command.split_whitespace().nth(1) else { return vec!["! Usage: /pardon-ip <address>".to_owned()] };
            if ip.parse::<std::net::IpAddr>().is_err() {
                return vec!["! Invalid IP address".to_owned()];
            }
            match crate::access::set(crate::access::List::BannedIps, ip, false) {
                Ok(true) => vec![format!("Unbanned IP §f{ip}")],
                Ok(false) => vec!["! Nothing changed. That IP isn't banned".to_owned()],
                Err(err) => vec![format!("! {err}")],
            }
        }
        "defaultgamemode" => {
            let modes = ["survival", "creative", "adventure", "spectator"];
            let Some(mode) = command.split_whitespace().nth(1).and_then(|m| modes.iter().position(|n| n.eq_ignore_ascii_case(m))) else { return vec!["! Usage: /defaultgamemode <survival|creative|adventure|spectator>".to_owned()] };
            ctx.players.set_default_game_mode(mode as i32);
            // (With `force_gamemode`, those who are on are put in it too.)
            if let Some(shared) = ctx.server.filter(|s| s.live.force_gamemode()) {
                for player in shared.players.names() {
                    run(&format!("gamemode {} {player}", modes[mode]), &Context { op: true, name: CONSOLE, players: ctx.players, world: ctx.world, position: ctx.position, stats: ctx.stats, latency: None, server: ctx.server, source: None });
                }
            }
            vec![format!("The default game mode is now §a{}§r §8(until the server restarts; default_gamemode in titan.toml sets it for good)", modes[mode])]
        }
        "save-off" | "save-on" => {
            let on = name == "save-on";
            if crate::server::set_saving(on) == on {
                return vec![format!("! Saving is already turned {}", if on { "on" } else { "off" })];
            }
            vec![format!("Automatic saving is now {}", if on { "enabled" } else { "disabled" })]
        }
        "setidletimeout" => match command.split_whitespace().nth(1).and_then(|m| m.parse::<u32>().ok()) {
            Some(minutes) => {
                crate::players::set_idle_minutes(minutes);
                crate::config::keep(|c| c.player_idle_timeout = minutes);
                vec![if minutes > 0 { format!("The player idle timeout is now §a{minutes}§r minute(s)") } else { "Players are no longer kicked for being idle".to_owned() }]
            }
            None => vec!["! Usage: /setidletimeout <minutes>".to_owned()],
        },
        "teammsg" | "tm" => team_message(command, ctx),
        "transfer" => transfer(command, ctx),
        "banlist" => {
            if command.split_whitespace().nth(1).is_some_and(|w| w.eq_ignore_ascii_case("ips")) {
                let banned = crate::access::names_on(crate::access::List::BannedIps);
                return vec![if banned.is_empty() { "There are no banned addresses".to_owned() } else { format!("There {} §a{}§r banned address{}: §f{}", if banned.len() == 1 { "is" } else { "are" }, banned.len(), if banned.len() == 1 { "" } else { "es" }, banned.join("§r, §f")) }];
            }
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
            // With a plugin's name, that plugin's commands.
            let mut words = command.split_whitespace().skip(1);
            if let Some(plugin) = words.next() {
                return plugin_commands(ctx, plugin, words.next()).unwrap_or_else(|| vec![format!("! No plugin called {plugin} has added commands. /plugins lists the plugins.")]);
            }
            // A section for each kind there are any of: Titan's own first, then Java's (green when on, red when one would not start).
            // Each name tells more of the plugin in a box when the pointer rests on it.
            let all = ctx.server.map(|s| s.plugins.commands()).unwrap_or_default();
            let adds = |name: &str| all.iter().filter(|c| c.owner == name).count();
            let rust: Vec<String> = ctx.server.map(|s| s.plugins.names()).unwrap_or_default().into_iter().map(|n| format!("§<§b{n}\n§7A Titan plugin (.wasm)\n§7Commands: §f{}§>§a{n}§<§>", adds(&n))).collect();
            let java: Vec<String> = crate::java::details().into_iter().map(|p| format!("§<{}§>{}{}§<§>", plugin_hover(&p, adds(&p.name)), if p.on { "§a" } else { "§c" }, p.name)).collect();
            if rust.is_empty() && java.is_empty() {
                return vec!["Plugins (0): §7none loaded. Titan's own plugins (.wasm) go in the plugins folder; so do Java plugins (.jar) with java_plugins = true.".to_owned()];
            }
            let mut lines = vec![format!("# Plugins §7({})", rust.len() + java.len())];
            for (kind, names) in [("Rust", rust), ("Java", java)] {
                if !names.is_empty() {
                    lines.push(format!("§e{kind} §7({})§r: {}", names.len(), names.join("§r, ")));
                }
            }
            lines.push("§8/plugins <name> lists one plugin's commands.".to_owned());
            lines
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
                    if let Some(server) = server.arc() {
                        crate::script::reload(&server);
                    }
                }
                vec!["Read ops.txt, banned.txt and whitelist.txt again, and loaded the plugins and data packs again. §7(titan.toml is read when the server starts.)".to_owned()]
            }
            Err(err) => vec![format!("! {err}")],
        },
        "list" => {
            // `/list uuids` says each player's id after their name, as the game does.
            let uuids = command.split_whitespace().nth(1).is_some_and(|w| w.eq_ignore_ascii_case("uuids"));
            let names: Vec<String> = ctx.players.names().into_iter().map(|name| match ctx.players.uuid_of(&name).filter(|_| uuids) {
                Some((uuid, _)) => format!("{name} ({uuid})"),
                None => name,
            }).collect();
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
        "perf" => perf(command, ctx),
        "publish" => publish(ctx),
        // (A server is not a game opened to the network by one of its players: there is nothing to close.)
        "unpublish" => vec!["! No multiplayer game published".to_owned()],
        "debug" => debug(command, ctx),
        "jfr" => jfr(command),
        "fetchprofile" => crate::script::Source::of(ctx).map_or_else(needs_server, |src| crate::profiles::command(&src, command.trim().trim_start_matches('/'))),
        "memory" | "mem" => memory(ctx),
        "uptime" => uptime(ctx),
        "ping" => match ctx.latency {
            Some(ms) => vec![format!("Your ping is {}{ms} ms§r.", if ms < 100 { "§a" } else if ms < 250 { "§e" } else { "§c" })],
            None => vec!["Your ping has not been measured yet; try again in a few seconds.".to_owned()],
        },
        "version" | "about" | "ver" => version(ctx),
        "particle" => particle(command, ctx),
        "gamerule" => gamerule(command, ctx),
        "difficulty" => difficulty(command, ctx),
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
        "clear" | "enchant" | "title" | "tellraw" | "spawnpoint" | "setworldspawn" | "locate" | "worldborder" | "bossbar" | "scoreboard" | "team" => {
            let words: Vec<&str> = crate::script::words(command);
            let done = match name.as_str() {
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
            None => match crate::happen::tell(crate::happen::Of::Unknown, || about![ctx.name, command]) {
                crate::happen::Answer::Yes => vec![crate::lang::tr_with("unknown_command", &[("name", other)])],
                crate::happen::Answer::No => Vec::new(),
                crate::happen::Answer::Instead(told) => vec![told],
            },
        },
    }
}

/// The operator level a command takes, as in the game: 2 for most, 3 for those that manage
/// players, 4 for those that manage the server itself.
pub fn needs(name: &str) -> u8 {
    match name {
        "stop" | "save-all" | "save-off" | "save-on" | "perf" | "publish" | "jfr" => 4,
        "ban" | "ban-ip" | "banlist" | "deop" | "kick" | "op" | "ops" | "pardon" | "pardon-ip" | "unban" | "whitelist" | "setidletimeout" | "transfer" | "tick" | "debug" => 3,
        _ => 2,
    }
}

/// The operator level of whoever runs a command: 4 for the console, an operator's own, 0 for anyone else.
pub fn level(ctx: &Context<'_>) -> u8 {
    match ctx.source {
        Some(source) => source.level,
        None if !ctx.op => 0,
        // (One let through as an operator without being on the list has the usual level.)
        None if ctx.players.uuid_of(ctx.name).is_some() => match crate::access::op_level(ctx.name) {
            0 => crate::access::usual_op_level(),
            level => level,
        },
        None => 4,
    }
}

/// Whether whoever ran a command may use it.
fn allowed(name: &str, ctx: &Context<'_>) -> bool {
    let level = level(ctx);
    match ctx.server {
        // (A function or a command block has the leave it has, whoever it goes by the name of.)
        Some(server) if ctx.name != CONSOLE && ctx.source.is_none_or(|s| s.typed_by.is_some()) => may(server, ctx.source.and_then(|s| s.typed_by.as_deref()).unwrap_or(ctx.name), level, name),
        Some(server) => level >= needs(name) || server.config.is_public(name),
        None => level >= needs(name) || crate::config::PUBLIC_COMMANDS.contains(&name),
    }
}

/// The one name a command has for permissions, whichever of its names is typed: what is denied
/// by one is denied by all.
fn permission_name(name: &str) -> &str {
    match name {
        "tp" => "teleport",
        "tell" | "w" | "r" => "msg",
        "xp" => "experience",
        "tm" => "teammsg",
        "unban" => "pardon",
        "bc" => "broadcast",
        "pl" => "plugins",
        "?" => "help",
        "mem" => "memory",
        "about" | "ver" => "version",
        "gm" | "gmc" | "gms" | "gmsp" | "gma" => "gamemode",
        "day" | "night" | "noon" | "midnight" => "time",
        "sun" | "rain" | "thunder" => "weather",
        "save-on" => "save-off",
        _ => name,
    }
}

/// Whether a player of an operator level may use a command. What a plugin that manages
/// permissions says of `minecraft.command.<name>` counts first, for operators as well.
pub fn may(server: &crate::state::Shared, who: &str, level: u8, name: &str) -> bool {
    if let Some(said) = server.plugins.permitted(server, who, &format!("minecraft.command.{}", permission_name(name))) {
        return said;
    }
    // (A Java plugin may give a command to somebody who is no operator, by the name Paper knows it by.)
    level >= needs(name) || server.config.is_public(name) || crate::java::permitted(who, &format!("minecraft.command.{name}"))
}

/// The commands a player may use, the plugins' among them.
/// `name` is who they are for: a Java plugin that manages permissions may have given them more.
pub fn tree_for(server: &crate::state::Shared, level: u8, name: &str) -> Vec<Spec> {
    let op = level >= 2;
    let mut specs = tree(&|command| if command == crate::gamerules::CARTS { server.rules.new_carts() } else { may(server, name, level, command) });
    // Timeline markers (from enabled data packs) are names `/time set` accepts.
    let markers: Vec<String> = server.script.packs().timelines().into_iter().flat_map(|timeline| timeline.3).map(|(name, _)| name).collect();
    if !markers.is_empty() {
        if let Some(time) = specs.iter_mut().find(|s| s.name == "time") {
            if let Some(set) = time.next.iter_mut().find(|s| s.name == "set") {
                set.next.extend(markers.iter().filter(|name| !["day", "noon", "night", "midnight"].iter().any(|own| name.strip_prefix("minecraft:") == Some(own))).map(|name| Spec::word(intern(name), vec![])));
            }
        }
    }
    for command in server.plugins.commands().into_iter().filter(|c| server.plugins.may_use(server, c, name, op)) {
        specs.push(Spec::word(intern(&command.name), vec![Spec::arg("arguments", ArgType::Text, vec![])]));
    }
    // With signed chat, what is said to somebody by a command is a message the game signs.
    if server.config.signed_chat {
        fn messages(spec: &mut Spec) {
            if spec.name == "message" && spec.arg == Some(ArgType::Text) {
                spec.arg = Some(ArgType::Message);
            }
            spec.next.iter_mut().for_each(messages);
        }
        specs.iter_mut().filter(|s| matches!(s.name, "say" | "me" | "msg" | "tell" | "w" | "teammsg" | "tm")).for_each(messages);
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

/// A line a command answered with, as a player is shown it in chat: gold for a heading, red for
/// a problem; with `symbols` each kind of line is marked by a sign of its own and takes the
/// colours of Titan's site.
pub fn shown(line: &str, symbols: bool) -> String {
    let (heading, problem) = (line.strip_prefix("# "), line.strip_prefix("! "));
    if !symbols {
        return match (heading, problem) {
            (Some(heading), _) => format!("§6{heading}"),
            (_, Some(problem)) => format!("§c{problem}"),
            _ => line.to_owned(),
        };
    }
    // The colours of Titan's site: violet and ice on the dark of space.
    const VIOLET: &str = "§#9b6bff";
    const LILAC: &str = "§#c9a3ff";
    const ICE: &str = "§#6fd6f0";
    const TEXT: &str = "§#dfe5ee";
    const MUTED: &str = "§#98a4b5";
    const DIM: &str = "§#5d6878";
    const ROSE: &str = "§#f87171";
    // The game's sixteen colours within a line give way to the nearest of the site's.
    let themed = |text: &str| {
        let mut out = String::with_capacity(text.len() + 32);
        let mut chars = text.chars().peekable();
        while let Some(c) = chars.next() {
            let code = if c == '§' { chars.peek().copied() } else { None };
            let colour = match code {
                Some('b' | '3' | '9') => Some(ICE),
                Some('7') => Some(MUTED),
                Some('8' | '0') => Some(DIM),
                Some('a' | '2') => Some("§#3ecf8e"),
                Some('c' | '4') => Some(ROSE),
                Some('e') => Some("§#f5c451"),
                Some('6') => Some("§#f5a524"),
                Some('f') => Some("§#ffffff"),
                Some('d') => Some(LILAC),
                Some('5' | '1') => Some(VIOLET),
                _ => None,
            };
            match (colour, code) {
                (Some(colour), _) => {
                    chars.next();
                    out.push_str(colour);
                }
                // Back to the plain colour of a line, which here is the site's soft white.
                (None, Some('r')) => {
                    chars.next();
                    out.push_str("§r");
                    out.push_str(TEXT);
                }
                _ => out.push(c),
            }
        }
        out
    };
    let arrow = format!(" {DIM}\u{00bb} ");
    if let Some(heading) = heading {
        return format!("{VIOLET}\u{2726} {LILAC}{}", themed(heading));
    }
    if let Some(problem) = problem {
        return format!("{ROSE}\u{2716} {}", themed(problem));
    }
    // A line of a list (a command in /help), set in a little.
    if let Some(entry) = line.strip_prefix(' ') {
        return format!(" {VIOLET}\u{2022} {TEXT}{}", themed(&entry.replace(" §8- ", &arrow)));
    }
    // A topic within a list.
    if let Some(topic) = line.strip_prefix("§e") {
        return format!("{ICE}\u{25b8} {}", themed(topic));
    }
    // A hint or a footer.
    if let Some(hint) = line.strip_prefix("§8") {
        return format!("{MUTED}\u{27a5} {}", themed(hint));
    }
    if line.is_empty() {
        return String::new();
    }
    format!("{VIOLET}\u{00bb} {TEXT}{}", themed(&line.replace(" §8- ", &arrow)))
}

/// Sends a player the commands they may use and their operator level (which the F3 debug keys go by).
pub fn send_permissions(server: &crate::state::Shared, name: &str) {
    let Some((entity_id, spelt)) = server.players.entity_of(name) else { return };
    let level = crate::access::op_level(&spelt);
    let mut tree = tree_for(server, level, &spelt);
    // (Plugins may leave some out of what they are shown; whoever knows of one may still use it.)
    let shown = || tree.iter().map(|s| s.name).collect::<Vec<&str>>().join(" ");
    let answer = server.players.uuid_of(&spelt).map(|(who, _)| crate::happen::tell(crate::happen::Of::CommandsShown, || about![who, shown()]));
    match answer {
        Some(crate::happen::Answer::No) => tree.clear(),
        Some(crate::happen::Answer::Instead(kept)) => tree.retain(|s| kept.split(' ').any(|k| k == s.name)),
        _ => {}
    }
    server.players.send_to(entity_id, crate::players::frame(&titan_protocol::packets::play::Commands { commands: tree }));
    server.players.send_to(entity_id, crate::players::frame(&titan_protocol::packets::play::EntityEvent { entity_id, event: 24 + level }));
}

fn op(command: &str, ctx: &Context<'_>) -> Vec<String> {
    let making = command.split_whitespace().next().is_some_and(|w| w.eq_ignore_ascii_case("op"));
    let Some(who) = command.split_whitespace().nth(1) else { return vec![format!("! Usage: /{} <player>", if making { "op" } else { "deop" })] };
    // A selector makes or takes operators one after another, as /kick and /ban do.
    if who.starts_with('@') {
        let all = meant(ctx, who);
        if all.is_empty() {
            return vec![crate::lang::tr_with("no_player", &[("name", who)])];
        }
        return all.iter().flat_map(|name| op(&command.replacen(who, name, 1), ctx)).collect();
    }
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

/// The players a word of a command means: the one of that name, or those a selector
/// picks (`@a`, `@a[gamemode=survival]`). A selector that picks nobody means nobody.
fn meant(ctx: &Context<'_>, word: &str) -> Vec<String> {
    if !word.starts_with('@') {
        return vec![word.to_owned()];
    }
    let own;
    let src = match ctx.source {
        Some(src) => src,
        None => match crate::script::Source::of(ctx) {
            Some(src) => {
                own = src;
                &own
            }
            None => return Vec::new(),
        },
    };
    let picked = crate::script::select::read(src, &mut crate::script::Reader::new(word)).unwrap_or_default();
    picked.into_iter().filter(|b| matches!(b.who, crate::script::Who::Player)).map(|b| b.name).collect()
}

/// Where the word of a command that names a player (the `index`th) is a selector, the command
/// as run for each player it picks, one after another; `None` where it is a plain name.
fn for_each_meant(command: &str, ctx: &Context<'_>, index: usize, run: fn(&str, &Context<'_>) -> Vec<String>) -> Option<Vec<String>> {
    let who = command.split_whitespace().nth(index).filter(|w| w.starts_with('@'))?;
    let all = meant(ctx, who);
    if all.is_empty() {
        return Some(vec![crate::lang::tr_with("no_player", &[("name", who)])]);
    }
    Some(all.iter().flat_map(|name| run(&command.replacen(who, name, 1), ctx)).collect())
}

fn kick(command: &str, ctx: &Context<'_>) -> Vec<String> {
    let Some(who) = command.split_whitespace().nth(1) else { return vec!["! Usage: /kick <player> [reason]".to_owned()] };
    let reason = match rest_after(command, 2) {
        "" => "Kicked by an operator",
        text => text,
    };
    let all = meant(ctx, who);
    if all.is_empty() {
        return vec![crate::lang::tr_with("no_player", &[("name", who)])];
    }
    all.iter()
        .map(|who| match ctx.players.kick(who, reason) {
            Some(spelt) => format!("Kicked §f{spelt}§r: {reason}"),
            None => crate::lang::tr_with("no_player", &[("name", who)]),
        })
        .collect()
}

fn ban(command: &str, ctx: &Context<'_>) -> Vec<String> {
    let Some(who) = command.split_whitespace().nth(1) else { return vec!["! Usage: /ban <player> [reason]".to_owned()] };
    // (A selector bans everyone it picks, one after another.)
    if who.starts_with('@') {
        let all = meant(ctx, who);
        if all.is_empty() {
            return vec![crate::lang::tr_with("no_player", &[("name", who)])];
        }
        return all.iter().flat_map(|name| ban(&command.replacen(who, name, 1), ctx)).collect();
    }
    let spelt = ctx.players.uuid_of(who).map_or_else(|| who.to_owned(), |(_, s)| s);
    let given = rest_after(command, 2);
    let reason = match given {
        "" => crate::lang::tr("banned"),
        text => text.to_owned(),
    };
    match crate::access::ban(crate::access::List::Banned, &spelt, given, ctx.name) {
        Ok(changed) => {
            ctx.players.kick(&spelt, &reason);
            vec![if changed { format!("Banned §f{spelt}§r: {reason}") } else { format!("! {spelt} is already banned") }]
        }
        Err(err) => vec![format!("! {err}")],
    }
}

/// `/ban-ip <address|player> [reason]`: nobody joins from there, and whoever is on from there goes.
fn ban_ip(command: &str, ctx: &Context<'_>) -> Vec<String> {
    if let Some(done) = for_each_meant(command, ctx, 1, ban_ip) {
        return done;
    }
    let Some(target) = command.split_whitespace().nth(1) else { return vec!["! Usage: /ban-ip <address|player> [reason]".to_owned()] };
    let Some(ip) = target.parse::<std::net::IpAddr>().ok().or_else(|| ctx.players.ip_of(target)) else { return vec!["! Invalid IP address or unknown player".to_owned()] };
    let given = rest_after(command, 2);
    let reason = match given {
        "" => crate::lang::tr("banned"),
        text => text.to_owned(),
    };
    match crate::access::ban(crate::access::List::BannedIps, &ip.to_string(), given, ctx.name) {
        Ok(true) => {
            let gone = ctx.players.joined_from(ip);
            for name in &gone {
                ctx.players.kick(name, &reason);
            }
            let mut lines = vec![format!("Banned IP §f{ip}§r: {reason}")];
            if !gone.is_empty() {
                lines.push(format!("This ban affects {} player(s): §f{}", gone.len(), gone.join("§r, §f")));
            }
            lines
        }
        Ok(false) => vec!["! Nothing changed. That IP is already banned".to_owned()],
        Err(err) => vec![format!("! {err}")],
    }
}

/// `/teammsg <message>`: to everyone on the sender's team.
fn team_message(command: &str, ctx: &Context<'_>) -> Vec<String> {
    let text = rest_after(command, 1);
    if text.is_empty() {
        return vec!["! Usage: /teammsg <message>".to_owned()];
    }
    let Some(server) = ctx.server else { return needs_server() };
    let Some((_, team)) = server.scoreboard.team_of(ctx.name) else { return vec!["! You must be on a team to message your team".to_owned()] };
    let shown = team.display.clone();
    let plain = crate::players::frame(&titan_protocol::packets::play::SystemChat::styled(format!("[{shown}] <{}> {text}", ctx.name)));
    // Signed by the game, it goes on signed.
    let signed = crate::signed::carried(text, ctx.name, "team_msg_command_incoming", Some(format!("[{shown}]")));
    for member in team.members.iter().filter(|m| !m.eq_ignore_ascii_case(ctx.name)) {
        if let Some((id, _)) = ctx.players.entity_of(member) {
            match &signed {
                Some(line) => ctx.players.send_signed(Some(id), plain.clone(), line.clone()),
                None => ctx.players.say(Some(id), plain.clone()),
            }
        }
    }
    let mine = format!("-> [{shown}] <{}> {text}", ctx.name);
    if let (Some(line), Some((id, _))) = (signed, ctx.players.entity_of(ctx.name)) {
        ctx.players.send_signed(Some(id), crate::players::frame(&titan_protocol::packets::play::SystemChat::styled(mine)), crate::signed::Line { kind: "team_msg_command_outgoing", ..line });
        return Vec::new();
    }
    vec![mine]
}

/// `/transfer <host> [port] [player]`: sends players on to another server (games from 1.20.5).
fn transfer(command: &str, ctx: &Context<'_>) -> Vec<String> {
    if let Some(done) = for_each_meant(command, ctx, 3, transfer) {
        return done;
    }
    let words: Vec<&str> = command.split_whitespace().skip(1).collect();
    let Some(host) = words.first() else { return vec!["! Usage: /transfer <host> [port] [player]".to_owned()] };
    let Some(port) = words.get(1).map_or(Some(25565), |p| p.parse::<u16>().ok().filter(|p| *p > 0)) else { return vec!["! The port is a number from 1 to 65535".to_owned()] };
    let who = match words.get(2) {
        Some(name) => name,
        None if ctx.players.uuid_of(ctx.name).is_some() => ctx.name,
        None => return vec!["! Say which player to transfer".to_owned()],
    };
    let Some((id, spelt)) = ctx.players.entity_of(who) else { return vec![crate::lang::tr_with("no_player", &[("name", who)])] };
    ctx.players.send_to(id, crate::players::frame(&titan_protocol::packets::play::Transfer { host: (*host).to_owned(), port: i32::from(port) }));
    vec![format!("Transferring §f{spelt}§r to {host}:{port}")]
}

fn pardon(command: &str) -> Vec<String> {
    let Some(who) = command.split_whitespace().nth(1) else { return vec!["! Usage: /pardon <player>".to_owned()] };
    match crate::access::set(crate::access::List::Banned, who, false) {
        Ok(true) => vec![format!("Unbanned §f{who}")],
        Ok(false) => vec![format!("! {who} is not banned")],
        Err(err) => vec![format!("! {err}")],
    }
}

/// Sends away whoever is on and not on the whitelist, while that is on and `enforce_whitelist` too.
pub fn kick_unlisted(server: &crate::state::Shared) {
    if crate::access::whitelist_on() && server.live.enforce_whitelist() {
        for name in server.players.names().iter().filter(|n| !crate::access::is_whitelisted(n)) {
            server.players.kick(name, &crate::lang::tr("not_whitelisted"));
        }
    }
}

fn whitelist(command: &str, ctx: &Context<'_>) -> Vec<String> {
    use crate::access::List;
    // (`/whitelist add @a` puts everyone who is on now onto it.)
    if let Some(done) = for_each_meant(command, ctx, 2, whitelist) {
        return done;
    }
    let words: Vec<&str> = command.split_whitespace().skip(1).collect();
    let lower: Vec<String> = words.iter().map(|w| w.to_ascii_lowercase()).collect();
    match lower.iter().map(String::as_str).collect::<Vec<_>>().as_slice() {
        ["on"] => {
            crate::access::set_whitelist(true);
            crate::happen::tell(crate::happen::Of::Whitelist, || about![true]);
            crate::config::keep(|c| c.whitelist = true);
            // Those online who are not on it go, if the server is set to do that.
            ctx.server.iter().for_each(|s| kick_unlisted(s));
            vec!["The whitelist is now §aon§r".to_owned()]
        }
        ["off"] => {
            crate::access::set_whitelist(false);
            crate::happen::tell(crate::happen::Of::Whitelist, || about![false]);
            crate::config::keep(|c| c.whitelist = false);
            vec!["The whitelist is now §coff§r".to_owned()]
        }
        ["list"] => {
            let names = crate::access::names_on(List::Whitelist);
            vec![format!("The whitelist is {} and has §a{}§r player{}: §f{}", if crate::access::whitelist_on() { "§aon§r" } else { "§coff§r" }, names.len(), if names.len() == 1 { "" } else { "s" }, names.join("§r, §f"))]
        }
        ["reload"] => match crate::access::reload() {
            Ok(()) => {
                ctx.server.iter().for_each(|s| kick_unlisted(s));
                vec!["Read whitelist.txt again".to_owned()]
            }
            Err(err) => vec![format!("! {err}")],
        },
        [verb @ ("add" | "remove"), _] => {
            let adding = *verb == "add";
            let who = words[1];
            let done = crate::access::set(List::Whitelist, who, adding);
            if !adding && done == Ok(true) {
                ctx.server.iter().for_each(|s| kick_unlisted(s));
            }
            match done {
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
    // (A selector whispers to everyone it picks.)
    if let Some(done) = (!replying).then(|| for_each_meant(command, ctx, 1, message)).flatten() {
        return done;
    }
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
    let mut signed = false;
    let spelt = if to_console {
        CONSOLE.to_owned()
    } else {
        let Some((entity_id, spelt)) = ctx.players.entity_of(&who) else { return vec![crate::lang::tr_with("no_player", &[("name", &who)])] };
        let plain = crate::players::frame(&titan_protocol::packets::play::SystemChat::styled(format!("§7§o{} whispers to you: {text}", ctx.name)));
        // Signed by the game, it goes on signed: to them, and back to whoever whispered.
        match (crate::signed::carried(text, ctx.name, "msg_command_incoming", None), ctx.players.entity_of(ctx.name)) {
            (Some(line), Some((me, _))) => {
                ctx.players.send_signed(Some(entity_id), plain, line.clone());
                let mine = crate::players::frame(&titan_protocol::packets::play::SystemChat::styled(format!("§7§oYou whisper to {spelt}: {text}")));
                ctx.players.send_signed(Some(me), mine, crate::signed::Line { kind: "msg_command_outgoing", target: Some(spelt.clone()), ..line });
                signed = true;
            }
            _ => ctx.players.say(Some(entity_id), plain),
        }
        spelt
    };
    tracing::info!("§7[{} -> {spelt}] {text}", ctx.name);
    let mut last = LAST_MESSAGED.lock().unwrap_or_else(|e| e.into_inner());
    let map = last.get_or_insert_with(Default::default);
    map.insert(spelt.to_lowercase(), ctx.name.to_owned());
    map.insert(ctx.name.to_lowercase(), spelt.clone());
    if signed {
        return Vec::new();
    }
    vec![format!("§7§oYou whisper to {spelt}: {text}")]
}

const SPEED_USAGE: &str = "! Usage: /speed <0-10> [walk|fly] [player]";

/// `/time`: the clock of the dimension it is run in, or `/time of <clock> …` for another.
/// It sets, moves, pauses and paces a clock and says where it and its timelines are (`TimeCommand`).
fn time(command: &str, ctx: &Context<'_>) -> Vec<String> {
    match ctx.server {
        Some(server) => time_of(server, command).1,
        None => needs_server(),
    }
}

/// The same for a server, with the number the command comes to (what `/execute store` keeps):
/// the clock's ticks, or what was asked.
pub fn time_of(server: &crate::state::Shared, command: &str) -> (i64, Vec<String>) {
    let (said, value) = time_said(server, command);
    (value.unwrap_or_else(|| i64::from(!said.first().is_some_and(|line| line.starts_with('!')))), said)
}

fn time_said(server: &crate::state::Shared, command: &str) -> (Vec<String>, Option<i64>) {
    use crate::clock::{self, Marker, Timeline};
    const USAGE: &str = "! Usage: /time [of <clock>] set <time or marker>, add <time>, query <time|gametime|a timeline [repetition]>, pause, resume, rate <rate>";
    let mut words: Vec<&str> = command.split_whitespace().skip(1).collect();
    // Which clock: one that is named, or the one the dimension goes by.
    let named = words.first().is_some_and(|w| w.eq_ignore_ascii_case("of"));
    let clock = if named {
        let Some(name) = words.get(1).copied() else { return (vec![USAGE.to_owned()], None) };
        let Some(clock) = clock::named(name) else { return (vec![format!("! There is no clock called {name} (there are {})", clock::names().join(" and "))], None) };
        words.drain(..2);
        clock
    } else if matches!(words.as_slice(), ["query", "gametime"]) {
        return (vec![format!("The game time is §a{}§r tick(s)", server.world_ticks())], Some(server.world_ticks()));
    } else {
        match clock::of_dimension(server.dim) {
            Some(clock) => clock,
            None => return (vec![format!("! There is no default clock in dimension {}", server.dimension_name())], None),
        }
    };
    let name = clock::names()[clock];
    // The timelines and markers: the game's own, and those of data packs.
    let (mut timelines, mut markers) = clock::builtin();
    for (id, of, period, marked) in server.script.packs().timelines() {
        let Some(of) = clock::named(&of) else { continue };
        markers.retain(|m| !marked.iter().any(|(marker, _)| *marker == m.name));
        markers.extend(marked.into_iter().map(|(marker, ticks)| Marker { name: marker, clock: of, ticks, period }));
        timelines.retain(|t| t.name != id);
        timelines.push(Timeline { name: id, clock: of, period });
    }
    let same = |have: &str, asked: &str| have.eq_ignore_ascii_case(asked) || have.strip_prefix("minecraft:").is_some_and(|h| h.eq_ignore_ascii_case(asked));
    let ticks_of = |w: &str| crate::script::ticks(&mut crate::script::Reader::new(w), "A time").ok();
    let total = server.clock_total(clock);
    // What the command comes to, where it is not the clock's ticks afterwards.
    let mut value = None;
    let said = 'said: {
    match words.as_slice() {
        ["set", what] => {
            if let Some(marker) = markers.iter().find(|m| same(&m.name, what)) {
                if marker.clock != clock {
                    break 'said vec![format!("! Time marker {} does not exist for clock {name}", marker.name)];
                }
                if marker.is_at(total) {
                    break 'said vec![format!("! Clock {name} is already at time marker {}", marker.name)];
                }
                server.set_clock_total(clock, marker.from(total));
                break 'said vec![format!("Set §f{name}§r to time marker §a{}", marker.name)];
            }
            // A number of ticks is where the clock is put, counted from its start.
            match ticks_of(what) {
                Some(n) if n == total => vec![format!("! Clock {name} is already set to {n} tick(s)")],
                Some(n) => {
                    server.set_clock_total(clock, n);
                    vec![format!("Set §f{name}§r to §a{n}§r tick(s)")]
                }
                None if what.parse::<f64>().is_err() && !what.ends_with(['t', 's', 'd']) => vec![format!("! Time marker {what} does not exist for clock {name}")],
                None => vec![format!("! Not a time: {what} (such as 1000, 30s or 2d, or a marker such as day, noon, night or midnight)")],
            }
        }
        ["add", n] => match n.parse::<i64>().ok().or_else(|| ticks_of(n)) {
            Some(n) => {
                server.clocks.add(clock, server.world_ticks(), n);
                server.tell_time();
                vec![format!("Set §f{name}§r to §a{}§r tick(s)", server.clock_total(clock))]
            }
            None => vec![format!("! Not a time: {n} (such as 1000, 30s or 2d)")],
        },
        ["query", "gametime"] => vec!["! /time query gametime is asked of the world, not of a clock".to_owned()],
        ["query"] | ["query", "time"] => vec![format!("Clock §f{name}§r is at §a{total}§r tick(s)")],
        // (As it was asked before the game had clocks: the time of day.)
        ["query", "daytime"] => vec![format!("The time is §a{}", total.rem_euclid(24_000))],
        ["query", timeline, rest @ ..] if rest.is_empty() || matches!(rest, ["repetition"]) => {
            let Some(timeline) = timelines.iter().find(|t| same(&t.name, timeline)) else { break 'said vec![format!("! There is no timeline called {timeline}")] };
            if timeline.clock != clock {
                break 'said vec![format!("! Timeline {} is not valid for clock {name}", timeline.name)];
            }
            match (rest.is_empty(), timeline.period) {
                (true, period) => {
                    value = Some(period.map_or(total, |p| total % p));
                    vec![format!("Timeline §f{}§r is at §a{}§r tick(s)", timeline.name, period.map_or(total, |p| total % p))]
                }
                (false, period) => {
                    value = Some(period.map_or(0, |p| total / p));
                    vec![format!("Timeline §f{}§r has passed §a{}§r repetition(s)", timeline.name, period.map_or(0, |p| total / p))]
                }
            }
        }
        ["pause"] | ["resume"] => {
            let pause = words[0] == "pause";
            if server.clocks.paused(clock) == pause {
                break 'said vec![format!("! Clock {name} is already {}", if pause { "paused" } else { "running" })];
            }
            server.clocks.set_paused(clock, pause);
            server.tell_time();
            vec![format!("{} clock §f{name}", if pause { "Paused" } else { "Resumed" })]
        }
        ["rate", rate] => match rate.parse::<f32>().ok().filter(|r| (1.0e-5..=1000.0).contains(r)) {
            Some(rate) if server.clocks.rate(clock) == rate => vec![format!("! Clock {name} is already advancing at {rate:?}x normal rate")],
            Some(rate) => {
                server.clocks.set_rate(clock, rate);
                server.tell_time();
                vec![format!("Clock §f{name}§r will now advance at §a{rate:?}x§r normal rate")]
            }
            None => vec![format!("! Not a rate: {rate} (a number from 0.00001 to 1000; 1 is the usual)")],
        },
        _ => vec![USAGE.to_owned()],
    }
    };
    let failed = said.first().is_some_and(|line| line.starts_with('!'));
    let kept = match words.first().copied() {
        _ if failed => Some(0),
        Some("pause" | "resume" | "rate") => Some(1),
        Some("set" | "add") => Some(server.clock_total(clock) % i64::from(i32::MAX)),
        _ => value.or(Some(total)).map(|v| v % i64::from(i32::MAX)),
    };
    (said, kept)
}

fn weather(command: &str, ctx: &Context<'_>) -> Vec<String> {
    const USAGE: &str = "! Usage: /weather <clear|rain|thunder> [how long, such as 600, 30s or 1d]";
    let Some(server) = ctx.server else { return needs_server() };
    let mut words = command.split_whitespace().skip(1);
    let (kind, name) = match words.next().map(str::to_ascii_lowercase).as_deref() {
        Some("clear" | "sun") => (0, "clear"),
        Some("rain") => (1, "rain"),
        Some("thunder") => (2, "thunder"),
        _ => return vec![USAGE.to_owned()],
    };
    let ticks = match words.next().map(|w| crate::script::ticks(&mut crate::script::Reader::new(w), "How long")) {
        None => None,
        Some(Ok(n)) => Some(n.clamp(1, i64::from(i32::MAX)) as i32),
        Some(Err(line)) => return vec![line],
    };
    server.skies.set(kind, ticks);
    vec![format!("Set the weather to §a{name}")]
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

/// Sets a game rule, and what goes with it. Gives its name and what it is now.
pub fn set_rule<'a>(server: &crate::state::Shared, rule: &'a str, value: &str) -> Result<(&'a str, String), String> {
    let value = match crate::happen::tell(crate::happen::Of::Rule, || about![rule.strip_prefix("minecraft:").unwrap_or(rule), value]) {
        crate::happen::Answer::Yes => std::borrow::Cow::Borrowed(value),
        crate::happen::Answer::No => return Err("A plugin keeps that rule as it is".to_owned()),
        crate::happen::Answer::Instead(other) => other.into(),
    };
    let now = server.rules.set(rule, &value)?;
    let rule = rule.strip_prefix("minecraft:").unwrap_or(rule);
    // What the client shows itself follows at once.
    let on = if now == "true" { 1.0 } else { 0.0 };
    let event = |event: u8| server.players.broadcast_everywhere(crate::players::frame(&titan_protocol::packets::play::GameEvent { event, value: on }));
    match rule {
        "immediate_respawn" => event(11),
        "limited_crafting" => event(12),
        "advance_time" => server.players.broadcast_everywhere(server.time_frame()),
        _ => {}
    }
    Ok((rule, now))
}

/// An operator set a rule on the game's own screen: every operator is told.
pub fn rule_chosen(server: &crate::state::Shared, by: &str, rule: &str, value: &str) {
    match set_rule(server, rule, value) {
        Ok((rule, now)) => {
            tracing::info!("§7[{by}: set the game rule {rule} to {now}]");
            let said = crate::players::frame(&titan_protocol::packets::play::SystemChatTranslated { key: "commands.gamerule.set".to_owned(), args: vec![titan_protocol::text::TextPart::Plain(rule.to_owned()), titan_protocol::text::TextPart::Plain(now)] });
            for player in server.players.names().into_iter().filter(|n| crate::access::is_op(n)) {
                if let Some((id, _)) = server.players.entity_of(&player) {
                    server.players.send_to(id, said.clone());
                }
            }
        }
        Err(e) => tracing::warn!("{by} chose a game rule that cannot be: {e}"),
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
            let mut out = vec!["Game rules:".to_owned()];
            let listed: Vec<String> = rules
                .names()
                .map(|rule| {
                    let value = rules.get(rule).unwrap_or_default();
                    format!("{rule}=§a{value}§r")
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
        [rule, value] => match set_rule(server, rule, value) {
            Ok((rule, now)) => vec![format!("Game rule {rule} is now set to: §a{now}§r")],
            Err(e) => vec![format!("! {e}")],
        },
        _ => vec!["! Usage: /gamerule [rule] [value]".to_owned()],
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
                    crate::happen::tell(crate::happen::Of::Difficulty, || about![now]);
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
        Some((now, peak)) => {
            let mut lines = vec!["# Memory".to_owned(), format!("In use: §a{}§r (highest so far §7{}§r)", format_bytes(now), format_bytes(peak))];
            lines.extend(crate::stats::heap().map(|(used, free)| format!("Of that, holding something: §7{}§r; freed and waiting to be used again: §7{}§r", format_bytes(used), format_bytes(free))));
            lines
        }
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

/// Words that show more in a box when the pointer rests on them and, where `click` says so
/// (`url:`, `run:` or `copy:`), do something when they are clicked. The console sees the words alone.
fn rich(words: &str, box_of: &[String], click: &str) -> String {
    format!("§<{}§>§[{click}§]{words}§r§[§]§<§>", box_of.join("\n"))
}

/// `/version`: what the server is, what it speaks and how it is set up. Most of it tells more
/// when the pointer rests on it, and the links can be clicked.
fn version(ctx: &Context<'_>) -> Vec<String> {
    const SITE: &str = "https://thetitanproject.dev";
    const CODE: &str = "https://github.com/Xathr/Titan";
    let (own, game, protocol) = (crate::updates::VERSION, titan_protocol::GAME_VERSION, titan_protocol::PROTOCOL_VERSION);
    let build = format!("{} {}, {}", std::env::consts::OS, std::env::consts::ARCH, if cfg!(debug_assertions) { "debug build" } else { "release build" });
    let release = if crate::updates::RELEASE.is_some() { "§aA released version" } else { "§eBuilt from the newest code, after the last release" };
    let copied = format!("Titan {own}, Minecraft {game} (protocol {protocol}), {build}");
    let mut lines = vec![
        format!("# {}", rich(&format!("Titan {own}"), &[format!("§fTitan {own}"), release.to_owned(), format!("§7Built for: §f{build}"), "§8Click to copy, for a bug report".to_owned()], &format!("copy:{copied}"))),
    ];
    if let Some(newer) = crate::updates::found() {
        lines.push(format!("§7Update:§r {}", rich(&format!("§a§n{newer} is out"), &[format!("§7This is §f{own}"), "§8Click to open the download page".to_owned()], &format!("url:{}", crate::updates::PAGE))));
    }
    let mut speaks = vec![format!("§fMinecraft: Java Edition {game}"), format!("§7Protocol: §f{protocol}")];
    let mut lets_in = None;
    if let Some(server) = ctx.server {
        let config = &server.config;
        let (short, more) = match (config.multiversion, config.allowed_versions.is_empty()) {
            (false, _) => ("§cnot accepted".to_owned(), vec![format!("§7Only §f{game}§7 can join"), "§7Set §fmultiversion = true§7 to let others in".to_owned()]),
            (true, true) => ("§aaccepted".to_owned(), vec!["§7Older clients are translated by Titan itself".to_owned()]),
            (true, false) => ("§asome accepted".to_owned(), vec![format!("§7Let in: §f{}", config.allowed_versions.join(", "))]),
        };
        speaks.push(format!("§7Other versions: {short}"));
        lets_in = Some(rich(&short, &[more, vec!["§8Click to read about older clients".to_owned()]].concat(), &format!("url:{SITE}/titan/docs/older-clients/")));
    }
    speaks.push("§8Click to read about this version".to_owned());
    lines.push(format!("§7Minecraft:§r {}{}", rich(&format!("§f{game}"), &speaks, &format!("url:https://minecraft.wiki/w/Java_Edition_{game}")), lets_in.map(|l| format!(" §8·§r §7other versions§r {l}")).unwrap_or_default()));
    if let Some(server) = ctx.server {
        let config = &server.config;
        let mut names = ctx.players.names();
        names.sort_unstable();
        let more = names.len().saturating_sub(10);
        let mut who = vec![if config.online_mode { "§7Accounts are checked with Mojang §f(online mode)" } else { "§7Accounts are not checked §f(offline mode)" }.to_owned()];
        who.extend(names.iter().take(10).map(|n| format!("§8- §f{}", n.replace('§', ""))));
        who.extend((more > 0).then(|| format!("§8and {more} more")));
        who.push("§8Click for the list of players".to_owned());
        lines.push(format!("§7Players:§r {}", rich(&format!("§f{}§r of {}", ctx.players.online(), server.players.max()), &who, "run:/list")));
        let world = [format!("§7Kind of world: §f{}", config.world_type), format!("§7View distance: §f{} chunks", server.live.view_distance()), format!("§7Simulation distance: §f{} chunks", server.live.simulation_distance()), format!("§7Difficulty: §f{}", server.rules.difficulty_name())];
        lines.push(format!("§7World:§r {}", rich(&format!("§f{}", config.world_type), &world, "")));
        let plugins = server.plugins.names();
        let java = crate::java::details();
        let mut list: Vec<String> = plugins.iter().chain(java.iter().map(|p| &p.name)).take(10).map(|n| format!("§8- §f{}", n.replace('§', ""))).collect();
        let count = plugins.len() + java.len();
        list.extend((count > 10).then(|| format!("§8and {} more", count - 10)));
        list.push("§8Click for more about each".to_owned());
        lines.push(format!("§7Plugins:§r {}", rich(&format!("§f{count}"), &list, "run:/plugins")));
    }
    if let Some(stats) = ctx.stats {
        let minute = std::time::Duration::from_secs(60);
        let mut health = vec![format!("§7Ticks a second: §f{:.1} §8of 20", stats.tps(minute).min(20.0))];
        health.extend(stats.tick_times(minute).map(|t| format!("§7A tick takes: §f{:.1} ms §8of 50", t.average)));
        health.push("§8Click for more".to_owned());
        lines.push(format!("§7Running for:§r {}", rich(&format!("§a{}", format_duration(stats.uptime())), &health, "run:/tps")));
    }
    // (The console has no links to click.)
    if ctx.name == CONSOLE {
        lines.push(format!("§7Website:§r {SITE}"));
        lines.push(format!("§7Source and bug reports:§r {CODE} §8(Rust, GPL-3.0)"));
        return lines;
    }
    let link = |name: &str, says: &str, to: &str| rich(&format!("§b§n{name}"), &[format!("§f{says}"), format!("§8{}", to.trim_start_matches("https://"))], &format!("url:{to}"));
    lines.push(format!(
        "§7Links:§r {}",
        [
            link("Website", "Titan's website", SITE),
            link("Docs", "How to set Titan up and use it", &format!("{SITE}/titan/docs/")),
            link("Changes", "What is new, change by change", &format!("{CODE}/blob/main/docs/CHANGELOG.md")),
            link("Source", "Titan's code: Rust, under the GPL-3.0", CODE),
            link("Report a bug", "Tell us what went wrong", &format!("{CODE}/issues/new")),
        ]
        .join(" §8|§r ")
    ));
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

/// `/perf start` measures the server for ten seconds, `/perf stop` ends that early; by itself
/// it gives the same health figures as `/lag`, with what last held a tick up.
fn perf(command: &str, ctx: &Context<'_>) -> Vec<String> {
    match command.split_whitespace().nth(1) {
        Some("start") => {
            if !crate::profiler::start_perf(ctx.name) {
                return vec!["! The performance profiler is already started".to_owned()];
            }
            // (While nobody is on, there are no ticks to end it.)
            if let Some(shared) = ctx.server.and_then(crate::state::Shared::arc) {
                let _ = std::thread::Builder::new().name("profiler".to_owned()).stack_size(1 << 20).spawn(move || {
                    std::thread::sleep(crate::profiler::RUN + std::time::Duration::from_millis(500));
                    if crate::profiler::overdue() {
                        end_perf(&shared);
                    }
                });
            }
            return vec!["Started a 10-second performance profiling run (use '/perf stop' to stop early)".to_owned()];
        }
        Some("stop") => {
            let Some(server) = ctx.server else { return needs_server() };
            return match stop_perf(server) {
                None => vec!["! The performance profiler hasn't started".to_owned()],
                Some((by, lines)) if by == ctx.name => lines,
                // (It is told to whoever started it.)
                Some((by, lines)) => {
                    tell(server, &by, &lines);
                    Vec::new()
                }
            };
        }
        _ => {}
    }
    let mut lines = lag(ctx);
    if let Some(stats) = ctx.stats {
        let (name, took) = stats.slowest_phase();
        lines.push(if name.is_empty() {
            "§7Slowest phase last:§r §8no tick has run over budget yet".to_owned()
        } else {
            format!("§7Slowest phase last:§r §f{name}§r §8({took:.0?})")
        });
    }
    lines
}

/// The ten seconds of `/perf` are over: the report is written, and whoever asked is told.
pub fn end_perf(shared: &crate::state::Shared) {
    if let Some((by, lines)) = stop_perf(shared) {
        tell(shared, &by, &lines);
    }
}

fn stop_perf(shared: &crate::state::Shared) -> Option<(String, Vec<String>)> {
    let world = shared.config.world_dir.file_name().map_or_else(|| "world".to_owned(), |n| n.to_string_lossy().into_owned());
    crate::profiler::stop_perf(&world, &system(shared))
}

/// What the game's reports say of the server and the computer it is on.
fn system(shared: &crate::state::Shared) -> String {
    let game = titan_protocol::GAME_VERSION;
    let mebibytes = |n: u64| format!("{n} bytes ({} MiB)", n >> 20);
    let names: Vec<String> = crate::script::select::everyone(shared).into_iter().map(|p| p.name).collect();
    let packs = shared.script.packs();
    let mut lines = vec![
        format!("Minecraft Version: {game}"),
        format!("Minecraft Version ID: {game}"),
        format!("Operating System: {} ({})", std::env::consts::OS, std::env::consts::ARCH),
        format!("Titan Version: {}", crate::updates::VERSION),
    ];
    lines.extend(crate::stats::process_memory().map(|(now, peak)| format!("Memory: {} in use, {} at most", mebibytes(now), mebibytes(peak))));
    lines.push(format!("CPUs: {}", std::thread::available_parallelism().map_or(1, usize::from)));
    lines.push("Server Running: true".to_owned());
    lines.push(format!("All players: {} / {}; {}", names.len(), shared.players.max(), names.join(", ")));
    lines.push(format!("Enabled Feature Flags: {}", [vec!["minecraft:vanilla".to_owned()], shared.rules.experiments(&packs.feature_flags)].concat().join(", ")));
    lines.push(format!("World Seed: {}", shared.world.seed() as i64));
    lines.push("Is Modded: Definitely; Server brand changed to 'Titan'".to_owned());
    lines.push("Type: Dedicated Server (map_server.txt)".to_owned());
    lines.join("\n") + "\n"
}

/// Tells whoever ran a command what came of it later: a player in chat, the console in the log.
pub fn tell(shared: &crate::state::Shared, who: &str, lines: &[String]) {
    match shared.players.entity_of(who).filter(|_| who != CONSOLE) {
        Some((id, _)) => {
            for line in lines {
                shared.players.send_to(id, crate::players::frame(&titan_protocol::packets::play::SystemChat::styled(shown(line, shared.config.command_symbols))));
            }
        }
        None => {
            for line in lines {
                tracing::info!("{}", titan_protocol::text::strip_codes(line.trim_start_matches("! ")));
            }
        }
    }
}

/// `/publish` opens a player's own world to others; a server is open already, as the game says too.
fn publish(ctx: &Context<'_>) -> Vec<String> {
    let Some(server) = ctx.server else { return needs_server() };
    let port = server.published.lock().unwrap_or_else(|e| e.into_inner()).map(|a| a.port());
    vec![port.map_or_else(|| "! Unable to host local game".to_owned(), |port| format!("! Local game is already hosted on port {port}"))]
}

/// `/debug start` times the parts of the ticks until `/debug stop`; `/debug function` runs a
/// function and writes down all it did. (`/debug report` is Titan's own.)
fn debug(command: &str, ctx: &Context<'_>) -> Vec<String> {
    let mut words = command.split_whitespace().skip(1);
    match (words.next().unwrap_or(""), words.next()) {
        ("function", Some(name)) => {
            let Some(src) = crate::script::Source::of(ctx) else { return needs_server() };
            crate::script::function::trace(&src, name).unwrap_or_else(|line| vec![line])
        }
        ("start", _) => vec![if crate::profiler::start_ticks() { "Started tick profiling" } else { "! The tick profiler is already started" }.to_owned()],
        ("stop", _) => crate::profiler::stop_ticks(),
        ("report", _) => {
            let mut lines = version(ctx);
            lines.push("# Debug report".to_owned());
            lines.extend(memory(ctx).into_iter().skip(1));
            lines
        }
        _ => vec!["! Usage: /debug <start|stop|report|function <name>>".to_owned()],
    }
}

/// `/jfr` starts Java's flight recorder. There is no Java here to record, so it fails the way
/// the game's own does where Java has none.
fn jfr(command: &str) -> Vec<String> {
    vec![match command.split_whitespace().nth(1) {
        Some("start") => "! Failed to start JFR profiling",
        Some("stop") => "! Failed to dump JFR recording: No recording in progress",
        _ => "! Usage: /jfr <start|stop>",
    }
    .to_owned()]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_a_player_hears_of_a_command_goes_by_the_rules() {
        let shared = crate::script::tests::flat(None);
        let said = |command: &str| tell_admins(&shared, "Amy", command, vec!["Done".to_owned(), "! But not that".to_owned()]).len();
        assert_eq!(said("time set day"), 2);
        shared.rules.set("send_command_feedback", "false").unwrap();
        assert_eq!(said("time set day"), 1, "only what went wrong");
        assert_eq!(said("tps"), 2, "Titan's own still answer");
    }

    #[test]
    fn players_who_are_not_operators_get_only_the_public_commands() {
        let players = Players::new(4);
        let world = World::new(0, crate::world::WorldBlocks::load());
        let ctx = Context { players: &players, name: "Guest", world: &world, position: (0.5, -60.0, 0.5), stats: None, latency: None, server: None, op: false, source: None };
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
        let ctx = Context { players: &players, name: "Amy", world: &world, position: (0.5, -60.0, 0.5), stats: None, latency: None, server: None, op: false, source: None };
        assert!(run("msg Nobody hi", &ctx)[0].contains("Nobody"));
        assert_eq!(run("msg Server hello there", &ctx), vec!["§7§oYou whisper to Server: hello there".to_owned()]);
        let console = Context { name: CONSOLE, op: true, ..ctx };
        // The console answers Amy, who is not online here.
        assert_eq!(run("r and to you", &console), vec!["! No player called Amy is online".to_owned()]);
    }
    use crate::world::WorldBlocks;
    use uuid::Uuid;

    /// A running flat server with a player on it, for commands that need one.
    fn server(name: &str) -> std::sync::Arc<crate::state::Shared> {
        let config = crate::config::Config { world_dir: std::path::PathBuf::new(), world_type: "flat".to_owned(), online_mode: false, plugins: false, ..Default::default() };
        let shared = crate::state::Shared::new(config, Default::default()).unwrap().with_nether().unwrap();
        let slot = shared.players.reserve(Uuid::from_u128(1), name, 1).unwrap();
        slot.announce();
        std::mem::forget(slot);
        shared
    }

    /// Runs a command there as an operator of that name.
    fn on(shared: &crate::state::Shared, name: &str, position: (f64, f64, f64), command: &str) -> String {
        let ctx = Context { players: &shared.players, name, world: &shared.world, position, stats: None, latency: None, server: Some(shared), op: true, source: None };
        plain(run(command, &ctx)).join(" ")
    }

    /// Reply lines without their colour codes.
    fn plain(lines: Vec<String>) -> Vec<String> {
        lines.iter().map(|l| titan_protocol::text::colour_runs(l).into_iter().map(|(t, _)| t).collect()).collect()
    }

    #[test]
    fn help_lists_one_plugins_commands() {
        let shared = crate::mobs::tests::flat_with_a_player();
        for i in 0..20 {
            crate::java::add_command_for_tests(&format!("/brush{i:02}"), "paints", "WorldEdit");
        }
        crate::java::add_command_for_tests("warp", "", "Warps");
        let (name, position) = ("Near", (0.5, -60.0, 0.5));
        let player = Context { players: &shared.players, name, world: &shared.world, position, stats: None, latency: None, server: Some(&shared), op: true, source: None };
        // By the plugin's name, whatever the case, a page at a time for a player.
        let first = run("help worldedit", &player);
        assert!(first[0].contains("WorldEdit commands") && first[0].contains("page 1 of"), "{first:?}");
        assert!(first[1].contains("//brush00") && first[1].contains("paints") && first.last().unwrap().contains("/help WorldEdit 2"));
        assert!(run("help WorldEdit 2", &player).iter().any(|l| l.contains("//brush1")));
        assert!(run("help WorldEdit 99", &player)[0].starts_with("! There are pages"));
        // The same from /plugins, and a plugin with one command and nothing said of it.
        assert_eq!(run("plugins Warps", &player), ["# Warps commands §7(1)", "§b/warp"]);
        assert!(run("plugins Nothing", &player)[0].starts_with("! No plugin called Nothing"));
        // The plugin's name is offered as it is typed, after either command.
        assert_eq!(crate::suggest::of(&shared, "/help Wor").map(|s| s.2), Some(vec!["WorldEdit".to_owned()]));
        assert_eq!(crate::suggest::of(&shared, "/plugins wa").map(|s| s.2), Some(vec!["Warps".to_owned()]));
        // The console is shown the whole list at once.
        let console = Context { name: CONSOLE, ..player };
        assert_eq!(run("help WorldEdit", &console).len(), 21);
    }

    #[test]
    fn answers_are_marked_for_chat() {
        assert_eq!(shown("# Titan commands §7(page 1)", true), "§#9b6bff\u{2726} §#c9a3ffTitan commands §#98a4b5(page 1)");
        assert_eq!(shown("! No such player", true), "§#f87171\u{2716} No such player");
        assert_eq!(shown(" §b/list §8- §7who is on", true), " §#9b6bff\u{2022} §#dfe5ee§#6fd6f0/list §#5d6878\u{00bb} §#98a4b5who is on");
        assert_eq!(shown("§eChat", true), "§#6fd6f0\u{25b8} Chat");
        assert_eq!(shown("§8More: /help 2", true), "§#98a4b5\u{27a5} More: /help 2");
        assert_eq!(shown("Set §aSteve§r's time", true), "§#9b6bff\u{00bb} §#dfe5eeSet §#3ecf8eSteve§r§#dfe5ee's time");
        // (Every line is one the game's own text reader takes whole.)
        assert!(titan_protocol::text::styled_runs(&shown("# A §lbold§r one", true)).len() >= 3);
        // Without them, as before: colour alone.
        assert_eq!(shown("# Titan commands", false), "§6Titan commands");
        assert_eq!(shown("! No such player", false), "§cNo such player");
        assert_eq!(shown("Set the time to 1000", false), "Set the time to 1000");
    }

    #[test]
    fn time_sets_moves_pauses_and_paces_the_clocks() {
        let shared = crate::mobs::tests::flat_with_a_player();
        let ctx = Context { players: &shared.players, name: CONSOLE, world: &shared.world, position: (0.0, 0.0, 0.0), stats: None, latency: None, server: Some(&shared), op: true, source: None };
        let say = |line: &str| time(line, &ctx).join(" ");
        use crate::clock::{END, OVERWORLD};
        // A number puts the clock there, counted from its start; a marker is gone on to.
        assert!(say("time set 31000").contains("to §a31000"), "{}", say("time query time"));
        assert_eq!(shared.clock_total(OVERWORLD), 31_000);
        assert!(say("time set 31000").starts_with("! Clock minecraft:overworld is already set"));
        let noon = say("time set noon");
        assert!(noon.contains("time marker §aminecraft:noon"), "{noon}");
        assert_eq!(shared.clock_total(OVERWORLD), 54_000, "the next noon, the days kept");
        assert!(say("time set minecraft:noon").starts_with("! Clock minecraft:overworld is already at time marker"));
        assert!(say("time set 2d").contains("48000"));
        assert!(say("time add 500").contains("48500"));
        assert!(say("time set teatime").starts_with("! Time marker teatime does not exist"));
        // Asked: the clock, the time of day, its timelines and how often they have come round.
        assert!(say("time query time").contains("is at §a48500"));
        assert!(say("time query daytime").contains("§a500"));
        assert!(say("time query day").contains("minecraft:day§r is at §a500"));
        assert!(say("time query moon repetition").contains("§a0§r repetition"));
        assert!(say("time query day repetition").contains("§a2§r repetition"));
        assert!(say("time query gametime").contains("game time"));
        // Paused and paced.
        assert!(say("time pause").starts_with("Paused clock"));
        assert!(say("time pause").starts_with("! Clock minecraft:overworld is already paused"));
        shared.advance_world();
        assert_eq!(shared.clock_total(OVERWORLD), 48_500);
        assert!(say("time resume").starts_with("Resumed clock"));
        assert!(say("time resume").starts_with("! Clock minecraft:overworld is already running"));
        assert!(say("time rate 3").contains("§a3.0x"));
        assert!(say("time rate 3").starts_with("! Clock minecraft:overworld is already advancing at 3.0x"));
        assert!(say("time rate 5000").starts_with("! Not a rate"));
        shared.advance_world();
        assert_eq!(shared.clock_total(OVERWORLD), 48_503);
        // The End's clock is its own, and the overworld's markers are not on it.
        assert!(say("time of minecraft:the_end set 77").contains("minecraft:the_end§r to §a77"));
        assert_eq!((shared.clock_total(END), shared.clock_total(OVERWORLD)), (77, 48_503));
        assert!(say("time of the_end set noon").starts_with("! Time marker minecraft:noon does not exist for clock minecraft:the_end"));
        assert!(say("time of the_end query day").starts_with("! Timeline minecraft:day is not valid for clock minecraft:the_end"));
        assert!(say("time of sundial pause").starts_with("! There is no clock called sundial"));
        assert!(say("time of the_end rate 0.5").contains("0.5x"));
        // Where a player sleeps the night away, the day is the next one, not the same one again.
        shared.set_day_time(0);
        assert_eq!(shared.clock_total(OVERWORLD), 72_000);
    }

    #[test]
    fn list_tells_ids_when_asked() {
        let shared = crate::mobs::tests::flat_with_a_player();
        let ctx = Context { players: &shared.players, name: CONSOLE, world: &shared.world, position: (0.0, 0.0, 0.0), stats: None, latency: None, server: Some(&shared), op: true, source: None };
        let (plain, with_ids) = (run("list", &ctx).join(" "), run("list uuids", &ctx).join(" "));
        let (id, _) = shared.players.uuid_of("Near").unwrap();
        assert!(plain.contains("Near") && !plain.contains(&id.to_string()), "{plain}");
        assert!(with_ids.contains(&format!("Near ({id})")), "{with_ids}");
    }

    #[test]
    fn list_and_help_and_unknown() {
        let players = Players::new(8);
        let world = World::new(0, WorldBlocks::load());
        let ctx = Context { players: &players, name: "Tester", world: &world, position: (0.5, -60.0, 0.5), stats: None, latency: None, server: None, op: true, source: None };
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
        // The version has links to click for a player, and their addresses for the console.
        let shown: Vec<_> = run("version", &ctx).iter().map(|l| shown(l, true)).collect();
        let runs: Vec<_> = shown.iter().flat_map(|l| titan_protocol::text::styled_runs(l)).collect();
        // Written out, each line is a text the game takes, links and all.
        for line in &shown {
            let mut out = Vec::new();
            titan_protocol::text::write_styled_nbt(&mut out, line);
            let (tag, read) = crate::nbt::read_network(&out).unwrap();
            assert!(read == out.len() && crate::script::rich::sound(&tag).is_some(), "{line}");
        }
        assert!(runs.iter().any(|r| r.text == "Website" && r.hover.is_some() && r.click == Some((titan_protocol::text::Click::Url, "https://thetitanproject.dev".to_owned()))), "{runs:?}");
        assert!(runs.iter().any(|r| r.text == titan_protocol::GAME_VERSION && r.hover.as_ref().is_some_and(|h| h.contains("Protocol"))));
        assert!(runs.last().is_some_and(|r| r.click.is_some()) && runs.iter().filter(|r| r.click.is_none()).all(|r| r.text != "Website"));
        assert!(plain(run("version", &Context { name: CONSOLE, players: &players, world: &world, ..ctx })).iter().any(|l| l.contains("https://thetitanproject.dev")));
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
        let ctx = Context { players: &players, name: "Tester", world: &world, position: (0.5, -60.0, 0.5), stats: None, latency: None, server: None, op: true, source: None };
        assert!(run("speed", &ctx)[0].starts_with("! Usage"));
        assert!(run("speed 11", &ctx)[0].starts_with("! Usage"));
        assert!(run("speed 2 nobody", &ctx)[0].contains("No player called nobody"));
        let shared = server("Zed");
        let zed = |line: &str| on(&shared, "Zed", (0.5, -60.0, 0.5), line);
        assert!(zed("tp").starts_with("! Usage"));
        assert!(zed("tp 1 2 x").contains("Not a coordinate"));
        assert!(zed("tp nobody").contains("No player called nobody"));
        assert!(zed("say").starts_with("! Usage"));
        assert!(run("time set day", &ctx)[0].contains("running server") || run("time set day", &ctx)[0].starts_with('!'));
    }

    #[test]
    fn light_reports_the_light_at_the_players_feet() {
        let players = Players::new(8);
        let world = World::new(0, WorldBlocks::load());
        let at = |position| Context { players: &players, name: "Tester", world: &world, position, stats: None, latency: None, server: None, op: true, source: None };
        let outside = run("light", &at((0.5, -60.0, 0.5)));
        assert!(plain(outside.clone())[0].contains("-60") && plain(outside.clone())[0].contains("sky 15, block 0"), "{outside:?}");
        let buried = run("light", &at((0.5, -62.5, 0.5)));
        assert!(plain(buried.clone())[0].contains("sky 0"), "{buried:?}");
        assert!(run("light", &at((0.5, 900.0, 0.5)))[0].contains("outside the world"));
    }

    #[test]
    fn setblock_and_fill_parse_and_limit() {
        let shared = server("Zed");
        let zed = |line: &str| on(&shared, "Zed", (10.5, -40.0, 20.5), line);
        let blocks = shared.world.blocks();
        assert_eq!(zed("setblock ~ ~1 ~-2 stone"), "Changed the block at 10, -39, 18");
        assert_eq!(shared.world.block_at(10, -39, 18), Some(1));
        assert_eq!(zed("fill 0 0 0 1 1 1 minecraft:stone"), "Changed 8 blocks.");
        assert!(zed("fill 0 0 0 100 100 100 stone").contains("limit"));
        assert!(zed("setblock 0 0 0 nonsense").contains("Unknown block"));
        assert!(zed("setblock 0 0 x stone").contains("Not a coordinate"));
        assert!(zed("fill 1 2").starts_with('!'));
        zed("setblock 0 0 0 oak_stairs[facing=east,half=top]");
        let state = shared.world.block_at(0, 0, 0).unwrap();
        assert_eq!((blocks.name_of(state), blocks.property(state, "facing"), blocks.property(state, "half")), ("oak_stairs", Some("east"), Some("top")));
        assert!(zed("setblock 0 0 0 oak_stairs[facing=up]").contains("can be"));
        assert!(zed("setblock 0 0 0 stone[a=b]").contains("no property a"));
        assert_eq!(zed("setblock 0 0 0 air"), "Changed the block at 0, 0, 0");
    }

    #[test]
    fn gamemode_checks_its_words() {
        let shared = server("Zed");
        let zed = |line: &str| on(&shared, "Zed", (0.5, -60.0, 0.5), line);
        assert!(zed("gamemode").starts_with("! Usage"));
        for (line, mode) in [("GAMEMODE C", 1), ("GmSp", 3), ("gma", 2), ("gamemode survival Zed", 0), ("gmc @a", 1)] {
            assert!(zed(line).starts_with("Set Zed's game mode"), "{line}");
            assert_eq!(shared.players.plugin_view("Zed").unwrap().game_mode, mode, "{line}");
        }
        assert!(zed("gm banana").starts_with("! Unknown game mode: banana"));
        assert!(zed("gm 1").starts_with("! Unknown game mode: 1"), "only the names and letters");
        assert!(on(&shared, "Tester", (0.5, -60.0, 0.5), "gmc").starts_with('!'), "the runner must be online");
    }

    #[test]
    fn give_fills_the_inventory_by_stack_size_and_checks_its_words() {
        let shared = server("Zed");
        let zed = |line: &str| on(&shared, "Zed", (0.5, -60.0, 0.5), line);
        assert!(zed("give Zed stone").starts_with("Gave"));
        assert!(zed("give zed minecraft:ender_pearl 20").starts_with("Gave"));
        // One stone in the first hotbar slot, then pearls 16 + 4.
        for (key, item, n) in [(36, "stone", 1), (37, "ender_pearl", 16), (38, "ender_pearl", 4)] {
            assert_eq!(shared.players.slot_of(Uuid::from_u128(1), key), Some(crate::drops::stack_of(crate::drops::item_named(item).unwrap(), n)));
        }
        assert!(zed("give Zed notanitem").starts_with("! There is no item"));
        assert!(zed("give Zed stone 0").starts_with("! The count"));
        assert!(zed("give Nobody stone").starts_with("! No player"));
        assert!(zed("give").starts_with("! Usage"));
        assert!(zed("give Zed stone 99999").starts_with("! The count"));
    }
}
