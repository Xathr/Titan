//! More of the game's commands: `/summon`, `/clear`, `/enchant`, `/title`,
//! `/tellraw`, `/spawnpoint`, `/setworldspawn`, `/locate`, `/worldborder` and
//! `/bossbar`, with the target selectors `@a`, `@p`, `@s` and `@r`.

use uuid::Uuid;

use crate::commands::{CONSOLE, Context};
use crate::players::frame;

/// The players a target word means: a name, or `@a` (everyone), `@s` (whoever
/// ran the command), `@p` (the nearest to them) or `@r` (one at random).
pub fn targets(word: &str, ctx: &Context<'_>) -> Result<Vec<(Uuid, String)>, String> {
    // Every selector there is, where a server runs to look in.
    if word.starts_with('@') {
        if let Some(src) = crate::script::Source::of(ctx) {
            return crate::script::players(&src, &mut crate::script::snbt::Reader::new(word)).map(|l| l.into_iter().map(|b| (b.uuid, b.name)).collect());
        }
    }
    let everyone = || -> Vec<(Uuid, String)> { ctx.players.names().into_iter().filter_map(|n| ctx.players.uuid_of(&n)).collect() };
    match word {
        "@a" | "@e" => {
            let all = everyone();
            if all.is_empty() { Err("! No player was found".to_owned()) } else { Ok(all) }
        }
        "@s" => {
            if ctx.name == CONSOLE {
                return Err("! The console is not a player: give a name".to_owned());
            }
            ctx.players.uuid_of(ctx.name).map(|t| vec![t]).ok_or_else(|| "! No player was found".to_owned())
        }
        "@p" => {
            let here = ctx.position;
            let far = |n: &str| ctx.players.position_of(n).map_or(f64::MAX, |(_, p)| (p.0 - here.0).powi(2) + (p.1 - here.1).powi(2) + (p.2 - here.2).powi(2));
            everyone().into_iter().min_by(|a, b| far(&a.1).total_cmp(&far(&b.1))).map(|t| vec![t]).ok_or_else(|| "! No player was found".to_owned())
        }
        "@r" => {
            let all = everyone();
            if all.is_empty() {
                return Err("! No player was found".to_owned());
            }
            let pick = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.subsec_nanos() as usize) % all.len();
            Ok(vec![all[pick].clone()])
        }
        name => ctx.players.uuid_of(name).map(|t| vec![t]).ok_or_else(|| crate::lang::tr_with("no_player", &[("name", name)])),
    }
}

/// A coordinate: a number, `~` for where the runner stands, or `~n` for so far from it.
pub fn coordinate(text: &str, here: f64) -> Result<f64, String> {
    let bad = || format!("! Not a coordinate: {text}");
    match text.strip_prefix('~') {
        Some("") => Ok(here),
        Some(rest) => rest.parse::<f64>().map(|d| here + d).map_err(|_| bad()),
        None => text.parse::<f64>().map_err(|_| bad()),
    }
}

/// Three coordinates from the words given, or where the runner stands if there are none.
fn position(words: &[&str], ctx: &Context<'_>) -> Result<(f64, f64, f64), String> {
    match words {
        [] => Ok(ctx.position),
        [x, y, z, ..] => Ok((coordinate(x, ctx.position.0)?, coordinate(y, ctx.position.1)?, coordinate(z, ctx.position.2)?)),
        _ => Err("! Give all three coordinates: x y z".to_owned()),
    }
}

fn server<'a>(ctx: &'a Context<'_>) -> Result<&'a crate::state::Shared, String> {
    ctx.server.ok_or_else(|| "! That needs a running server".to_owned())
}

fn bare(name: &str) -> &str {
    name.strip_prefix("minecraft:").unwrap_or(name)
}

/// `/clear [targets] [item] [most]`.
pub fn clear(words: &[&str], ctx: &Context<'_>) -> Result<String, String> {
    let who = match words.get(1) {
        Some(w) => targets(w, ctx)?,
        None => targets("@s", ctx)?,
    };
    // An item, `#a_tag` of them or `*` for any, with what it must have in brackets after it.
    let fits: crate::script::execute::ItemTest = match words.get(2) {
        Some(asked) => {
            let mut r = crate::script::snbt::Reader { text: asked, at: 0 };
            let fits = crate::script::execute::item_test(server(ctx)?, &mut r)?;
            if !r.rest().is_empty() {
                return Err(format!("! Not expected after the item: {}", r.rest()));
            }
            fits
        }
        None => Box::new(|_| true),
    };
    let most = match words.get(3) {
        Some(n) => Some(n.parse::<u32>().map_err(|_| format!("! Not a number: {n}"))?),
        None => None,
    };
    let mut total = 0;
    for (uuid, _) in &who {
        total += ctx.players.clear_items(*uuid, &fits, most);
    }
    let whom = if who.len() == 1 { who[0].1.clone() } else { format!("{} players", who.len()) };
    if most == Some(0) {
        return Ok(format!("Found §a{total}§r matching item(s) on §f{whom}"));
    }
    if total == 0 {
        return Err(format!("! No items were found on {whom}"));
    }
    Ok(format!("Removed §a{total}§r item(s) from §f{whom}"))
}

