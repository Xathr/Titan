//! The game's management server: programs that look after the server ask it for things and
//! change its settings over a WebSocket, in JSON (JSON-RPC 2.0), and are told what happens.
//! Off unless `management_enabled` is on. What there is to ask for is in `data/management.json`,
//! which `rpc.discover` gives out.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use serde::Deserialize;
use serde_json::{Value, json};
use sha1::{Digest, Sha1};
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, BufReader};
use tokio::net::TcpListener;
use tokio::sync::broadcast;
use uuid::Uuid;

use crate::access::{self, Ban, List};
use crate::nbt::Tag;
use crate::state::Shared;

/// Who bans made here are by, unless they say.
const SOURCE: &str = "Management server";
/// The most one message may hold, and the head of the first request.
const MOST: usize = 65_536;
const MOST_HEAD: usize = 16_384;
const MODES: [&str; 4] = ["survival", "creative", "adventure", "spectator"];

const INVALID_REQUEST: (i64, &str) = (-32600, "Invalid Request");
const NO_SUCH_METHOD: (i64, &str) = (-32601, "Method not found");
const INVALID_PARAMS: (i64, &str) = (-32602, "Invalid params");
const INTERNAL: (i64, &str) = (-32603, "Internal error");

type Known = HashMap<String, (Option<Uuid>, Instant)>;
type Problem = ((i64, &'static str), String);

/// Where word of what happens goes, once the management server is up.
static BELL: OnceLock<broadcast::Sender<Arc<str>>> = OnceLock::new();
/// Set once the management server is listening and ready to take connections, so start-up is not
/// announced before panels can come in.
pub static READY: AtomicBool = AtomicBool::new(false);
/// `server/started` is told once, even though it is first asked for before the doors are open.
static STARTED: AtomicBool = AtomicBool::new(false);
/// How often everyone connected is sent the server's status, in seconds (0 = never).
static HEARTBEAT: AtomicU32 = AtomicU32::new(0);
/// The ids of players by name in small letters, and when that was found; nothing for a name
/// that is no account (or was not found to be one: that is asked again after a while).
static KNOWN: Mutex<Option<Known>> = Mutex::new(None);

/// Tells everyone connected of something. (Costs nothing while nobody is.)
pub fn tell(what: &str, about: impl FnOnce() -> Option<Value>) {
    if let Some(bell) = BELL.get().filter(|b| b.receiver_count() > 0) {
        if what == "server/started" && STARTED.swap(true, Relaxed) {
            return;
        }
        let mut said = json!({ "jsonrpc": "2.0", "method": format!("minecraft:notification/{what}") });
        if let Some(about) = about() {
            said["params"] = json!([about]);
        }
        let _ = bell.send(said.to_string().into());
    }
}

/// Listens to what is told in tests, so announcements can be checked.
#[cfg(test)]
pub(crate) fn bell() -> broadcast::Receiver<Arc<str>> {
    BELL.get_or_init(|| broadcast::channel(256).0).subscribe()
}

/// Keeps tests that receive announcements from hearing one another's.
#[cfg(test)]
pub(crate) static BELL_TEST: Mutex<()> = Mutex::new(());

/// A player came (or went): programs are told, and their id is remembered.
pub fn player(what: &str, name: &str, id: Uuid) {
    if BELL.get().is_some() {
        remember(name, Some(id));
        tell(what, || Some(person(name)));
    }
}

/// Somebody is logging in: told of at most every half a minute.
pub fn activity() {
    static LAST: Mutex<Option<Instant>> = Mutex::new(None);
    if BELL.get().is_some() {
        let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
        if last.is_none_or(|l| l.elapsed() >= Duration::from_secs(30)) {
            *last = Some(Instant::now());
            tell("server/activity", || None);
        }
    }
}

/// A game rule was given a value.
pub fn rule_changed(name: &str, value: &str) {
    tell("gamerules/updated", || Some(typed_rule(name, value)));
}

/// Somebody went onto one of the server's lists, or off it; `line` is as they stood there.
pub fn listed(list: List, line: &str, on: bool) {
    let name = line.split_whitespace().next().unwrap_or(line);
    let what = match (list, on) {
        (List::Ops, true) => "operators/added",
        (List::Ops, false) => "operators/removed",
        (List::Whitelist, true) => "allowlist/added",
        (List::Whitelist, false) => "allowlist/removed",
        (List::Banned, true) => "bans/added",
        (List::Banned, false) => "bans/removed",
        (List::BannedIps, true) => "ip_bans/added",
        (List::BannedIps, false) => "ip_bans/removed",
    };
    tell(what, || Some(match (list, on) {
        (List::Ops, _) => operator(access::operator(name).filter(|_| on).unwrap_or_else(|| access::read_operator(line))),
        (List::Banned, true) => user_ban(&access::ban_of(list, name)?),
        (List::BannedIps, true) => ip_ban(&access::ban_of(list, name)?),
        (List::BannedIps, false) => json!(name),
        _ => person(name),
    }));
}

fn remember(name: &str, id: Option<Uuid>) {
    KNOWN.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_default().insert(name.to_lowercase(), (id, Instant::now()));
}

fn remembered(name: &str) -> Option<Option<Uuid>> {
    KNOWN.lock().unwrap_or_else(|e| e.into_inner()).as_ref()?.get(&name.to_lowercase()).filter(|k| k.0.is_some() || k.1.elapsed() < Duration::from_secs(60)).map(|k| k.0)
}

/// A player by name, with their id if it is known.
fn person(name: &str) -> Value {
    match remembered(name).flatten() {
        Some(id) => json!({ "id": id.to_string(), "name": name }),
        None => json!({ "name": name }),
    }
}

fn operator((name, level, bypass): (String, u8, bool)) -> Value {
    json!({ "player": person(&name), "permissionLevel": level, "bypassesPlayerLimit": bypass })
}

/// Why, by whom and until when, as far as that is known.
fn particulars(ban: &Ban, mut out: Value) -> Value {
    if let Some(reason) = &ban.reason {
        out["reason"] = json!(reason);
    }
    out["source"] = json!(ban.by.as_deref().unwrap_or("(Unknown)"));
    if let Some(until) = ban.until {
        out["expires"] = json!(access::written_time(until));
    }
    out
}

fn user_ban(ban: &Ban) -> Value {
    particulars(ban, json!({ "player": person(&ban.who) }))
}

fn ip_ban(ban: &Ban) -> Value {
    particulars(ban, json!({ "ip": ban.who }))
}

fn typed_rule(name: &str, value: &str) -> Value {
    let (kind, value) = match value.parse::<i32>() {
        Ok(n) => ("integer", json!(n)),
        Err(_) => ("boolean", json!(value == "true")),
    };
    json!({ "type": kind, "key": format!("minecraft:{name}"), "value": value })
}

#[derive(Deserialize)]
struct Person {
    id: Option<String>,
    name: Option<String>,
}

#[derive(Deserialize)]
struct Text {
    literal: Option<String>,
    translatable: Option<String>,
    #[serde(rename = "translatableParams")]
    with: Option<Vec<String>>,
}

impl Text {
    fn component(self) -> Option<Tag> {
        let text = |s: String| Tag::String(s);
        if let Some(key) = self.translatable {
            let mut out = vec![("translate".to_owned(), text(key))];
            out.extend(self.with.filter(|w| !w.is_empty()).map(|w| ("with".to_owned(), Tag::List(w.into_iter().map(text).collect()))));
            return Some(Tag::Compound(out));
        }
        self.literal.map(text)
    }
}

#[derive(Deserialize)]
struct Kick {
    player: Person,
    message: Option<Text>,
}

#[derive(Deserialize)]
struct Operator {
    player: Person,
    #[serde(rename = "permissionLevel")]
    level: Option<u8>,
    #[serde(rename = "bypassesPlayerLimit")]
    bypass: Option<bool>,
}

/// A ban of a player, or of an address (which may be given as a player who is on).
#[derive(Deserialize)]
struct Banning {
    player: Option<Person>,
    ip: Option<String>,
    reason: Option<String>,
    source: Option<String>,
    expires: Option<String>,
}

#[derive(Deserialize)]
struct Announcement {
    message: Text,
    overlay: bool,
    #[serde(rename = "receivingPlayers")]
    to: Option<Vec<Person>>,
}

fn wrong(why: impl std::fmt::Display) -> Problem {
    (INVALID_PARAMS, why.to_string())
}

/// What a method that takes one thing was given, by name or by place.
fn given<T: serde::de::DeserializeOwned>(params: Option<&Value>, name: &str) -> Result<T, Problem> {
    let one = match params {
        Some(Value::Object(named)) => named.get(name).ok_or_else(|| wrong(format!("Params passed by-name, but expected param [{name}] does not exist")))?,
        Some(Value::Array(list)) => match &list[..] {
            [one] => one,
            _ => return Err(wrong("Expected exactly one element in the params array")),
        },
        _ => return Err(wrong("Expected params as array or named")),
    };
    T::deserialize(one).map_err(wrong)
}

fn nothing(params: Option<&Value>) -> Result<(), Problem> {
    match params {
        None => Ok(()),
        Some(Value::Array(list)) if list.is_empty() => Ok(()),
        Some(Value::Object(named)) if named.is_empty() => Ok(()),
        _ => Err(wrong("Expected no params, or an empty array or object")),
    }
}

/// The name of whoever is meant, on or not, with their id noted. (May ask the account service.)
fn who(shared: &Shared, person: &Person) -> Result<Option<String>, Problem> {
    let id = person.id.as_deref().map(Uuid::parse_str).transpose().map_err(|e| wrong(format!("Invalid UUID: {e}")))?;
    if let Some(id) = id {
        if let Some(name) = shared.players.name_of_uuid(id) {
            remember(&name, Some(id));
            return Ok(Some(name));
        }
        #[cfg(feature = "online")]
        if let Some(found) = shared.auth.as_ref().and_then(|a| a.by_id(id)) {
            remember(&found.name, Some(id));
            return Ok(Some(found.name));
        }
    }
    let Some(name) = &person.name else { return Ok(None) };
    // (It goes into a list of one name a line.)
    if name.is_empty() || name.len() > 16 || !name.bytes().all(|b| b.is_ascii_graphic() && !matches!(b, b'[' | b']' | b'#')) {
        return Err(wrong(format!("Not a player's name: {name:?}")));
    }
    Ok(find(shared, name).map(|(name, _)| name))
}

/// A player's name as they spell it, and their id.
fn find(shared: &Shared, name: &str) -> Option<(String, Uuid)> {
    if let Some((id, name)) = shared.players.uuid_of(name) {
        remember(&name, Some(id));
        return Some((name, id));
    }
    if let Some(known) = remembered(name) {
        return known.map(|id| (name.to_owned(), id));
    }
    #[cfg(feature = "online")]
    if let Some(auth) = &shared.auth {
        let found = auth.by_name(name);
        remember(name, found.as_ref().map(|p| p.uuid));
        return found.map(|p| (p.name, p.uuid));
    }
    let id = crate::login::offline_uuid(name);
    remember(name, Some(id));
    Some((name.to_owned(), id))
}

/// Everyone meant who is somebody.
fn all(shared: &Shared, people: &[Person]) -> Result<Vec<String>, Problem> {
    Ok(people.iter().map(|p| who(shared, p)).collect::<Result<Vec<_>, _>>()?.into_iter().flatten().collect())
}

fn failed(problem: String) -> Problem {
    tracing::error!("{problem}");
    (INTERNAL, problem)
}

fn put(list: List, name: &str, on: bool) -> Result<(), Problem> {
    access::set(list, name, on).map(drop).map_err(failed)
}

/// The lists as they are, the ids of those on them looked up where they are not known yet.
fn allowlist(shared: &Shared) -> Value {
    access::names_on(List::Whitelist).iter().map(|n| {
        find(shared, n);
        person(n)
    }).collect()
}

fn operators(shared: &Shared) -> Value {
    access::operators_now().into_iter().map(|o| {
        find(shared, &o.0);
        operator(o)
    }).collect()
}

fn bans(shared: &Shared) -> Value {
    access::bans(List::Banned).iter().map(|b| {
        find(shared, &b.who);
        user_ban(b)
    }).collect()
}

fn ip_bans() -> Value {
    access::bans(List::BannedIps).iter().map(ip_ban).collect()
}

/// Runs a command of the console's, which does what goes with a change.
fn command(shared: &Shared, line: &str) {
    let ctx = crate::commands::Context { players: &shared.players, name: crate::commands::CONSOLE, world: &shared.world, position: shared.world.spawn(), stats: Some(&shared.stats), latency: None, server: Some(shared), op: true, source: None };
    crate::commands::run(line, &ctx);
}

/// Makes somebody an operator, or changes what they may do as one.
fn op(shared: &Shared, name: &str, level: Option<u8>, bypass: Option<bool>) -> Result<(), Problem> {
    if level.is_some_and(|l| l > 4) {
        return Err(wrong("Permission level must be from 0 to 4"));
    }
    if access::set_operator(name, level, bypass).map_err(failed)? {
        crate::commands::send_permissions(shared, name);
    }
    Ok(())
}

fn deop(shared: &Shared, name: &str) -> Result<(), Problem> {
    put(List::Ops, name, false)?;
    crate::commands::send_permissions(shared, name);
    Ok(())
}

impl Banning {
    fn of(&self, who: String) -> Result<Ban, Problem> {
        let until = self.expires.as_deref().map(|t| access::read_time(t).ok_or_else(|| wrong(format!("Not a time: {t}")))).transpose()?;
        Ok(Ban { who, by: Some(self.source.clone().unwrap_or_else(|| SOURCE.to_owned())), until, reason: self.reason.clone().filter(|r| !r.is_empty()) }.tidy())
    }

    fn of_player(&self, shared: &Shared) -> Result<Option<Ban>, Problem> {
        let Some(player) = &self.player else { return Err(wrong("No key player")) };
        who(shared, player)?.map(|name| self.of(name)).transpose()
    }
}

/// Bans, and sends away whoever that is.
fn ban(shared: &Shared, list: List, ban: &Ban) -> Result<(), Problem> {
    access::ban_with(list, ban).map_err(failed)?;
    let gone = match (list, ban.who.parse()) {
        (List::BannedIps, Ok(ip)) => shared.players.joined_from(ip),
        _ => vec![ban.who.clone()],
    };
    for name in gone {
        shared.players.kick(&name, &ban.said());
    }
    Ok(())
}

fn kick(shared: &Shared, kick: Kick) -> Result<Option<Value>, Problem> {
    let name = match (&kick.player.id, &kick.player.name) {
        (Some(id), _) => shared.players.name_of_uuid(Uuid::parse_str(id).map_err(wrong)?),
        (None, Some(name)) => shared.players.uuid_of(name).map(|p| p.1),
        _ => None,
    };
    let Some((entity, spelt)) = name.and_then(|n| shared.players.entity_of(&n)) else { return Ok(None) };
    match kick.message.and_then(Text::component) {
        None => drop(shared.players.kick(&spelt, "Kicked by an operator")),
        Some(Tag::String(said)) => drop(shared.players.kick(&spelt, &said)),
        Some(said) => shared.players.send_to(entity, crate::recipebook::framed(<titan_protocol::packets::play::PlayDisconnect as titan_protocol::Packet>::ID, &crate::nbt::write_network(&said))),
    }
    Ok(Some(json!({ "id": shared.players.uuid_of(&spelt).map(|p| p.0.to_string()).or(kick.player.id), "name": spelt })))
}

fn announce(shared: &Shared, said: Announcement) -> Result<bool, Problem> {
    let Some(text) = said.message.component() else { return Ok(false) };
    let packet = crate::players::frame(&titan_protocol::packets::play::SystemChatNbt { nbt: crate::nbt::write_network(&text), overlay: said.overlay });
    match said.to {
        Some(people) if people.is_empty() => return Ok(false),
        Some(people) => {
            for p in people {
                let name = match (&p.id, &p.name) {
                    (Some(id), _) => shared.players.name_of_uuid(Uuid::parse_str(id).map_err(wrong)?),
                    (None, name) => name.clone(),
                };
                if let Some((entity, _)) = name.and_then(|n| shared.players.entity_of(&n)) {
                    shared.players.send_to(entity, packet.clone());
                }
            }
        }
        None => {
            if let Tag::String(line) = &text {
                tracing::info!("{line}");
            }
            shared.players.broadcast_everywhere(packet);
        }
    }
    Ok(true)
}

fn status(shared: &Shared) -> Value {
    json!({ "started": true, "players": players(shared), "version": { "name": titan_protocol::GAME_VERSION, "protocol": titan_protocol::PROTOCOL_VERSION } })
}

fn players(shared: &Shared) -> Value {
    shared.players.everyone().iter().map(|p| json!({ "id": p.0.to_string(), "name": p.2 })).collect()
}

/// The settings: each by name, what it is given as, and what it is now.
fn setting(shared: &Shared, name: &str) -> Option<(&'static str, Value)> {
    let live = &shared.live;
    Some(match name {
        "autosave" => ("enable", json!(crate::server::saving())),
        "difficulty" => ("difficulty", json!(shared.rules.difficulty_name())),
        "enforce_allowlist" => ("enforce", json!(live.enforce_whitelist())),
        "use_allowlist" => ("use", json!(access::whitelist_on())),
        "max_players" => ("max", json!(shared.players.max())),
        "pause_when_empty_seconds" => ("seconds", json!(live.pause_when_empty_seconds())),
        "player_idle_timeout" => ("seconds", json!(crate::players::idle_minutes())),
        "allow_flight" => ("allow", json!(live.allow_flight())),
        "motd" => ("message", json!(*live.motd())),
        "spawn_protection_radius" => ("radius", json!(live.spawn_protection())),
        "force_game_mode" => ("force", json!(live.force_gamemode())),
        "game_mode" => ("mode", json!(MODES.get(shared.players.default_game_mode() as usize).unwrap_or(&MODES[0]))),
        "view_distance" => ("distance", json!(live.view_distance())),
        "simulation_distance" => ("distance", json!(live.simulation_distance())),
        "accept_transfers" => ("accept", json!(live.accept_transfers())),
        "status_heartbeat_interval" => ("seconds", json!(HEARTBEAT.load(Relaxed))),
        "operator_user_permission_level" => ("level", json!(access::usual_op_level())),
        "hide_online_players" => ("hide", json!(live.hide_online_players())),
        "status_replies" => ("enable", json!(live.server_list())),
        "entity_broadcast_range" => ("percentage_points", json!(live.entity_broadcast_range_percentage())),
        _ => return None,
    })
}

fn set(shared: &Shared, name: &str, param: &'static str, params: Option<&Value>) -> Result<(), Problem> {
    let live = &shared.live;
    let yes = || given::<bool>(params, param);
    // (Below nought is as good as nought.)
    let number = || given::<i32>(params, param).map(|n| n.max(0) as u32);
    let distance = || number().map(|n| n.clamp(2, 32) as u8);
    match name {
        "autosave" => drop(crate::server::set_saving(yes()?)),
        "difficulty" => {
            let to: String = given(params, param)?;
            if !crate::gamerules::DIFFICULTIES.contains(&to.as_str()) {
                return Err(wrong(format!("Unknown element name:{to}")));
            }
            command(shared, &format!("difficulty {to}"));
        }
        "enforce_allowlist" => {
            let on = yes()?;
            live.set_enforce_whitelist(on);
            crate::config::keep(|c| c.enforce_whitelist = on);
            crate::commands::kick_unlisted(shared);
        }
        "use_allowlist" => {
            let on = yes()?;
            access::set_whitelist(on);
            crate::config::keep(|c| c.whitelist = on);
            crate::commands::kick_unlisted(shared);
        }
        "max_players" => {
            let most = number()?.max(1);
            shared.players.set_max(most as usize);
            crate::config::keep(|c| c.max_players = most);
        }
        "pause_when_empty_seconds" => {
            let seconds = number()?;
            live.set_pause_when_empty_seconds(seconds);
            crate::config::keep(|c| c.pause_when_empty_seconds = seconds);
        }
        "player_idle_timeout" => {
            let minutes = number()?;
            crate::players::set_idle_minutes(minutes);
            crate::config::keep(|c| c.player_idle_timeout = minutes);
        }
        "allow_flight" => {
            let on = yes()?;
            live.set_allow_flight(on);
            crate::config::keep(|c| c.allow_flight = on);
        }
        "motd" => {
            let text: String = given(params, param)?;
            live.set_motd(&text);
            crate::config::keep(|c| c.motd = text);
        }
        "spawn_protection_radius" => {
            let radius = number()?;
            live.set_spawn_protection(radius);
            crate::config::keep(|c| c.spawn_protection = radius);
        }
        "force_game_mode" => {
            let on = yes()?;
            live.set_force_gamemode(on);
            shared.players.force_game_mode(on);
            crate::config::keep(|c| c.force_gamemode = on);
            if on {
                command(shared, &format!("defaultgamemode {}", MODES[shared.players.default_game_mode().clamp(0, 3) as usize]));
            }
        }
        "game_mode" => {
            let to: String = given(params, param)?;
            if !MODES.contains(&to.as_str()) {
                return Err(wrong(format!("Unknown element name:{to}")));
            }
            command(shared, &format!("defaultgamemode {to}"));
            crate::config::keep(|c| c.default_gamemode = to);
        }
        "view_distance" => {
            let chunks = distance()?;
            live.set_view_distance(chunks);
            crate::config::keep(|c| c.view_distance = chunks);
        }
        "simulation_distance" => {
            let chunks = distance()?;
            live.set_simulation_distance(chunks);
            crate::config::keep(|c| c.simulation_distance = chunks);
        }
        "accept_transfers" => {
            let on = yes()?;
            live.set_accept_transfers(on);
            crate::config::keep(|c| c.accept_transfers = on);
        }
        "status_heartbeat_interval" => {
            let seconds = number()?;
            HEARTBEAT.store(seconds, Relaxed);
            crate::config::keep(|c| c.status_heartbeat_seconds = seconds);
        }
        "operator_user_permission_level" => {
            let level = given::<u8>(params, param)?;
            if !(1..=4).contains(&level) {
                return Err(wrong("Permission level must be from 1 to 4"));
            }
            access::set_op_level(level);
            crate::config::keep(|c| c.op_permission_level = level);
            for name in shared.players.names().iter().filter(|n| access::is_op(n)) {
                crate::commands::send_permissions(shared, name);
            }
        }
        "hide_online_players" => {
            let on = yes()?;
            live.set_hide_online_players(on);
            crate::config::keep(|c| c.hide_online_players = on);
        }
        "status_replies" => {
            let on = yes()?;
            live.set_server_list(on);
            crate::config::keep(|c| c.server_list = on);
        }
        "entity_broadcast_range" => {
            let percent = number()?.clamp(10, 1000);
            live.set_entity_broadcast_range_percentage(percent);
            crate::config::keep(|c| c.entity_broadcast_range_percentage = percent);
        }
        _ => {}
    }
    Ok(())
}

/// Does what is asked and gives back the answer. (It may wait for the account service.)
fn apply(shared: &Shared, method: &str, params: Option<&Value>) -> Result<Value, Problem> {
    if let Some(name) = method.strip_prefix("serversettings/") {
        let (name, setting_it) = name.strip_suffix("/set").map_or((name, false), |n| (n, true));
        let (param, now) = setting(shared, name).ok_or_else(|| (NO_SUCH_METHOD, format!("Method not found: {method}")))?;
        if !setting_it {
            nothing(params)?;
            return Ok(now);
        }
        set(shared, name, param, params)?;
        return Ok(setting(shared, name).map_or(Value::Null, |s| s.1));
    }
    Ok(match method {
        "allowlist" => {
            nothing(params)?;
            allowlist(shared)
        }
        "allowlist/set" => {
            let new = all(shared, &given::<Vec<Person>>(params, "players")?)?;
            for old in access::names_on(List::Whitelist).iter().filter(|o| !new.iter().any(|n| n.eq_ignore_ascii_case(o))) {
                put(List::Whitelist, old, false)?;
            }
            new.iter().try_for_each(|n| put(List::Whitelist, n, true))?;
            crate::commands::kick_unlisted(shared);
            allowlist(shared)
        }
        "allowlist/add" => {
            all(shared, &given::<Vec<Person>>(params, "add")?)?.iter().try_for_each(|n| put(List::Whitelist, n, true))?;
            allowlist(shared)
        }
        "allowlist/remove" => {
            all(shared, &given::<Vec<Person>>(params, "remove")?)?.iter().try_for_each(|n| put(List::Whitelist, n, false))?;
            crate::commands::kick_unlisted(shared);
            allowlist(shared)
        }
        "allowlist/clear" => {
            nothing(params)?;
            access::names_on(List::Whitelist).iter().try_for_each(|n| put(List::Whitelist, n, false))?;
            allowlist(shared)
        }
        "bans" => {
            nothing(params)?;
            bans(shared)
        }
        "bans/set" | "bans/add" => {
            let setting_it = method == "bans/set";
            let new: Vec<Ban> = given::<Vec<Banning>>(params, if setting_it { "bans" } else { "add" })?.iter().map(|b| b.of_player(shared)).collect::<Result<Vec<_>, _>>()?.into_iter().flatten().collect();
            let old = access::bans(List::Banned);
            if setting_it {
                old.iter().filter(|o| !new.iter().any(|n| n.who.eq_ignore_ascii_case(&o.who))).try_for_each(|o| put(List::Banned, &o.who, false))?;
            }
            new.iter().filter(|n| !setting_it || !old.contains(n)).try_for_each(|n| ban(shared, List::Banned, n))?;
            bans(shared)
        }
        "bans/remove" => {
            all(shared, &given::<Vec<Person>>(params, "remove")?)?.iter().try_for_each(|n| put(List::Banned, n, false))?;
            bans(shared)
        }
        "bans/clear" => {
            nothing(params)?;
            access::bans(List::Banned).iter().try_for_each(|b| put(List::Banned, &b.who, false))?;
            bans(shared)
        }
        "ip_bans" => {
            nothing(params)?;
            ip_bans()
        }
        "ip_bans/set" | "ip_bans/add" => {
            let setting_it = method == "ip_bans/set";
            let mut new = Vec::new();
            for b in given::<Vec<Banning>>(params, if setting_it { "banlist" } else { "add" })? {
                let ip = b.ip.as_deref().and_then(|ip| ip.parse::<std::net::IpAddr>().ok());
                let on = || {
                    let player = b.player.as_ref().filter(|_| !setting_it)?;
                    let name = player.id.as_deref().and_then(|id| shared.players.name_of_uuid(Uuid::parse_str(id).ok()?)).or(player.name.clone())?;
                    shared.players.ip_of(&name)
                };
                if let Some(ip) = ip.or_else(on) {
                    new.push(b.of(ip.to_string())?);
                }
            }
            let old = access::bans(List::BannedIps);
            if setting_it {
                old.iter().filter(|o| !new.iter().any(|n| n.who == o.who)).try_for_each(|o| put(List::BannedIps, &o.who, false))?;
            }
            new.iter().filter(|n| !setting_it || !old.contains(n)).try_for_each(|n| ban(shared, List::BannedIps, n))?;
            ip_bans()
        }
        "ip_bans/remove" => {
            // (Written the way they are kept, however that is given.)
            given::<Vec<String>>(params, "ip")?.iter().try_for_each(|ip| put(List::BannedIps, &ip.parse::<std::net::IpAddr>().map_or(ip.clone(), |ip| ip.to_string()), false))?;
            ip_bans()
        }
        "ip_bans/clear" => {
            nothing(params)?;
            access::bans(List::BannedIps).iter().try_for_each(|b| put(List::BannedIps, &b.who, false))?;
            ip_bans()
        }
        "players" => {
            nothing(params)?;
            players(shared)
        }
        "players/kick" => given::<Vec<Kick>>(params, "kick")?.into_iter().map(|k| kick(shared, k)).collect::<Result<Vec<_>, _>>()?.into_iter().flatten().collect(),
        "operators" => {
            nothing(params)?;
            operators(shared)
        }
        "operators/set" | "operators/add" => {
            let setting_it = method == "operators/set";
            let mut new = Vec::new();
            for o in given::<Vec<Operator>>(params, if setting_it { "operators" } else { "add" })? {
                if let Some(name) = who(shared, &o.player)? {
                    new.push((name, o.level, o.bypass));
                }
            }
            if setting_it {
                access::operators_now().iter().filter(|o| !new.iter().any(|n| n.0.eq_ignore_ascii_case(&o.0))).try_for_each(|o| deop(shared, &o.0))?;
            }
            new.iter().try_for_each(|(name, level, bypass)| op(shared, name, *level, *bypass))?;
            operators(shared)
        }
        "operators/remove" => {
            all(shared, &given::<Vec<Person>>(params, "remove")?)?.iter().try_for_each(|n| deop(shared, n))?;
            operators(shared)
        }
        "operators/clear" => {
            nothing(params)?;
            access::operators_now().iter().try_for_each(|o| deop(shared, &o.0))?;
            operators(shared)
        }
        "server/status" => {
            nothing(params)?;
            status(shared)
        }
        "server/stop" => {
            nothing(params)?;
            shared.stop_requested.notify_one();
            json!(true)
        }
        "server/system_message" => json!(announce(shared, given(params, "message")?)?),
        "gamerules" => {
            nothing(params)?;
            shared.rules.names().filter_map(|n| Some(typed_rule(n, &shared.rules.get(n)?))).collect()
        }
        "gamerules/update" => {
            #[derive(Deserialize)]
            struct Update {
                key: String,
                value: Value,
            }
            let update: Update = given(params, "gamerule")?;
            let name = crate::script::bare(&update.key);
            let (rule, now) = crate::commands::set_rule(shared, name, &update.value.to_string()).map_err(wrong)?;
            typed_rule(rule, &now)
        }
        "rpc.discover" => {
            nothing(params)?;
            serde_json::from_str(include_str!("../data/management.json")).map_err(|e| failed(e.to_string()))?
        }
        _ => return Err((NO_SUCH_METHOD, format!("Method not found: {method}"))),
    })
}

fn error(id: Value, (code, message): (i64, &str), about: &str) -> Value {
    let mut out = json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } });
    if !about.trim().is_empty() {
        out["error"]["data"] = json!(about);
    }
    out
}

