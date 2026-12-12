//! State shared by every connection.

use std::sync::atomic::{AtomicU32, Ordering};

use crate::config::Config;
use crate::config_data::ConfigData;

pub struct Shared {
    pub config: Config,
    pub config_data: ConfigData,
    online: AtomicU32,
}

impl Shared {
    pub fn new(config: Config) -> Self {
        let config_data = ConfigData::load().expect("embedded registry data is valid");
        Self { config, config_data, online: AtomicU32::new(0) }
    }

    pub fn online(&self) -> u32 {
        self.online.load(Ordering::Relaxed)
    }
}
