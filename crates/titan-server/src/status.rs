//! The JSON document shown in the multiplayer server list, and the older answer to it that
//! games from before 1.7 ask for.

use serde_json::json;
use tokio::io::AsyncWriteExt;
use titan_protocol::{GAME_VERSION, PROTOCOL_VERSION};

use crate::config::Config;
use crate::live::Live;

/// The server list icon, as a data URL, made once at startup.
static ICON: std::sync::OnceLock<String> = std::sync::OnceLock::new();

const DEFAULT_ICON: &[u8] = include_bytes!("../data/icon.png");

pub(crate) fn base64(bytes: &[u8]) -> String {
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

/// The answer to a game older than 1.7 asking the server list (`LegacyQueryHandler`): its list
/// entry as a 0xFF kick packet. `old` is for a game before 1.4, which knows only the plain
/// form of that entry.
pub fn legacy_pong(live: &Live, max: usize, online: u32, old: bool) -> Vec<u8> {
    let motd = titan_protocol::text::ampersand(&live.motd()).replace("{online}", &online.to_string()).replace("{max}", &max.to_string());
    titan_protocol::legacy::pong(&motd, GAME_VERSION, online, max as u32, old)
}

/// Answers a server-list ask from a game older than 1.7, which its own protocol has and the
/// newer one does not: a first byte of `0xFE` (`LegacyQueryHandler`). True if the ask was
/// answered — such a game sees the server in its list but cannot join it.
pub async fn serve_legacy_ping(stream: &mut tokio::net::TcpStream, live: &Live, max: usize, online: u32) -> bool {
    let mut buf = [0u8; 8];
    let Ok(mut n) = stream.peek(&mut buf).await else { return false };
    if n == 0 || buf[0] != 0xFE {
        return false;
    }
    // A game from 1.4 to 1.6 says what it is with a second byte, 1; before that the ask is the
    // one byte alone. Give a second byte a moment to come before taking it for the older kind.
    for _ in 0..10 {
        if n >= 2 {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        n = stream.peek(&mut buf).await.unwrap_or(0);
    }
    let answer = legacy_pong(live, max, online, n < 2 || buf[1] != 0x01);
    let _ = stream.write_all(&answer).await;
    let _ = stream.shutdown().await;
    true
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
pub fn status_json(config: &Config, live: &Live, max: usize, online: u32, sample: &[(String, uuid::Uuid)]) -> String {
    let icon = ICON.get_or_init(|| format!("data:image/png;base64,{}", base64(DEFAULT_ICON)));
    // The message may have colours (hex ones too), a second line, and the player counts.
    let motd = titan_protocol::text::ampersand(&live.motd()).replace("{online}", &online.to_string()).replace("{max}", &max.to_string());
    let description: serde_json::Value = serde_json::from_str(&titan_protocol::text::styled_json(&motd)).unwrap_or_else(|_| json!({ "text": motd }));
    let mut status = json!({
        "favicon": icon,
        "version": { "name": GAME_VERSION, "protocol": PROTOCOL_VERSION },
        "players": { "max": max, "online": online, "sample": sample.iter().filter(|_| !live.hide_online_players()).map(|(name, id)| json!({ "name": name, "id": id.to_string() })).collect::<Vec<_>>() },
        "description": description,
        "enforcesSecureChat": config.needs_signatures(),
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
        let v: serde_json::Value = serde_json::from_str(&status_json(&Config::default(), &Live::of(&Config::default()), 20, 1, &[("Amy".to_owned(), id)])).unwrap();
        assert_eq!(v["players"]["sample"][0]["name"], "Amy");
        assert_eq!(v["players"]["sample"][0]["id"], id.to_string());
    }

    #[test]
    fn the_message_can_have_colours_lines_and_counts() {
        let config = Config { motd: "&#ff8800&lTitan\n&7{online}/{max} playing".into(), max_players: 20, ..Config::default() };
        let v: serde_json::Value = serde_json::from_str(&status_json(&config, &Live::of(&config), config.max_players as usize, 3, &[])).unwrap();
        assert_eq!(v["description"]["extra"], json!([{ "text": "Titan\n", "color": "#ff8800", "bold": true }, { "text": "3/20 playing", "color": "gray" }]));
    }

    #[test]
    fn contains_expected_fields() {
        let config = Config { motd: "Hi \"there\"".into(), ..Config::default() };
        let v: serde_json::Value = serde_json::from_str(&status_json(&config, &Live::of(&config), config.max_players as usize, 3, &[])).unwrap();
        assert_eq!(v["version"]["protocol"], PROTOCOL_VERSION);
        assert_eq!(v["players"]["online"], 3);
        assert_eq!(v["players"]["max"], 20);
        assert_eq!(v["description"]["text"], "Hi \"there\"");
        assert!(v["favicon"].as_str().unwrap().starts_with("data:image/png;base64,iVBORw0KGgo"));
    }

    #[test]
    fn an_old_game_sees_the_message_and_the_counts() {
        let config = Config { motd: "&7Hi\n&a{online}/{max}".into(), max_players: 20, ..Config::default() };
        let packet = legacy_pong(&Live::of(&config), config.max_players as usize, 3, false);
        assert_eq!(packet[0], 0xFF);
        assert_eq!(usize::from(u16::from_be_bytes([packet[1], packet[2]])), packet[3..].len() / 2, "the short counts code units");
        let units: Vec<u16> = packet[3..].chunks(2).map(|c| u16::from_be_bytes([c[0], c[1]])).collect();
        let wanted = format!("§1\u{0}{}\u{0}{}\u{0}§7Hi §a3/20\u{0}3\u{0}20", titan_protocol::legacy::LEGACY_PROTOCOL, GAME_VERSION);
        assert_eq!(String::from_utf16(&units).unwrap(), wanted);
        // A game before 1.4 knows only the plain form, which has one line.
        let old: Vec<u16> = legacy_pong(&Live::of(&config), config.max_players as usize, 3, true)[3..].chunks(2).map(|c| u16::from_be_bytes([c[0], c[1]])).collect();
        assert_eq!(String::from_utf16(&old).unwrap(), "§7Hi §a3/20§3§20");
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
