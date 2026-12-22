//! Text as commands and NBT write it: a word, a list, or a compound with
//! `text`, `translate`, `score`, `selector` and the rest.
//!
//! A player's game drops the connection over text it cannot read, so all of it
//! is gone through here first: what the game would not take is an error, and
//! scores, selectors and NBT become the words they stand for.

use super::snbt::{self, Path, Reader, number};
use super::{Being, Res, Source, bare, data};
use crate::nbt::Tag;

const COLOURS: [&str; 16] = ["black", "dark_blue", "dark_green", "dark_aqua", "dark_red", "dark_purple", "gold", "gray", "dark_gray", "blue", "green", "aqua", "red", "light_purple", "yellow", "white"];
/// How deep text may lie within text.
const DEEPEST: u32 = 64;

/// Who asks for the text and who is to read it, for the parts that stand for something.
#[derive(Clone, Copy, Default)]
pub struct Eyes<'a> {
    pub src: Option<&'a Source>,
    pub reader: Option<&'a Being>,
}

/// Text from a command: SNBT or JSON (JSON is SNBT too), or plain words with colour codes.
pub fn read(raw: &str, eyes: Eyes<'_>) -> Res<Tag> {
    let raw = raw.trim();
    if raw.starts_with(['{', '[', '"', '\'']) {
        // (JSON escapes such as \u00e9 are JSON's own, so that is tried first.)
        let tag = match serde_json::from_str::<serde_json::Value>(raw) {
            Ok(json) => super::packs::from_json(&json),
            Err(_) => snbt::parse(raw).map_err(|e| format!("! {e}"))?,
        };
        return tidy(&tag, eyes);
    }
    let mut out = Vec::new();
    titan_protocol::text::write_styled_nbt(&mut out, &titan_protocol::text::ampersand(raw));
    crate::nbt::read_network(&out).map(|t| t.0).ok_or_else(|| "! That is not text".to_owned())
}

/// The text as a packet may carry it, or what is wrong with it.
pub fn tidy(tag: &Tag, eyes: Eyes<'_>) -> Res<Tag> {
    part(tag, eyes, 0)
}

/// Text that is right as it stands, else none: for NBT that nobody typed just now.
pub fn sound(tag: &Tag) -> Option<Tag> {
    tidy(tag, Eyes::default()).ok()
}

fn text(s: impl Into<String>) -> Tag {
    Tag::String(s.into())
}

fn part(tag: &Tag, eyes: Eyes<'_>, depth: u32) -> Res<Tag> {
    if depth > DEEPEST {
        return Err("! That text goes too deep".to_owned());
    }
    match tag {
        Tag::String(s) => Ok(text(s.as_str())),
        Tag::List(items) if !items.is_empty() => Ok(Tag::List(items.iter().map(|i| part(i, eyes, depth + 1)).collect::<Res<_>>()?)),
        Tag::Compound(_) => whole(tag, eyes, depth),
        // The game takes numbers for nothing but `with`, yet older packs write them.
        t if number(t).is_some() => Ok(text(snbt::bare(t))),
        _ => Err(format!("! That is not text: {}", snbt::print(tag))),
    }
}

