//! Login helpers: name validation and offline UUIDs.

use md5::{Digest, Md5};
use uuid::Uuid;

/// Vanilla accepts 1-16 printable ASCII characters without spaces.
pub fn is_valid_name(name: &str) -> bool {
    (1..=16).contains(&name.len()) && name.bytes().all(|b| (33..=126).contains(&b))
}

/// The UUID vanilla assigns to a player on an offline-mode server:
/// a version-3 style UUID over the MD5 of `OfflinePlayer:<name>`.
pub fn offline_uuid(name: &str) -> Uuid {
    let hash: [u8; 16] = Md5::digest(format!("OfflinePlayer:{name}")).into();
    uuid::Builder::from_md5_bytes(hash).into_uuid()
}

/// A player whose identity is settled: by the session server, or by the
/// version translator on a connection it opened itself.
pub struct Verified {
    pub uuid: uuid::Uuid,
    pub name: String,
    pub properties: Vec<titan_protocol::packets::login::Property>,
}

/// Who a BungeeCord-style proxy says a player is, from the address its handshake carries:
/// the host, the player's own address, their id (without hyphens) and their profile's
/// properties (the skin), each after a NUL. `None` if it carries no such thing.
pub fn bungee(address: &str, name: &str) -> Option<(std::net::IpAddr, Verified)> {
    let mut parts = address.split('\0').skip(1);
    let ip = parts.next()?.parse().ok()?;
    let uuid = uuid::Uuid::parse_str(parts.next()?).ok()?;
    let properties = parts.next().and_then(|json| serde_json::from_str::<serde_json::Value>(json).ok());
    let properties = properties.as_ref().and_then(|p| p.as_array()).into_iter().flatten().filter_map(|p| {
        Some(titan_protocol::packets::login::Property { name: p["name"].as_str()?.to_owned(), value: p["value"].as_str()?.to_owned(), signature: p["signature"].as_str().map(str::to_owned) })
    });
    Some((ip, Verified { uuid, name: name.to_owned(), properties: properties.collect() }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bungeecord_proxy_says_who_the_player_is() {
        let address = "play.example.com\x00203.0.113.7\x00069a79f444e94726a5befca90e38aaf5\x00[{\"name\":\"textures\",\"value\":\"abc\",\"signature\":\"sig\"}]";
        let (ip, who) = bungee(address, "Notch").unwrap();
        assert_eq!(ip.to_string(), "203.0.113.7");
        assert_eq!((who.uuid.to_string().as_str(), who.name.as_str()), ("069a79f4-44e9-4726-a5be-fca90e38aaf5", "Notch"));
        assert_eq!((who.properties.len(), who.properties[0].name.as_str(), who.properties[0].signature.as_deref()), (1, "textures", Some("sig")));
        // No skin sent along is fine; a plain address is nobody's word at all.
        assert_eq!(bungee("host\x0010.0.0.1\x00069a79f444e94726a5befca90e38aaf5", "Notch").unwrap().1.properties.len(), 0);
        assert!(bungee("play.example.com", "Notch").is_none());
        assert!(bungee("host\x00not-an-address\x00069a79f444e94726a5befca90e38aaf5", "Notch").is_none());
    }

    #[test]
    fn offline_uuid_matches_vanilla() {
        assert_eq!(
            offline_uuid("Notch").to_string(),
            "b50ad385-829d-3141-a216-7e7d7539ba7f"
        );
    }

    #[test]
    fn name_validation() {
        assert!(is_valid_name("Steve_01"));
        assert!(!is_valid_name(""));
        assert!(!is_valid_name("has space"));
        assert!(!is_valid_name("waytoolongplayername"));
        assert!(!is_valid_name("ünï"));
    }
}
