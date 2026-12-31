//! Text sent to players, in the form their version reads.
//!
//! From 1.20.3 text components travel as NBT; 1.20.2 still takes JSON in a
//! string. Login disconnects are JSON in every version.

use serde_json::Value;
use titan_protocol::WriteExt;
use titan_protocol::text::{styled_json, write_styled_nbt};

/// The first version whose text components are NBT.
const NBT_SINCE: i32 = 765;

/// Text with `§` colour codes as a component for a client on `protocol`.
pub fn component(protocol: i32, text: &str) -> Vec<u8> {
    let mut out = Vec::with_capacity(text.len() + 24);
    if protocol >= NBT_SINCE {
        write_styled_nbt(&mut out, text);
    } else {
        out.write_string(&styled_json(text));
    }
    out
}

/// A JSON component (as a server's login disconnect carries) as a component
/// for a client on `protocol`.
pub fn component_from_json(protocol: i32, json: &str) -> Vec<u8> {
    let mut out = Vec::with_capacity(json.len() + 8);
    if protocol < NBT_SINCE {
        out.write_string(json);
        return out;
    }
    match serde_json::from_str::<Value>(json) {
        Ok(value) => {
            let value = normal(value);
            out.push(tag_of(&value));
            write_payload(&mut out, &value);
        }
        Err(_) => write_styled_nbt(&mut out, json),
    }
    out
}

/// A component in JSON may be a bare array, which stands for its first entry
/// with the rest appended; NBT has no such short form. `extra` is a list of
/// components too, each of which has to be a compound once written as NBT.
fn normal(value: Value) -> Value {
    match value {
        Value::Array(mut items) if !items.is_empty() => {
            let first = items.remove(0);
            let mut first = match normal(first) {
                Value::Object(map) => map,
                other => serde_json::Map::from_iter([("text".to_owned(), other)]),
            };
            if !items.is_empty() {
                first.insert("extra".to_owned(), Value::Array(items.into_iter().map(extra_part).collect()));
            }
            Value::Object(first)
        }
        Value::Array(_) | Value::Null => Value::String(String::new()),
        Value::Object(mut map) => {
            if let Some(extra) = map.remove("extra") {
                let items = match extra {
                    Value::Array(items) => items,
                    other => vec![other],
                };
                map.insert("extra".to_owned(), Value::Array(items.into_iter().map(extra_part).collect()));
            }
            Value::Object(map)
        }
        other => other,
    }
}

/// One entry of `extra`: in NBT every component is a compound, even when in JSON
/// it was written as a plain string.
fn extra_part(value: Value) -> Value {
    match normal(value) {
        Value::Object(map) => Value::Object(map),
        other => Value::Object(serde_json::Map::from_iter([("text".to_owned(), other)])),
    }
}

/// Whether a JSON whole number needs NBT's 64-bit tag rather than 32-bit.
fn big_int(number: &serde_json::Number) -> bool {
    !number.is_f64() && number.as_i64().is_none_or(|n| n < i32::MIN as i64 || n > i32::MAX as i64)
}

fn i64_of(number: &serde_json::Number) -> i64 {
    number.as_i64().or_else(|| number.as_u64().map(|n| n as i64)).unwrap_or(0)
}

fn tag_of(value: &Value) -> u8 {
    match value {
        Value::Bool(_) => 1,
        Value::Number(n) if n.is_f64() => 6,
        Value::Number(n) if big_int(n) => 4,
        Value::Number(_) => 3,
        Value::String(_) => 8,
        Value::Array(_) => 9,
        Value::Object(_) => 10,
        Value::Null => 8,
    }
}

fn write_nbt_string(out: &mut Vec<u8>, text: &str) {
    // Modified UTF-8 differs from UTF-8 only for NUL and characters beyond the
    // basic plane; those are replaced rather than sent wrongly.
    let safe: String;
    let text = if text.chars().any(|c| c == '\0' || c as u32 > 0xFFFF) {
        safe = text.chars().map(|c| if c == '\0' || c as u32 > 0xFFFF { '?' } else { c }).collect();
        &safe
    } else {
        text
    };
    let bytes = &text.as_bytes()[..text.len().min(65535)];
    out.write_u16(bytes.len() as u16);
    out.write_bytes(bytes);
}

