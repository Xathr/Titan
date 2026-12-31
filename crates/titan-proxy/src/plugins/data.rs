//! What plugins that keep players' data are given: databases, logins that wait for them,
//! permissions, and messages to and from the servers. (The work itself is in `titan-plugins`,
//! which the server uses too.)

use std::time::Duration;

use titan_plugins::logins::Verdict;
use titan_plugins::relay::{self, Way};
use titan_plugins::sql::{Statement, wire};
use uuid::Uuid;

use super::*;

/// The most a query and its values, or a list of permissions, may come to.
const MOST: u32 = 1024 * 1024;
/// What a call gives a plugin the owner has not allowed it.
pub(super) const NOT_ALLOWED: i32 = -2;

/// The databases, if this plugin may use them; otherwise it is told once in the console how to allow it.
fn databases(caller: &mut Caller<'_, Host>) -> Option<std::sync::Arc<titan_plugins::sql::Hub>> {
    let host = caller.data_mut();
    if host.sql.is_none() && !host.warned_sql {
        host.warned_sql = true;
        warn!("plugin {} tried to use a database, which it is not allowed to; to allow it, add \"{}\" to plugin_sql in titan-proxy.toml", host.name, host.name);
    }
    host.sql.clone()
}

/// Who is meant by a UUID or the name of somebody online.
fn who(proxy: &Proxy, text: &str) -> Option<Uuid> {
    Uuid::parse_str(text).ok().or_else(|| proxy.find(text).map(|p| p.identity.uuid))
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
        if let Some(proxy) = proxy_of(&c) {
            proxy.plugins.logins.answer(&c.data().name, id, Ok(()));
        }
    });
    let _ = linker.func_wrap("titan", "login_deny", |c: Caller<'_, Host>, id: i32, p: i32, l: i32| {
        // (A reason that cannot be read still turns them away.)
        let reason = read_text(&c, p, l).unwrap_or_default();
        if let Some(proxy) = proxy_of(&c) {
            proxy.plugins.logins.answer(&c.data().name, id, Err(reason));
        }
    });

    // What a player has, one node a line with `-` before one denied. 1 if they are here (or logging in).
    let _ = linker.func_wrap("titan", "set_permissions", |c: Caller<'_, Host>, up: i32, ul: i32, np: i32, nl: i32| -> i32 {
        let (Some(name), Some(nodes)) = (read_text(&c, up, ul), read_upto(&c, np, nl, MOST).and_then(|b| String::from_utf8(b).ok())) else { return 0 };
        let Some(proxy) = proxy_of(&c) else { return 0 };
        let Some(uuid) = who(&proxy, &name) else { return 0 };
        let set = proxy.plugins.permissions.set(&c.data().name, uuid, &nodes);
        if set {
            proxy.refresh_commands(Some(uuid));
        }
        set.into()
    });
    // 1 given, 0 denied, -1 where nobody has said.
    let _ = linker.func_wrap("titan", "has_permission", |c: Caller<'_, Host>, pp: i32, pl: i32, np: i32, nl: i32| -> i32 {
        let (Some(name), Some(node), Some(proxy)) = (read_text(&c, pp, pl), read_text(&c, np, nl), proxy_of(&c)) else { return -1 };
        who(&proxy, &name).and_then(|uuid| proxy.plugins.permissions.has(uuid, &node)).map_or(-1, i32::from)
    });
    let _ = linker.func_wrap("titan", "register_command_with", |mut c: Caller<'_, Host>, np: i32, nl: i32, hp: i32, hl: i32, pp: i32, pl: i32, ap: i32, al: i32| {
        let clean = |name: &str| name.trim().trim_start_matches('/').to_ascii_lowercase();
        if let (Some(name), Some(help), Some(node), Some(aliases)) = (read_text(&c, np, nl), read_text(&c, hp, hl), read_text(&c, pp, pl), read_text(&c, ap, al)) {
            let aliases = aliases.lines().map(clean).filter(|a| !a.is_empty()).collect();
            c.data_mut().actions.push(Action::RegisterWith { name: clean(&name), help, node: node.trim().to_owned(), aliases });
        }
    });
    // What may be typed next, one a line (`on_tab_complete`).
    let _ = linker.func_wrap("titan", "answer", |mut c: Caller<'_, Host>, p: i32, l: i32| {
        let answer = read_text(&c, p, l);
        c.data_mut().answer = answer;
    });

    let _ = linker.func_wrap("titan", "player_ip", |mut c: Caller<'_, Host>, np: i32, nl: i32, out: i32, capacity: i32| -> i32 {
        let ip = read_text(&c, np, nl).and_then(|name| proxy_of(&c)?.find(&name)).map(|p| p.identity.addr.ip().to_canonical().to_string());
        match ip {
            Some(ip) => give_back(&mut c, out, capacity, ip.as_bytes()),
            None => -1,
        }
    });
    // To the plugins on a server (or on every one, `*`), on the connection of somebody there. 1 if it went to any.
    let _ = linker.func_wrap("titan", "network_message", |c: Caller<'_, Host>, tp: i32, tl: i32, cp: i32, cl: i32, dp: i32, dl: i32| -> i32 {
        let (Some(to), Some(channel), Some(data), Some(proxy)) = (read_text(&c, tp, tl), read_text(&c, cp, cl), read_bytes(&c, dp, dl), proxy_of(&c)) else { return 0 };
        let Some(sealed) = relay::seal(&proxy.config().secret, Way::ToServer, &channel, &data) else { return 0 };
        let mut told: Vec<String> = Vec::new();
        for player in proxy.everyone() {
            let server = player.server();
            if player.is_settled() && (to == "*" || to == server) && !told.contains(&server) && player.ask(Control::ToServer(relay::CHANNEL.to_owned(), sealed.clone())) {
                told.push(server);
            }
        }
        (!told.is_empty()).into()
    });

    let _ = linker.func_wrap("titan", "send_action_bar", |mut c: Caller<'_, Host>, np: i32, nl: i32, tp: i32, tl: i32| {
        if let (Some(player), Some(text)) = (read_text(&c, np, nl), read_text(&c, tp, tl)) {
            c.data_mut().actions.push(Action::Show { player, what: Control::ActionBar(text) });
        }
    });
    let _ = linker.func_wrap("titan", "show_title", |mut c: Caller<'_, Host>, np: i32, nl: i32, tp: i32, tl: i32, sp: i32, sl: i32, fade_in: i32, stay: i32, fade_out: i32| {
        if let (Some(player), Some(title), Some(subtitle)) = (read_text(&c, np, nl), read_text(&c, tp, tl), read_text(&c, sp, sl)) {
            c.data_mut().actions.push(Action::Show { player, what: Control::Title { title, subtitle, times: [fade_in.max(0), stay.max(0), fade_out.max(0)] } });
        }
    });
    let _ = linker.func_wrap("titan", "play_sound", |mut c: Caller<'_, Host>, np: i32, nl: i32, sp: i32, sl: i32, volume: f32, pitch: f32| {
        if let (Some(player), Some(sound)) = (read_text(&c, np, nl), read_text(&c, sp, sl)) {
            c.data_mut().actions.push(Action::Show { player, what: Control::Sound { sound, volume: volume.clamp(0.0, 10.0), pitch: pitch.clamp(0.5, 2.0) } });
        }
    });
}

