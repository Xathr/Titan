//! The JSON document shown in the multiplayer server list.

use serde_json::json;
use titan_protocol::{GAME_VERSION, PROTOCOL_VERSION};

use crate::config::Config;

/// The server list icon, as a data URL, made once at startup.
static ICON: std::sync::OnceLock<String> = std::sync::OnceLock::new();

const DEFAULT_ICON: &[u8] = include_bytes!("../data/icon.png");

fn base64(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let n = (u32::from(chunk[0]) << 16) | (u32::from(*chunk.get(1).unwrap_or(&0)) << 8) | u32::from(*chunk.get(2).unwrap_or(&0));
        out.push(TABLE[(n >> 18) as usize & 63] as char);
        out.push(TABLE[(n >> 12) as usize & 63] as char);
        out.push(if chunk.len() > 1 { TABLE[(n >> 6) as usize & 63] as char } else { '=' });
        out.push(if chunk.len() > 2 { TABLE[n as usize & 63] as char } else { '=' });
    }
    out
}

/// A PNG that is exactly 64 by 64 pixels (what the game's server list shows).
fn is_64_square_png(bytes: &[u8]) -> bool {
    bytes.len() > 24 && bytes.starts_with(b"\x89PNG\r\n\x1a\n") && bytes[16..20] == 64u32.to_be_bytes() && bytes[20..24] == 64u32.to_be_bytes()
}

/// Picks the icon: `server-icon.png` next to the server if it is a 64 by 64
/// PNG (as in the vanilla server), otherwise Titan's logo.
pub fn load_icon() {
    let custom = std::fs::read("server-icon.png").ok().filter(|b| is_64_square_png(b));
    let bytes = custom.as_deref().unwrap_or(DEFAULT_ICON);
    let _ = ICON.set(format!("data:image/png;base64,{}", base64(bytes)));
}

/// The icon as a PNG: `server-icon.png` next to the server if it fits, otherwise Titan's logo.
pub fn icon_png() -> Vec<u8> {
    std::fs::read("server-icon.png").ok().filter(|b| is_64_square_png(b)).unwrap_or_else(|| DEFAULT_ICON.to_vec())
}

/// `sample` is a few of those online, by name and id, for the list shown on hovering over the count.
pub fn status_json(config: &Config, online: u32, sample: &[(String, uuid::Uuid)]) -> String {
    let icon = ICON.get_or_init(|| format!("data:image/png;base64,{}", base64(DEFAULT_ICON)));
    // The message may have colours (hex ones too), a second line, and the player counts.
    let motd = titan_protocol::text::ampersand(&config.motd).replace("{online}", &online.to_string()).replace("{max}", &config.max_players.to_string());
    let description: serde_json::Value = serde_json::from_str(&titan_protocol::text::styled_json(&motd)).unwrap_or_else(|_| json!({ "text": motd }));
    let mut status = json!({
        "favicon": icon,
        "version": { "name": GAME_VERSION, "protocol": PROTOCOL_VERSION },
        "players": { "max": config.max_players, "online": online, "sample": sample.iter().map(|(name, id)| json!({ "name": name, "id": id.to_string() })).collect::<Vec<_>>() },
        "description": description,
        "enforcesSecureChat": false,
    });
    if !config.status_contact_details.is_empty() {
        status["contact"] = json!(config.status_contact_details);
    }
    status.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn some_of_those_online_are_named() {
        let id = uuid::Uuid::from_u128(7);
        let v: serde_json::Value = serde_json::from_str(&status_json(&Config::default(), 1, &[("Amy".to_owned(), id)])).unwrap();
        assert_eq!(v["players"]["sample"][0]["name"], "Amy");
        assert_eq!(v["players"]["sample"][0]["id"], id.to_string());
    }

    #[test]
    fn the_message_can_have_colours_lines_and_counts() {
        let config = Config { motd: "&#ff8800&lTitan\n&7{online}/{max} playing".into(), max_players: 20, ..Config::default() };
        let v: serde_json::Value = serde_json::from_str(&status_json(&config, 3, &[])).unwrap();
        assert_eq!(v["description"]["extra"], json!([{ "text": "Titan\n", "color": "#ff8800", "bold": true }, { "text": "3/20 playing", "color": "gray" }]));
    }

    #[test]
    fn contains_expected_fields() {
        let config = Config { motd: "Hi \"there\"".into(), ..Config::default() };
        let v: serde_json::Value = serde_json::from_str(&status_json(&config, 3, &[])).unwrap();
        assert_eq!(v["version"]["protocol"], PROTOCOL_VERSION);
        assert_eq!(v["players"]["online"], 3);
        assert_eq!(v["players"]["max"], 20);
        assert_eq!(v["description"]["text"], "Hi \"there\"");
        assert!(v["favicon"].as_str().unwrap().starts_with("data:image/png;base64,iVBORw0KGgo"));
    }

    #[test]
    fn base64_matches_the_standard_alphabet() {
        assert_eq!(base64(b""), "");
        assert_eq!(base64(b"f"), "Zg==");
        assert_eq!(base64(b"fo"), "Zm8=");
        assert_eq!(base64(b"foo"), "Zm9v");
        assert_eq!(base64(b"foobar"), "Zm9vYmFy");
        assert!(is_64_square_png(DEFAULT_ICON));
    }
}
