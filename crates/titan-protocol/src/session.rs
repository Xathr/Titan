//! The key exchange of an encrypted login (new in 26.4).
//!
//! Both sides make an X25519 key pair and swap the public halves. From the
//! shared secret, a salt and the two names, HKDF-SHA256 gives the two stream
//! keys, a key that vouches for the connection to Mojang and a key that proves
//! neither side was tampered with. The server is side A and the player side B.

use hkdf::Hkdf;
use hmac::{Hmac, Mac};
use sha2::Sha256;
use x25519_dalek::{PublicKey, StaticSecret};

type HmacSha256 = Hmac<Sha256>;

/// Fixed bytes mixed into every key (three numbers, big-endian).
const SALT: [i64; 3] = [3_195_254_534_265_565_831, 8_302_438_179_253_405_948, 6_794_457_759_077_931_664];
/// What an X25519 public key looks like in X.509 form before its 32 bytes.
const X509_PREFIX: [u8; 12] = [0x30, 0x2a, 0x30, 0x05, 0x06, 0x03, 0x2b, 0x65, 0x6e, 0x03, 0x21, 0x00];
const SEPARATOR: u8 = b'+';

/// A public key in the form sent over the wire.
pub fn encode_public_key(key: &[u8; 32]) -> Vec<u8> {
    let mut der = X509_PREFIX.to_vec();
    der.extend_from_slice(key);
    der
}

/// Reads a public key sent by the other side.
pub fn decode_public_key(der: &[u8]) -> Option<[u8; 32]> {
    let rest = der.strip_prefix(&X509_PREFIX)?;
    <[u8; 32]>::try_from(rest).ok()
}

/// What both sides know about the connection.
#[derive(Debug, Clone, Copy)]
pub struct Common {
    pub protocol: i32,
    pub salt: i64,
    pub authentication_requested: bool,
}

/// One side of the exchange.
pub struct Exchange {
    secret: StaticSecret,
    public: [u8; 32],
    name: String,
    is_server: bool,
    common: Common,
}

/// The keys both sides derive.
pub struct Keys {
    pub a_to_b: [u8; 16],
    pub b_to_a: [u8; 16],
    auth_key: [u8; 32],
    integrity_key: [u8; 32],
    common: Common,
    a: (String, [u8; 32]),
    b: (String, [u8; 32]),
}

impl Exchange {
    /// Starts an exchange with a fresh key pair from `secret_bytes`.
    pub fn new(secret_bytes: [u8; 32], name: &str, is_server: bool, common: Common) -> Self {
        let secret = StaticSecret::from(secret_bytes);
        let public = PublicKey::from(&secret).to_bytes();
        Self { secret, public, name: name.to_owned(), is_server, common }
    }

    pub fn public_key(&self) -> [u8; 32] {
        self.public
    }

    /// The keys, given the other side's public key and name.
    pub fn derive(&self, peer_public: &[u8; 32], peer_name: &str) -> Keys {
        let shared = self.secret.diffie_hellman(&PublicKey::from(*peer_public));
        let own = (self.name.clone(), self.public);
        let peer = (peer_name.to_owned(), *peer_public);
        let (a, b) = if self.is_server { (own, peer) } else { (peer, own) };
        let connection = format!("a={};b={};protocol={}", a.0, b.0, self.common.protocol);
        let authentication = format!("a={};b={}", a.0, b.0);
        let mut salt = self.common.salt.to_be_bytes().to_vec();
        for part in SALT {
            salt.extend_from_slice(&part.to_be_bytes());
        }
        let hkdf = Hkdf::<Sha256>::new(Some(&salt), shared.as_bytes());
        let expand = |info: String, out: &mut [u8]| hkdf.expand(info.as_bytes(), out).expect("the length is valid");
        let (mut a_to_b, mut b_to_a, mut auth_key, mut integrity_key) = ([0u8; 16], [0u8; 16], [0u8; 32], [0u8; 32]);
        expand(format!("a_to_b;{connection}"), &mut a_to_b);
        expand(format!("b_to_a;{connection}"), &mut b_to_a);
        expand(format!("authenticate;{authentication}"), &mut auth_key);
        expand(format!("verify;{authentication}"), &mut integrity_key);
        Keys { a_to_b, b_to_a, auth_key, integrity_key, common: self.common, a, b }
    }
}

impl Keys {
    fn peer_digest(mac: &mut HmacSha256, peer: &(String, [u8; 32])) {
        mac.update(peer.0.as_bytes());
        mac.update(&[SEPARATOR]);
        mac.update(&encode_public_key(&peer.1));
    }

    /// What the server tells Mojang's session server: it identifies this very
    /// connection (both public keys) without giving away the keys.
    pub fn authentication_digest(&self) -> String {
        let mut mac = HmacSha256::new_from_slice(&self.auth_key).expect("any key length works");
        mac.update(&encode_public_key(&self.a.1));
        mac.update(&[SEPARATOR]);
        mac.update(&encode_public_key(&self.b.1));
        let digest = mac.finalize().into_bytes();
        base32_hex(&digest[..25])
    }

