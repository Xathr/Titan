//! Text as the game keeps it in its files (a text component, as NBT), to and from the
//! styled text Titan works with (`§` codes: colours, bold and the rest).

use crate::nbt::Tag;

const COLOURS: [(&str, char); 16] = [
    ("black", '0'), ("dark_blue", '1'), ("dark_green", '2'), ("dark_aqua", '3'), ("dark_red", '4'), ("dark_purple", '5'), ("gold", '6'), ("gray", '7'),
    ("dark_gray", '8'), ("blue", '9'), ("green", 'a'), ("aqua", 'b'), ("red", 'c'), ("light_purple", 'd'), ("yellow", 'e'), ("white", 'f'),
];
const LOOKS: [(&str, char); 5] = [("bold", 'l'), ("italic", 'o'), ("underlined", 'n'), ("strikethrough", 'm'), ("obfuscated", 'k')];

/// Styled text as a text component.
pub fn to_tag(styled: &str) -> Tag {
    let mut bytes = Vec::new();
    titan_protocol::text::write_styled_nbt(&mut bytes, styled);
    crate::nbt::read_network(&bytes).map_or_else(|| Tag::String(styled.to_owned()), |(tag, _)| tag)
}

/// A text component as styled text: its words with its colours and looks, and those of the
/// parts within it. What only a game can work out (a key binding, a score) is left as its fallback.
pub fn from_tag(tag: &Tag) -> String {
    let mut out = String::new();
    part(tag, "", &mut out);
    // (Nothing has been said yet for the first code to undo.)
    out.strip_prefix("§r").map(str::to_owned).unwrap_or(out)
}

fn part(tag: &Tag, inherited: &str, out: &mut String) {
    match tag {
        Tag::String(words) => {
            if !words.is_empty() {
                out.push_str("§r");
                out.push_str(inherited);
                out.push_str(words);
            }
        }
        Tag::List(parts) => {
            // The first of a list is the parent of the rest.
            let Some((first, rest)) = parts.split_first() else { return };
            let own = style_of(first, inherited);
            part(first, inherited, out);
            rest.iter().for_each(|p| part(p, &own, out));
        }
        Tag::Compound(_) => {
            let own = style_of(tag, inherited);
            let words = ["text", "fallback", "translate"].iter().find_map(|key| tag.get(key).and_then(Tag::as_str)).unwrap_or("");
            if !words.is_empty() {
                out.push_str("§r");
                out.push_str(&own);
                out.push_str(words);
            }
            if let Some(Tag::List(more)) = tag.get("extra") {
                more.iter().for_each(|p| part(p, &own, out));
            }
        }
        _ => {}
    }
}

/// The codes for a part's own style on top of what it inherits.
fn style_of(tag: &Tag, inherited: &str) -> String {
    let mut codes = inherited.to_owned();
    if let Some(colour) = tag.get("color").and_then(Tag::as_str) {
        let colour = colour.trim_start_matches("minecraft:");
        if let Some((_, code)) = COLOURS.iter().find(|(name, _)| *name == colour) {
            // (A colour code undoes the looks before it, so it goes first.)
            codes = format!("§{code}{}", looks_in(&codes));
        } else if colour.len() == 7 && colour.starts_with('#') {
            codes = format!("§{colour}{}", looks_in(&codes));
        }
    }
    for (name, code) in LOOKS {
        // (A part may take a look on, or say it has not the one it would inherit.)
        match tag.get(name).and_then(Tag::as_number).map(|n| n != 0.0) {
            Some(true) if !codes.contains(&format!("§{code}")) => {
                codes.push('§');
                codes.push(code);
            }
            Some(false) => codes = codes.replace(&format!("§{code}"), ""),
            _ => {}
        }
    }
    codes
}

/// The looks (bold and the rest) among some codes, without their colours.
fn looks_in(codes: &str) -> String {
    LOOKS.iter().filter(|(_, code)| codes.contains(&format!("§{code}"))).map(|(_, code)| format!("§{code}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn styled_text_goes_to_a_component_and_back() {
        // Plain words stay plain.
        assert_eq!(to_tag("Kills"), Tag::String("Kills".to_owned()));
        assert_eq!(from_tag(&Tag::String("Kills".to_owned())), "Kills");
        // Colours and looks come back as the same codes, whatever shape the component takes.
        for styled in ["§cKills", "§6§lTop §r§7of the week", "§#9b6bffTitan §fserver"] {
            let back = from_tag(&to_tag(styled));
            assert_eq!(titan_protocol::text::strip_codes(&back), titan_protocol::text::strip_codes(styled), "{styled}");
            assert_eq!(to_tag(&back), to_tag(styled), "{styled} came back as {back}");
        }
        // As the game writes one: a parent whose colour the parts within it take.
        let game = crate::script::snbt::parse(r#"{text:"",color:"gold",bold:true,extra:[{text:"A"},{text:"B",color:"red",bold:false},"C"]}"#).unwrap();
        assert_eq!(from_tag(&game), "§6§lA§r§cB§r§6§lC");
    }
}
