//! The JSON document shown in the multiplayer server list.

use serde_json::json;
use titan_protocol::{GAME_VERSION, PROTOCOL_VERSION};

use crate::config::Config;

pub fn status_json(config: &Config, online: u32) -> String {
    json!({
        "version": { "name": GAME_VERSION, "protocol": PROTOCOL_VERSION },
        "players": { "max": config.max_players, "online": online },
        "description": { "text": config.motd },
        "enforcesSecureChat": false,
    })
    .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn contains_expected_fields() {
        let config = Config { motd: "Hi \"there\"".into(), ..Config::default() };
        let v: serde_json::Value = serde_json::from_str(&status_json(&config, 3)).unwrap();
        assert_eq!(v["version"]["protocol"], PROTOCOL_VERSION);
        assert_eq!(v["players"]["online"], 3);
        assert_eq!(v["players"]["max"], 20);
        assert_eq!(v["description"]["text"], "Hi \"there\"");
    }
}