    /// The signature the player sends to show the exchange was not tampered with.
    pub fn integrity_digest(&self) -> [u8; 32] {
        let mut mac = HmacSha256::new_from_slice(&self.integrity_key).expect("any key length works");
        mac.update(&self.common.protocol.to_be_bytes());
        mac.update(&[SEPARATOR]);
        mac.update(&self.common.salt.to_be_bytes());
        mac.update(&[SEPARATOR]);
        mac.update(&[if self.common.authentication_requested { 1 } else { 2 }]);
        mac.update(&[SEPARATOR]);
        Self::peer_digest(&mut mac, &self.a);
        mac.update(&[SEPARATOR]);
        Self::peer_digest(&mut mac, &self.b);
        mac.finalize().into_bytes().into()
    }
}

/// Base 32 with the digits 0-9 and letters A-V, and no padding (the length
/// used here is a multiple of 5 bytes).
fn base32_hex(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 32] = b"0123456789ABCDEFGHIJKLMNOPQRSTUV";
    let mut out = String::new();
    let (mut buffer, mut bits) = (0u32, 0u32);
    for &byte in bytes {
        buffer = (buffer << 8) | u32::from(byte);
        bits += 8;
        while bits >= 5 {
            out.push(ALPHABET[((buffer >> (bits - 5)) & 31) as usize] as char);
            bits -= 5;
        }
        buffer &= (1 << bits) - 1;
    }
    if bits > 0 {
        out.push(ALPHABET[((buffer << (5 - bits)) & 31) as usize] as char);
    }
    out
}

/// The two stream IVs, made the way the game does it: a `java.util.Random`
/// seeded with the hash of the integrity digest gives 16 bytes each, first
/// for server to client and then for client to server.
pub fn stream_ivs(integrity: &[u8; 32]) -> ([u8; 16], [u8; 16]) {
    let mut hash: i32 = 1;
    for &byte in integrity {
        hash = hash.wrapping_mul(31).wrapping_add(i32::from(byte as i8));
    }
    let mut seed = (i64::from(hash) ^ 0x5DEECE66D) & ((1 << 48) - 1);
    let mut next_int = || {
        seed = (seed.wrapping_mul(0x5DEECE66D).wrapping_add(0xB)) & ((1 << 48) - 1);
        (seed >> 16) as i32
    };
    let mut generate = || {
        let mut bytes = [0u8; 16];
        let mut i = 0;
        while i < 16 {
            let mut value = next_int();
            for _ in 0..4 {
                bytes[i] = value as u8;
                i += 1;
                value >>= 8;
            }
        }
        bytes
    };
    let server_to_client = generate();
    let client_to_server = generate();
    (server_to_client, client_to_server)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bytes<const N: usize>(hex: &str) -> [u8; N] {
        let mut out = [0u8; N];
        for (i, b) in out.iter_mut().enumerate() {
            *b = u8::from_str_radix(&hex[2 * i..2 * i + 2], 16).unwrap();
        }
        out
    }

    /// Produced by the game's own `SessionKeyExchange` (26.4).
    #[test]
    fn matches_the_game() {
        let common = Common { protocol: 778, salt: 4_242_424_242, authentication_requested: true };
        let server = Exchange::new(bytes("3341364643f912989c6035dd55f6c03c5f51dd2e316cb3cf3f638bbfc88b2ec7"), "server", true, common);
        let client = Exchange::new(bytes("8ceee9bfbc987c57a9cf8f7b638c742c37ee87a20c115a1a11210c26c1758b8f"), "Xathr", false, common);
        assert_eq!(server.public_key(), bytes::<32>("afb63d9d5ecf8b3768449cb768ca9e729b52734ae777cb4b0680086b7c90de31"));
        assert_eq!(encode_public_key(&server.public_key()), bytes::<44>("302a300506032b656e032100afb63d9d5ecf8b3768449cb768ca9e729b52734ae777cb4b0680086b7c90de31"));
        assert_eq!(client.public_key(), bytes::<32>("67a9b2acfea0902e15066ac6fe2372d05a95facbea791a1c01f47119eac09100"));
        let keys = server.derive(&client.public_key(), "Xathr");
        assert_eq!(keys.a_to_b, bytes::<16>("40a2feaf8a6ab1f82431a3d4c4b87862"));
        assert_eq!(keys.b_to_a, bytes::<16>("ed17ce72de16b724eecd17855c973118"));
        assert_eq!(keys.auth_key, bytes::<32>("fcee627f5386535276c05c24eb906c5bd03ff4da57604148ed96ab67562d6ca3"));
        assert_eq!(keys.integrity_key, bytes::<32>("036fca9626a8429e22b34c6bba7ec54f2f77f0e97411d07ea39502c7ed0787b2"));
        assert_eq!(keys.authentication_digest(), "UKJPCPG1FUC8P2T1QR6J8P8C9UOFCLA0K1DKQ2FS");
        let integrity = keys.integrity_digest();
        assert_eq!(integrity, bytes::<32>("d9a99050192a1e755a5d33417d6e46e1f68a423dcf73e6feddb618673d3ca557"));
        assert_eq!(client.derive(&server.public_key(), "server").integrity_digest(), integrity);
        let (to_client, to_server) = stream_ivs(&integrity);
        assert_eq!(to_client, bytes::<16>("c6b5ec84c9197992b1d66124affdf88c"));
        assert_eq!(to_server, bytes::<16>("3135fe268158fa3c64452c794b6d6244"));
    }

    #[test]
    fn public_keys_round_trip() {
        let key = [9u8; 32];
        assert_eq!(decode_public_key(&encode_public_key(&key)), Some(key));
        assert_eq!(decode_public_key(&[0u8; 44]), None);
        assert_eq!(decode_public_key(&encode_public_key(&key)[..40]), None);
    }
}
