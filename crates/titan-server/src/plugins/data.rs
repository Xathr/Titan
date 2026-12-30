//! What plugins that keep players' data are given: databases, logins that wait for them,
//! permissions, and messages to and from the proxy. (The work itself is in `titan-plugins`,
//! which the proxy uses too.)

use std::time::Duration;

use titan_plugins::logins::Verdict;
use titan_plugins::relay::{self, Way};
use titan_plugins::sql::{Statement, wire};
use uuid::Uuid;

use super::*;

/// The most a query and its values, or a list of permissions, may come to.
const MOST: u32 = 1024 * 1024;

/// The databases, if this plugin may use them; otherwise it is told once in the console how to allow it.
fn databases(caller: &mut Caller<'_, Host>) -> Option<std::sync::Arc<titan_plugins::sql::Hub>> {
    let host = caller.data_mut();
    if host.sql.is_none() && !host.warned_sql {
        host.warned_sql = true;
        warn!("plugin {} tried to use a database, which it is not allowed to; to allow it, add \"{}\" to plugin_sql in titan.toml", host.name, host.name);
    }
    host.sql.clone()
}

/// Who is meant by a UUID or the name of somebody online.
fn who(shared: &Shared, text: &str) -> Option<Uuid> {
    Uuid::parse_str(text).ok().or_else(|| shared.players.id_named(text))
}

