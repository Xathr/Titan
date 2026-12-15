//! The login encryption 26.4 clients use: an X25519 key exchange instead of RSA, with separate
//! keys and starting values for each direction and a signature that proves both sides saw the
//! same exchange.

use hmac::{Hmac, Mac};
use sha2::Sha256;
use x25519_dalek::{x25519, X25519_BASEPOINT_BYTES};

type HmacSha256 = Hmac<Sha256>;

/// What the server calls itself in the exchange.
pub const SERVER_NAME: &str = "server";

const SALT: [i64; 3] = [3_195_254_534_265_565_831, 8_302_438_179_253_405_948, 6_794_457_759_077_931_664];
const SEPARATOR: u8 = b'+';
const AUTH_DIGEST_LENGTH: usize = 25;
const X509_PREFIX: [u8; 12] = [0x30, 0x2a, 0x30, 0x05, 0x06, 0x03, 0x2b, 0x65, 0x6e, 0x03, 0x21, 0x00];
const X509_LENGTH: usize = X509_PREFIX.len() + 32;

/// A key as the client sends it: 44 bytes, an X25519 key behind a fixed header.
fn encode_x509(key: &[u8; 32]) -> [u8; X509_LENGTH] {
    let mut out = [0; X509_LENGTH];
    out[..X509_PREFIX.len()].copy_from_slice(&X509_PREFIX);
    out[X509_PREFIX.len()..].copy_from_slice(key);
    out
}

fn decode_x509(encoded: &[u8]) -> Option<[u8; 32]> {
    encoded.strip_prefix(X509_PREFIX.as_slice())?.try_into().ok()
}

fn hmac(key: &[u8], parts: &[&[u8]]) -> [u8; 32] {
    let mut mac = <HmacSha256 as Mac>::new_from_slice(key).expect("hmac takes any key length");
    for part in parts {
        mac.update(part);
    }
    mac.finalize().into_bytes().into()
}

/// HKDF-SHA256 (RFC 5869) for up to 32 bytes of output, which is all this needs.
fn hkdf(salt: &[u8], secret: &[u8], info: &[u8], out: &mut [u8]) {
    let prk = hmac(salt, &[secret]);
    let block = hmac(&prk, &[info, &[1]]);
    out.copy_from_slice(&block[..out.len()]);
}

/// The server's half of one exchange.
pub struct Exchange {
    pub protocol: i32,
    pub salt: i64,
    pub authenticate: bool,
    private: [u8; 32],
    public: [u8; X509_LENGTH],
}

/// Both directions' AES key and starting value.
pub struct StreamKeys {
    pub inbound_key: [u8; 16],
    pub inbound_iv: [u8; 16],
    pub outbound_key: [u8; 16],
    pub outbound_iv: [u8; 16],
}

/// What a finished exchange gives: the stream keys, and the digest Mojang's session check is made with.
pub struct Outcome {
    pub keys: StreamKeys,
    pub digest: String,
}

impl Exchange {
    pub fn new(protocol: i32, authenticate: bool) -> Self {
        let private: [u8; 32] = crate::platform::random_bytes(32).try_into().expect("32 random bytes");
        let salt = i64::from_be_bytes(crate::platform::random_bytes(8).try_into().expect("8 random bytes"));
        Self::from_parts(private, protocol, salt, authenticate)
    }

    fn from_parts(private: [u8; 32], protocol: i32, salt: i64, authenticate: bool) -> Self {
        Self { protocol, salt, authenticate, private, public: encode_x509(&x25519(private, X25519_BASEPOINT_BYTES)) }
    }

    /// The server's key, as sent in the encryption request.
    pub fn public_key(&self) -> &[u8] {
        &self.public
    }

    /// Checks the client's answer (its key and a signature over the exchange) and derives the keys.
    pub fn finish(&self, client_key: &[u8], signature: &[u8], client_name: &str) -> Result<Outcome, String> {
        let point = decode_x509(client_key).ok_or("bad client key")?;
        let shared = x25519(self.private, point);
        if shared == [0; 32] {
            return Err("bad client key".into());
        }
        let mut salt = Vec::with_capacity(32);
        salt.extend_from_slice(&self.salt.to_be_bytes());
        for part in SALT {
            salt.extend_from_slice(&part.to_be_bytes());
        }
        let auth_params = format!("a={SERVER_NAME};b={client_name}");
        let connection_params = format!("{auth_params};protocol={}", self.protocol);
        let derive = |label: &str, params: &str, out: &mut [u8]| hkdf(&salt, &shared, format!("{label};{params}").as_bytes(), out);
        let (mut a_to_b, mut b_to_a, mut authenticate, mut verify) = ([0u8; 16], [0u8; 16], [0u8; 32], [0u8; 32]);
        derive("a_to_b", &connection_params, &mut a_to_b);
        derive("b_to_a", &connection_params, &mut b_to_a);
        derive("authenticate", &auth_params, &mut authenticate);
        derive("verify", &auth_params, &mut verify);

        let client_key = encode_x509(&point);
        let expected = hmac(
            &verify,
            &[
                &self.protocol.to_be_bytes(),
                &[SEPARATOR],
                &self.salt.to_be_bytes(),
                &[SEPARATOR],
                &[if self.authenticate { 1 } else { 2 }],
                &[SEPARATOR],
                SERVER_NAME.as_bytes(),
                &[SEPARATOR],
                &self.public,
                &[SEPARATOR],
                client_name.as_bytes(),
                &[SEPARATOR],
                &client_key,
            ],
        );
        // Compared without stopping at the first difference.
        let same = signature.len() == expected.len() && signature.iter().zip(&expected).fold(0u8, |acc, (a, b)| acc | (a ^ b)) == 0;
        if !same {
            return Err("signature mismatch".into());
        }
        let digest = base32hex(&hmac(&authenticate, &[&self.public, &[SEPARATOR], &client_key])[..AUTH_DIGEST_LENGTH]);

        // The starting values come from a Java-style random generator seeded by the signature.
        let seed = signature.iter().fold(1i32, |hash, &byte| hash.wrapping_mul(31).wrapping_add(i32::from(byte as i8)));
        let mut random = JavaRandom::new(i64::from(seed) as u64);
        let to_client = random.iv();
        let to_server = random.iv();
        Ok(Outcome { keys: StreamKeys { inbound_key: b_to_a, inbound_iv: to_server, outbound_key: a_to_b, outbound_iv: to_client }, digest })
    }
}