/// Answers one request. (Nothing for what asks for no answer.)
async fn answer(shared: &Arc<Shared>, number: u32, asked: Value) -> Option<Value> {
    let id = asked.get("id").cloned();
    let method = asked.get("method").and_then(Value::as_str).map(str::to_owned);
    // (The server asks nothing itself, so there is nothing for an answer to be to.)
    let answers = asked.get("result").is_some() || asked.get("error").is_some();
    let Some(method) = method.filter(|_| !answers) else {
        return if answers && asked.get("method").is_none() { None } else { Some(error(id.unwrap_or_default(), INVALID_REQUEST, "")) };
    };
    if id.as_ref().is_some_and(|id| !id.is_null() && !id.is_number() && !id.is_string()) {
        return Some(error(Value::Null, INVALID_REQUEST, "Invalid request id - only String, Number and NULL supported"));
    }
    let params = asked.get("params").cloned();
    let name = method.strip_prefix("minecraft:").unwrap_or(&method).to_owned();
    if name.contains('/') && !matches!(name.as_str(), "server/status") && !(name.starts_with("serversettings/") && !name.ends_with("/set")) {
        tracing::info!("§7Management connection #{number}: {name}");
    }
    let done = if name == "server/save" {
        match given::<bool>(params.as_ref(), "flush") {
            Ok(_) => {
                crate::server::save_world(shared, true).await;
                Ok(json!(true))
            }
            Err(problem) => Err(problem),
        }
    } else {
        let shared = shared.clone();
        tokio::task::spawn_blocking(move || apply(&shared, &name, params.as_ref())).await.unwrap_or_else(|_| Err((INTERNAL, String::new())))
    };
    let id = id?;
    Some(match done {
        Ok(result) => json!({ "jsonrpc": "2.0", "id": id, "result": result }),
        Err((kind, why)) => error(id, kind, &why),
    })
}

