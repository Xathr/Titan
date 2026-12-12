//! State shared by every connection.

use std::sync::atomic::{AtomicU32, Ordering};

use crate::config::Config;

pub struct Shared {
    pub config: Config,
    online: AtomicU32,
}

impl Shared {
    pub fn new(config: Config) -> Self {
        Self { config, online: AtomicU32::new(0) }
    }

    pub fn online(&self) -> u32 {
        self.online.load(Ordering::Relaxed)
    }
}
