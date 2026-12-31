//! Who may come in and what they may do, on the server and on Titan Proxy.

use crate::sys;

/// Lets in a player [`on_login!`](crate::on_login) asked about.
pub fn login_allow(login_id: i32) {
    unsafe { sys::login_allow(login_id) }
}

/// Turns away a player [`on_login!`](crate::on_login) asked about. The reason may have
/// `§` colours and more than one line.
pub fn login_deny(login_id: i32, reason: &str) {
    unsafe { sys::login_deny(login_id, reason.as_ptr(), reason.len()) }
}

/// Sets all a player may do, in place of what this plugin said before: nodes such as
/// `minecraft.command.gamemode`, `myplugin.*` or `*`, with `-` before one they may not have.
/// It lasts until they leave. `false` if they are neither online nor logging in.
pub fn set_permissions(uuid: &str, nodes: &[impl AsRef<str>]) -> bool {
    let nodes = nodes.iter().map(AsRef::as_ref).collect::<Vec<&str>>().join("\n");
    unsafe { sys::set_permissions(uuid.as_ptr(), uuid.len(), nodes.as_ptr(), nodes.len()) != 0 }
}

/// Whether a player (by name or UUID) has a permission; `None` where no plugin has said.
pub fn has_permission(player: &str, node: &str) -> Option<bool> {
    match unsafe { sys::has_permission(player.as_ptr(), player.len(), node.as_ptr(), node.len()) } {
        0 => Some(false),
        1 => Some(true),
        _ => None,
    }
}

/// Adds a command for those with a permission (`""`: for everybody), with other names it goes
/// by. Where no plugin has set the permission, operators (the proxy's admins) may use it.
/// `on_command!` is given the command's own name, whichever was typed.
pub fn register_command_with(name: &str, help: &str, node: &str, aliases: &[&str]) {
    let aliases = aliases.join("\n");
    unsafe { sys::register_command_with(name.as_ptr(), name.len(), help.as_ptr(), help.len(), node.as_ptr(), node.len(), aliases.as_ptr(), aliases.len()) }
}

/// The address a player joined from; `None` if they are not online.
pub fn player_ip(player: &str) -> Option<String> {
    crate::read_out(48, |p, c| unsafe { sys::player_ip(player.as_ptr(), player.len(), p, c) })
}

/// Sends something to the plugins at the other end, between the proxy and its servers. They
/// hear it with [`on_network_message!`](crate::on_network_message). On the proxy, `target` is a server's name, or
/// `*` for all of them; on a server it is `proxy`. At most 30,000 bytes, and both need the same
/// `forwarding_secret`. It travels on the connection of a player who is there: `false` if there is none.
pub fn network_message(target: &str, channel: &str, data: &[u8]) -> bool {
    unsafe { sys::network_message(target.as_ptr(), target.len(), channel.as_ptr(), channel.len(), data.as_ptr(), data.len()) != 0 }
}

#[doc(hidden)]
pub fn give_completions(all: Vec<String>) {
    let all = all.join("\n");
    unsafe { sys::answer(all.as_ptr(), all.len()) }
}

/// Somebody is logging in, and waits until every plugin with this event has answered with
/// [`login_allow`](crate::login_allow) or [`login_deny`](crate::login_deny): here, or later (in
/// `on_sql!`, say). `on_login!(|login_id, name, uuid, ip| { ... });`
#[macro_export]
macro_rules! on_login {
    ($handler:expr) => {
        #[unsafe(no_mangle)]
        pub extern "C" fn on_login(np: *const u8, nl: usize, up: *const u8, ul: usize, ip: *const u8, il: usize, id: i32) {
            let handler: fn(i32, &str, &str, &str) = $handler;
            handler(id, unsafe { $crate::__private::text(np, nl) }, unsafe { $crate::__private::text(up, ul) }, unsafe { $crate::__private::text(ip, il) })
        }
    };
}

/// Something came from the plugins at the other end, between the proxy and its servers:
/// `from` is the server's name, or `proxy`. `on_network_message!(|from, channel, data| { ... });`
#[macro_export]
macro_rules! on_network_message {
    ($handler:expr) => {
        #[unsafe(no_mangle)]
        pub extern "C" fn on_network_message(fp: *const u8, fl: usize, cp: *const u8, cl: usize, dp: *const u8, dl: usize) {
            let handler: fn(&str, &str, &[u8]) = $handler;
            handler(unsafe { $crate::__private::text(fp, fl) }, unsafe { $crate::__private::text(cp, cl) }, unsafe { $crate::__private::bytes(dp, dl) })
        }
    };
}

/// A plugin message on `channel`: on the server from the player's game (or the proxy), on the
/// proxy from the server the player is on. On the proxy, returning true keeps it from the game.
/// `on_plugin_message!(|player, channel, data| false);`
#[macro_export]
macro_rules! on_plugin_message {
    ($handler:expr) => {
        #[unsafe(no_mangle)]
        pub extern "C" fn on_plugin_message(pp: *const u8, pl: usize, cp: *const u8, cl: usize, dp: *const u8, dl: usize) -> i32 {
            let handler: fn(&str, &str, &[u8]) -> bool = $handler;
            i32::from(handler(unsafe { $crate::__private::text(pp, pl) }, unsafe { $crate::__private::text(cp, cl) }, unsafe { $crate::__private::bytes(dp, dl) }))
        }
    };
}

/// A player is typing one of this plugin's commands: what the last word may be. `line` is
/// without the `/` and ends where they are (with a space when a new word begins); words that do
/// not go on from what is typed are left out for you.
/// `on_tab_complete!(|player, line| vec!["1d".to_owned(), "7d".to_owned()]);`
#[macro_export]
macro_rules! on_tab_complete {
    ($handler:expr) => {
        #[unsafe(no_mangle)]
        pub extern "C" fn on_tab_complete(pp: *const u8, pl: usize, lp: *const u8, ll: usize) {
            let handler: fn(&str, &str) -> Vec<String> = $handler;
            $crate::__private::give_completions(handler(unsafe { $crate::__private::text(pp, pl) }, unsafe { $crate::__private::text(lp, ll) }))
        }
    };
}
