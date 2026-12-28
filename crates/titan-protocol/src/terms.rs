//! What a server's own side of a connection and the side that faces the player tell each other
//! when they are two: the packets go between them plain, and it is the outer side that
//! compresses and encrypts, from the moment the inner one says so.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard};

use tokio::sync::Notify;

use crate::crypto::{Decrypt, Encrypt};

#[derive(Default)]
struct Said {
    decrypt: Option<Decrypt>,
    encrypt: Option<Encrypt>,
    expect_compressed: Option<i32>,
    compress: Option<i32>,
}

#[derive(Default)]
pub struct Terms {
    said: Mutex<Said>,
    /// The inner side waits for a packet. (The outer one takes none from the player before that:
    /// it could not know yet whether that one is compressed or encrypted.)
    wants: AtomicBool,
    asked: Notify,
    /// The player's game keeps to another version, so compression is not agreed on.
    pub plain: AtomicBool,
}

impl Terms {
    fn said(&self) -> MutexGuard<'_, Said> {
        self.said.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub(crate) fn decrypt(&self, cipher: Decrypt) {
        self.said().decrypt = Some(cipher);
    }

    pub(crate) fn encrypt(&self, cipher: Encrypt) {
        self.said().encrypt = Some(cipher);
    }

    pub(crate) fn expect_compressed(&self, threshold: i32) {
        self.said().expect_compressed = Some(threshold);
    }

    pub(crate) fn compress(&self, threshold: i32) {
        self.said().compress = Some(threshold);
    }

    pub(crate) fn want(&self) {
        self.wants.store(true, Ordering::Release);
        self.asked.notify_one();
    }

    /// Waits until the inner side wants a packet.
    pub async fn wanted(&self) {
        while !self.wants.load(Ordering::Acquire) {
            self.asked.notified().await;
        }
    }

    /// The inner side is given a packet.
    pub fn given(&self) {
        self.wants.store(false, Ordering::Release);
    }

    /// Does what the inner side has said about what the player sends.
    pub fn settle_reader<R: tokio::io::AsyncRead + Unpin>(&self, reader: &mut crate::FrameReader<R>) {
        let mut said = self.said();
        if let Some(cipher) = said.decrypt.take() {
            reader.enable_encryption(cipher);
        }
        if let Some(threshold) = said.expect_compressed.take() {
            reader.enable_compression(threshold);
        }
    }

    /// Does what the inner side has said about what the player is sent.
    pub fn settle_writer<W>(&self, writer: &mut crate::FrameWriter<W>) {
        let mut said = self.said();
        if let Some(cipher) = said.encrypt.take() {
            writer.enable_encryption(cipher);
        }
        if let Some(threshold) = said.compress.take() {
            writer.enable(threshold);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use tokio::io::AsyncWriteExt;

    use super::Terms;
    use crate::{FrameReader, FrameWriter};

    /// What the inner side agrees on is done by the outer one: from then on its packets are
    /// encrypted and compressed for the player, and plain between the two.
    #[tokio::test]
    async fn the_outer_side_does_what_the_inner_one_agrees_on() {
        let key = [9u8; 16];
        let terms = Arc::new(Terms::default());
        let (near, far) = tokio::io::duplex(64 * 1024);
        let mut inner_writer = FrameWriter::facing(near, terms.clone());
        let (to, from) = tokio::io::duplex(64 * 1024);
        let mut outer = FrameWriter::new(to);
        let mut player = FrameReader::new(from);
        let mut pipe = FrameReader::new(far);
        for agreed in [false, true] {
            if agreed {
                let (encrypt, decrypt) = crate::crypto::ciphers(&key, &key, &key, &key);
                inner_writer.enable_encryption(encrypt);
                inner_writer.enable(64);
                player.enable_encryption(decrypt);
                player.enable_compression(64);
            }
            crate::write_packet(&mut inner_writer, 5, &[3; 500]).await.unwrap();
            inner_writer.flush().await.unwrap();
            let plain = pipe.next_packet().await.unwrap();
            assert_eq!((plain.id, plain.body.len()), (5, 500), "plain between the two");
            terms.settle_writer(&mut outer);
            crate::write_packet(&mut outer, plain.id, &plain.body).await.unwrap();
            outer.flush().await.unwrap();
            let got = player.next_packet().await.unwrap();
            assert_eq!((got.id, &got.body[..]), (5, &[3u8; 500][..]));
        }
    }

    #[tokio::test]
    async fn nothing_is_taken_from_the_player_before_it_is_wanted() {
        let terms = Arc::new(Terms::default());
        let (_near, far) = tokio::io::duplex(1024);
        let mut inner = FrameReader::facing(far, terms.clone());
        assert!(!inner.stays_plain());
        tokio::select! {
            biased;
            () = terms.wanted() => panic!("not yet"),
            () = std::future::ready(()) => {}
        }
        tokio::select! {
            biased;
            _ = inner.next_packet() => panic!("there is none"),
            () = terms.wanted() => {}
        }
        terms.given();
        terms.plain.store(true, std::sync::atomic::Ordering::Relaxed);
        assert!(inner.stays_plain());
    }
}
