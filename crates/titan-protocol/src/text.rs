//! Text components as sent over the network.
//!
//! Since 1.20.3 most packets carry a text component as network NBT. A
//! component that is just plain text is sent as a bare String tag, which is
//! all Titan needs for now. Login-state disconnects still use JSON.

use crate::writer::WriteExt;

const TAG_STRING: u8 = 8;

/// Appends a plain-text component as a nameless root String tag.
pub fn write_plain_nbt(out: &mut Vec<u8>, text: &str) {
    let encoded = modified_utf8(text);
    let len = u16::try_from(encoded.len()).expect("text component under 64 KiB");
    out.write_u8(TAG_STRING);
    out.write_u16(len);
    out.write_bytes(&encoded);
}

/// A part of a translated text: plain text, or a key the game translates itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TextPart {
    Plain(String),
    Key(String),
}

/// Appends a text the player's game translates into their own language, such as
/// `death.attack.mob` with the dead player's and the killer's names: a network NBT
/// compound `{translate, with: [...]}`.
pub fn write_translated_nbt(out: &mut Vec<u8>, key: &str, args: &[TextPart]) {
    const TAG_COMPOUND: u8 = 10;
    const TAG_LIST: u8 = 9;
    const TAG_END: u8 = 0;
    let string = |out: &mut Vec<u8>, name: &str, value: &str| {
        out.write_u8(TAG_STRING);
        out.write_u16(name.len() as u16);
        out.write_bytes(name.as_bytes());
        let value = modified_utf8(value);
        out.write_u16(u16::try_from(value.len()).expect("text under 64 KiB"));
        out.write_bytes(&value);
    };
    out.write_u8(TAG_COMPOUND);
    string(out, "translate", key);
    if !args.is_empty() {
        out.write_u8(TAG_LIST);
        out.write_u16(4);
        out.write_bytes(b"with");
        out.write_u8(TAG_COMPOUND);
        out.write_i32(args.len() as i32);
        for arg in args {
            match arg {
                TextPart::Plain(text) => string(out, "text", text),
                TextPart::Key(key) => string(out, "translate", key),
            }
            out.write_u8(TAG_END);
        }
    }
    out.write_u8(TAG_END);
}

/// Two texts of the game's own with a dash between, the second with a number in it: "Raid -
/// Raiders Remaining: 2".
pub fn write_counted_nbt(out: &mut Vec<u8>, first: &str, second: &str, many: u32) {
    const TAG_COMPOUND: u8 = 10;
    const TAG_LIST: u8 = 9;
    const TAG_END: u8 = 0;
    let mut lead = Vec::new();
    write_translated_nbt(&mut lead, first, &[]);
    // (As it stands, but for its end: more comes.)
    lead.truncate(lead.len() - 1);
    out.write_bytes(&lead);
    out.write_u8(TAG_LIST);
    out.write_u16(5);
    out.write_bytes(b"extra");
    out.write_u8(TAG_COMPOUND);
    out.write_i32(2);
    out.write_u8(TAG_STRING);
    out.write_u16(4);
    out.write_bytes(b"text");
    out.write_u16(3);
    out.write_bytes(b" - ");
    out.write_u8(TAG_END);
    let mut rest = Vec::new();
    write_translated_nbt(&mut rest, second, &[TextPart::Plain(many.to_string())]);
    // (A list's compounds are not marked as such one by one.)
    out.write_bytes(&rest[1..]);
    out.write_u8(TAG_END);
}