fn whole(tag: &Tag, eyes: Eyes<'_>, depth: u32) -> Res<Tag> {
    let string = |k: &str| tag.get(k).and_then(Tag::as_str);
    let need = |k: &str| string(k).map(str::to_owned).ok_or_else(|| format!("! The text needs a {k}"));
    let truth = |k: &str| tag.get(k).and_then(number).map(|n| n != 0.0);
    let kind = string("type").map(str::to_owned).or_else(|| {
        [("text", "text"), ("translate", "translatable"), ("keybind", "keybind"), ("score", "score"), ("selector", "selector"), ("nbt", "nbt"), ("sprite", "object"), ("player", "object")].iter().find(|(k, _)| tag.get(k).is_some()).map(|k| k.1.to_owned())
    });
    let mut out: Vec<(String, Tag)> = Vec::new();
    let mut more: Vec<Tag> = Vec::new();
    let mut put = |k: &str, v: Tag| out.push((k.to_owned(), v));
    match kind.as_deref() {
        Some("text") => put("text", text(tag.get("text").map(snbt::bare).ok_or("! The text needs a text")?)),
        Some("translatable") => {
            put("translate", text(need("translate")?));
            if let Some(f) = string("fallback") {
                put("fallback", text(f));
            }
            if let Some(with) = tag.get("with") {
                let with = with.as_list().ok_or("! with takes a list")?;
                put("with", Tag::List(with.iter().map(|w| part(w, eyes, depth + 1)).collect::<Res<_>>()?));
            }
        }
        Some("keybind") => put("keybind", text(need("keybind")?)),
        Some("score") => {
            let score = tag.get("score").ok_or("! The text needs a score")?;
            let field = |k: &str| score.get(k).and_then(Tag::as_str).ok_or_else(|| format!("! A score needs a {k}"));
            put("text", text(points(field("name")?, field("objective")?, eyes)));
        }
        Some("selector") => {
            let found = named(string("selector").ok_or("! The text needs a selector")?, eyes)?;
            let between = match tag.get("separator") {
                Some(s) => part(s, eyes, depth + 1)?,
                None => crate::nbt::compound([("text", text(", ")), ("color", text("gray"))]),
            };
            put("text", text(""));
            more = joined(found.into_iter().map(text).collect(), &between);
        }
        Some("nbt") => {
            let between = match tag.get("separator") {
                Some(s) => part(s, eyes, depth + 1)?,
                None => text(", "),
            };
            let found = kept(tag, eyes)?;
            let interpret = truth("interpret").unwrap_or(false);
            let found = found.iter().filter_map(|t| if interpret { part(t, eyes, depth + 1).ok() } else { Some(text(if let Tag::String(s) = t { s.clone() } else { snbt::print(t) })) }).collect();
            put("text", text(""));
            more = joined(found, &between);
        }
        Some("object") => {
            // (A player's head is left to its name: what is known of players is not all here.)
            if let Some(sprite) = string("sprite") {
                put("sprite", text(id(sprite)?));
                if let Some(atlas) = string("atlas") {
                    put("atlas", text(id(atlas)?));
                }
            } else {
                let who = tag.get("player").and_then(|p| p.as_str().or_else(|| p.get("name").and_then(Tag::as_str))).ok_or("! An object is a sprite, or a player by name")?;
                if who.len() > 16 || who.is_empty() || !who.bytes().all(|c| c.is_ascii_graphic()) {
                    return Err(format!("! {who} cannot be a player's name"));
                }
                put("player", crate::nbt::compound([("name", text(who))]));
                if let Some(hat) = truth("hat") {
                    put("hat", Tag::Byte(i8::from(hat)));
                }
            }
        }
        _ => return Err(format!("! That is not text: {}", snbt::print(tag))),
    }
    style(tag, &mut out, eyes, depth)?;
    if let Some(extra) = tag.get("extra") {
        let extra = extra.as_list().filter(|e| !e.is_empty()).ok_or("! extra takes a list with something in it")?;
        for e in extra {
            more.push(part(e, eyes, depth + 1)?);
        }
    }
    if !more.is_empty() {
        out.push(("extra".to_owned(), Tag::List(more)));
    }
    Ok(Tag::Compound(out))
}

fn joined(found: Vec<Tag>, between: &Tag) -> Vec<Tag> {
    let mut out = Vec::new();
    for t in found {
        if !out.is_empty() {
            out.push(between.clone());
        }
        out.push(t);
    }
    out
}

/// A name the game takes for a thing: small letters, digits and a few signs.
fn id(name: &str) -> Res<String> {
    let (space, path) = name.split_once(':').unwrap_or(("minecraft", name));
    let fits = |s: &str, slash: bool| s.bytes().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, b'_' | b'-' | b'.') || (slash && c == b'/'));
    if !path.is_empty() && fits(space, false) && fits(path, true) { Ok(format!("{space}:{path}")) } else { Err(format!("! {name} cannot be a name")) }
}