impl Plugins {
    /// Hands the plugins what came of their queries since the last call.
    pub(super) fn deliver_answers(&self, proxy: &Proxy) {
        for answer in self.sql.take(256) {
            self.each_bytes(proxy, Some(&answer.plugin), "on_sql", &[], &[&answer.bytes], &[answer.id]);
        }
    }

    /// Waits a moment for what the plugins asked of their databases last.
    pub fn finish(&self) {
        if !self.sql.finish(Duration::from_secs(3)) {
            warn!("Some of what plugins asked of their databases was not done in time");
        }
    }

    /// Asks every plugin with `on_login` whether somebody may come in, and waits for all of
    /// them: why not, if one turned them away.
    pub async fn ask_login(&self, proxy: &Proxy, uuid: Uuid, name: &str, ip: std::net::IpAddr) -> Option<String> {
        let asked: Vec<String> = self.at_the_door.lock().unwrap_or_else(|e| e.into_inner()).clone();
        if asked.is_empty() {
            return None;
        }
        let login = self.logins.hold(asked.clone());
        let (id, ip) = (uuid.to_string(), ip.to_canonical().to_string());
        for plugin in &asked {
            self.each(proxy, Some(plugin), "on_login", &[name, &id, &ip], &[login.id]);
        }
        let config = proxy.config();
        match login.verdict(Duration::from_secs(config.plugin_login_timeout.into())).await {
            Verdict::Allowed => None,
            Verdict::Denied(reason) if reason.trim().is_empty() => Some("You may not join this server.".to_owned()),
            Verdict::Denied(reason) => Some(reason),
            Verdict::Silent(plugins) => {
                let lets_in = config.plugin_login_timeout_lets_in;
                warn!("{name} was {}: {} did not answer in time", if lets_in { "let in" } else { "turned away" }, plugins.join(", "));
                (!lets_in).then(|| "The proxy could not check your login.\nPlease try again in a moment.".to_owned())
            }
        }
    }