/// Appends a text component with an optional colour as a network NBT compound.
///
/// Colours are the vanilla names (`"yellow"`, `"gray"`, ...). Without a colour
/// this is the same compact String tag as [`write_plain_nbt`].
pub fn write_component_nbt(out: &mut Vec<u8>, text: &str, color: Option<&str>) {
    let Some(color) = color else {
        return write_plain_nbt(out, text);
    };
    // Text with codes of its own starts in the given colour and goes on from there.
    if text.contains('§') {
        const NAMES: [&str; 16] = ["black", "dark_blue", "dark_green", "dark_aqua", "dark_red", "dark_purple", "gold", "gray", "dark_gray", "blue", "green", "aqua", "red", "light_purple", "yellow", "white"];
        let start = NAMES.iter().position(|name| *name == color).and_then(|i| char::from_digit(i as u32, 16));
        let coded = match start {
            Some(code) => format!("§{code}{}", text.replace("§r", &format!("§{code}"))),
            None => text.to_owned(),
        };
        return write_styled_nbt(out, &coded);
    }
    const TAG_COMPOUND: u8 = 10;
    const TAG_END: u8 = 0;
    out.write_u8(TAG_COMPOUND);
    for (name, value) in [("text", text), ("color", color)] {
        out.write_u8(TAG_STRING);
        out.write_u16(name.len() as u16);
        out.write_bytes(name.as_bytes());
        let value = modified_utf8(value);
        out.write_u16(u16::try_from(value.len()).expect("text component under 64 KiB"));
        out.write_bytes(&value);
    }
    out.write_u8(TAG_END);
}

/// The colour names for the legacy `§` codes (`§a` is green, and so on).
fn legacy_colour(code: char) -> Option<&'static str> {
    Some(match code.to_ascii_lowercase() {
        '0' => "black",
        '1' => "dark_blue",
        '2' => "dark_green",
        '3' => "dark_aqua",
        '4' => "dark_red",
        '5' => "dark_purple",
        '6' => "gold",
        '7' => "gray",
        '8' => "dark_gray",
        '9' => "blue",
        'a' => "green",
        'b' => "aqua",
        'c' => "red",
        'd' => "light_purple",
        'e' => "yellow",
        'f' => "white",
        _ => return None,
    })
}

/// A stretch of text in one style.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Run {
    pub text: String,
    /// A colour's name (`"gold"`), or a hex colour as the game writes it (`"#ffaa00"`).
    pub colour: Option<String>,
    pub bold: bool,
    pub italic: bool,
    pub underlined: bool,
    pub strikethrough: bool,
    pub obfuscated: bool,
    /// Text shown in a box when the pointer rests on the run (itself with `§` codes).
    pub hover: Option<String>,
    /// What a click on the run does: how (`url`, `run`, `suggest` or `copy`), and with what.
    pub click: Option<(Click, String)>,
}

/// What a click on a piece of text does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Click {
    /// Opens a web page (the game asks first).
    Url,
    /// Runs a command, as whoever clicks.
    Run,
    /// Puts a command in the chat box, to be finished.
    Suggest,
    Copy,
}

impl Click {
    /// `url:https://...`, `run:/list`, `suggest:/msg ` or `copy:words`.
    fn read(text: &str) -> Option<(Self, String)> {
        let (how, what) = text.split_once(':')?;
        let how = match how {
            // (The game takes no other kind of address, and drops whoever is sent one.)
            "url" if what.starts_with("https://") || what.starts_with("http://") => Self::Url,
            "run" => Self::Run,
            "suggest" => Self::Suggest,
            "copy" => Self::Copy,
            _ => return None,
        };
        Some((how, what.to_owned()))
    }

    /// The game's names for it, and for what goes with it.
    fn names(self) -> (&'static str, &'static str) {
        match self {
            Self::Url => ("open_url", "url"),
            Self::Run => ("run_command", "command"),
            Self::Suggest => ("suggest_command", "command"),
            Self::Copy => ("copy_to_clipboard", "value"),
        }
    }
}

impl Run {
    fn is_plain(&self) -> bool {
        self.colour.is_none() && self.hover.is_none() && self.click.is_none() && !(self.bold || self.italic || self.underlined || self.strikethrough || self.obfuscated)
    }
}

/// Turns the `&` codes people write in settings files into the `§` codes the
/// rest of the server uses: `&c` for a colour, `&l` for bold and so on, and
/// `&#ff8800` for any colour by its hex number. An `&` that is not followed
/// by a code is left as it is, so "salt & pepper" stays as written.
pub fn ampersand(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    for (i, &c) in chars.iter().enumerate() {
        let next = chars.get(i + 1).copied();
        let is_code = next.is_some_and(|n| n == '#' && chars.get(i + 2..i + 8).is_some_and(|hex| hex.iter().all(char::is_ascii_hexdigit)) || "0123456789abcdefklmnorABCDEFKLMNOR".contains(n));
        out.push(if c == '&' && is_code { '§' } else { c });
    }
    out
}