fn style(tag: &Tag, out: &mut Vec<(String, Tag)>, eyes: Eyes<'_>, depth: u32) -> Res<()> {
    let mut put = |k: &str, v: Tag| out.push((k.to_owned(), v));
    if let Some(c) = tag.get("color") {
        let c = c.as_str().ok_or("! color takes a name or #rrggbb")?;
        let hex = c.strip_prefix('#').is_some_and(|h| (1..=6).contains(&h.len()) && h.bytes().all(|b| b.is_ascii_hexdigit()));
        if !hex && !COLOURS.contains(&c) {
            return Err(format!("! There is no colour {c}"));
        }
        put("color", text(c));
    }
    if let Some(c) = tag.get("shadow_color") {
        let c = match c {
            Tag::List(l) if l.len() == 4 && l.iter().all(|n| number(n).is_some()) => {
                // Red, green, blue and how solid, from 0 to 1.
                let part = |i: usize| (number(&l[i]).unwrap_or(0.0).clamp(0.0, 1.0) * 255.0).floor() as u32;
                Tag::Int((part(3) << 24 | part(0) << 16 | part(1) << 8 | part(2)) as i32)
            }
            n => Tag::Int(number(n).ok_or("! shadow_color takes a number")? as i64 as i32),
        };
        put("shadow_color", c);
    }
    for k in ["bold", "italic", "underlined", "strikethrough", "obfuscated"] {
        if let Some(v) = tag.get(k) {
            put(k, Tag::Byte(i8::from(number(v).ok_or_else(|| format!("! {k} takes true or false"))? != 0.0)));
        }
    }
    if let Some(v) = tag.get("insertion") {
        put("insertion", text(v.as_str().ok_or("! insertion takes a text")?));
    }
    if let Some(v) = tag.get("font") {
        put("font", text(id(v.as_str().ok_or("! font takes a name")?)?));
    }
    // The names these had before 1.21.5 are taken too, since so many packs still use them.
    if let Some(v) = tag.get("click_event").or_else(|| tag.get("clickEvent")) {
        put("click_event", click(v)?);
    }
    if let Some(v) = tag.get("hover_event").or_else(|| tag.get("hoverEvent")) {
        put("hover_event", hover(v, eyes, depth)?);
    }
    Ok(())
}

fn click(tag: &Tag) -> Res<Tag> {
    let action = tag.get("action").and_then(Tag::as_str).ok_or("! A click_event needs an action")?;
    let field = |k: &str| tag.get(k).or_else(|| tag.get("value")).ok_or_else(|| format!("! {action} needs a {k}"));
    let words = |k: &str| field(k)?.as_str().map(str::to_owned).ok_or_else(|| format!("! {action} needs a {k}"));
    let (key, value) = match action {
        "open_url" => {
            let url = words("url")?;
            let fits = (url.starts_with("https://") || url.starts_with("http://")) && url.bytes().all(|b| b.is_ascii_graphic() && !matches!(b, b'"' | b'<' | b'>' | b'\\' | b'^' | b'`' | b'{' | b'|' | b'}'));
            if !fits {
                return Err(format!("! {url} is not a web address"));
            }
            ("url", text(url))
        }
        "run_command" | "suggest_command" => {
            let c = words("command")?;
            if c.chars().any(|c| c == '§' || c < ' ' || c == '\u{7f}') {
                return Err("! A clicked command may not have such signs in it".to_owned());
            }
            ("command", text(c))
        }
        "copy_to_clipboard" => ("value", text(words("value")?)),
        "change_page" => {
            let page = field("page")?;
            let page = number(page).or_else(|| page.as_str().and_then(|p| p.parse().ok())).filter(|p| *p >= 1.0).ok_or("! change_page needs a page of 1 or more")?;
            ("page", Tag::Int(page as i32))
        }
        other => return Err(format!("! There is no click_event {other}")),
    };
    Ok(crate::nbt::compound([("action", text(action)), (key, value)]))
}