/// Answers one message, which may hold several requests.
async fn message(shared: &Arc<Shared>, number: u32, text: &[u8]) -> Option<Value> {
    match serde_json::from_slice(text) {
        Err(err) => Some(error(Value::Null, (-32700, "Parse error"), &err.to_string())),
        Ok(Value::Array(several)) => {
            let mut out = Vec::new();
            for one in several {
                out.extend(answer(shared, number, one).await);
            }
            // (A batch of nothing but notifications asks for no answer at all.)
            if out.is_empty() { None } else { Some(out.into()) }
        }
        Ok(one @ Value::Object(_)) => answer(shared, number, one).await,
        Ok(_) => Some(error(Value::Null, INVALID_REQUEST, "")),
    }
}

/// Who may come in: the secret, and the web pages that may bring it.
struct Door {
    secret: String,
    origins: Vec<String>,
}

impl Door {
    /// Why somebody is not let in, or whether they brought the secret as a web page must.
    fn check(&self, heads: &HashMap<String, String>) -> Result<bool, &'static str> {
        // (As long over a wrong one as over the right one.)
        let right = |key: &str| key.len() == self.secret.len() && key.bytes().zip(self.secret.bytes()).fold(0, |d, (a, b)| d | (a ^ b)) == 0;
        if let Some(key) = heads.get("authorization").and_then(|h| h.strip_prefix("Bearer ")) {
            return if right(key.trim()) { Ok(false) } else { Err("Invalid API key") };
        }
        let Some(key) = heads.get("sec-websocket-protocol").and_then(|h| h.strip_prefix("minecraft-v1,")) else { return Err("Missing API key") };
        if !heads.get("origin").is_some_and(|o| self.origins.contains(o)) {
            return Err("Origin Not Allowed");
        }
        if right(key.trim()) { Ok(true) } else { Err("Invalid API key") }
    }
}

