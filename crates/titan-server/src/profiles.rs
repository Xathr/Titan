//! `/fetchprofile`: who an account is and how it looks, by its name, its id, or off a player
//! or mannequin, with something to click that gives their head or puts them there as a mannequin.

use std::sync::Arc;

use uuid::Uuid;

use crate::nbt::{Tag, compound};
use crate::script::snbt::{Reader, print};
use crate::script::{Source, select};
use crate::state::Shared;

fn text(s: &str) -> Tag {
    Tag::String(s.to_owned())
}

/// A player's profile as the game keeps one.
fn profile(id: Uuid, name: &str, properties: &[titan_protocol::packets::login::Property]) -> Tag {
    let mut fields = vec![("id".to_owned(), crate::script::uuid_tag(id)), ("name".to_owned(), text(name))];
    if !properties.is_empty() {
        let one = |p: &titan_protocol::packets::login::Property| {
            let mut fields = vec![("name".to_owned(), text(&p.name)), ("value".to_owned(), text(&p.value))];
            fields.extend(p.signature.as_ref().map(|s| ("signature".to_owned(), text(s))));
            Tag::Compound(fields)
        };
        fields.push(("properties".to_owned(), Tag::List(properties.iter().map(one).collect())));
    }
    Tag::Compound(fields)
}

/// `/fetchprofile <name <name>|id <id>|entity <entity>>`.
pub fn command(src: &Source, line: &str) -> Vec<String> {
    let mut words = line.splitn(3, char::is_whitespace);
    let (kind, what) = (words.nth(1).unwrap_or(""), words.next().unwrap_or("").trim());
    match kind {
        "name" if !what.is_empty() => {
            let name = what.to_owned();
            look_up(src, "name", what, move |s| s.by_name(&name));
        }
        "id" if !what.is_empty() => {
            let Ok(id) = Uuid::parse_str(what) else { return vec!["! Invalid UUID".to_owned()] };
            look_up(src, "ID", &id.to_string(), move |s| s.by_id(id));
        }
        "entity" if !what.is_empty() => {
            let found = match select::read(src, &mut Reader::new(what)) {
                Ok(found) => found,
                Err(line) => return vec![line],
            };
            let being = match &found[..] {
                [one] => one,
                [] => return vec!["! No entity was found".to_owned()],
                _ => return vec!["! Only one entity is allowed, but the provided selector allows more than one".to_owned()],
            };
            let profile = match being.kind {
                "player" => profile(being.uuid, &being.name, &src.shared.players.properties_of(being.uuid)),
                "mannequin" => being.home(src).mobs.nbt_of(being.id).and_then(|t| t.get("profile").cloned()).unwrap_or(Tag::Compound(Vec::new())),
                _ => return vec![format!("! Entity {} has no profile", being.name)],
            };
            tell(&src.shared, &src.name, "entity", &being.name, &profile);
        }
        _ => return vec!["! Usage: /fetchprofile <name <name>|id <id>|entity <entity>>".to_owned()],
    }
    Vec::new()
}

/// Asks away from the tick, and tells whoever asked once it is known.
#[cfg(feature = "online")]
fn look_up(src: &Source, by: &'static str, what: &str, ask: impl FnOnce(&crate::online::Authenticator) -> Option<crate::online::Profile> + Send + 'static) {
    let (shared, who, what) = (src.shared.clone(), src.name.clone(), what.to_owned());
    let asked = std::thread::Builder::new().name("profiles".to_owned()).stack_size(1 << 20).spawn(move || {
        match crate::online::Authenticator::new(&shared.config.session_server).ok().and_then(|s| ask(&s)) {
            Some(p) => tell(&shared, &who, by, &what, &profile(p.uuid, &p.name, &p.properties)),
            None => crate::commands::tell(&shared, &who, &[format!("! Failed to resolve profile for {by} {what}")]),
        }
    });
    if let Err(err) = asked {
        tracing::warn!(%err, "a profile could not be asked for");
    }
}

/// Without online mode in this build there is nobody to ask.
#[cfg(not(feature = "online"))]
fn look_up(src: &Source, by: &'static str, what: &str, _ask: impl FnOnce(&Nobody) -> Option<Tag>) {
    crate::commands::tell(&src.shared, &src.name, &[format!("! Failed to resolve profile for {by} {what}")]);
}

#[cfg(not(feature = "online"))]
struct Nobody;

#[cfg(not(feature = "online"))]
impl Nobody {
    fn by_name(&self, _: &str) -> Option<Tag> {
        None
    }

    fn by_id(&self, _: Uuid) -> Option<Tag> {
        None
    }
}