/// Splits text with `§` codes into runs of one style each: `§0`-`§f` and
/// `§#rrggbb` set the colour (and, as in the game, clear bold and the rest),
/// `§l` `§o` `§n` `§m` `§k` are bold, italic, underlined, struck through and
/// obfuscated, and `§r` goes back to plain. `§<words§>` has `words` shown in a box when the
/// pointer rests on what follows, until an empty `§<§>`; `§[url:https://...§]` has a click on
/// what follows open a page (or `run:` or `suggest:` a command, or `copy:` words), until `§[§]`.
pub fn styled_runs(text: &str) -> Vec<Run> {
    let mut runs: Vec<Run> = Vec::new();
    let mut style = Run::default();
    let chars: Vec<char> = text.chars().collect();
    let mut i = 0;
    let flush = |style: &mut Run, runs: &mut Vec<Run>| {
        if !style.text.is_empty() {
            runs.push(Run { text: std::mem::take(&mut style.text), ..style.clone() });
        }
    };
    while i < chars.len() {
        if chars[i] != '§' {
            style.text.push(chars[i]);
            i += 1;
            continue;
        }
        let Some(&code) = chars.get(i + 1) else { break };
        flush(&mut style, &mut runs);
        i += 2;
        if code == '<' || code == '[' {
            // (Up to the `§>` or `§]` that closes it; left open, it takes the rest.)
            let close = if code == '<' { '>' } else { ']' };
            let end = (i..chars.len().saturating_sub(1)).find(|&j| chars[j] == '§' && chars[j + 1] == close).unwrap_or(chars.len());
            let words: String = chars[i..end].iter().collect();
            if code == '<' {
                style.hover = (!words.is_empty()).then_some(words);
            } else {
                style.click = Click::read(&words);
            }
            i = (end + 2).min(chars.len());
            continue;
        }
        if code == '#' && chars.get(i..i + 6).is_some_and(|hex| hex.iter().all(char::is_ascii_hexdigit)) {
            let hex: String = chars[i..i + 6].iter().collect();
            style = Run { colour: Some(format!("#{}", hex.to_ascii_lowercase())), hover: style.hover.take(), click: style.click.take(), ..Run::default() };
            i += 6;
            continue;
        }
        match code.to_ascii_lowercase() {
            'l' => style.bold = true,
            'o' => style.italic = true,
            'n' => style.underlined = true,
            'm' => style.strikethrough = true,
            'k' => style.obfuscated = true,
            'r' => style = Run { hover: style.hover.take(), click: style.click.take(), ..Run::default() },
            other => {
                if let Some(name) = legacy_colour(other) {
                    style = Run { colour: Some(name.to_owned()), hover: style.hover.take(), click: style.click.take(), ..Run::default() };
                }
            }
        }
    }
    flush(&mut style, &mut runs);
    runs
}

/// Text with its `§` codes taken out.
pub fn strip_codes(text: &str) -> String {
    styled_runs(text).into_iter().map(|run| run.text).collect()
}

