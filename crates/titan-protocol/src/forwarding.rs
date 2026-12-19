//! Player forwarding between a proxy and the servers behind it.
//!
//! A proxy logs the player in itself, so the server behind it never sees the
//! player's real account or address. With "modern" forwarding (the scheme
//! Velocity introduced, which Paper and its forks understand) the server asks
//! for them during login on the `velocity:player_info` channel, and the proxy
//! answers with the details signed with a secret both sides share. A server
//! that checks the signature knows the login came through its proxy.

use hmac::{Hmac, Mac};
use sha2::Sha256;
use uuid::Uuid;

use crate::packets::login::{Property, write_properties};
use crate::reader::Reader;
use crate::writer::WriteExt;

/// The login plugin channel the details are asked for on.
pub const CHANNEL: &str = "velocity:player_info";
/// The plain layout: address, UUID, name and properties.
pub const VERSION_DEFAULT: u8 = 1;
/// The same layout, as servers for 1.19.3 and later ask for it (no chat key).
pub const VERSION_LAZY_SESSION: u8 = 4;

/// What a proxy vouches for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Forwarded {
    /// The player's own address, as text.
    pub address: String,
    pub uuid: Uuid,
    pub name: String,
    pub properties: Vec<Property>,
}

fn sign(secret: &[u8], data: &[u8]) -> [u8; 32] {
    let mut mac = Hmac::<Sha256>::new_from_slice(secret).expect("any key length works");
    mac.update(data);
    mac.finalize().into_bytes().into()
}

/// The data of the proxy's answer. `requested` is what the server sent with
/// its question: nothing, or the newest layout it understands.
pub fn answer(secret: &[u8], requested: &[u8], player: &Forwarded) -> Vec<u8> {
    let version = if requested.first().is_some_and(|&v| v >= VERSION_LAZY_SESSION) { VERSION_LAZY_SESSION } else { VERSION_DEFAULT };
    let mut body = Vec::with_capacity(96 + player.properties.iter().map(|p| p.value.len() + p.signature.as_ref().map_or(0, String::len) + 16).sum::<usize>());
    body.write_varint(i32::from(version));
    body.write_string(&player.address);
    body.write_uuid(player.uuid);
    body.write_string(&player.name);
    write_properties(&mut body, &player.properties);
    let mut out = Vec::with_capacity(32 + body.len());
    out.extend_from_slice(&sign(secret, &body));
    out.extend_from_slice(&body);
    out
}

/// Checks a proxy's answer against the shared secret and reads it. `None` if
/// the signature is wrong or the data is not understood.
pub fn verify(secret: &[u8], data: &[u8]) -> Option<Forwarded> {
    if data.len() < 33 {
        return None;
    }
    let (signature, body) = data.split_at(32);
    let expected = sign(secret, body);
    // Compared without stopping at the first difference.
    if signature.iter().zip(&expected).fold(0u8, |acc, (a, b)| acc | (a ^ b)) != 0 {
        return None;
    }
    let mut r = Reader::new(body);
    let version = r.read_varint().ok()?;
    if version != i32::from(VERSION_DEFAULT) && version != i32::from(VERSION_LAZY_SESSION) {
        return None;
    }
    let address = r.read_string(255).ok()?;
    let uuid = r.read_uuid().ok()?;
    let name = r.read_string(16).ok()?;
    let count = usize::try_from(r.read_varint().ok()?).ok().filter(|&n| n <= 16)?;
    let mut properties = Vec::with_capacity(count);
    for _ in 0..count {
        let name = r.read_string(64).ok()?;
        let value = r.read_string(32767).ok()?;
        let signature = if r.read_bool().ok()? { Some(r.read_string(1024).ok()?) } else { None };
        properties.push(Property { name, value, signature });
    }
    Some(Forwarded { address, uuid, name, properties })
}

/// The server address of a handshake with the player's details packed into
/// it, the older (BungeeCord) way: host, address, UUID and properties with a
/// NUL between them. Nothing is signed, so a server taking this must only be
/// reachable from its proxy. `token` adds a BungeeGuard token to the
/// properties, which servers running BungeeGuard check.
pub fn legacy_host(host: &str, player: &Forwarded, token: Option<&str>) -> String {
    fn escaped(out: &mut String, text: &str) {
        for c in text.chars() {
            match c {
                '"' => out.push_str("\\\""),
                '\\' => out.push_str("\\\\"),
                c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
                c => out.push(c),
            }
        }
    }
    let mut out = String::with_capacity(host.len() + 96);
    out.push_str(host);
    out.push('\0');
    out.push_str(&player.address);
    out.push('\0');
    out.push_str(&player.uuid.simple().to_string());
    out.push_str("\0[");
    let mut first = true;
    let mut entry = |out: &mut String, name: &str, value: &str, signature: Option<&str>| {
        if !std::mem::take(&mut first) {
            out.push(',');
        }
        out.push_str("{\"name\":\"");
        escaped(out, name);
        out.push_str("\",\"value\":\"");
        escaped(out, value);
        out.push('"');
        if let Some(signature) = signature {
            out.push_str(",\"signature\":\"");
            escaped(out, signature);
            out.push('"');
        }
        out.push('}');
    };
    for p in &player.properties {
        entry(&mut out, &p.name, &p.value, p.signature.as_deref());
    }
    if let Some(token) = token {
        entry(&mut out, "bungeeguard-token", token, Some(""));
    }
    out.push(']');
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn player() -> Forwarded {
        Forwarded {
            address: "203.0.113.7".to_owned(),
            uuid: Uuid::from_u128(0x069a79f444e94726a5befca90e38aaf5),
            name: "Notch".to_owned(),
            properties: vec![Property { name: "textures".to_owned(), value: "abc".to_owned(), signature: Some("sig".to_owned()) }],
        }
    }

    #[test]
    fn a_signed_answer_is_read_back_and_a_forged_one_is_not() {
        let data = answer(b"secret", &[], &player());
        assert_eq!(data[32], VERSION_DEFAULT);
        assert_eq!(verify(b"secret", &data), Some(player()));
        assert_eq!(verify(b"other", &data), None, "the wrong secret");
        let mut forged = data.clone();
        *forged.last_mut().unwrap() ^= 1;
        assert_eq!(verify(b"secret", &forged), None, "changed after signing");
        assert_eq!(verify(b"secret", &data[..20]), None);
        // A server for 1.19.3 or later asks for the newer layout and gets it.
        let data = answer(b"secret", &[4], &player());
        assert_eq!(data[32], VERSION_LAZY_SESSION);
        assert_eq!(verify(b"secret", &data), Some(player()));
    }

    #[test]
    fn the_signature_is_hmac_sha256_of_the_details() {
        // RFC 4231, test case 2, to be sure it is the standard HMAC.
        let mac = sign(b"Jefe", b"what do ya want for nothing?");
        assert_eq!(mac[..4], [0x5b, 0xdc, 0xc1, 0x46]);
    }

    #[test]
    fn the_older_way_packs_the_details_into_the_host() {
        let host = legacy_host("play.example.com", &player(), None);
        assert_eq!(host, "play.example.com\x00203.0.113.7\x00069a79f444e94726a5befca90e38aaf5\x00[{\"name\":\"textures\",\"value\":\"abc\",\"signature\":\"sig\"}]");
        let guarded = legacy_host("h", &Forwarded { properties: Vec::new(), ..player() }, Some("tok"));
        assert!(guarded.ends_with("\0[{\"name\":\"bungeeguard-token\",\"value\":\"tok\",\"signature\":\"\"}]"));
    }
}
