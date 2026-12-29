//! Online mode: proving that a player owns the account they claim.
//!
//! The client and server swap X25519 keys and derive the stream keys and a
//! digest that identifies the connection (see `titan_protocol::session`).
//! The server asks Mojang's session server whether that client has just
//! "joined" under that name with that digest. If it has, the reply names the
//! account and carries its skin.

use std::time::Duration;

use titan_protocol::packets::login::Property;
use uuid::Uuid;

/// A verified player.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Profile {
    pub uuid: Uuid,
    pub name: String,
    pub properties: Vec<Property>,
}

#[derive(Debug, thiserror::Error)]
pub enum AuthError {
    /// Mojang does not know this player as having joined.
    #[error("the session server does not vouch for this player")]
    NotVerified,
    #[error("the session server could not be reached: {0}")]
    Unavailable(String),
    #[error("the session server's reply was not understood: {0}")]
    BadReply(String),
}

pub struct Authenticator {
    session_url: String,
    agent: ureq::Agent,
}

impl Authenticator {
    pub fn new(session_url: &str) -> Result<Self, String> {
        let agent = ureq::AgentBuilder::new().timeout(Duration::from_secs(10)).build();
        Ok(Self { session_url: session_url.trim_end_matches('/').to_owned(), agent })
    }

    /// The account of this name, if there is one, with its skin. (Waits for the answer.)
    pub fn by_name(&self, name: &str) -> Option<Profile> {
        // A session server of one's own keeps the names beside it, by the usual layout.
        let at = match self.session_url.strip_suffix("/sessionserver") {
            Some(root) => format!("{root}/api/users/profiles/minecraft"),
            None => "https://api.minecraftservices.com/minecraft/profile/lookup/name".to_owned(),
        };
        let reply = self.agent.get(&format!("{at}/{}", url_encode(name))).call().ok().filter(|r| r.status() == 200)?;
        self.by_id(parse_profile(&reply.into_string().ok()?).ok()?.uuid)
    }

    /// The account of this id, if there is one, with its skin. (Waits for the answer.)
    pub fn by_id(&self, id: Uuid) -> Option<Profile> {
        let url = format!("{}/session/minecraft/profile/{}?unsigned=false", self.session_url, id.simple());
        let reply = self.agent.get(&url).call().ok().filter(|r| r.status() == 200)?;
        parse_profile(&reply.into_string().ok()?).ok()
    }

    /// Asks the session server whether `name` has joined with this `hash` (and `from` that address, if given).
    pub async fn verify(&self, name: &str, hash: &str, from: Option<std::net::IpAddr>) -> Result<Profile, AuthError> {
        // A valid player name can still hold `&`, `=` and other URL punctuation
        // (printable ASCII is all the check allows), so encode both values: a raw
        // `name&serverId=` would let the name rewrite the query.
        let mut url = format!("{}/session/minecraft/hasJoined?username={}&serverId={}", self.session_url, url_encode(name), url_encode(hash));
        if let Some(from) = from {
            url.push_str(&format!("&ip={}", url_encode(&from.to_canonical().to_string())));
        }
        let agent = self.agent.clone();
        let reply = tokio::task::spawn_blocking(move || agent.get(&url).call().map_err(Box::new))
            .await
            .map_err(|e| AuthError::Unavailable(e.to_string()))?;
        match reply {
            Ok(response) if response.status() == 200 => {
                let body = response.into_string().map_err(|e| AuthError::BadReply(e.to_string()))?;
                parse_profile(&body)
            }
            Ok(_) => Err(AuthError::NotVerified),
            Err(e) => match *e {
                ureq::Error::Status(204 | 403, _) => Err(AuthError::NotVerified),
                other => Err(AuthError::Unavailable(other.to_string())),
            },
        }
    }
}

fn url_encode(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(b as char),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

/// Reads the session server's reply.
pub fn parse_profile(json: &str) -> Result<Profile, AuthError> {
    let bad = |what: &str| AuthError::BadReply(what.to_owned());
    let value: serde_json::Value = serde_json::from_str(json).map_err(|e| AuthError::BadReply(e.to_string()))?;
    let uuid = value["id"].as_str().and_then(|id| Uuid::parse_str(id).ok()).ok_or_else(|| bad("no id"))?;
    let name = value["name"].as_str().ok_or_else(|| bad("no name"))?.to_owned();
    let mut properties = Vec::new();
    for p in value["properties"].as_array().into_iter().flatten() {
        properties.push(Property {
            name: p["name"].as_str().ok_or_else(|| bad("property without a name"))?.to_owned(),
            value: p["value"].as_str().ok_or_else(|| bad("property without a value"))?.to_owned(),
            signature: p["signature"].as_str().map(str::to_owned),
        });
    }
    Ok(Profile { uuid, name, properties })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn query_values_are_encoded_so_a_name_cannot_rewrite_the_url() {
        assert_eq!(url_encode("Steve_01"), "Steve_01");
        assert_eq!(url_encode("a&serverId=fake"), "a%26serverId%3Dfake");
        assert_eq!(url_encode("x y%z"), "x%20y%25z");
    }

    #[test]
    fn reads_a_profile_with_skin_properties() {
        let json = r#"{"id":"069a79f444e94726a5befca90e38aaf5","name":"Notch","properties":[{"name":"textures","value":"abc","signature":"sig"},{"name":"extra","value":"x"}]}"#;
        let p = parse_profile(json).unwrap();
        assert_eq!(p.name, "Notch");
        assert_eq!(p.uuid.to_string(), "069a79f4-44e9-4726-a5be-fca90e38aaf5");
        assert_eq!(p.properties[0].signature.as_deref(), Some("sig"));
        assert_eq!(p.properties[1].signature, None);
        assert!(parse_profile("{}").is_err() && parse_profile("nonsense").is_err());
    }
}