/// The first request: what it asks for, and its headers by name in small letters.
async fn read_head<R: AsyncRead + Unpin>(r: &mut BufReader<R>) -> std::io::Result<(String, HashMap<String, String>)> {
    let mut lines = r.take(MOST_HEAD as u64).lines();
    let first = lines.next_line().await?.unwrap_or_default();
    let mut heads = HashMap::new();
    loop {
        match lines.next_line().await? {
            Some(line) if line.is_empty() => return Ok((first, heads)),
            Some(line) => {
                if let Some((name, value)) = line.split_once(':') {
                    heads.insert(name.trim().to_ascii_lowercase(), value.trim().to_owned());
                }
            }
            None => return Err(std::io::ErrorKind::UnexpectedEof.into()),
        }
    }
}

fn page(status: &str, body: &str) -> String {
    format!("HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len())
}

/// One frame of the socket's, as it is sent.
fn wrap(kind: u8, body: &[u8]) -> Vec<u8> {
    let mut out = vec![0x80 | kind];
    match body.len() {
        n @ 0..=125 => out.push(n as u8),
        n @ 126..=0xFFFF => {
            out.push(126);
            out.extend_from_slice(&(n as u16).to_be_bytes());
        }
        n => {
            out.push(127);
            out.extend_from_slice(&(n as u64).to_be_bytes());
        }
    }
    out.extend_from_slice(body);
    out
}

/// One frame as it comes: whether it is the last of its message, its kind, and what it holds.
async fn read_frame<R: AsyncRead + Unpin>(r: &mut R) -> std::io::Result<(bool, u8, Vec<u8>)> {
    let bad = || std::io::Error::from(std::io::ErrorKind::InvalidData);
    let (first, second) = (r.read_u8().await?, r.read_u8().await?);
    let length = match second & 0x7F {
        126 => u64::from(r.read_u16().await?),
        127 => r.read_u64().await?,
        n => u64::from(n),
    };
    // (Clients mask what they send, always.)
    if first & 0x70 != 0 || second & 0x80 == 0 || length > MOST as u64 || (first & 8 != 0 && length > 125) {
        return Err(bad());
    }
    let mut mask = [0; 4];
    r.read_exact(&mut mask).await?;
    let mut body = vec![0; length as usize];
    r.read_exact(&mut body).await?;
    body.iter_mut().zip(mask.iter().cycle()).for_each(|(b, m)| *b ^= m);
    Ok((first & 0x80 != 0, first & 15, body))
}

/// One program's connection, from its first request until it goes.
async fn serve<T: AsyncRead + AsyncWrite + Unpin + Send + 'static>(stream: T, shared: Arc<Shared>, door: Arc<Door>, from: String) -> std::io::Result<()> {
    static NUMBER: AtomicU32 = AtomicU32::new(0);
    let mut stream = BufReader::new(stream);
    let Ok(head) = tokio::time::timeout(Duration::from_secs(10), read_head(&mut stream)).await else { return Ok(()) };
    let (first, heads) = head?;
    let by_page = match door.check(&heads) {
        Ok(by_page) => by_page,
        Err(why) => {
            tracing::debug!("Management connection from {from} turned away: {why}");
            stream.write_all(page("401 Unauthorized", &json!({ "error": "Unauthorized", "message": why }).to_string()).as_bytes()).await?;
            return stream.shutdown().await;
        }
    };
    let path = first.split(' ').nth(1).unwrap_or_default().split('?').next().unwrap_or_default();
    let key = heads.get("sec-websocket-key").filter(|_| first.starts_with("GET ") && path == "/" && heads.get("upgrade").is_some_and(|u| u.eq_ignore_ascii_case("websocket")));
    let Some(key) = key else {
        stream.write_all(page(if path == "/" { "400 Bad Request" } else { "404 Not Found" }, "{}").as_bytes()).await?;
        return stream.shutdown().await;
    };
    let accept = crate::status::base64(&Sha1::digest(format!("{key}258EAFA5-E914-47DA-95CA-C5AB0DC85B11")));
    let kind = if by_page { "Sec-WebSocket-Protocol: minecraft-v1\r\n" } else { "" };
    stream.write_all(format!("HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: {accept}\r\n{kind}\r\n").as_bytes()).await?;
    stream.flush().await?;
    let number = NUMBER.fetch_add(1, Relaxed) + 1;
    tracing::info!("§7Management connection #{number} opened from {from}");

    let (mut r, w) = tokio::io::split(stream);
    let w = Arc::new(tokio::sync::Mutex::new(w));
    // Word of what happens goes out beside the answers.
    let news = BELL.get().map(|bell| {
        let (mut heard, w) = (bell.subscribe(), w.clone());
        tokio::spawn(async move {
            loop {
                match heard.recv().await {
                    Ok(said) => {
                        let mut w = w.lock().await;
                        if w.write_all(&wrap(1, said.as_bytes())).await.is_err() || w.flush().await.is_err() {
                            return;
                        }
                    }
                    Err(broadcast::error::RecvError::Lagged(_)) => {}
                    Err(broadcast::error::RecvError::Closed) => return,
                }
            }
        })
    });
    let ended = async {
        // What has come of a message sent in pieces, and whether it is text.
        let mut whole: Option<(bool, Vec<u8>)> = None;
        loop {
            let (last, kind, body) = read_frame(&mut r).await?;
            let reply = match kind {
                0..=2 => {
                    match &mut whole {
                        Some((_, so_far)) if kind == 0 && so_far.len() + body.len() <= MOST => so_far.extend(body),
                        None if kind != 0 => whole = Some((kind == 1, body)),
                        _ => return Err(std::io::ErrorKind::InvalidData.into()),
                    }
                    match whole.take_if(|_| last) {
                        Some((true, text)) => message(&shared, number, &text).await.map(|said| wrap(1, said.to_string().as_bytes())),
                        _ => None,
                    }
                }
                8 => {
                    let mut w = w.lock().await;
                    w.write_all(&wrap(8, &body)).await?;
                    return w.shutdown().await;
                }
                9 => Some(wrap(10, &body)),
                _ => None,
            };
            if let Some(reply) = reply {
                let mut w = w.lock().await;
                w.write_all(&reply).await?;
                w.flush().await?;
            }
        }
    }
    .await;
    if let Some(news) = news {
        news.abort();
    }
    tracing::info!("§7Management connection #{number} closed");
    ended
}