/// Splits text with `§` colour codes into runs of one named colour each
/// (hex colours and the other styles are left out). For the console.
pub fn colour_runs(text: &str) -> Vec<(String, Option<&'static str>)> {
    const NAMES: [&str; 16] = ["black", "dark_blue", "dark_green", "dark_aqua", "dark_red", "dark_purple", "gold", "gray", "dark_gray", "blue", "green", "aqua", "red", "light_purple", "yellow", "white"];
    let mut out: Vec<(String, Option<&'static str>)> = Vec::new();
    for run in styled_runs(text) {
        let colour = run.colour.as_deref().and_then(|c| NAMES.iter().find(|n| **n == c).copied());
        match out.last_mut() {
            Some((text, last)) if *last == colour => text.push_str(&run.text),
            _ => out.push((run.text, colour)),
        }
    }
    out
}

/// Appends a component made of several styled pieces, from text with `§`
/// codes, as a network NBT compound with an `extra` list. Text without any
/// is the compact String tag.
pub fn write_styled_nbt(out: &mut Vec<u8>, text: &str) {
    const TAG_BYTE: u8 = 1;
    const TAG_LIST: u8 = 9;
    const TAG_COMPOUND: u8 = 10;
    const TAG_END: u8 = 0;
    let write_string = |out: &mut Vec<u8>, name: &str, value: &str| {
        out.write_u8(TAG_STRING);
        out.write_u16(name.len() as u16);
        out.write_bytes(name.as_bytes());
        let value = modified_utf8(value);
        out.write_u16(u16::try_from(value.len()).expect("text component under 64 KiB"));
        out.write_bytes(&value);
    };
    let runs = styled_runs(text);
    if runs.iter().all(Run::is_plain) {
        return write_plain_nbt(out, &runs.into_iter().map(|run| run.text).collect::<String>());
    }
    out.write_u8(TAG_COMPOUND);
    write_string(out, "text", "");
    out.write_u8(TAG_LIST);
    out.write_u16(5);
    out.write_bytes(b"extra");
    out.write_u8(TAG_COMPOUND);
    out.write_bytes(&(runs.len() as i32).to_be_bytes());
    for run in &runs {
        write_string(out, "text", &run.text);
        if let Some(colour) = &run.colour {
            write_string(out, "color", colour);
        }
        for (name, on) in [("bold", run.bold), ("italic", run.italic), ("underlined", run.underlined), ("strikethrough", run.strikethrough), ("obfuscated", run.obfuscated)] {
            if on {
                out.write_u8(TAG_BYTE);
                out.write_u16(name.len() as u16);
                out.write_bytes(name.as_bytes());
                out.write_u8(1);
            }
        }
        if let Some((how, what)) = &run.click {
            let (action, with) = how.names();
            out.write_u8(TAG_COMPOUND);
            out.write_u16(11);
            out.write_bytes(b"click_event");
            write_string(out, "action", action);
            write_string(out, with, what);
            out.write_u8(TAG_END);
        }
        // What is shown when the pointer rests on it: a text of its own, written the same way.
        if let Some(hover) = &run.hover {
            out.write_u8(TAG_COMPOUND);
            out.write_u16(11);
            out.write_bytes(b"hover_event");
            write_string(out, "action", "show_text");
            let mut shown = Vec::new();
            write_styled_nbt(&mut shown, hover);
            out.write_u8(shown[0]);
            out.write_u16(5);
            out.write_bytes(b"value");
            out.write_bytes(&shown[1..]);
            out.write_u8(TAG_END);
        }
        out.write_u8(TAG_END);
    }
    out.write_u8(TAG_END);
}

fn json_escaped(out: &mut String, text: &str) {
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
}

/// Renders text with `§` codes as a JSON text component, for the places that
/// still take JSON (login disconnects, the server list).
pub fn styled_json(text: &str) -> String {
    let runs = styled_runs(text);
    if runs.iter().all(Run::is_plain) {
        return plain_json(&runs.into_iter().map(|run| run.text).collect::<String>());
    }
    let mut out = String::with_capacity(text.len() + 32 * runs.len());
    out.push_str("{\"text\":\"\",\"extra\":[");
    for (i, run) in runs.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        out.push_str("{\"text\":\"");
        json_escaped(&mut out, &run.text);
        out.push('"');
        if let Some(colour) = &run.colour {
            out.push_str(",\"color\":\"");
            out.push_str(colour);
            out.push('"');
        }
        for (name, on) in [("bold", run.bold), ("italic", run.italic), ("underlined", run.underlined), ("strikethrough", run.strikethrough), ("obfuscated", run.obfuscated)] {
            if on {
                out.push_str(&format!(",\"{name}\":true"));
            }
        }
        out.push('}');
    }
    out.push_str("]}");
    out
}