fn write_payload(out: &mut Vec<u8>, value: &Value) {
    match value {
        Value::Bool(b) => out.push(u8::from(*b)),
        Value::Number(n) if n.is_f64() => out.write_f64(n.as_f64().unwrap_or(0.0)),
        Value::Number(n) if big_int(n) => out.write_i64(i64_of(n)),
        Value::Number(n) => out.write_i32(n.as_i64().unwrap_or(0) as i32),
        Value::String(s) => write_nbt_string(out, s),
        Value::Null => write_nbt_string(out, ""),
        Value::Array(items) => {
            // A list holds one kind of tag: anything that is not a compound is wrapped in one.
            let all_same = items.first().map(tag_of).filter(|t| items.iter().all(|i| tag_of(i) == *t));
            match all_same {
                Some(tag) => {
                    out.push(tag);
                    out.write_i32(items.len() as i32);
                    // What is in a list has neither name nor tag of its own: the list said it once.
                    for i in items {
                        write_payload(out, i);
                    }
                }
                None if items.is_empty() => {
                    out.push(0);
                    out.write_i32(0);
                }
                None => {
                    out.push(10);
                    out.write_i32(items.len() as i32);
                    for item in items {
                        match item {
                            Value::Object(_) => write_payload(out, item),
                            other => {
                                out.push(tag_of(other));
                                write_nbt_string(out, "text");
                                write_payload(out, other);
                                out.push(0);
                            }
                        }
                    }
                }
            }
        }
        Value::Object(map) => {
            for (key, v) in map {
                out.push(tag_of(v));
                write_nbt_string(out, key);
                write_payload(out, v);
            }
            out.push(0);
        }
    }
}

/// The readable text of a JSON component, for the console.
pub fn plain_of_json(json: &str) -> String {
    fn walk(value: &Value, out: &mut String) {
        match value {
            Value::String(s) => out.push_str(s),
            Value::Array(items) => items.iter().for_each(|i| walk(i, out)),
            Value::Object(map) => {
                if let Some(Value::String(s)) = map.get("text") {
                    out.push_str(s);
                } else if let Some(Value::String(s)) = map.get("translate") {
                    out.push_str(s);
                }
                if let Some(extra) = map.get("extra") {
                    walk(extra, out);
                }
            }
            _ => {}
        }
    }
    let mut out = String::new();
    match serde_json::from_str::<Value>(json) {
        Ok(value) => walk(&value, &mut out),
        Err(_) => out.push_str(json),
    }
    out
}

/// A string as Java's `DataOutput.writeUTF` writes it (plugin messages).
pub fn write_utf(out: &mut Vec<u8>, text: &str) {
    let bytes = &text.as_bytes()[..text.len().min(65535)];
    out.write_u16(bytes.len() as u16);
    out.write_bytes(bytes);
}