/// `/enchant <targets> <enchantment> [level]`: enchants what each target holds.
pub fn enchant(words: &[&str], ctx: &Context<'_>) -> Result<String, String> {
    let (Some(who), Some(name)) = (words.get(1), words.get(2)) else { return Err("! Usage: /enchant <player> <enchantment> [level]".to_owned()) };
    let e = crate::enchant::named(bare(name)).ok_or_else(|| format!("! There is no enchantment called {name}"))?;
    let level = match words.get(3) {
        Some(l) => l.parse::<i32>().map_err(|_| format!("! Not a number: {l}"))?,
        None => 1,
    };
    if !(1..=e.max_level).contains(&level) {
        return Err(format!("! {} goes up to level {}", e.name, e.max_level));
    }
    let mut done = 0;
    let mut last_err = String::new();
    for (uuid, spelt) in targets(who, ctx)? {
        let Some(key) = ctx.players.held_key(uuid) else { continue };
        let Some(raw) = ctx.players.slot_of(uuid, key) else {
            last_err = format!("! {spelt} is not holding anything");
            continue;
        };
        let stack = crate::menu::Stack::from_raw(&raw);
        if !e.supports(stack.item) {
            last_err = format!("! {} cannot go on what {spelt} holds", e.name);
            continue;
        }
        let clash = crate::enchant::of(&stack).iter().filter_map(|(id, _)| crate::enchant::get(*id)).find(|other| other.id != e.id && !e.compatible(other)).map(|o| o.name.clone());
        if let Some(other) = clash {
            last_err = format!("! {} cannot go with {other}", e.name);
            continue;
        }
        ctx.players.set_slot(uuid, key, crate::enchant::apply(&stack, &[(e.id, level)]).to_raw());
        done += 1;
    }
    if done == 0 {
        return Err(if last_err.is_empty() { "! Nobody was holding anything".to_owned() } else { last_err });
    }
    Ok(format!("Applied enchantment §f{} {level}§r to {done} player(s)' items", e.name))
}

/// Text from a command: JSON text (`{"text":"Hi","color":"red"}`, `"Hi"`, `[...]`) turned into
/// colour-coded text, or the words as they are (`§` and `&` codes work).
pub fn text_of(raw: &str) -> String {
    let raw = raw.trim();
    if raw.starts_with('{') || raw.starts_with('[') || raw.starts_with('"') {
        if let Ok(value) = serde_json::from_str::<serde_json::Value>(raw) {
            let mut out = String::new();
            flatten(&value, &mut out);
            return out;
        }
    }
    titan_protocol::text::ampersand(raw)
}

/// Writes a JSON text component as colour-coded text.
fn flatten(value: &serde_json::Value, out: &mut String) {
    use serde_json::Value;
    match value {
        Value::String(s) => out.push_str(s),
        Value::Array(list) => list.iter().for_each(|v| flatten(v, out)),
        Value::Object(map) => {
            let mut codes = String::new();
            if let Some(colour) = map.get("color").and_then(Value::as_str) {
                codes.push_str(&colour_code(colour));
            }
            for (key, code) in [("bold", 'l'), ("italic", 'o'), ("underlined", 'n'), ("strikethrough", 'm'), ("obfuscated", 'k')] {
                if map.get(key).and_then(Value::as_bool) == Some(true) {
                    codes.push('§');
                    codes.push(code);
                }
            }
            out.push_str(&codes);
            if let Some(text) = map.get("text").and_then(Value::as_str) {
                out.push_str(text);
            } else if let Some(key) = map.get("translate").and_then(Value::as_str) {
                out.push_str(key);
            } else if let Some(sel) = map.get("selector").and_then(Value::as_str) {
                out.push_str(sel);
            }
            if let Some(extra) = map.get("extra") {
                flatten(extra, out);
            }
            if !codes.is_empty() {
                out.push_str("§r");
            }
        }
        other => out.push_str(&other.to_string()),
    }
}

