//! Online mode: proving that a player owns the account they claim.
//!
//! The client and server agree on an AES key using the server's RSA key, then
//! the server asks Mojang's session server whether that client has just
//! "joined" under that name with a hash of the shared secret. If it has, the
//! reply names the account and carries its skin.

use std::time::Duration;

use rand_core::OsRng;
use rsa::pkcs8::EncodePublicKey;
use rsa::{Pkcs1v15Encrypt, RsaPrivateKey, RsaPublicKey};
use sha1::{Digest, Sha1};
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
    key: RsaPrivateKey,
    public_der: Vec<u8>,
    session_url: String,
    agent: ureq::Agent,
}

impl Authenticator {
    /// Makes the server's key pair (1024-bit RSA, as vanilla does).
    pub fn new(session_url: &str) -> Result<Self, String> {
        let key = RsaPrivateKey::new(&mut OsRng, 1024).map_err(|e| e.to_string())?;
        let public_der = RsaPublicKey::from(&key).to_public_key_der().map_err(|e| e.to_string())?.as_bytes().to_vec();
        let agent = ureq::AgentBuilder::new().timeout(Duration::from_secs(10)).build();
        Ok(Self { key, public_der, session_url: session_url.trim_end_matches('/').to_owned(), agent })
    }

    /// The public key in the form the client expects.
    pub fn public_der(&self) -> &[u8] {
        &self.public_der
    }

    /// Decrypts something the client encrypted with our public key.
    pub fn decrypt(&self, data: &[u8]) -> Option<Vec<u8>> {
        self.key.decrypt(Pkcs1v15Encrypt, data).ok()
    }

    /// Asks the session server whether `name` has joined with this `hash`.
    pub async fn verify(&self, name: &str, hash: &str) -> Result<Profile, AuthError> {
        let url = format!("{}/session/minecraft/hasJoined?username={name}&serverId={hash}", self.session_url);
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

/// Minecraft's odd "hex digest": SHA-1 read as a signed number, so a leading
/// bit set gives a minus sign and the digits are not zero-padded.
pub fn server_hash(server_id: &str, secret: &[u8], public_der: &[u8]) -> String {
    let mut sha = Sha1::new();
    sha.update(server_id.as_bytes());
    sha.update(secret);
    sha.update(public_der);
    signed_hex(sha.finalize().into())
}

fn signed_hex(mut digest: [u8; 20]) -> String {
    let negative = digest[0] & 0x80 != 0;
    if negative {
        // Two's complement: invert, then add one.
        let mut carry = true;
        for byte in digest.iter_mut().rev() {
            *byte = !*byte;
            if carry {
                let (sum, overflow) = byte.overflowing_add(1);
                *byte = sum;
                carry = overflow;
            }
        }
    }
    let hex: String = digest.iter().map(|b| format!("{b:02x}")).collect();
    let trimmed = hex.trim_start_matches('0');
    format!("{}{}", if negative { "-" } else { "" }, if trimmed.is_empty() { "0" } else { trimmed })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sha1_hex(text: &str) -> String {
        signed_hex(Sha1::digest(text.as_bytes()).into())
    }

    #[test]
    fn matches_the_published_examples() {
        // From the protocol documentation.
        assert_eq!(sha1_hex("Notch"), "4ed1f46bbe04bc756bcb17c0c7ce3e4632f06a48");
        assert_eq!(sha1_hex("jeb_"), "-7c9d5b0044c130109a5d7b5fb5c317c02b4e28c1");
        assert_eq!(sha1_hex("simon"), "88e16a1019277b15d58faf0541e11910eb756f6");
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