/// The message of the game: what was found, and what may be done with it.
fn message(by: &str, what: &str, profile: &Tag) -> Tag {
    let whole = print(profile);
    // Their face, as a piece of text.
    let face = |white: bool| {
        let mut fields = vec![("player".to_owned(), profile.clone())];
        fields.extend(white.then(|| ("color".to_owned(), text("white"))));
        Tag::Compound(fields)
    };
    let button = |key: &str, usual: &str, with: Option<Tag>, event: (&str, &str, String)| {
        let mut label = vec![("translate".to_owned(), text(&format!("commands.fetchprofile.{key}"))), ("fallback".to_owned(), text(usual)), ("color".to_owned(), text("green"))];
        label.extend(with.map(|w| ("with".to_owned(), Tag::List(vec![w]))));
        label.push(("click_event".to_owned(), compound([("action", text(event.0)), (event.1, Tag::String(event.2))])));
        compound([("translate", text("chat.square_brackets")), ("with", Tag::List(vec![Tag::Compound(label)]))])
    };
    let buttons = [
        button("copy_component", "Copy Component", None, ("copy_to_clipboard", "value", whole.clone())),
        button("give_item", "Give Item", None, ("run_command", "command", format!("give @s minecraft:player_head[profile={whole}]"))),
        button("summon_mannequin", "Summon Mannequin", None, ("run_command", "command", format!("summon minecraft:mannequin ~ ~ ~ {{profile:{whole}}}"))),
        button("copy_text", "Copy %s", Some(face(true)), ("copy_to_clipboard", "value", print(&face(false)))),
    ];
    let mut row = Vec::new();
    for b in buttons {
        if !row.is_empty() {
            row.push(compound([("text", text(" "))]));
        }
        row.push(b);
    }
    let key = format!("commands.fetchprofile.{}.success", by.to_ascii_lowercase());
    let row = compound([("text", text("")), ("extra", Tag::List(row))]);
    compound([("translate", text(&key)), ("fallback", text(&format!("Resolved profile for {by} %s: %s"))), ("with", Tag::List(vec![compound([("text", text(what))]), row]))])
}

/// A player gets the message with its buttons; the console, the profile itself.
fn tell(shared: &Arc<Shared>, who: &str, by: &str, what: &str, profile: &Tag) {
    match shared.players.entity_of(who).filter(|_| who != crate::commands::CONSOLE) {
        Some((id, _)) => {
            let nbt = crate::nbt::write_network(&message(by, what, profile));
            shared.players.send_to(id, crate::players::frame(&titan_protocol::packets::play::SystemChatNbt { nbt, overlay: false }));
        }
        None => crate::commands::tell(shared, who, &[format!("Resolved profile for {by} {what}: {}", print(profile))]),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::script::tests::{flat, player};

    #[test]
    fn a_profile_is_shown_with_what_may_be_done_with_it_and_a_mannequin_wears_it() {
        let shared = flat(None);
        player(&shared, "Amy", (0.5, -60.0, 0.5));
        let src = Source::server(&shared, "Server");
        let skin = [titan_protocol::packets::login::Property { name: "textures".to_owned(), value: "abc=".to_owned(), signature: Some("sig".to_owned()) }];
        let who = profile(Uuid::from_u128(7), "Amy", &skin);
        let said = print(&message("name", "Amy", &who));
        assert!(said.contains("commands.fetchprofile.name.success") && said.contains("give @s minecraft:player_head[profile=") && said.contains("copy_to_clipboard"), "{said}");
        // What the button runs is taken: a mannequin with that skin, which it keeps.
        let out = crate::script::run(&src, &format!("summon minecraft:mannequin 2 -60 2 {{profile:{},pose:\"crouching\",hide_description:1b}}", print(&who)));
        assert_eq!(out.successes(), 1, "{:?}", out.lines);
        let out = crate::script::run(&src, &format!("give Amy minecraft:player_head[profile={}]", print(&who)));
        assert_eq!(out.successes(), 1, "{:?}", out.lines);
        let id = shared.mobs.seen().iter().find(|m| m.kind == "mannequin").unwrap().id;
        let nbt = shared.mobs.nbt_of(id).unwrap();
        assert_eq!(nbt.get("profile"), Some(&who));
        assert_eq!(nbt.get("pose").and_then(Tag::as_str), Some("crouching"));
        assert!(command(&src, "fetchprofile entity @e[type=mannequin]").is_empty());
        shared.mobs.summon(&shared, "pig", (4.5, -60.0, 0.5));
        assert_eq!(command(&src, "fetchprofile entity @e[type=pig]"), ["! Entity Pig has no profile"]);
        assert_eq!(command(&src, "fetchprofile id nonsense"), ["! Invalid UUID"]);
        assert!(crate::components::profile(&who).is_some_and(|raw| raw[0] == 1 && raw.ends_with(&[0; 4])));
    }
}