fn colour_code(name: &str) -> String {
    const NAMES: [&str; 16] = ["black", "dark_blue", "dark_green", "dark_aqua", "dark_red", "dark_purple", "gold", "gray", "dark_gray", "blue", "green", "aqua", "red", "light_purple", "yellow", "white"];
    if let Some(i) = NAMES.iter().position(|n| *n == name) {
        return format!("§{:x}", i);
    }
    if name.starts_with('#') && name.len() == 7 {
        return format!("§{name}");
    }
    String::new()
}

/// `/tellraw <targets> <text>`.
pub fn tellraw(command: &str, ctx: &Context<'_>) -> Result<String, String> {
    let words = crate::script::words(command);
    let raw = words.get(2).and_then(|w| command.get(w.as_ptr() as usize - command.as_ptr() as usize..));
    let (Some(who), Some(raw)) = (words.get(1).copied(), raw) else { return Err("! Usage: /tellraw <player> <text>".to_owned()) };
    let text = text_of(raw);
    for (uuid, _) in targets(who, ctx)? {
        if let Some(id) = ctx.players.entity_id_of(uuid) {
            ctx.players.send_to(id, frame(&titan_protocol::packets::play::SystemChat::styled(text.clone())));
        }
    }
    Ok(String::new())
}

/// `/title <targets> <title|subtitle|actionbar> <text>`, `clear`, `reset` or `times <in> <stay> <out>`.
pub fn title(command: &str, ctx: &Context<'_>) -> Result<String, String> {
    use titan_protocol::packets::play::{ClearTitles, SetSubtitleText, SetTitleText, SetTitlesAnimation, SystemChat};
    let words = crate::script::words(command);
    let rest = words.get(3).and_then(|w| command.get(w.as_ptr() as usize - command.as_ptr() as usize..)).unwrap_or("");
    let (Some(who), Some(what)) = (words.get(1).copied(), words.get(2).copied()) else { return Err("! Usage: /title <player> <title|subtitle|actionbar|clear|reset|times> ...".to_owned()) };
    let send = |packet: Vec<u8>| -> Result<usize, String> {
        let who = targets(who, ctx)?;
        for (uuid, _) in &who {
            if let Some(id) = ctx.players.entity_id_of(*uuid) {
                ctx.players.send_to(id, packet.clone().into());
            }
        }
        Ok(who.len())
    };
    let n = match what {
        "title" => send(frame(&SetTitleText { text: text_of(rest) }).to_vec())?,
        "subtitle" => send(frame(&SetSubtitleText { text: text_of(rest) }).to_vec())?,
        "actionbar" => send(frame(&SystemChat { text: text_of(rest), color: None, overlay: true }).to_vec())?,
        "clear" => send(frame(&ClearTitles { reset: false }).to_vec())?,
        "reset" => send(frame(&ClearTitles { reset: true }).to_vec())?,
        "times" => {
            let t: Vec<i32> = rest.split_whitespace().filter_map(|w| w.trim_end_matches('t').parse().ok()).collect();
            let [fade_in, stay, fade_out] = t[..] else { return Err("! Usage: /title <player> times <fade in> <stay> <fade out> (in ticks)".to_owned()) };
            send(frame(&SetTitlesAnimation { fade_in, stay, fade_out }).to_vec())?
        }
        other => return Err(format!("! {other}? Use title, subtitle, actionbar, clear, reset or times")),
    };
    Ok(format!("Done for {n} player(s)"))
}

/// `/spawnpoint [targets] [x y z]`.
pub fn spawnpoint(words: &[&str], ctx: &Context<'_>) -> Result<String, String> {
    let who = match words.get(1) {
        Some(w) => targets(w, ctx)?,
        None => targets("@s", ctx)?,
    };
    let at = position(words.get(2..).unwrap_or(&[]), ctx)?;
    let at = (at.0.floor() + 0.5, at.1.floor(), at.2.floor() + 0.5);
    let dim = ctx.server.map_or(0, |s| s.dim);
    for (uuid, _) in &who {
        if crate::happen::tell(crate::happen::Of::Home, || about![uuid, dim, at.0, at.1, at.2, "command"]).no() {
            continue;
        }
        ctx.players.set_spawn_point(*uuid, at, dim);
    }
    Ok(format!("Set the spawn point to {} {} {} for {}", at.0.floor(), at.1, at.2.floor(), if who.len() == 1 { who[0].1.clone() } else { format!("{} players", who.len()) }))
}