/// `java.util.Random`'s generator, for the starting values.
struct JavaRandom(u64);

impl JavaRandom {
    fn new(seed: u64) -> Self {
        Self((seed ^ 0x5_DEEC_E66D) & 0xFFFF_FFFF_FFFF)
    }
    fn next_i32(&mut self) -> i32 {
        self.0 = self.0.wrapping_mul(0x5_DEEC_E66D).wrapping_add(11) & 0xFFFF_FFFF_FFFF;
        (self.0 >> 16) as i32
    }
    fn iv(&mut self) -> [u8; 16] {
        let mut iv = [0; 16];
        for chunk in iv.chunks_mut(4) {
            let value = self.next_i32();
            for (i, byte) in chunk.iter_mut().enumerate() {
                *byte = (value >> (8 * i)) as u8;
            }
        }
        iv
    }
}

/// Base32 with the extended hex alphabet and no padding.
fn base32hex(data: &[u8]) -> String {
    const ALPHABET: &[u8; 32] = b"0123456789ABCDEFGHIJKLMNOPQRSTUV";
    let mut out = String::with_capacity((data.len() * 8).div_ceil(5));
    let (mut buffer, mut bits) = (0u32, 0);
    for &byte in data {
        buffer = (buffer << 8) | u32::from(byte);
        bits += 8;
        while bits >= 5 {
            bits -= 5;
            out.push(ALPHABET[((buffer >> bits) & 31) as usize] as char);
        }
    }
    if bits > 0 {
        out.push(ALPHABET[((buffer << (5 - bits)) & 31) as usize] as char);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scalar(start: u8) -> [u8; 32] {
        std::array::from_fn(|i| start.wrapping_add(7 * i as u8))
    }

    /// The values a 26.4 server and client produce for the same exchange.
    #[test]
    fn matches_vanilla_key_exchange() {
        let server = Exchange::from_parts(scalar(1), 1_073_742_172, -1_234_567_890_123_456_789, true);
        assert_eq!(hex::encode(server.public_key()), "302a300506032b656e032100c8feca81be196cdf2cadeabf13c4903d7632dce4955aa68b6e5d9adef54e2616");
        let client_key = encode_x509(&x25519(scalar(100), X25519_BASEPOINT_BYTES));
        assert_eq!(hex::encode(client_key), "302a300506032b656e032100a2ce93c64b85e78a62d23d888e41770269b04dc5565edd1db54030ae3781ef6e");
        let signature = hex::decode("82ea16ffafb1811ca20f4b538fb4ed09e5ecd670eaccbf41f3b7eb474e229804").unwrap();
        let outcome = server.finish(&client_key, &signature, "Notch").unwrap();
        assert_eq!(outcome.digest, "TF46N7AVRJ5PNOUJONAKO5PN3BP7JGB3UTQMBK7S");
        assert_eq!(hex::encode(outcome.keys.outbound_key), "2d1ba8e8b5360180709f60ba95ccf2ef");
        assert_eq!(hex::encode(outcome.keys.inbound_key), "6287334e78899d73f835d1c415e7d96d");
        assert_eq!(hex::encode(outcome.keys.outbound_iv), "fdd517036241fcab3999c85e81ece9ab");
        assert_eq!(hex::encode(outcome.keys.inbound_iv), "5f804ddd27d3711f2c67bae3439469e8");
        assert!(server.finish(&client_key, &[0; 32], "Notch").is_err());
    }

    #[test]
    fn refuses_malformed_and_small_order_keys() {
        let server = Exchange::new(1, false);
        assert!(server.finish(&[0; 44], &[0; 32], "a").is_err());
        assert!(server.finish(&encode_x509(&[0; 32]), &[0; 32], "a").is_err());
    }

    #[test]
    fn random_matches_java() {
        // java.util.Random(0).nextInt()
        let mut random = JavaRandom::new(0);
        assert_eq!([random.next_i32(), random.next_i32()], [-1_155_484_576, -723_955_400]);
    }

    #[test]
    fn base32hex_has_no_padding() {
        assert_eq!(base32hex(b"f"), "CO");
        assert_eq!(base32hex(b"foobar"), "CPNMUOJ1E8");
    }
}
