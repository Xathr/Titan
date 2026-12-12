//! The TCP accept loop.

use std::net::SocketAddr;

use tokio::net::{TcpListener, TcpStream};
use tracing::{debug, info, warn};

use crate::config::Config;

pub struct Server {
    config: Config,
    listener: TcpListener,
}

impl Server {
    /// Binds the listening socket described by `config`.
    pub async fn bind(config: Config) -> std::io::Result<Self> {
        let addr = SocketAddr::new(config.address, config.port);
        let listener = TcpListener::bind(addr).await?;
        Ok(Self { config, listener })
    }

    pub fn local_addr(&self) -> std::io::Result<SocketAddr> {
        self.listener.local_addr()
    }

    /// Accepts connections until `shutdown` resolves.
    pub async fn run(self, shutdown: impl Future<Output = ()>) {
        info!(addr = ?self.local_addr().ok(), motd = %self.config.motd, "listening");
        tokio::pin!(shutdown);
        loop {
            tokio::select! {
                () = &mut shutdown => break,
                accepted = self.listener.accept() => match accepted {
                    Ok((stream, peer)) => {
                        tokio::spawn(handle_connection(stream, peer));
                    }
                    Err(err) => warn!(%err, "failed to accept connection"),
                },
            }
        }
        info!("shutting down");
    }
}

async fn handle_connection(stream: TcpStream, peer: SocketAddr) {
    // Protocol handling arrives in a later release; for now just note the peer.
    debug!(%peer, "connection opened");
    drop(stream);
}