/// `/setworldspawn [x y z]`.
pub fn setworldspawn(words: &[&str], ctx: &Context<'_>) -> Result<String, String> {
    let shared = server(ctx)?;
    if shared.dim != 0 {
        return Err("! The world's spawn can only be set in the overworld".to_owned());
    }
    let at = position(&words[1..], ctx)?;
    let block = (at.0.floor() as i32, at.1.floor() as i32, at.2.floor() as i32);
    let dir = (!shared.config.world_dir.as_os_str().is_empty()).then_some(shared.config.world_dir.as_path());
    shared.world.move_spawn(block, dir);
    crate::happen::later(crate::happen::Of::SpawnPoint, || about![block.0, block.1, block.2]);
    shared.players.set_spawn((f64::from(block.0) + 0.5, f64::from(block.1), f64::from(block.2) + 0.5));
    shared.players.broadcast(frame(&titan_protocol::packets::play::SetDefaultSpawnPosition { dimension: "minecraft:overworld".to_owned(), x: block.0, y: block.1, z: block.2, yaw: 0.0, pitch: 0.0 }));
    Ok(format!("Set the world spawn point to {} {} {}", block.0, block.1, block.2))
}

/// `/locate <structure>`: the nearest of a kind of structure (a village, a
/// stronghold...). Finding one far off takes a moment, so it is looked for
/// away from the game and the answer comes when it is found.
/// The blocks that are a point of interest of a kind (a villager's workplace, a bed, a bell...).
fn poi_blocks(kind: &str) -> Option<&'static [&'static str]> {
    Some(match kind {
        "armorer" => &["blast_furnace"],
        "bee_nest" => &["bee_nest"],
        "beehive" => &["beehive"],
        "butcher" => &["smoker"],
        "cartographer" => &["cartography_table"],
        "cleric" => &["brewing_stand"],
        "farmer" => &["composter"],
        "fisherman" => &["barrel"],
        "fletcher" => &["fletching_table"],
        "home" => &["_bed"],
        "leatherworker" => &["cauldron", "water_cauldron", "lava_cauldron", "powder_snow_cauldron"],
        "librarian" => &["lectern"],
        "lightning_rod" => &["lightning_rod"],
        "lodestone" => &["lodestone"],
        "mason" => &["stonecutter"],
        "meeting" => &["bell"],
        "nether_portal" => &["nether_portal"],
        "shepherd" => &["loom"],
        "toolsmith" => &["smithing_table"],
        "weaponsmith" => &["grindstone"],
        _ => return None,
    })
}

/// `/locate poi <kind|#tag>`: the nearest such block in the land that is in memory, within 256 blocks.
fn locate_poi(shared: &crate::state::Shared, wanted: &str, from: (f64, f64, f64)) -> Result<String, String> {
    const JOBS: [&str; 13] = ["armorer", "butcher", "cartographer", "cleric", "farmer", "fisherman", "fletcher", "leatherworker", "librarian", "mason", "shepherd", "toolsmith", "weaponsmith"];
    let name = bare(wanted);
    // (A data pack's tag of these, or one of the game's that a pack has changed, comes first.)
    let packed = name.strip_prefix('#').and_then(|tag| shared.script.packs().tag("point_of_interest_type", tag));
    let packed: Vec<String> = packed.unwrap_or_default().iter().map(|kind| bare(kind).to_owned()).collect();
    let kinds: Vec<&str> = match name {
        "" => return Err("! Usage: /locate poi <kind>, e.g. /locate poi meeting or /locate poi #village".to_owned()),
        _ if !packed.is_empty() => packed.iter().map(String::as_str).collect(),
        "#acquirable_job_site" => JOBS.to_vec(),
        "#bee_home" => vec!["bee_nest", "beehive"],
        "#village" => JOBS.iter().copied().chain(["home", "meeting"]).collect(),
        one => vec![one],
    };
    let mut blocks: Vec<&str> = Vec::new();
    for kind in &kinds {
        blocks.extend(poi_blocks(kind).ok_or_else(|| format!("! There is no point of interest called {name}"))?);
    }
    let is = |block: &str| blocks.iter().any(|b| if b.starts_with('_') { block.ends_with(b) } else { block == *b });
    let chunks = shared.world.residents(&shared.world.chunks_near(&[from], 16));
    let far = |p: &(i32, i32, i32)| (f64::from(p.0) + 0.5 - from.0).hypot(f64::from(p.2) + 0.5 - from.2);
    let nearest = chunks.iter().flat_map(|(cx, cz)| shared.world.find_in_chunk(*cx, *cz, is)).min_by(|a, b| far(a).total_cmp(&far(b)));
    match nearest {
        Some(at) => Ok(format!("The nearest §f{name}§r is at §a{} {} {}§r ({} blocks away)", at.0, at.1, at.2, far(&at).round())),
        None => Err(format!("! Could not find a {name} within reasonable distance")),
    }
}