    /// Whether somebody may use a command a plugin added.
    pub fn may_use(&self, command: &PluginCommand, player: Uuid, admin: bool) -> bool {
        match command.node.as_deref() {
            None => admin || !command.op_only,
            Some("") => true,
            Some(node) => self.permissions.has(player, node).unwrap_or(admin),
        }
    }

    /// Whether what a player may use can change while they are on.
    pub fn commands_change(&self) -> bool {
        self.wants("on_login") || self.loaded.lock().unwrap_or_else(|e| e.into_inner()).iter().flat_map(|p| &p.commands).any(|c| c.node.is_some())
    }

    /// Whether any plugin says what may be typed after its commands.
    pub fn completes(&self) -> bool {
        self.wants("on_tab_complete")
    }

    /// What may be typed next after one of a plugin's own commands; `None` if the plugin has
    /// nothing to say of it.
    pub fn complete(&self, proxy: &Proxy, player: &crate::state::Identity, line: &str, admin: bool) -> Option<Vec<String>> {
        const EVENT: &str = "on_tab_complete";
        if !self.wants(EVENT) {
            return None;
        }
        let (command, line) = self.own_command(line)?;
        if !self.may_use(&command, player.uuid, admin) {
            return Some(Vec::new());
        }
        let mut loaded = self.loaded.lock().unwrap_or_else(|e| e.into_inner());
        let plugin = loaded.iter_mut().find(|p| p.name == command.plugin)?;
        let host = plugin.store.data_mut();
        host.proxy = self.proxy.get().cloned().unwrap_or_default();
        host.answer = None;
        plugin.call(EVENT, &[player.name.as_bytes(), line.as_bytes()], &[])?;
        let actions = self.take_actions(plugin, self.now.load(std::sync::atomic::Ordering::Relaxed));
        let all = plugin.store.data_mut().answer.take().unwrap_or_default();
        drop(loaded);
        for (plugin, action) in actions {
            apply(proxy, &plugin, action);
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

    /// Something came from a server on the channel between its plugins and the proxy's.
    pub fn on_network_message(&self, proxy: &Proxy, server: &str, sealed: &[u8]) {
        match relay::open(&proxy.config().secret, Way::ToProxy, sealed) {
            Some((channel, data)) => {
                self.each_bytes(proxy, None, "on_network_message", &[server, channel], &[data], &[]);
            }
            None => crate::debug!("{server} sent something on {} that is not signed with the forwarding secret", relay::CHANNEL),
        }
    }
}