fn hover(tag: &Tag, eyes: Eyes<'_>, depth: u32) -> Res<Tag> {
    let action = tag.get("action").and_then(Tag::as_str).ok_or("! A hover_event needs an action")?;
    let old = tag.get("contents");
    match action {
        "show_text" => {
            let value = tag.get("value").or(old).ok_or("! show_text needs a value")?;
            Ok(crate::nbt::compound([("action", text(action)), ("value", part(value, eyes, depth + 1)?)]))
        }
        "show_item" => {
            let item = old.unwrap_or(tag);
            let stack = crate::playerdata::item_from_tag(item).ok_or("! show_item needs an item's id")?;
            let Some(Tag::Compound(mut f)) = crate::playerdata::item_tag(0, &stack) else { return Err("! show_item needs an item".to_owned()) };
            f.retain(|(k, _)| k != "Slot" && k != "titan_stack");
            f.insert(0, ("action".to_owned(), text(action)));
            Ok(Tag::Compound(f))
        }
        "show_entity" => {
            let of = old.unwrap_or(tag);
            // Before 1.21.5 `type` was the kind and `id` the uuid.
            let (kind, uuid) = if of.get("type").is_some() { (of.get("type"), of.get("id")) } else { (of.get("id"), of.get("uuid")) };
            let kind = kind.and_then(Tag::as_str).map(bare).filter(|k| *k == "player" || crate::props::Kind::named(k).is_some() || crate::mobs::entity_type_of(k).is_some()).ok_or("! show_entity needs an entity's id")?;
            let uuid = match uuid {
                Some(Tag::String(s)) => uuid::Uuid::parse_str(s).ok(),
                Some(t) => super::uuid_of(t),
                None => None,
            }
            .ok_or("! show_entity needs a uuid")?;
            let mut f = vec![("action".to_owned(), text(action)), ("id".to_owned(), text(format!("minecraft:{kind}"))), ("uuid".to_owned(), super::uuid_tag(uuid))];
            if let Some(name) = of.get("name") {
                f.push(("name".to_owned(), part(name, eyes, depth + 1)?));
            }
            Ok(Tag::Compound(f))
        }
        other => Err(format!("! There is no hover_event {other}")),
    }
}

/// The names of all a selector means.
fn named(selector: &str, eyes: Eyes<'_>) -> Res<Vec<String>> {
    let Some(src) = eyes.src else { return Ok(vec![selector.to_owned()]) };
    Ok(super::select::read(src, &mut Reader::new(selector)).unwrap_or_default().into_iter().map(|b| b.name).collect())
}

fn points(name: &str, objective: &str, eyes: Eyes<'_>) -> String {
    let Some(src) = eyes.src else { return String::new() };
    let holder = match name {
        "*" => eyes.reader.map(Being::holder),
        n if n.starts_with('@') => super::select::read(src, &mut Reader::new(n)).ok().and_then(|f| f.first().map(Being::holder)),
        n => Some(n.to_owned()),
    };
    holder.and_then(|h| src.shared.scoreboard.get(&h, objective)).map(|n| n.to_string()).unwrap_or_default()
}

/// What is at a path in a block's, an entity's or a storage's NBT.
fn kept(tag: &Tag, eyes: Eyes<'_>) -> Res<Vec<Tag>> {
    let string = |k: &str| tag.get(k).and_then(Tag::as_str);
    let path = Path::read(&mut Reader::new(string("nbt").ok_or("! The text needs an nbt path")?)).map_err(|e| format!("! {}", e.trim_start_matches("! ")))?;
    let Some(src) = eyes.src else { return Ok(Vec::new()) };
    let whole: Vec<Tag> = if let Some(at) = string("block") {
        data::Place::read(src, "block", &mut Reader::new(at)).and_then(|p| p.get(src)).into_iter().collect()
    } else if let Some(who) = string("entity") {
        super::select::read(src, &mut Reader::new(who)).unwrap_or_default().iter().filter_map(|b| data::being_nbt(src, b)).collect()
    } else if let Some(id) = string("storage") {
        return Ok(src.shared.script.look_at_storage(&super::full(id), |tag| path.get(tag)));
    } else {
        return Err("! The text's nbt needs a block, entity or storage".to_owned());
    };
    Ok(whole.iter().flat_map(|t| path.get(t)).collect())
}