pub fn locate(words: &[&str], ctx: &Context<'_>) -> Result<String, String> {
    let shared = server(ctx)?;
    let mut name = words.get(1).map(|n| bare(n)).unwrap_or("");
    if name == "poi" {
        return locate_poi(shared, words.get(2).copied().unwrap_or(""), ctx.position);
    }
    let biome = name == "biome";
    if matches!(name, "structure" | "biome") {
        name = words.get(2).map(|n| bare(n)).unwrap_or("");
    }
    if name.is_empty() {
        return Err("! Usage: /locate <structure|biome> <name>, e.g. /locate structure village_plains".to_owned());
    }
    // A name, or every name in a `#tag`.
    let kind = if biome { "worldgen/biome" } else { "worldgen/structure" };
    let names: Vec<String> = if name.starts_with('#') { crate::extras::get().names_in(kind, &name.into()).iter().map(|n| bare(n).to_owned()).collect() } else { vec![name.to_owned()] };
    if names.is_empty() {
        return Err(format!("! There is no tag {name}"));
    }
    if biome && !name.starts_with('#') && crate::config_data::registry_entry_id(kind, name).is_none() {
        return Err(format!("! There is no biome {name}"));
    }
    let Some(finder) = shared.world.structure_finder() else { return Err(format!("! This world has no {} to find", if biome { "other biomes" } else { "structures" })) };
    let (x, y, z) = (ctx.position.0.floor() as i32, ctx.position.1.floor() as i32, ctx.position.2.floor() as i32);
    let who = ctx.players.entity_of(ctx.name).map(|(id, _)| id);
    let (name, players) = (name.to_owned(), ctx.players.clone());
    std::thread::spawn(move || {
        let away = |fx: i32, fz: i32| f64::from(fx - x).hypot(f64::from(fz - z)).round();
        let found = if biome {
            let wanted: Vec<&str> = names.iter().map(String::as_str).collect();
            finder.nearest_biome(&wanted, (x, y, z)).map(|(name, (fx, fy, fz))| format!("The nearest §f{name}§r is at §a{fx} {fy} {fz}§r ({} blocks away)", away(fx, fz)))
        } else {
            names.iter().filter_map(|n| Some((n, finder.nearest(n, x, z)?))).min_by_key(|(_, (fx, fz))| away(*fx, *fz) as i64).map(|(n, (fx, fz))| format!("The nearest §f{n}§r is at §a{fx} ~ {fz}§r ({} blocks away)", away(fx, fz)))
        };
        let line = found.unwrap_or_else(|| if biome { format!("§cNo {name} was found within 6400 blocks") } else { format!("§cNo {name} was found within 6400 blocks (or there is no structure called that)") });
        match who {
            Some(id) => players.send_to(id, frame(&titan_protocol::packets::play::SystemChat::styled(line))),
            None => tracing::info!("{line}"),
        }
    });
    Ok(format!("Looking for the nearest {}...", words.iter().skip(1).copied().collect::<Vec<_>>().join(" ")))
}