/// The certificate and its key, out of a PEM file with both.
#[cfg(feature = "online")]
fn certificate(path: &str) -> Result<tokio_rustls::TlsAcceptor, String> {
    use tokio_rustls::rustls::pki_types::{CertificateDer, PrivateKeyDer, pem::PemObject};
    use tokio_rustls::rustls::ServerConfig;
    if path.is_empty() {
        return Err("management_tls is on, but management_tls_file is not set".to_owned());
    }
    let pem = std::fs::read(path).map_err(|e| format!("could not read {path}: {e}"))?;
    let chain: Vec<_> = CertificateDer::pem_slice_iter(&pem).collect::<Result<_, _>>().map_err(|e| format!("{path}: {e}"))?;
    let key = PrivateKeyDer::from_pem_slice(&pem).map_err(|e| format!("{path} has no private key that can be read: {e}"))?;
    // (The library would rather have a far bigger one; this is what logging in uses as well.)
    #[allow(deprecated)]
    let config = ServerConfig::builder().with_no_client_auth().with_single_cert(chain, key).map_err(|e| format!("{path}: {e}"))?;
    Ok(Arc::new(config).into())
}

/// Forty letters and digits nobody can guess.
pub fn new_secret() -> String {
    const LETTERS: &[u8; 62] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789";
    let mut out = String::with_capacity(40);
    while out.len() < 40 {
        // (Six bits at a time, but for the two bytes every such id has alike, and none past the last letter.)
        out.extend(Uuid::new_v4().as_bytes().iter().enumerate().filter(|(i, _)| !matches!(i, 6 | 8)).map(|(_, b)| usize::from(b & 63)).filter_map(|i| LETTERS.get(i)).map(|b| char::from(*b)));
    }
    out.truncate(40);
    out
}

