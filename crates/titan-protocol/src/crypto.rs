//! The stream cipher used once a connection is encrypted: AES-128 in CFB8
//! mode, with a key and an IV for each direction (from the key exchange).

use aes::Aes128;
use cfb8::{Decryptor, Encryptor};
use cipher::generic_array::GenericArray;
use cipher::{BlockDecryptMut, BlockEncryptMut, KeyIvInit};

/// Encrypts the bytes the server sends.
pub struct Encrypt(Encryptor<Aes128>);

/// Decrypts the bytes the client sends.
pub struct Decrypt(Decryptor<Aes128>);

/// Builds the two directions' ciphers from the stream keys and IVs.
pub fn ciphers(encrypt_key: &[u8; 16], encrypt_iv: &[u8; 16], decrypt_key: &[u8; 16], decrypt_iv: &[u8; 16]) -> (Encrypt, Decrypt) {
    (
        Encrypt(Encryptor::<Aes128>::new(encrypt_key.into(), encrypt_iv.into())),
        Decrypt(Decryptor::<Aes128>::new(decrypt_key.into(), decrypt_iv.into())),
    )
}

impl Encrypt {
    /// Encrypts `data` in place. Successive calls continue the same stream.
    pub fn apply(&mut self, data: &mut [u8]) {
        for byte in data {
            let mut block = GenericArray::from([*byte]);
            self.0.encrypt_block_mut(&mut block);
            *byte = block[0];
        }
    }
}

impl Decrypt {
    /// Decrypts `data` in place. Successive calls continue the same stream.
    pub fn apply(&mut self, data: &mut [u8]) {
        for byte in data {
            let mut block = GenericArray::from([*byte]);
            self.0.decrypt_block_mut(&mut block);
            *byte = block[0];
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_across_calls_of_any_size() {
        let secret = [7u8; 16];
        let (mut enc, _) = ciphers(&secret, &secret, &secret, &secret);
        let (_, mut dec) = ciphers(&secret, &secret, &secret, &secret);
        let plain: Vec<u8> = (0..=255u8).cycle().take(1000).collect();
        let mut wire = plain.clone();
        let (a, b) = wire.split_at_mut(333);
        enc.apply(a);
        enc.apply(b);
        assert_ne!(wire, plain);
        let (a, b) = wire.split_at_mut(1);
        dec.apply(a);
        dec.apply(b);
        assert_eq!(wire, plain);
    }

    #[test]
    fn matches_javas_aes_cfb8_with_the_key_as_iv() {
        // Produced by the JDK's own "AES/CFB8/NoPadding" with key = IV = sixteen 0x07 bytes.
        let expected: [u8; 23] = [
            0x96, 0x48, 0x93, 0x12, 0x1e, 0x82, 0x42, 0x9e, 0xb5, 0x75, 0xa4, 0x77, 0x97, 0x51, 0x40, 0x5b, 0xe4, 0xa1, 0xb2,
            0x91, 0xec, 0x51, 0xb7,
        ];
        let (mut enc, _) = ciphers(&[7; 16], &[7; 16], &[7; 16], &[7; 16]);
        let mut data = *b"Minecraft: Java Edition";
        enc.apply(&mut data);
        assert_eq!(data, expected);
    }
}