/// Reads a `writeUTF` string from the front of `data`, moving past it.
pub fn read_utf(data: &mut &[u8]) -> Option<String> {
    let len = usize::from(u16::from_be_bytes([*data.first()?, *data.get(1)?]));
    let text = std::str::from_utf8(data.get(2..2 + len)?).ok()?.to_owned();
    *data = &data[2 + len..];
    Some(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_is_json_for_1_20_2_and_nbt_after() {
        let old = component(764, "hi");
        assert_eq!(&old[1..], br#"{"text":"hi"}"#);
        assert_eq!(component(765, "hi"), [8, 0, 2, b'h', b'i'], "plain text is a bare string tag");
        let new = component(765, "§#ff8800hi\n§lthere");
        assert_eq!(new[0], 10, "a compound");
        assert!(new.windows(7).any(|w| w == b"#ff8800") && new.windows(4).any(|w| w == b"bold"));
        let old = component(764, "§#ff8800hi");
        assert_eq!(&old[1..], br##"{"text":"","extra":[{"text":"hi","color":"#ff8800"}]}"##);
    }

    #[test]
    fn a_servers_json_reason_becomes_nbt() {
        let nbt = component_from_json(779, r#"{"translate":"multiplayer.disconnect.not_whitelisted","color":"red","bold":true}"#);
        let mut expected = vec![10u8];
        expected.extend([1, 0, 4]);
        expected.extend(b"bold");
        expected.push(1);
        expected.extend([8, 0, 5]);
        expected.extend(b"color");
        expected.extend([0, 3]);
        expected.extend(b"red");
        expected.extend([8, 0, 9]);
        expected.extend(b"translate");
        expected.extend([0, 38]);
        expected.extend(b"multiplayer.disconnect.not_whitelisted");
        expected.push(0);
        assert_eq!(nbt, expected);
        // A bare string stays a string tag; mixed lists are made of compounds.
        assert_eq!(component_from_json(779, "\"bye\""), [8, 0, 3, b'b', b'y', b'e']);
        let mixed = component_from_json(779, r#"{"text":"a","extra":["b",{"text":"c"}]}"#);
        assert!(mixed.windows(7).any(|w| w == [9, 0, 5, b'e', b'x', b't', b'r']));
        assert_eq!(component_from_json(764, "\"bye\"")[1..], *b"\"bye\"");
        assert_eq!(plain_of_json(r#"{"text":"You are ","extra":[{"text":"banned"}]}"#), "You are banned");
    }

    #[test]
    fn plugin_components_keep_extra_as_compounds_and_big_numbers() {
        let nbt = component_from_json(779, r#"{"text":"a","extra":["b","c"],"score":{"value":5000000000}}"#);
        // The top level is a compound with a list of two compounds in `extra`.
        let mut expected = vec![10u8];
        expected.extend([9, 0, 5]);
        expected.extend(b"extra");
        expected.extend([10, 0, 0, 0, 2]);
        expected.extend([8, 0, 4]);
        expected.extend(b"text");
        expected.extend([0, 1]);
        expected.extend(b"b");
        expected.push(0);
        expected.extend([8, 0, 4]);
        expected.extend(b"text");
        expected.extend([0, 1]);
        expected.extend(b"c");
        expected.push(0);
        expected.extend([10, 0, 5]);
        expected.extend(b"score");
        expected.extend([4, 0, 5]);
        expected.extend(b"value");
        expected.extend(5_000_000_000i64.to_be_bytes());
        expected.push(0);
        expected.extend([8, 0, 4]);
        expected.extend(b"text");
        expected.extend([0, 1]);
        expected.extend(b"a");
        expected.push(0);
        assert_eq!(nbt, expected);
    }

    /// Reads a component back as a game does. All of it has to be used.
    fn read_back(protocol: i32, json: &str) -> titan_multiversion::proto::nbt::Tag {
        use titan_multiversion::proto::{buf::Reader, nbt};
        let bytes = component_from_json(protocol, json);
        let mut r = Reader::new(&bytes);
        let tag = nbt::read(&mut r).expect("a game can read it");
        assert!(r.remaining().is_empty(), "nothing is left over: {json}");
        tag
    }

    #[test]
    fn a_reason_in_several_parts_can_be_read() {
        // As Titan and most plugins turn a player away: colours, styles and several lines.
        let tag = read_back(779, &styled_json("§c§lYou are banned\n§7for §ogriefing"));
        let parts = tag.get("extra").and_then(|t| t.as_list()).unwrap();
        assert_eq!(parts[0].get("text").and_then(|t| t.as_str()), Some("You are banned\n"));
        assert_eq!(parts[0].get("color").and_then(|t| t.as_str()), Some("red"));
        assert!(parts.len() > 2);
        // Parts within parts, lists of both kinds of things, and a bare array.
        for json in [
            r#"{"text":"a","extra":["b",{"text":"c","extra":[{"text":"d","bold":true},"e"]}]}"#,
            r#"{"translate":"x","with":["Amy",{"text":"b","italic":true},3]}"#,
            r#"{"translate":"x","with":[{"text":"b"},{"text":"c"}]}"#,
            r#"[{"text":"a"},"b",{"text":"c","hover_event":{"action":"show_text","value":[{"text":"d"},"e"]}}]"#,
            r#"{"text":"a","extra":[]}"#,
        ] {
            read_back(779, json);
        }
    }

    #[test]
    fn java_strings_round_trip() {
        let mut out = Vec::new();
        write_utf(&mut out, "Connect");
        write_utf(&mut out, "lobby");
        let mut data = out.as_slice();
        assert_eq!(read_utf(&mut data).as_deref(), Some("Connect"));
        assert_eq!(read_utf(&mut data).as_deref(), Some("lobby"));
        assert_eq!(read_utf(&mut data), None);
    }
}
