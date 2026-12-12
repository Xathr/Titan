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

/// Appends a text component with an optional colour as a network NBT compound.
///
/// Colours are the vanilla names (`"yellow"`, `"gray"`, ...). Without a colour
/// this is the same compact String tag as [`write_plain_nbt`].
pub fn write_component_nbt(out: &mut Vec<u8>, text: &str, color: Option<&str>) {
    let Some(color) = color else {
        return write_plain_nbt(out, text);
    };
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

/// Splits text with `§` colour codes into runs of one colour each. `§r`
/// goes back to no colour; other format codes are dropped.
pub fn colour_runs(text: &str) -> Vec<(String, Option<&'static str>)> {
    let mut runs: Vec<(String, Option<&'static str>)> = Vec::new();
    let mut colour = None;
    let mut current = String::new();
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        if c != '§' {
            current.push(c);
            continue;
        }
        let Some(code) = chars.next() else { break };
        if !current.is_empty() {
            runs.push((std::mem::take(&mut current), colour));
        }
        match legacy_colour(code) {
            Some(name) => colour = Some(name),
            None if code.eq_ignore_ascii_case(&'r') => colour = None,
            None => {}
        }
    }
    if !current.is_empty() {
        runs.push((current, colour));
    }
    runs
}

/// Appends a component made of several coloured pieces, from text with `§`
/// colour codes, as a network NBT compound with an `extra` list.
pub fn write_styled_nbt(out: &mut Vec<u8>, text: &str) {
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
    let runs = colour_runs(text);
    out.write_u8(TAG_COMPOUND);
    write_string(out, "text", "");
    out.write_u8(TAG_LIST);
    out.write_u16(5);
    out.write_bytes(b"extra");
    out.write_u8(TAG_COMPOUND);
    out.write_bytes(&(runs.len() as i32).to_be_bytes());
    for (piece, colour) in &runs {
        write_string(out, "text", piece);
        if let Some(colour) = colour {
            write_string(out, "color", colour);
        }
        out.write_u8(TAG_END);
    }
    out.write_u8(TAG_END);
}

/// Renders plain text as a JSON text component, e.g. `{"text":"hi"}`.
pub fn plain_json(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 12);
    out.push_str("{\"text\":\"");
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
    out.push_str("\"}");
    out
}

/// Java's "modified UTF-8": NUL becomes `C0 80` and supplementary characters
/// are written as two three-byte surrogates.
fn modified_utf8(s: &str) -> Vec<u8> {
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