/// Renders plain text as a JSON text component, e.g. `{"text":"hi"}`.
pub fn plain_json(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 12);
    out.push_str("{\"text\":\"");
    json_escaped(&mut out, text);
    out.push_str("\"}");
    out
}

/// Java's "modified UTF-8": NUL becomes `C0 80` and supplementary characters
/// are written as two three-byte surrogates.
pub fn modified_utf8(s: &str) -> Vec<u8> {
    let mut out = Vec::with_capacity(s.len());
    for unit in s.encode_utf16() {
        match unit {
            0x0001..=0x007F => out.push(unit as u8),
            0x0000 | 0x0080..=0x07FF => {
                out.push(0xC0 | (unit >> 6) as u8);
                out.push(0x80 | (unit & 0x3F) as u8);
            }
            _ => {
                out.push(0xE0 | (unit >> 12) as u8);
                out.push(0x80 | ((unit >> 6) & 0x3F) as u8);
                out.push(0x80 | (unit & 0x3F) as u8);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    #[test]
    fn colour_codes_split_into_runs() {
        use super::colour_runs;
        assert_eq!(
            colour_runs("§6Title §7gray §rplain"),
            vec![("Title ".to_owned(), Some("gold")), ("gray ".to_owned(), Some("gray")), ("plain".to_owned(), None)]
        );
        assert_eq!(colour_runs("no codes"), vec![("no codes".to_owned(), None)]);
        assert_eq!(colour_runs("§aab§l§cde§"), vec![("ab".to_owned(), Some("green")), ("de".to_owned(), Some("red"))]);
    }

    #[test]
    fn words_shown_when_the_pointer_rests() {
        let runs = styled_runs("Plugins: §<§bWorldEdit\n§7Running§>§aWorldEdit§<§>, §cOther");
        assert_eq!(runs.len(), 4);
        assert_eq!((runs[0].text.as_str(), &runs[0].hover), ("Plugins: ", &None));
        // The box stays over what follows whatever its colour, until it is closed.
        assert_eq!((runs[1].text.as_str(), runs[1].colour.as_deref(), runs[1].hover.as_deref()), ("WorldEdit", Some("green"), Some("§bWorldEdit\n§7Running")));
        assert!(runs[2].hover.is_none() && runs[3].hover.is_none());
        // The console is shown the words alone.
        assert_eq!(strip_codes("§<a box§>§aName§<§> rest"), "Name rest");
        // Written out, the box is a text of its own under the name the game knows.
        let mut out = Vec::new();
        write_styled_nbt(&mut out, "§<§bBox§>§aName");
        let has = |needle: &[u8]| out.windows(needle.len()).any(|w| w == needle);
        assert!(has(b"hover_event") && has(b"show_text") && has(b"value") && has(b"Box"));
    }

    #[test]
    fn words_that_can_be_clicked() {
        let runs = styled_runs("See §<The site§>§[url:https://a.b/c§]§bhere§[§]§<§> or §[run:/list§]list§[§].");
        assert_eq!(runs.iter().map(|r| (r.text.as_str(), r.click.as_ref().map(|c| (c.0, c.1.as_str())))).collect::<Vec<_>>(), [
            ("See ", None),
            ("here", Some((Click::Url, "https://a.b/c"))),
            (" or ", None),
            ("list", Some((Click::Run, "/list"))),
            (".", None),
        ]);
        assert_eq!(runs[1].hover.as_deref(), Some("The site"));
        // The game drops whoever is sent another kind of address, so those do nothing.
        assert!(styled_runs("§[url:file:///etc§]x§[§]").iter().all(|r| r.click.is_none()));
        let mut out = Vec::new();
        write_styled_nbt(&mut out, "§[copy:words§]x");
        let has = |needle: &[u8]| out.windows(needle.len()).any(|w| w == needle);
        assert!(has(b"click_event") && has(b"copy_to_clipboard") && has(b"value") && has(b"words"));
    }

    #[test]
    fn styles_hex_colours_and_ampersands() {
        use super::{Run, ampersand, strip_codes, styled_json, styled_runs};
        assert_eq!(ampersand("&cRed &#FF8800orange &lbold R&D salt & pepper &zno"), "§cRed §#FF8800orange §lbold R§D salt & pepper &zno");
        assert_eq!(ampersand("ends with &"), "ends with &");
        let runs = styled_runs("§#FF8800§lHi§r there\n§cbye");
        assert_eq!(runs[0], Run { text: "Hi".into(), colour: Some("#ff8800".into()), bold: true, ..Run::default() });
        assert_eq!(runs[1], Run { text: " there\n".into(), ..Run::default() });
        assert_eq!(runs[2].colour.as_deref(), Some("red"));
        // A colour clears bold, as in the game.
        assert!(!styled_runs("§lA§cB")[1].bold);
        assert_eq!(strip_codes("§#00ff00§lHi §rthere"), "Hi there");
        assert_eq!(styled_json("plain \"text\""), r#"{"text":"plain \"text\""}"#);
        assert_eq!(styled_json("§cDown\n§#00ff00§oback soon"), r##"{"text":"","extra":[{"text":"Down\n","color":"red"},{"text":"back soon","color":"#00ff00","italic":true}]}"##);
        let mut nbt = Vec::new();
        super::write_styled_nbt(&mut nbt, "§#00ff00§lHi");
        assert!(nbt.windows(7).any(|w| w == b"#00ff00") && nbt.windows(4).any(|w| w == b"bold"));
        let mut plain = Vec::new();
        super::write_styled_nbt(&mut plain, "no codes");
        assert_eq!(plain[0], 8, "plain text stays a bare string tag");
    }

    #[test]
    fn styled_text_is_a_compound_with_extra_pieces() {
        let mut out = Vec::new();
        super::write_styled_nbt(&mut out, "§aHi§cYo");
        // compound, "text": "", list "extra" of two compounds, end.
        assert_eq!(out[0], 10);
        assert!(out.windows(5).any(|w| w == b"extra"));
        assert!(out.windows(5).any(|w| w == b"green") && out.windows(3).any(|w| w == b"red"));
        assert_eq!(*out.last().unwrap(), 0);
    }

    use super::*;

    #[test]
    fn ascii_string_tag() {
        let mut out = Vec::new();
        write_plain_nbt(&mut out, "hi");
        assert_eq!(out, [8, 0, 2, b'h', b'i']);
    }

    #[test]
    fn coloured_component_is_a_compound() {
        let mut out = Vec::new();
        write_component_nbt(&mut out, "hi", Some("red"));
        assert_eq!(
            out,
            [
                10, // compound
                8, 0, 4, b't', b'e', b'x', b't', 0, 2, b'h', b'i', // text: "hi"
                8, 0, 5, b'c', b'o', b'l', b'o', b'r', 0, 3, b'r', b'e', b'd', // color: "red"
                0, // end
            ]
        );
        let mut plain = Vec::new();
        write_component_nbt(&mut plain, "hi", None);
        assert_eq!(plain, [8, 0, 2, b'h', b'i']);
        // Codes inside coloured text: it starts in that colour and "reset" comes back to it.
        let (mut coded, mut same) = (Vec::new(), Vec::new());
        write_component_nbt(&mut coded, "a §#ff8800b§r c", Some("yellow"));
        write_styled_nbt(&mut same, "§ea §#ff8800b§e c");
        assert_eq!(coded, same);
    }

    #[test]
    fn modified_utf8_edge_cases() {
        assert_eq!(modified_utf8("\0"), [0xC0, 0x80]);
        assert_eq!(modified_utf8("é"), [0xC3, 0xA9]);
        // U+1F600 is the surrogate pair D83D DE00, three bytes each.
        assert_eq!(modified_utf8("😀"), [0xED, 0xA0, 0xBD, 0xED, 0xB8, 0x80]);
    }

    #[test]
    fn json_is_escaped() {
        assert_eq!(plain_json("a \"b\"\n"), r#"{"text":"a \"b\"\n"}"#);
    }
}