/// Listens for programs until the server stops.
pub async fn listen(shared: Arc<Shared>) {
    READY.store(false, Relaxed);
    let config = &shared.config;
    let secret = match config.management_secret.clone() {
        none if none.is_empty() => {
            let secret = new_secret();
            crate::config::keep(|c| c.management_secret = secret.clone());
            tracing::info!("§7Made a secret for the management server: management_secret in titan.toml");
            secret
        }
        secret => secret,
    };
    #[cfg(feature = "online")]
    let tls = match config.management_tls.then(|| certificate(&config.management_tls_file)).transpose() {
        Ok(tls) => tls,
        Err(why) => return tracing::error!("The management server is not started: {why}"),
    };
    #[cfg(not(feature = "online"))]
    if config.management_tls {
        return tracing::error!("The management server is not started: management_tls is on, but this build does not include it");
    }
    let listener = match TcpListener::bind((config.management_host.as_str(), config.management_port)).await {
        Ok(listener) => listener,
        Err(err) => return tracing::error!("The management server could not listen on {}:{}: {err}", config.management_host, config.management_port),
    };
    if let Ok(at) = listener.local_addr() {
        tracing::info!("§7Management server listening on {at}{}", if config.management_tls { "" } else { ", without encryption" });
    }
    let _ = BELL.set(broadcast::channel(256).0);
    HEARTBEAT.store(config.status_heartbeat_seconds, Relaxed);
    let door = Arc::new(Door { secret, origins: config.management_allowed_origins.split(',').map(|o| o.trim().to_owned()).filter(|o| !o.is_empty()).collect() });
    READY.store(true, Relaxed);
    let mut second = tokio::time::interval(Duration::from_secs(1));
    let mut since = 0;
    loop {
        tokio::select! {
            accepted = listener.accept() => {
                let Ok((stream, peer)) = accepted else {
                    // (Out of file handles, most likely: the others have a moment to finish.)
                    tokio::time::sleep(Duration::from_millis(200)).await;
                    continue;
                };
                let _ = stream.set_nodelay(true);
                let from = if config.log_ips { peer.ip().to_string() } else { "a hidden address".to_owned() };
                let (shared, door) = (shared.clone(), door.clone());
                #[cfg(feature = "online")]
                if let Some(tls) = tls.clone() {
                    tokio::spawn(async move {
                        match tokio::time::timeout(Duration::from_secs(10), tls.accept(stream)).await {
                            Ok(Ok(stream)) => drop(serve(stream, shared, door, from).await),
                            Ok(Err(err)) => tracing::debug!("Management connection from {from} without encryption: {err}"),
                            Err(_) => {}
                        }
                    });
                    continue;
                }
                tokio::spawn(serve(stream, shared, door, from));
            }
            _ = second.tick() => {
                since += 1;
                let every = HEARTBEAT.load(Relaxed);
                if every > 0 && since >= every {
                    since = 0;
                    tell("server/status", || Some(status(&shared)));
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::DuplexStream;

    const SECRET: &str = "abcdefghijABCDEFGHIJ0123456789abcdefghij";

    async fn knock(shared: &Arc<Shared>, heads: &str) -> (DuplexStream, String) {
        let (mut mine, theirs) = tokio::io::duplex(1 << 20);
        let door = Arc::new(Door { secret: SECRET.to_owned(), origins: vec!["https://panel.example".to_owned()] });
        tokio::spawn(serve(theirs, shared.clone(), door, "a test".to_owned()));
        mine.write_all(format!("GET / HTTP/1.1\r\nHost: x\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Version: 13\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\n{heads}\r\n").as_bytes()).await.unwrap();
        let mut said = Vec::new();
        while !said.ends_with(b"\r\n\r\n") {
            said.push(mine.read_u8().await.unwrap());
        }
        (mine, String::from_utf8(said).unwrap())
    }

    /// Sends one frame as a client does, masked.
    async fn send(s: &mut DuplexStream, first: u8, body: &[u8]) {
        let mut out = vec![first, 0x80 | 126];
        out.extend_from_slice(&(body.len() as u16).to_be_bytes());
        out.extend_from_slice(&[1, 2, 3, 4]);
        out.extend(body.iter().zip([1u8, 2, 3, 4].iter().cycle()).map(|(b, m)| b ^ m));
        s.write_all(&out).await.unwrap();
    }

    async fn hear(s: &mut DuplexStream) -> Value {
        assert_eq!(s.read_u8().await.unwrap(), 0x81);
        let length = match s.read_u8().await.unwrap() {
            126 => usize::from(s.read_u16().await.unwrap()),
            127 => s.read_u64().await.unwrap() as usize,
            n => usize::from(n),
        };
        let mut body = vec![0; length];
        s.read_exact(&mut body).await.unwrap();
        serde_json::from_slice(&body).unwrap()
    }

    async fn ask(s: &mut DuplexStream, method: &str, params: Value) -> Value {
        send(s, 0x81, json!({ "jsonrpc": "2.0", "id": 7, "method": method, "params": params }).to_string().as_bytes()).await;
        loop {
            let said = hear(s).await;
            if said.get("id").is_some() {
                assert_eq!(said["id"], 7);
                return if said.get("result").is_some() { said["result"].clone() } else { said["error"].clone() };
            }
        }
    }

    #[tokio::test]
    async fn only_those_with_the_secret_come_in() {
        let shared = crate::script::tests::flat(None);
        for (heads, why) in [
            (String::new(), "Missing API key"),
            ("Authorization: Bearer nonsense\r\n".to_owned(), "Invalid API key"),
            (format!("Sec-WebSocket-Protocol: minecraft-v1,{SECRET}\r\n"), "Origin Not Allowed"),
            (format!("Origin: https://evil.example\r\nSec-WebSocket-Protocol: minecraft-v1,{SECRET}\r\n"), "Origin Not Allowed"),
        ] {
            let (mut s, head) = knock(&shared, &heads).await;
            let mut body = String::new();
            s.read_to_string(&mut body).await.unwrap();
            assert!(head.starts_with("HTTP/1.1 401 ") && body.contains(why), "{head}{body}");
        }
        let (_, head) = knock(&shared, &format!("Origin: https://panel.example\r\nSec-WebSocket-Protocol: minecraft-v1,{SECRET}\r\n")).await;
        assert!(head.starts_with("HTTP/1.1 101 ") && head.contains("Sec-WebSocket-Protocol: minecraft-v1\r\n"));
        // (The key and its answer are the standard's own example.)
        assert!(head.contains("Sec-WebSocket-Accept: s3pPLMBiTxaQ9kYGzzhZRbK+xOo=\r\n"), "{head}");
        let secret = new_secret();
        assert!(secret.len() == 40 && secret.bytes().all(|b| b.is_ascii_alphanumeric()) && secret != new_secret());
    }

    #[tokio::test]
    async fn server_started_is_told_once() {
        let _guard = BELL_TEST.lock().unwrap_or_else(|e| e.into_inner());
        let mut heard = bell();
        tell("server/started", || None);
        tell("server/started", || None);
        let mut count = 0;
        while let Ok(said) = heard.try_recv() {
            if said.contains("minecraft:notification/server/started") {
                count += 1;
            }
        }
        assert_eq!(count, 1);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn it_answers_as_the_game_does_and_tells_of_what_happens() {
        let _guard = BELL_TEST.lock().unwrap_or_else(|e| e.into_inner());
        let _ = BELL.set(broadcast::channel(256).0);
        let shared = crate::script::tests::flat(None);
        let amy = crate::script::tests::player(&shared, "Amy", (0.5, -60.0, 0.5));
        let (mut s, _) = knock(&shared, &format!("Authorization: Bearer {SECRET}\r\n")).await;
        let s = &mut s;
        assert_eq!(ask(s, "minecraft:players", json!([])).await, json!([{ "id": amy.to_string(), "name": "Amy" }]));
        assert_eq!(ask(s, "minecraft:server/status", json!([])).await["version"]["name"], titan_protocol::GAME_VERSION);
        // Everything it says there is to ask for and change is there.
        let all = ask(s, "minecraft:rpc.discover", json!([])).await;
        let names: Vec<&str> = all["methods"].as_array().unwrap().iter().filter_map(|m| m["name"].as_str()).collect();
        // All 89 methods of the game's spec, plus rpc.discover itself: 90 calls.
        assert_eq!(names.len(), 89);
        let notices: Vec<&str> = names.iter().copied().filter(|n| n.contains("notification/")).collect();
        assert_eq!(notices.len(), 21);
        for name in ["server/started", "world/upgrade_started", "world/upgrade_progress", "world/upgrade_finished", "world/upgrade_failed"] {
            let full = format!("minecraft:notification/{name}");
            assert!(notices.contains(&full.as_str()), "{name}");
        }
        for name in names.iter().filter(|n| !n.contains("notification/")) {
            // (One thing too many: nothing is done.)
            let answer = ask(s, name, json!([1, 2])).await;
            assert_eq!(answer["code"], -32602, "{name}: {answer}");
        }
        // Every setting takes what it is told and says so.
        for (name, param, to) in [("view_distance", "distance", json!(5)), ("simulation_distance", "distance", json!(4)), ("max_players", "max", json!(3)), ("motd", "message", json!("Hello")), ("allow_flight", "allow", json!(true)), ("spawn_protection_radius", "radius", json!(9)), ("game_mode", "mode", json!("adventure")), ("force_game_mode", "force", json!(true)), ("difficulty", "difficulty", json!("hard")), ("accept_transfers", "accept", json!(true)), ("hide_online_players", "hide", json!(true)), ("status_replies", "enable", json!(false)), ("entity_broadcast_range", "percentage_points", json!(50)), ("pause_when_empty_seconds", "seconds", json!(7)), ("enforce_allowlist", "enforce", json!(false))] {
            let method = format!("minecraft:serversettings/{name}");
            assert_eq!(ask(s, &format!("{method}/set"), json!({ param: to })).await, to, "{name}");
            assert_eq!(ask(s, &method, json!([])).await, to, "{name}");
        }
        assert_eq!((shared.live.view_distance(), shared.players.max(), shared.rules.difficulty()), (5, 3, 3));
        let rule = json!({ "type": "boolean", "key": "minecraft:keep_inventory", "value": true });
        assert_eq!(ask(s, "minecraft:gamerules/update", json!([{ "key": "minecraft:keep_inventory", "value": true }])).await, rule);
        assert!(ask(s, "minecraft:gamerules", json!([])).await.as_array().unwrap().contains(&rule));
        assert_eq!(ask(s, "minecraft:gamerules/update", json!([{ "key": "minecraft:keep_inventory", "value": 3 }])).await["code"], -32602);
        assert_eq!(ask(s, "minecraft:nothing", json!([])).await["code"], -32601);
        assert_eq!(ask(s, "minecraft:server/system_message", json!([{ "message": { "translatable": "chat.type.text", "translatableParams": ["a", "b"] }, "overlay": false }])).await, true);
        assert_eq!(ask(s, "minecraft:players/kick", json!([[{ "player": { "name": "amy" } }, { "player": { "name": "Nobody" } }]])).await.as_array().unwrap().len(), 1);
        // Several at once, one of which wants no answer; what is no JSON; and a message in pieces.
        send(s, 0x81, br#"[{"id":1,"method":"minecraft:players"},{"method":"minecraft:players"},5]"#).await;
        assert_eq!(hear(s).await.as_array().unwrap().len(), 2);
        assert_eq!(ask(s, "minecraft:players", json!({})).await, json!([{ "id": amy.to_string(), "name": "Amy" }]));
        // A batch of only notifications sends no frame at all.
        send(s, 0x81, br#"[{"jsonrpc":"2.0","method":"minecraft:players"},{"jsonrpc":"2.0","method":"minecraft:players"}]"#).await;
        send(s, 0x89, b"hi").await;
        assert_eq!((s.read_u8().await.unwrap(), s.read_u8().await.unwrap(), s.read_u16().await.unwrap()), (0x8A, 2, u16::from_be_bytes(*b"hi")));
        send(s, 0x81, b"{nonsense").await;
        assert_eq!(hear(s).await["error"]["code"], -32700);
        send(s, 0x01, br#"{"id":"x","method":"#).await;
        send(s, 0x89, b"hi").await;
        assert_eq!((s.read_u8().await.unwrap(), s.read_u8().await.unwrap(), s.read_u16().await.unwrap()), (0x8A, 2, u16::from_be_bytes(*b"hi")));
        send(s, 0x80, br#""serversettings/max_players"}"#).await;
        // Notifications from earlier rule changes may arrive before this answer.
        let reply = loop {
            let said = hear(s).await;
            if said.get("id") == Some(&json!("x")) {
                break said;
            }
        };
        assert_eq!(reply, json!({ "jsonrpc": "2.0", "id": "x", "result": 3 }));
        // Word of what happens comes by itself. (Other tests' too.)
        player("players/joined", "Zed", Uuid::from_u128(5));
        loop {
            let said = hear(s).await;
            if said["method"] == "minecraft:notification/players/joined" && said["params"][0]["name"] == "Zed" {
                assert_eq!(said["params"], json!([{ "id": Uuid::from_u128(5).to_string(), "name": "Zed" }]));
                break;
            }
        }
        send(s, 0x88, b"").await;
        assert_eq!(s.read_u8().await.unwrap(), 0x88);
    }
}