/// `/tellraw <targets> <text>`: to each as they are to read it.
pub fn tellraw(src: &Source, r: &mut Reader<'_>) -> Res<(i32, String)> {
    let who = super::players(src, r)?;
    r.space();
    if r.rest().is_empty() {
        return Err("! Usage: /tellraw <player> <text>".to_owned());
    }
    for b in &who {
        let nbt = crate::nbt::write_network(&read(r.rest(), Eyes { src: Some(src), reader: Some(b) })?);
        src.shared.players.send_to(b.id, crate::players::frame(&titan_protocol::packets::play::SystemChatNbt { nbt, overlay: false }));
    }
    Ok((who.len() as i32, String::new()))
}

/// `/title <targets> <title|subtitle|actionbar> <text>`.
pub fn title(src: &Source, r: &mut Reader<'_>) -> Res<(i32, String)> {
    use titan_protocol::packets::play::{SetSubtitleNbt, SetTitleNbt, SystemChatNbt};
    let who = super::players(src, r)?;
    let what = super::word(r, "title, subtitle, actionbar, clear, reset or times")?;
    r.space();
    for b in &who {
        let nbt = crate::nbt::write_network(&read(r.rest(), Eyes { src: Some(src), reader: Some(b) })?);
        let packet = match what {
            "title" => crate::players::frame(&SetTitleNbt(nbt)),
            "subtitle" => crate::players::frame(&SetSubtitleNbt(nbt)),
            "actionbar" => crate::players::frame(&SystemChatNbt { nbt, overlay: true }),
            other => return Err(format!("! {other}? Use title, subtitle, actionbar, clear, reset or times")),
        };
        src.shared.players.send_to(b.id, packet);
    }
    Ok((who.len() as i32, format!("Done for {} player(s)", who.len())))
}

/// Text without its looks, for a name in a list.
pub fn plain(tag: &Tag) -> String {
    let mut out = match tag {
        Tag::String(s) => return s.clone(),
        Tag::List(l) => return l.iter().map(plain).collect(),
        t => ["text", "fallback", "translate", "keybind"].iter().find_map(|k| t.get(k).and_then(Tag::as_str)).unwrap_or_default().to_owned(),
    };
    if let Some(Tag::List(more)) = tag.get("extra") {
        out.extend(more.iter().map(plain));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tidied(s: &str) -> Res<String> {
        read(s, Eyes::default()).map(|t| snbt::print(&t))
    }

    #[test]
    fn text_the_game_would_not_take_is_an_error() {
        assert_eq!(tidied("'hi'").unwrap(), "\"hi\"");
        assert_eq!(tidied("{text:hi,color:red,bold:true}").unwrap(), "{text: \"hi\", color: \"red\", bold: 1b}");
        assert_eq!(tidied(r#"["a",{"text":"b\u00e9"}]"#).unwrap(), "[\"a\", {text: \"bé\"}]");
        assert_eq!(tidied("{text:a,clickEvent:{action:run_command,value:'/x'}}").unwrap(), "{text: \"a\", click_event: {action: \"run_command\", command: \"/x\"}}");
        assert_eq!(tidied("{text:a,hover_event:{action:show_text,value:{text:b}}}").unwrap(), "{text: \"a\", hover_event: {action: \"show_text\", value: {text: \"b\"}}}");
        for bad in ["{}", "[]", "{text:a,color:rainbow}", "{text:a,extra:[]}", "{bold:true}", "{text:a,click_event:{action:open_url,url:'file:///x'}}", "{text:a,font:'A B'}", "{text:a,hover_event:{action:show_item,id:nothing}}"] {
            assert!(tidied(bad).is_err(), "{bad}");
        }
        assert_eq!(plain(&read("{text:a,extra:[b,{text:c}]}", Eyes::default()).unwrap()), "abc");
    }
}
