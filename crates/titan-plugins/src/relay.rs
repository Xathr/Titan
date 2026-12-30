//! Messages between plugins on the proxy and plugins on the servers behind it.
//!
//! They travel on a player's connection, as plugin messages do, on a channel
//! of their own. A player's game could send on any channel it likes, so each
//! is signed with the forwarding secret the proxy and its servers share: one
//! that is not is thrown away, and without a secret there are none.

use hmac::{Hmac, Mac};
use sha2::Sha256;

/// The channel they travel on.
pub const CHANNEL: &str = "titan:plugins";
/// The most one may carry, so that it fits the game's own limit with room for the rest.
pub const MOST: usize = 30_000;

/// Which way a message goes. It is signed too, so one cannot be sent back as if it were an answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Way {
    ToServer = 1,
    ToProxy = 2,
}

fn sum(secret: &[u8], way: Way, body: &[u8]) -> Hmac<Sha256> {
    let mut mac = Hmac::<Sha256>::new_from_slice(secret).expect("any key length works");
    mac.update(b"titan:plugins\0");
    mac.update(&[way as u8]);
    mac.update(body);
    mac
}

/// A message ready to send; `None` without a secret or if it is too long.
pub fn seal(secret: &[u8], way: Way, channel: &str, data: &[u8]) -> Option<Vec<u8>> {
    let length = u16::try_from(channel.len()).ok()?;
    if secret.is_empty() || channel.is_empty() || channel.len() + data.len() > MOST {
        return None;
    }
    let mut body = length.to_be_bytes().to_vec();
    body.extend_from_slice(channel.as_bytes());
    body.extend_from_slice(data);
    let mut out = sum(secret, way, &body).finalize().into_bytes().to_vec();
    out.extend_from_slice(&body);
    Some(out)
}

/// The channel and data of a message, if it was signed with the secret and goes this way.
pub fn open<'a>(secret: &[u8], way: Way, sealed: &'a [u8]) -> Option<(&'a str, &'a [u8])> {
    if secret.is_empty() {
        return None;
    }
    let (signature, body) = sealed.split_at_checked(32)?;
    sum(secret, way, body).verify_slice(signature).ok()?;
    let (length, rest) = body.split_first_chunk::<2>()?;
    let (channel, data) = rest.split_at_checked(usize::from(u16::from_be_bytes(*length)))?;
    Some((std::str::from_utf8(channel).ok()?, data))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_message_signed_for_this_way_is_opened() {
        let sealed = seal(b"secret", Way::ToServer, "punishments:mute", b"Amy\0").unwrap();
        assert_eq!(open(b"secret", Way::ToServer, &sealed), Some(("punishments:mute", &b"Amy\0"[..])));
        assert_eq!(open(b"secret", Way::ToProxy, &sealed), None);
        assert_eq!(open(b"other", Way::ToServer, &sealed), None);
        assert_eq!(open(b"", Way::ToServer, &sealed), None);
        for i in 0..sealed.len() {
            let mut changed = sealed.clone();
            changed[i] ^= 1;
            assert_eq!(open(b"secret", Way::ToServer, &changed), None);
            assert_eq!(open(b"secret", Way::ToServer, &sealed[..i]), None);
        }
        assert_eq!(seal(b"", Way::ToServer, "a", b""), None);
        assert_eq!(seal(b"s", Way::ToServer, "a", &[0; MOST]), None);
    }
}
