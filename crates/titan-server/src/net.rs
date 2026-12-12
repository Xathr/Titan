//! Small networking helpers.

use std::io::{self, IoSlice};

use tokio::io::{AsyncWrite, AsyncWriteExt};

/// Writes every part, in order, using as few system calls as the socket allows.
///
/// Like `write_all`, but takes many separate slices so they need not be copied
/// into one buffer first. A write may accept only some of the bytes, so this
/// keeps going from wherever the last one stopped.
pub async fn write_all_vectored<W: AsyncWrite + Unpin>(w: &mut W, parts: &[&[u8]]) -> io::Result<()> {
    let total: usize = parts.iter().map(|p| p.len()).sum();
    let mut written = 0;
    while written < total {
        let mut skip = written;
        let slices: Vec<IoSlice<'_>> = parts
            .iter()
            .filter_map(|part| {
                if skip >= part.len() {
                    skip -= part.len();
                    return None;
                }
                let slice = IoSlice::new(&part[skip..]);
                skip = 0;
                Some(slice)
            })
            .collect();
        match w.write_vectored(&slices).await? {
            0 => return Err(io::ErrorKind::WriteZero.into()),
            n => written += n,
        }
    }
    Ok(())
}

#[cfg(test)]
pub mod testing {
    use super::*;

    /// A writer that accepts only a few bytes per call, like a busy socket.
    pub struct Dribble {
        pub out: Vec<u8>,
        pub limit: usize,
        pub calls: usize,
    }

    impl AsyncWrite for Dribble {
        fn poll_write(
            mut self: std::pin::Pin<&mut Self>,
            _: &mut std::task::Context<'_>,
            buf: &[u8],
        ) -> std::task::Poll<io::Result<usize>> {
            let n = buf.len().min(self.limit);
            self.out.extend_from_slice(&buf[..n]);
            self.calls += 1;
            std::task::Poll::Ready(Ok(n))
        }

        fn poll_write_vectored(
            mut self: std::pin::Pin<&mut Self>,
            _: &mut std::task::Context<'_>,
            bufs: &[IoSlice<'_>],
        ) -> std::task::Poll<io::Result<usize>> {
            let mut room = self.limit;
            let mut taken = 0;
            for buf in bufs {
                let n = buf.len().min(room);
                self.out.extend_from_slice(&buf[..n]);
                room -= n;
                taken += n;
            }
            self.calls += 1;
            std::task::Poll::Ready(Ok(taken))
        }

        fn is_write_vectored(&self) -> bool {
            true
        }

        fn poll_flush(
            self: std::pin::Pin<&mut Self>,
            _: &mut std::task::Context<'_>,
        ) -> std::task::Poll<io::Result<()>> {
            std::task::Poll::Ready(Ok(()))
        }

        fn poll_shutdown(
            self: std::pin::Pin<&mut Self>,
            _: &mut std::task::Context<'_>,
        ) -> std::task::Poll<io::Result<()>> {
            std::task::Poll::Ready(Ok(()))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::testing::Dribble;
    use super::*;

    #[tokio::test]
    async fn vectored_writes_survive_partial_writes_at_any_size() {
        let parts: [&[u8]; 6] = [b"alpha", b"", b"b", b"charlie-delta", b"", b"echo"];
        let expected: Vec<u8> = parts.concat();
        for limit in [1, 2, 3, 5, 7, 11, 100] {
            let mut w = Dribble { out: Vec::new(), limit, calls: 0 };
            write_all_vectored(&mut w, &parts).await.unwrap();
            assert_eq!(w.out, expected, "limit {limit}");
        }
        // With room for everything, it takes one call.
        let mut w = Dribble { out: Vec::new(), limit: 1000, calls: 0 };
        write_all_vectored(&mut w, &parts).await.unwrap();
        assert_eq!(w.calls, 1);
        // Nothing to write is fine too.
        write_all_vectored(&mut w, &[]).await.unwrap();
        write_all_vectored(&mut w, &[b"", b""]).await.unwrap();
        assert_eq!(w.calls, 1);
    }
}