pub(super) fn add_data_calls(linker: &mut Linker<Host>) {
    let _ = linker.func_wrap("titan", "sql_open", |mut c: Caller<'_, Host>, p: i32, l: i32| -> i32 {
        let Some(sql) = databases(&mut c) else { return NOT_ALLOWED };
        let Some(url) = read_text(&c, p, l) else { return -1 };
        let host = c.data();
        sql.open(&host.name, &url, &host.sql_folder).unwrap_or_else(|why| {
            warn!("plugin {} could not open a database: {why}", host.name);
            -1
        })
    });
    let _ = linker.func_wrap("titan", "sql_query", |mut c: Caller<'_, Host>, handle: i32, sp: i32, sl: i32, pp: i32, pl: i32| -> i32 {
        let Some(sql) = databases(&mut c) else { return NOT_ALLOWED };
        let text = read_upto(&c, sp, sl, MOST).and_then(|b| String::from_utf8(b).ok());
        let (Some(text), Some(params)) = (text, read_upto(&c, pp, pl, MOST).and_then(|b| wire::read_values(&b))) else { return -1 };
        sql.query(&c.data().name, handle, Statement { sql: text, params }).unwrap_or(-1)
    });
    let _ = linker.func_wrap("titan", "sql_batch", |mut c: Caller<'_, Host>, handle: i32, p: i32, l: i32| -> i32 {
        let Some(sql) = databases(&mut c) else { return NOT_ALLOWED };
        let Some(all) = read_upto(&c, p, l, MOST).and_then(|b| wire::read_statements(&b)) else { return -1 };
        sql.batch(&c.data().name, handle, all).unwrap_or(-1)
    });
    let _ = linker.func_wrap("titan", "sql_close", |mut c: Caller<'_, Host>, handle: i32| {
        if let Some(sql) = databases(&mut c) {
            sql.close(&c.data().name, handle);
        }
    });

    let _ = linker.func_wrap("titan", "login_allow", |c: Caller<'_, Host>, id: i32| {
        if let Some(shared) = c.data().shared.upgrade() {
            shared.plugins.logins.answer(&c.data().name, id, Ok(()));
        }
    });
    let _ = linker.func_wrap("titan", "login_deny", |c: Caller<'_, Host>, id: i32, p: i32, l: i32| {
        // (A reason that cannot be read still turns them away.)
        let reason = read_text(&c, p, l).unwrap_or_default();
        if let Some(shared) = c.data().shared.upgrade() {
            shared.plugins.logins.answer(&c.data().name, id, Err(reason));
        }
    });

    // What a player has, one node a line with `-` before one denied. 1 if they are here (or logging in).
    let _ = linker.func_wrap("titan", "set_permissions", |mut c: Caller<'_, Host>, up: i32, ul: i32, np: i32, nl: i32| -> i32 {
        let (Some(name), Some(nodes)) = (read_text(&c, up, ul), read_upto(&c, np, nl, MOST).and_then(|b| String::from_utf8(b).ok())) else { return 0 };
        let Some(shared) = c.data().shared.upgrade() else { return 0 };
        let Some(uuid) = who(&shared, &name) else { return 0 };
        let set = shared.plugins.permissions.set(&c.data().name, uuid, &nodes);
        if set {
            // (Their list of commands is made again once the plugin is done.)
            c.data_mut().actions.push(Action::Permissions { uuid });
        }
        set.into()
    });
    // 1 given, 0 denied, -1 where nobody has said.
    let _ = linker.func_wrap("titan", "has_permission", |c: Caller<'_, Host>, pp: i32, pl: i32, np: i32, nl: i32| -> i32 {
        let (Some(name), Some(node), Some(shared)) = (read_text(&c, pp, pl), read_text(&c, np, nl), c.data().shared.upgrade()) else { return -1 };
        who(&shared, &name).and_then(|uuid| shared.plugins.permissions.has(uuid, &node)).map_or(-1, i32::from)
    });
    let _ = linker.func_wrap("titan", "register_command_with", |mut c: Caller<'_, Host>, np: i32, nl: i32, hp: i32, hl: i32, pp: i32, pl: i32, ap: i32, al: i32| {
        let clean = |name: &str| name.trim().trim_start_matches('/').to_ascii_lowercase();
        if let (Some(name), Some(help), Some(node), Some(aliases)) = (read_text(&c, np, nl), read_text(&c, hp, hl), read_text(&c, pp, pl), read_text(&c, ap, al)) {
            let aliases = aliases.lines().map(clean).filter(|a| !a.is_empty()).collect();
            c.data_mut().actions.push(Action::RegisterWith { name: clean(&name), help, node: node.trim().to_owned(), aliases });
        }
    });

    let _ = linker.func_wrap("titan", "player_ip", |mut c: Caller<'_, Host>, np: i32, nl: i32, out: i32, capacity: i32| -> i32 {
        let ip = read_text(&c, np, nl).and_then(|name| c.data().shared.upgrade()?.players.ip_of(&name));
        match ip {
            Some(ip) => give_back(&mut c, out, capacity, ip.to_canonical().to_string().as_bytes()),
            None => -1,
        }
    });
    // To the plugins on the proxy in front, on the connection of somebody online. 1 if it went.
    let _ = linker.func_wrap("titan", "network_message", |c: Caller<'_, Host>, tp: i32, tl: i32, cp: i32, cl: i32, dp: i32, dl: i32| -> i32 {
        let (Some(to), Some(channel), Some(data), Some(shared)) = (read_text(&c, tp, tl), read_text(&c, cp, cl), read_bytes(&c, dp, dl), c.data().shared.upgrade()) else { return 0 };
        if to != "proxy" {
            return 0;
        }
        let Some(sealed) = relay::seal(shared.config.forwarding_secret.as_bytes(), Way::ToProxy, &channel, &data) else { return 0 };
        let Some((carrier, _)) = c.data().online.first().and_then(|name| shared.players.entity_of(name)) else { return 0 };
        shared.players.send_to(carrier, crate::players::frame(&titan_protocol::packets::play::PluginMessage { channel: relay::CHANNEL.to_owned(), data: sealed }));
        1
    });
}

impl Plugins {
    /// Hands the plugins what came of their queries since the last call.
    pub(super) fn deliver_answers(&self, shared: &Shared) {
        for answer in self.sql.take(256) {
            self.each_raw(shared, Some(&answer.plugin), "on_sql", &[&answer.bytes], &[answer.id]);
        }
    }

    /// Whether there may be work for plugins while nobody is online: a timer, a database's
    /// answer, a player at the door.
    pub fn wakeful(&self) -> bool {
        self.networked() || !self.timers.lock().unwrap_or_else(|e| e.into_inner()).is_empty() || ["on_login", "on_sql"].iter().any(|e| self.exported.lock().unwrap_or_else(|p| p.into_inner()).contains(*e))
    }

