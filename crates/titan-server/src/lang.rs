//! Player-facing text, loaded from `lang.toml` so operators can translate or reword it.
//!
//! The file holds `key = "text"` lines; `{name}` style placeholders are filled in
//! by the server. Missing keys fall back to the built-in English text, so an old
//! file never breaks a newer server.

use std::collections::HashMap;
use std::path::Path;
use std::sync::OnceLock;

/// The built-in English text, also what a fresh `lang.toml` is written from.
pub const DEFAULT: &str = include_str!("../lang.toml");

static ACTIVE: OnceLock<HashMap<String, String>> = OnceLock::new();

/// Reads the file. The `&` codes people write colours with become the `§`
/// codes the server uses; only the file's own text is read that way, never
/// the names and messages later put into it.
fn parse(text: &str) -> Result<HashMap<String, String>, toml::de::Error> {
    let map: HashMap<String, String> = toml::from_str(text)?;
    Ok(map.into_iter().map(|(key, value)| (key, titan_protocol::text::ampersand(&value))).collect())
}

fn defaults() -> &'static HashMap<String, String> {
    static BUILT_IN: OnceLock<HashMap<String, String>> = OnceLock::new();
    BUILT_IN.get_or_init(|| parse(DEFAULT).expect("built-in lang.toml is valid"))
}

/// Loads `path`, writing the default file first when it does not exist.
pub fn load_or_create(path: &Path) -> Result<(), String> {
    if !path.exists() {
        std::fs::write(path, DEFAULT).map_err(|e| format!("could not write {}: {e}", path.display()))?;
    }
    let text = std::fs::read_to_string(path).map_err(|e| format!("could not read {}: {e}", path.display()))?;
    let map = parse(&text).map_err(|e| format!("{} is not valid: {e}", path.display()))?;
    let _ = ACTIVE.set(map);
    Ok(())
}

/// The text for `key`, or the key itself when nothing defines it.
pub fn tr(key: &str) -> String {
    ACTIVE.get().and_then(|m| m.get(key)).or_else(|| defaults().get(key)).cloned().unwrap_or_else(|| key.to_owned())
}

/// Like [`tr`], replacing each `{name}` with its value.
pub fn tr_with(key: &str, values: &[(&str, &str)]) -> String {
    let mut text = tr(key);
    for (name, value) in values {
        text = text.replace(&format!("{{{name}}}"), value);
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colour_codes_are_read_from_the_file_but_not_from_what_is_filled_in() {
        let map = parse("kick_spam = \"&c&lKicked\\n&#ff8800for spamming, {name}\"").unwrap();
        assert_eq!(map["kick_spam"], "§c§lKicked\n§#ff8800for spamming, {name}");
        // A player called "&cRed" stays as typed: only the file's own text has codes.
        assert_eq!(map["kick_spam"].replace("{name}", "&cRed"), "§c§lKicked\n§#ff8800for spamming, &cRed");
    }

    #[test]
    fn built_in_file_parses_and_fills_in_values() {
        assert!(defaults().len() >= 10);
        assert_eq!(tr_with("player_joined", &[("name", "Zed")]), "Zed joined the game");
        assert_eq!(tr("no_such_key"), "no_such_key");
    }

    #[test]
    fn a_fresh_file_is_written_and_reloads() {
        let dir = std::env::temp_dir().join(format!("titan-lang-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("lang.toml");
        load_or_create(&path).unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), DEFAULT);
        let _ = std::fs::remove_dir_all(dir);
    }
}
