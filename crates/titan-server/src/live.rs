//! The settings that can change while the server runs. They start as `titan.toml` has them;
//! the management server (see [`crate::manage`]) changes them.

use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, Ordering::Relaxed};
use std::sync::{Arc, RwLock};

use crate::config::Config;

macro_rules! live {
    ($($name:ident $set:ident $cell:ident $kind:ty,)*) => {
        /// The settings as they are now.
        pub struct Live {
            $($name: $cell,)*
            motd: RwLock<Arc<str>>,
        }

        impl Live {
            pub fn of(config: &Config) -> Self {
                Self { $($name: $cell::new(config.$name),)* motd: RwLock::new(config.motd.as_str().into()) }
            }

            $(pub fn $name(&self) -> $kind {
                self.$name.load(Relaxed)
            }

            pub fn $set(&self, to: $kind) {
                self.$name.store(to, Relaxed);
            })*
        }
    };
}

live! {
    view_distance set_view_distance AtomicU8 u8,
    simulation_distance set_simulation_distance AtomicU8 u8,
    allow_flight set_allow_flight AtomicBool bool,
    spawn_protection set_spawn_protection AtomicU32 u32,
    hide_online_players set_hide_online_players AtomicBool bool,
    server_list set_server_list AtomicBool bool,
    accept_transfers set_accept_transfers AtomicBool bool,
    entity_broadcast_range_percentage set_entity_broadcast_range_percentage AtomicU32 u32,
    pause_when_empty_seconds set_pause_when_empty_seconds AtomicU32 u32,
    enforce_whitelist set_enforce_whitelist AtomicBool bool,
    force_gamemode set_force_gamemode AtomicBool bool,
}

impl Live {
    pub fn motd(&self) -> Arc<str> {
        self.motd.read().unwrap_or_else(|e| e.into_inner()).clone()
    }

    pub fn set_motd(&self, to: &str) {
        *self.motd.write().unwrap_or_else(|e| e.into_inner()) = to.into();
    }
}