/// `/worldborder <get|set|add|center|damage|warning> ...`.
pub fn worldborder(words: &[&str], ctx: &Context<'_>) -> Result<String, String> {
    let shared = server(ctx)?;
    let border = &shared.border;
    let now = shared.world_ticks();
    let number = |i: usize| -> Result<f64, String> { words.get(i).ok_or_else(|| "! A number is missing".to_owned())?.parse::<f64>().map_err(|_| format!("! Not a number: {}", words[i])) };
    let seconds = |i: usize| -> Result<i64, String> { Ok(words.get(i).map(|s| s.parse::<f64>().map_err(|_| format!("! Not a number: {s}"))).transpose()?.map_or(0, |s| (s * 20.0) as i64)) };
    match words.get(1).copied() {
        Some("get") | None => Ok(format!("The world border is currently {:.0} block(s) wide", border.shape().size(now))),
        Some(how @ ("set" | "add")) => {
            let n = number(2)?;
            let size = if how == "add" { border.shape().target + n } else { n };
            let ticks = seconds(3)?;
            if crate::happen::tell(crate::happen::Of::Border, || about![border.shape().size(now), size, ticks]).no() {
                return Err("! A plugin keeps the world border as it is".to_owned());
            }
            let packet = border.resize(size, ticks, now);
            shared.players.broadcast_everywhere(packet);
            Ok(if ticks > 0 { format!("Growing the world border to {size:.0} block(s) wide over {} second(s)", ticks / 20) } else { format!("Set the world border to {size:.0} block(s) wide") })
        }
        Some("center") => {
            let (x, z) = (coordinate(words.get(2).ok_or("! Usage: /worldborder center <x> <z>")?, ctx.position.0)?, coordinate(words.get(3).ok_or("! Usage: /worldborder center <x> <z>")?, ctx.position.2)?);
            if crate::happen::tell(crate::happen::Of::BorderCentre, || about![x, z]).no() {
                return Err("! A plugin keeps the world border as it is".to_owned());
            }
            shared.players.broadcast_everywhere(frame(&border.recenter((x, z), now)));
            Ok(format!("Set the center of the world border to {x:.1}, {z:.1}"))
        }
        Some("damage") => match words.get(2).copied() {
            Some("amount") => {
                border.set_damage(Some(number(3)?), None, now);
                Ok(format!("Set the world border damage to {} per block each second", number(3)?))
            }
            Some("buffer") => {
                border.set_damage(None, Some(number(3)?), now);
                Ok(format!("Set the world border damage buffer to {} block(s)", number(3)?))
            }
            _ => Err("! Usage: /worldborder damage <amount|buffer> <number>".to_owned()),
        },
        Some("warning") => {
            let n = number(3)? as i32;
            let packet = match words.get(2).copied() {
                Some("distance") => border.set_warning(n, false, now),
                Some("time") => border.set_warning(n, true, now),
                _ => return Err("! Usage: /worldborder warning <distance|time> <number>".to_owned()),
            };
            shared.players.broadcast_everywhere(packet);
            Ok("Set the world border warning".to_owned())
        }
        Some(other) => Err(format!("! {other}? Use get, set, add, center, damage or warning")),
    }
}

