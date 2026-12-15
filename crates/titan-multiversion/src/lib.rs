//! Protocol translation between a 26.4 server and clients on other versions.
//!
//! This is the translation core of the Multiversion plugin, built into Titan:
//! a chain of per-version translators (see [`translate::Chain`]) that convert
//! packets one version step at a time, and the per-version pieces of login.
#![allow(clippy::all)]
#![allow(dead_code)]

pub mod auth;
pub mod color;
pub mod config;
pub mod conn;
pub mod crypto;
pub mod i18n;
pub mod key_exchange;
pub mod status;
pub mod platform;
pub mod proto;
pub mod translate;

/// Console messages, through the server's own logging.
pub mod log {
    use std::collections::HashSet;
    use std::sync::Mutex;

    /// Warns once per `key`, however often it happens.
    pub fn warn_once(key: &str, msg: &str) {
        static SEEN: Mutex<Option<HashSet<String>>> = Mutex::new(None);
        let mut seen = SEEN.lock().unwrap_or_else(|e| e.into_inner());
        if seen.get_or_insert_with(HashSet::new).insert(key.to_owned()) {
            tracing::warn!("{msg}");
        }
    }
    pub fn info(msg: &str) {
        tracing::info!("{msg}");
    }
    pub fn warn(msg: &str) {
        tracing::warn!("{msg}");
    }
    pub fn error(msg: &str) {
        tracing::error!("{msg}");
    }
    pub fn debug(msg: &str) {
        tracing::debug!("{msg}");
    }
}

/// Connection handles, as the connection code names them.
pub mod net {
    pub mod reactor {
        pub type Token = u32;
    }
}
