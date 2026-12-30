//! What Titan and Titan Proxy both give their plugins, written once: databases
//! ([`sql`]), logins that wait for an answer ([`logins`]), permissions
//! ([`permissions`]) and messages between the two ([`relay`]).
//!
//! Nothing here knows of WebAssembly: the two programs hand over what a plugin
//! asked for, and are handed what came of it.

pub mod logins;
pub mod permissions;
pub mod relay;
pub mod sql;