/// `/bossbar <add|remove|list|get|set> ...`.
pub fn bossbar(command: &str, ctx: &Context<'_>) -> Result<String, String> {
    use titan_protocol::packets::play::{BossChange, BossEvent};
    let words: Vec<&str> = command.split_whitespace().collect();
    let bars = &server(ctx)?.bossbars;
    let id = words.get(2).map(|i| bare(i).to_owned());
    let need_id = || id.clone().ok_or_else(|| "! Give the bar's id".to_owned());
    // Sends a change to everyone who sees the bar.
    let tell = |bar: &crate::bossbars::Bar, change: BossChange| {
        for name in &bar.players {
            if let Some((entity, _)) = ctx.players.entity_of(name) {
                ctx.players.send_to(entity, frame(&BossEvent { id: bar.uuid, change: change.clone() }));
            }
        }
    };
    match words.get(1).copied() {
        Some("list") | None => {
            let ids = bars.ids();
            Ok(if ids.is_empty() { "There are no custom boss bars".to_owned() } else { format!("There are {} custom boss bar(s): §f{}", ids.len(), ids.join("§r, §f")) })
        }
        Some("add") => {
            let id = need_id()?;
            let name = command.splitn(4, char::is_whitespace).nth(3).map(text_of).unwrap_or_else(|| id.clone());
            bars.with(|all| {
                if all.contains_key(&id) {
                    return Err(format!("! A boss bar called {id} already exists"));
                }
                all.insert(id.clone(), crate::bossbars::Bar { uuid: Uuid::new_v4(), name, color: 6, style: 0, value: 0, max: 100, visible: true, players: Vec::new() });
                Ok(format!("Created custom boss bar §f{id}§r. Show it with /bossbar set {id} players <player>"))
            })
        }
        Some("remove") => {
            let id = need_id()?;
            let gone = bars.with(|all| all.remove(&id)).ok_or_else(|| format!("! No boss bar called {id}"))?;
            tell(&gone, BossChange::Remove);
            Ok(format!("Removed custom boss bar {id}"))
        }
        Some("get") => {
            let id = need_id()?;
            let bar = bars.get(&id).ok_or_else(|| format!("! No boss bar called {id}"))?;
            Ok(match words.get(3).copied() {
                Some("value") => format!("{id} has a value of {}", bar.value),
                Some("max") => format!("{id} has a maximum of {}", bar.max),
                Some("visible") => format!("{id} is {}", if bar.visible { "shown" } else { "hidden" }),
                Some("players") => format!("{id} is shown to: {}", if bar.players.is_empty() { "nobody".to_owned() } else { bar.players.join(", ") }),
                _ => return Err("! Usage: /bossbar get <id> <value|max|visible|players>".to_owned()),
            })
        }
        Some("set") => {
            let id = need_id()?;
            let field = words.get(3).copied().unwrap_or("");
            let value = command.splitn(5, char::is_whitespace).nth(4).unwrap_or("").trim().to_owned();
            let int = || value.parse::<i32>().map_err(|_| format!("! Not a number: {value}"));
            let before = bars.get(&id).ok_or_else(|| format!("! No boss bar called {id}"))?;
            let mut bar = before.clone();
            match field {
                "name" => bar.name = text_of(&value),
                "color" => bar.color = crate::bossbars::COLORS.iter().position(|c| *c == value).ok_or("! Colours: pink, blue, red, green, yellow, purple, white")? as i32,
                "style" => bar.style = crate::bossbars::STYLES.iter().position(|c| *c == value).ok_or("! Styles: progress, notched_6, notched_10, notched_12, notched_20")? as i32,
                "value" => bar.value = int()?.max(0),
                "max" => bar.max = int()?.max(1),
                "visible" => bar.visible = value == "true",
                "players" => {
                    bar.players = if value.is_empty() { Vec::new() } else { value.split_whitespace().map(|w| targets(w, ctx)).collect::<Result<Vec<_>, _>>()?.into_iter().flatten().map(|(_, n)| n).collect() };
                }
                _ => return Err("! Usage: /bossbar set <id> <name|color|style|value|max|visible|players> <value>".to_owned()),
            }
            // Who saw it before and who sees it now: it goes from some, comes to others, changes for the rest.
            let saw: Vec<String> = before.players.iter().filter(|_| before.visible).cloned().collect();
            let sees: Vec<String> = bar.players.iter().filter(|_| bar.visible).cloned().collect();
            for name in &saw {
                if !sees.contains(name) {
                    if let Some((entity, _)) = ctx.players.entity_of(name) {
                        ctx.players.send_to(entity, frame(&BossEvent { id: bar.uuid, change: BossChange::Remove }));
                    }
                }
            }
            for name in &sees {
                if let Some((entity, _)) = ctx.players.entity_of(name) {
                    let change = if saw.contains(name) {
                        match field {
                            "name" => BossChange::Title(bar.name.clone().into()),
                            "color" | "style" => BossChange::Style { color: bar.color, notches: bar.style },
                            _ => BossChange::Progress(bar.progress()),
                        }
                    } else {
                        bar.add_packet().change
                    };
                    ctx.players.send_to(entity, frame(&BossEvent { id: bar.uuid, change }));
                }
            }
            let _ = tell;
            bars.with(|all| all.insert(id.clone(), bar));
            Ok(format!("Changed the {field} of boss bar {id}"))
        }
        Some(other) => Err(format!("! {other}? Use add, remove, list, get or set")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn server() -> std::sync::Arc<crate::state::Shared> {
        let config = crate::config::Config { world_dir: std::path::PathBuf::new(), world_type: "flat".to_owned(), online_mode: false, spawn_monsters: false, spawn_animals: false, plugins: false, ..Default::default() };
        crate::state::Shared::new(config, Default::default()).unwrap().with_nether().unwrap()
    }

    #[test]
    fn the_new_commands_do_what_they_say() {
        let shared = server();
        let slot = shared.players.reserve(Uuid::from_u128(1), "Amy", 99).unwrap();
        let _ = slot.announce();
        let ctx = Context { players: &shared.players, name: "Amy", world: &shared.world, position: (3.5, -60.0, 3.5), stats: None, latency: None, server: Some(&shared), op: true, source: None };
        let run = |line: &str| crate::commands::run(line, &ctx);
        // /summon: a creature, where asked.
        assert!(run("summon minecraft:pig ~2 ~ ~")[0].contains("Pig"), "{:?}", run("summon pig"));
        assert!(shared.mobs.bodies().iter().any(|b| (b.1 .0 - 5.5).abs() < 0.01 && shared.mobs.type_of(b.0) == crate::mobs::entity_type_of("pig")));
        assert!(run("summon dragon_of_doom")[0].starts_with('!'));
        // /give then /clear: some, then all; /enchant what is held.
        crate::commands::run("give Amy diamond_sword 1", &ctx);
        crate::commands::run("give Amy stone 20", &ctx);
        assert_eq!(run("clear Amy stone 0"), vec!["Found §a20§r matching item(s) on §fAmy".to_owned()]);
        assert!(run("clear @s stone 5")[0].contains("§a5§r"));
        assert!(run("enchant Amy sharpness 5")[0].starts_with("Applied"), "{:?}", run("enchant Amy sharpness 5"));
        let held = slot.held_stack();
        assert_eq!(crate::enchant::level(&held, "sharpness"), 5);
        assert!(run("enchant Amy sharpness 9")[0].starts_with('!'), "too high a level");
        assert!(run("enchant Amy smite 1")[0].starts_with('!'), "smite cannot go with sharpness");
        assert!(run("clear Amy")[0].contains("§a16§r"), "{:?}", run("clear Amy"));
        // /spawnpoint: no bed needed.
        run("spawnpoint Amy 10 -60 10");
        assert!(slot.spawn_forced() && slot.bed() == Some((10.5, -60.0, 10.5)));
        // /setworldspawn moves where newcomers appear.
        run("setworldspawn 20 -60 -20");
        assert_eq!(shared.world.spawn(), (20.5, -60.0, -19.5));
        assert_eq!(shared.players.spawn(), (20.5, -60.0, -19.5));
        // /worldborder: set and grow.
        run("worldborder set 100");
        assert_eq!(shared.border.shape().target, 100.0);
        run("worldborder add 50 10");
        assert_eq!(shared.border.shape().target, 150.0);
        assert!(run("worldborder get")[0].contains("100"), "still 100 until it has grown");
        // /bossbar: made, shown to someone, changed, removed.
        assert!(run("bossbar add event The §6Event")[0].starts_with("Created"));
        run("bossbar set event players Amy");
        run("bossbar set event value 40");
        let bar = shared.bossbars.get("event").unwrap();
        assert_eq!((bar.players.clone(), bar.value, bar.name.clone()), (vec!["Amy".to_owned()], 40, "The §6Event".to_owned()));
        assert_eq!(shared.bossbars.join_packets("amy", uuid::Uuid::from_u128(1)).len(), 1);
        assert!(run("bossbar set event color teal")[0].starts_with('!'));
        run("bossbar remove event");
        assert!(shared.bossbars.get("event").is_none());
        // Titles and raw text go without complaint; a flat world has nothing to locate.
        assert!(run("title @a title {\"text\":\"Hi\",\"color\":\"gold\"}")[0].starts_with("Done"));
        assert!(run("tellraw @p &aHello").is_empty());
        assert!(run("locate village")[0].starts_with('!'));
        std::mem::forget(slot);
    }

    #[test]
    fn json_text_turns_into_colour_codes() {
        assert_eq!(text_of(r#"{"text":"Hi","color":"red","bold":true}"#), "§c§lHi§r");
        assert_eq!(text_of(r##"["A",{"text":"B","color":"#ff8800"}]"##), "A§#ff8800B§r");
        assert_eq!(text_of(r#""plain""#), "plain");
        assert_eq!(text_of("&aGreen words"), "§aGreen words");
        assert_eq!(coordinate("~", 10.0), Ok(10.0));
        assert_eq!(coordinate("~-2.5", 10.0), Ok(7.5));
        assert_eq!(coordinate("4", 10.0), Ok(4.0));
        assert!(coordinate("x", 0.0).is_err());
    }

    #[test]
    fn damage_command_hurts_an_armor_stand() {
        let shared = server();
        let stand = shared.props.summon(&shared, crate::props::Kind::Stand, (3.5, -60.0, 3.5), &crate::nbt::Tag::Compound(Vec::new()));
        let ctx = Context { players: &shared.players, name: "Amy", world: &shared.world, position: (3.5, -60.0, 3.5), stats: None, latency: None, server: Some(&shared), op: true, source: None };
        let line = crate::commands::run("damage @e[type=armor_stand] 6", &ctx);
        assert!(line[0].contains("invulnerable"), "{line:?}");
        assert!(shared.props.seen_one(stand).is_some());
        let line = crate::commands::run("damage @e[type=armor_stand] 1 minecraft:arrow", &ctx);
        assert!(line[0].starts_with("Applied"), "{line:?}");
        assert!(shared.props.seen_one(stand).is_none());
    }
}