    /// Asks every plugin with `on_login` whether somebody may come in, and waits for all of
    /// them: why not, if one turned them away.
    pub async fn ask_login(&self, shared: &Shared, uuid: Uuid, name: &str, ip: std::net::IpAddr) -> Option<String> {
        let asked: Vec<String> = self.at_the_door.lock().unwrap_or_else(|e| e.into_inner()).clone();
        if asked.is_empty() {
            return None;
        }
        let login = self.logins.hold(asked.clone());
        let (id, ip) = (uuid.to_string(), ip.to_canonical().to_string());
        for plugin in &asked {
            self.each_in(shared, Some(plugin), "on_login", &[name, &id, &ip], &[login.id]);
        }
        match login.verdict(Duration::from_secs(shared.config.plugin_login_timeout.into())).await {
            Verdict::Allowed => None,
            Verdict::Denied(reason) if reason.trim().is_empty() => Some("You may not join this server.".to_owned()),
            Verdict::Denied(reason) => Some(reason),
            Verdict::Silent(plugins) => {
                let lets_in = shared.config.plugin_login_timeout_lets_in;
                warn!("{name} was {}: {} did not answer in time", if lets_in { "let in" } else { "turned away" }, plugins.join(", "));
                (!lets_in).then(|| "The server could not check your login.\nPlease try again in a moment.".to_owned())
            }
        }
    }

    /// Whether a player has a node, by what a plugin of Titan's own said; `None` where none has.
    pub fn permitted(&self, shared: &Shared, name: &str, node: &str) -> Option<bool> {
        self.permissions.has(shared.players.id_named(name)?, node)
    }

    /// Whether somebody may use a command a plugin added. (The console may use any.)
    pub fn may_use(&self, shared: &Shared, command: &PluginCommand, player: &str, op: bool) -> bool {
        match command.node.as_deref() {
            None => op || !command.op_only,
            Some("") => true,
            Some(_) if player == crate::commands::CONSOLE => true,
            Some(node) => self.permitted(shared, player, node).unwrap_or(op),
        }
    }

    /// What may be typed next after one of a plugin's own commands; `None` if the plugin has
    /// nothing to say of it (or whoever asks may not use it).
    pub fn complete(&self, shared: &Shared, player: &str, line: &str, op: bool) -> Option<Vec<String>> {
        const EVENT: &str = "on_tab_complete";
        if !self.wants(EVENT) {
            return None;
        }
        let (command, line) = self.own_command(line)?;
        if !self.may_use(shared, &command, player, op) {
            return Some(Vec::new());
        }
        let online = shared.players.names();
        let mut loaded = self.loaded.lock().unwrap_or_else(|e| e.into_inner());
        let plugin = loaded.iter_mut().find(|p| p.name == command.plugin)?;
        let host = plugin.store.data_mut();
        host.shared = self.shared.get().cloned().unwrap_or_default();
        host.answer = None;
        RUNNING.set(true);
        let called = plugin.call_raw(EVENT, &[player.as_bytes(), line.as_bytes()], &[], &online);
        RUNNING.set(false);
        called?;
        let actions = self.take_actions(plugin, self.now.load(std::sync::atomic::Ordering::Relaxed));
        let all = plugin.store.data_mut().answer.take().unwrap_or_default();
        drop(loaded);
        for (plugin, action) in actions {
            apply(shared, &plugin, action);
        }
        // What does not go on from what is typed is left out: the game shows all it is given.
        let partial = line.rsplit(' ').next().unwrap_or("").to_lowercase();
        Some(all.lines().filter(|word| word.to_lowercase().starts_with(&partial)).take(200).map(str::to_owned).collect())
    }

    /// The command of a (WebAssembly) plugin's a line is for, and the line with the command's
    /// own name where another name for it was typed.
    pub(super) fn own_command(&self, line: &str) -> Option<(PluginCommand, String)> {
        let line = line.trim_start();
        let (typed, rest) = line.find(char::is_whitespace).map_or((line, ""), |at| line.split_at(at));
        let name = typed.to_ascii_lowercase();
        let command = self.loaded.lock().unwrap_or_else(|e| e.into_inner()).iter().flat_map(|p| &p.commands).find(|c| c.name == name).cloned()?;
        let line = match &command.stands_for {
            Some(own) => format!("{own}{rest}"),
            None => line.to_owned(),
        };
        Some((command, line))
    }

    /// Something came on the channel between the proxy's plugins and the servers'. (Unless the
    /// proxy signed it, it is a player's game making it up.)
    pub fn on_network_message(&self, shared: &Shared, player: &str, sealed: &[u8]) {
        match relay::open(shared.config.forwarding_secret.as_bytes(), Way::ToServer, sealed) {
            Some((channel, data)) => {
                self.each_raw(shared, None, "on_network_message", &[b"proxy", channel.as_bytes(), data], &[]);
            }
            None => tracing::debug!("{player} sent something on {} that the proxy did not sign", relay::CHANNEL),
        }
    }
}
