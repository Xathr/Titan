//! More of what plugins may listen for. Nothing here is asked, noted or worked out unless some
//! plugin does (see [`listens`]).

use std::cell::Cell;
use std::collections::HashSet;
use std::sync::{Arc, Mutex, MutexGuard};

use uuid::Uuid;

use super::{happening, listens};
use crate::menu::Stack;
use crate::state::Shared;

type Pos = (i32, i32, i32);

const HELD: u64 = 1 << 25;
const SNEAK: u64 = 1 << 26;
const SPRINT: u64 = 1 << 27;
const MODE: u64 = 1 << 28;
const EAT: u64 = 1 << 29;
pub const FOOD: u64 = 1 << 30;
const CONSOLE: u64 = 1 << 31;
const PING: u64 = 1 << 32;
const SKY: u64 = 1 << 33;
const BORN: u64 = 1 << 34;
const SWAP: u64 = 1 << 35;
const KICK: u64 = 1 << 36;
const BED: u64 = 1 << 37;
const LAUNCH: u64 = 1 << 38;
const LAND: u64 = 1 << 39;
const DECAY: u64 = 1 << 40;
const GROW: u64 = 1 << 41;
const FORM: u64 = 1 << 42;
const CHUNK: u64 = 1 << 43;

// Paper and Spigot events told of by `happening` (bits 45..58, in `java.rs` after `DIG`). Each
// `what` below is matched by the same name in `Host.java` / `News.java` / `More.java` and its bit
// is set there for the event classes a plugin listens for.
/// `io.papermc.paper.event.player.PlayerStopUsingItemEvent`.
pub const STOP_USING_ITEM: u64 = 1 << 45;
/// `com.destroystokyo.paper.event.player.PlayerLaunchProjectileEvent`.
pub const LAUNCH_PROJECTILE: u64 = 1 << 46;
/// `io.papermc.paper.event.player.PlayerFailMoveEvent`.
pub const FAIL_MOVE: u64 = 1 << 47;
/// `io.papermc.paper.event.player.PlayerShearBlockEvent`.
pub const SHEAR_BLOCK: u64 = 1 << 48;
/// `com.destroystokyo.paper.event.entity.EntityKnockbackEvent`.
pub const KNOCKBACK: u64 = 1 << 49;
/// `io.papermc.paper.event.entity.EntityMoveEvent`.
pub const ENTITY_MOVE: u64 = 1 << 50;
/// `org.bukkit.event.player.PlayerVelocityEvent`.
pub const VELOCITY: u64 = 1 << 51;
/// `org.bukkit.event.entity.EntityAirChangeEvent`.
pub const AIR_CHANGE: u64 = 1 << 52;
/// `org.bukkit.event.server.BroadcastMessageEvent`.
pub const BROADCAST: u64 = 1 << 53;
/// `io.papermc.paper.event.block.AnvilDamagedEvent`.
pub const ANVIL_DAMAGED: u64 = 1 << 54;
/// `org.bukkit.event.player.PluginMessageEvent`.
pub const PLUGIN_MESSAGE: u64 = 1 << 55;
/// `org.bukkit.event.player.PlayerCommandPreprocessEvent`.
pub const COMMAND_PREPROCESS: u64 = 1 << 56;
/// `org.bukkit.event.player.PlayerRegisterChannelEvent` and `org.bukkit.event.player.PlayerUnregisterChannelEvent`.
pub const CHANNEL_CHANGED: u64 = 1 << 57;
/// `com.destroystokyo.paper.event.server.ServerLoadEvent`.
pub const SERVER_LOAD: u64 = 1 << 58;

fn item(stack: &Stack) -> String {
    super::looks::stack_text(&stack.to_raw()).unwrap_or_default()
}

fn stop_using_item_about(who: Uuid, off_hand: bool, stack: &Stack) -> String {
    format!("{who} {off_hand}\n{}", item(stack))
}

fn launch_projectile_about(who: Uuid, kind: &str, off_hand: bool, stack: &Stack) -> String {
    format!("{who} {kind} {off_hand}\n{}", item(stack))
}

fn coords(at: (f64, f64, f64)) -> String {
    format!("{:.3} {:.3} {:.3}", at.0, at.1, at.2)
}

/// A player turns to another hotbar slot. True if a plugin would have them stay.
pub fn turned_to(who: Uuid, from: u8, to: u8) -> bool {
    from != to && happening(HELD, "held", || format!("{who} {from} {to}")) == "no"
}

/// A player starts or stops sneaking, or sprinting.
pub fn crouched(who: Uuid, on: bool) {
    happening(SNEAK, "sneak", || format!("{who} {on}"));
}

pub fn ran(who: Uuid, on: bool) {
    happening(SPRINT, "sprint", || format!("{who} {on}"));
}

/// A player is about to be put in another game mode. True if a plugin stopped it.
pub fn mode(shared: &Shared, name: &str, to: i32) -> bool {
    listens(MODE)
        && shared.players.plugin_view(name).is_some_and(|v| v.game_mode != to && happening(MODE, "mode", || format!("{} {to}", v.uuid)) == "no")
}

/// Something is about to be eaten or drunk up. True if a plugin stopped it.
pub fn consumed(who: Uuid, stack: &Stack, off_hand: bool) -> bool {
    happening(EAT, "eat", || format!("{who} {off_hand}\n{}", item(stack))) == "no"
}

/// A player's food goes from one level to another: the one it is to go to.
pub fn fed(who: Uuid, from: i32, to: i32) -> i32 {
    match happening(FOOD, "food", || format!("{who} {to}")).as_str() {
        "no" => from,
        other => other.strip_prefix('=').and_then(|n| n.parse().ok()).unwrap_or(to),
    }
}

/// A line typed at the console: what is to be run of it, if anything.
pub fn typed(line: &str) -> Option<String> {
    let answer = happening(CONSOLE, "console", || format!("\n{}", line.trim().trim_start_matches('/')));
    match answer.strip_prefix('=') {
        Some(other) => Some(other.to_owned()),
        None if answer == "no" => None,
        None => Some(line.to_owned()),
    }
}

/// The answer to a client asking after the server, as plugins would have it; none if they would not answer.
pub fn asked_after(json: String, from: std::net::SocketAddr) -> Option<String> {
    if !listens(PING) {
        return Some(json);
    }
    let mut v: serde_json::Value = serde_json::from_str(&json).ok()?;
    let answer = happening(PING, "ping", || {
        let (players, version) = (&v["players"], &v["version"]);
        format!("{} {} {} {} {}\n{}\n{}", from.ip(), from.port(), players["online"], players["max"], version["protocol"], version["name"].as_str().unwrap_or(""), v["description"])
    });
    if answer == "no" {
        return None;
    }
    // "online max protocol shown", the version, the message, an icon if they gave one, and a name a line.
    let mut lines = answer.split('\n');
    let n: Vec<i64> = lines.next().unwrap_or("").split(' ').filter_map(|w| w.parse().ok()).collect();
    let (&[online, max, protocol, shown], Some(version), Some(said), Some(icon)) = (n.as_slice(), lines.next(), lines.next(), lines.next()) else { return Some(json) };
    v["version"] = serde_json::json!({ "name": version, "protocol": protocol });
    if let Ok(said) = serde_json::from_str::<serde_json::Value>(said) {
        v["description"] = said;
    }
    if !icon.is_empty() {
        v["favicon"] = serde_json::json!(icon);
    }
    let names: Vec<serde_json::Value> = lines.filter_map(|l| l.split_once(' ')).map(|(id, name)| serde_json::json!({ "name": name, "id": id })).collect();
    if shown == 0 {
        v.as_object_mut()?.remove("players");
    } else {
        v["players"] = serde_json::json!({ "max": max, "online": online, "sample": names });
    }
    Some(v.to_string())
}

/// It is about to start or stop raining, or thundering. True if a plugin stopped it.
pub fn sky(thunder: bool, on: bool) -> bool {
    happening(SKY, "sky", || format!("{thunder} {on}")) == "no"
}

/// A player swaps what is in their hands. True if a plugin stopped it.
pub fn swapped(who: Uuid) -> bool {
    happening(SWAP, "swap", || who.to_string()) == "no"
}

/// A player is about to be thrown out: why, unless a plugin keeps them.
pub fn kicked(who: Uuid, why: String) -> Option<String> {
    let answer = happening(KICK, "kick", || format!("{who}\n{why}"));
    match answer.strip_prefix('=') {
        Some(other) => Some(other.to_owned()),
        None if answer == "no" => None,
        None => Some(why),
    }
}

/// A player gets into a bed, or out of it. True if a plugin stopped it.
pub fn bed(who: Uuid, into: bool, at: Pos) -> bool {
    happening(BED, if into { "to_bed" } else { "got_up" }, || format!("{who} {} {} {}", at.0, at.1, at.2)) == "no"
}

/// Leaves are about to go for want of a log. True if a plugin stopped it.
pub fn decays(shared: &Shared, at: Pos) -> bool {
    happening(DECAY, "decay", || format!("{} {} {} {}", shared.dim, at.0, at.1, at.2)) == "no"
}

/// Ice or snow is about to form. True if a plugin stopped it.
pub fn forms(shared: &Shared, at: Pos, state: u16) -> bool {
    happening(FORM, "form", || becomes(shared, at, state)) == "no"
}

fn becomes(shared: &Shared, at: Pos, state: u16) -> String {
    format!("{} {} {} {} minecraft:{}", shared.dim, at.0, at.1, at.2, shared.world.blocks().describe(state))
}

/// A player lets go of what they were using (a bow, food, a tool). True if a plugin stopped it.
pub fn stopped_using_item(who: Uuid, stack: &Stack, off_hand: bool) -> bool {
    happening(STOP_USING_ITEM, "stop_using_item", || stop_using_item_about(who, off_hand, stack)) == "no"
}

/// A player is about to let fly a projectile. True if a plugin stopped it.
pub fn launched_by(who: Uuid, kind: &str, stack: &Stack, off_hand: bool) -> bool {
    happening(LAUNCH_PROJECTILE, "launch_projectile", || launch_projectile_about(who, kind, off_hand, stack)) == "no"
}

/// A player's move was refused: where they were and where they tried to go.
pub fn failed_move(who: Uuid, from: (f64, f64, f64), to: (f64, f64, f64)) {
    happening(FAIL_MOVE, "fail_move", || format!("{who} {} {}", coords(from), coords(to)));
}

/// A player is about to shear a block. True if a plugin stopped it.
pub fn sheared_block(shared: &Shared, who: Uuid, at: Pos, block: &str) -> bool {
    happening(SHEAR_BLOCK, "shear_block", || format!("{} {who} {} {} {} {block}", shared.dim, at.0, at.1, at.2)) == "no"
}

/// Something is about to be knocked back. True if a plugin stopped it.
pub fn knocked(shared: &Shared, id: i32, by: Option<Uuid>, vel: (f64, f64, f64)) -> bool {
    happening(KNOCKBACK, "knockback", || format!("{} {id} {} {}", shared.dim, by.map_or_else(|| "-".to_owned(), |b| b.to_string()), coords(vel))) == "no"
}

/// An entity moved from one place to another.
pub fn entity_moved(shared: &Shared, id: i32, from: (f64, f64, f64), to: (f64, f64, f64)) {
    happening(ENTITY_MOVE, "entity_move", || format!("{} {id} {} {}", shared.dim, coords(from), coords(to)));
}

/// A player is about to be given a velocity. True if a plugin stopped it.
pub fn velocity(who: Uuid, vel: (f64, f64, f64)) -> bool {
    happening(VELOCITY, "velocity", || format!("{who} {}", coords(vel))) == "no"
}

/// An entity's air is about to change. True if a plugin stopped it.
pub fn air_changed(shared: &Shared, id: i32, to: i32) -> bool {
    happening(AIR_CHANGE, "air_change", || format!("{} {id} {to}", shared.dim)) == "no"
}

/// A message is about to be broadcast: what plugins would have sent, or `None` if one stopped it.
pub fn broadcasted(said: &str) -> Option<String> {
    let answer = happening(BROADCAST, "broadcast", || format!("\n{said}"));
    match answer.strip_prefix('=') {
        Some(other) => Some(other.to_owned()),
        None if answer == "no" => None,
        None => Some(said.to_owned()),
    }
}

/// An anvil is about to take damage from being used. True if a plugin stopped it.
pub fn anvil_damaged(shared: &Shared, who: Uuid, at: Pos) -> bool {
    happening(ANVIL_DAMAGED, "anvil_damaged", || format!("{} {who} {} {} {}", shared.dim, at.0, at.1, at.2)) == "no"
}

/// Bytes came from a player's game on a named channel: the channel, a line break, and the bytes in
/// hex. True if a plugin stopped `org.bukkit.event.player.PluginMessageEvent`.
pub fn plugin_told(who: Uuid, channel: &str, data: &[u8]) -> bool {
    let hex = data.iter().map(|b| format!("{b:02x}")).collect::<String>();
    happening(PLUGIN_MESSAGE, "plugin_message", || format!("{who} {channel}\n{hex}")) == "no"
}

/// A command was typed (`id` is empty for the console): what is to be run, or `None` if a plugin
/// stopped `org.bukkit.event.player.PlayerCommandPreprocessEvent`.
pub fn command_typed(id: &str, line: &str) -> Option<String> {
    let answer = happening(COMMAND_PREPROCESS, "command_preprocess", || format!("{id}\n{line}"));
    match answer.strip_prefix('=') {
        Some(other) => Some(other.to_owned()),
        None if answer == "no" => None,
        None => Some(line.to_owned()),
    }
}

/// A player's game said it listens on `channel` (`on`), or no longer does.
/// `org.bukkit.event.player.PlayerRegisterChannelEvent` / `PlayerUnregisterChannelEvent`.
pub fn channel_changed(who: Uuid, channel: &str, on: bool) {
    happening(CHANNEL_CHANGED, if on { "channel_register" } else { "channel_unregister" }, || format!("{who} {channel}"));
}

/// The server finished loading its plugins. `com.destroystokyo.paper.event.server.ServerLoadEvent`.
pub fn server_loaded(count: usize) {
    happening(SERVER_LOAD, "server_load", || count.to_string());
}

thread_local! {
    /// The block whose turn it is to grow, while plugins listen for that.
    static GROWING: Cell<Option<Pos>> = const { Cell::new(None) };
    /// Why the creatures made now are made.
    static WHY: Cell<&'static str> = const { Cell::new("NATURAL") };
}

/// Lets a block have its turn, `f`: what it then changes is asked about (see [`grows`]).
pub fn turn_of(at: Pos, f: impl FnOnce()) {
    let asks = listens(GROW);
    GROWING.set(asks.then_some(at));
    f();
    if asks {
        GROWING.set(None);
    }
}

/// A block changes: true if it does by growing, spreading or fading, and a plugin stopped that.
pub fn grows(shared: &Shared, at: Pos, state: u16) -> bool {
    let Some(from) = GROWING.get() else { return false };
    let blocks = shared.world.blocks();
    let Some(was) = shared.world.block_at_resident(at.0, at.1, at.2).filter(|was| *was != state) else { return false };
    let (old, new) = (blocks.name_of(was), blocks.name_of(state));
    let fades = matches!(old, "ice" | "snow" | "snow_block" | "frosted_ice" | "farmland") && old != new || matches!(new, "dirt" | "netherrack") || old.contains("coral") && new.contains("dead");
    let what = if fades { "fade" } else if from != at && old != new { "spread" } else { "grow" };
    // (What it asks may itself change blocks, which is no growth.)
    GROWING.set(None);
    let stopped = happening(GROW, what, || format!("{} {} {} {}", becomes(shared, at, state), from.0, from.1, from.2)) == "no";
    GROWING.set(Some(from));
    stopped
}

// What has come into the world, told of at the next tick: whoever makes it holds the lock of its list.

struct New {
    dim: u8,
    id: i32,
    /// Why it was made; nothing for a projectile let fly.
    why: Option<&'static str>,
}

static NEW: Mutex<Vec<New>> = Mutex::new(Vec::new());
static ROUND: Mutex<Round> = Mutex::new(Round { by: Vec::new(), loaded: None, waiting: false });

/// The chunks round players, as last told to plugins that listen for them.
struct Round {
    by: Vec<(u8, i32, i32)>,
    loaded: Option<HashSet<(u8, i32, i32)>>,
    /// Some were not there yet.
    waiting: bool,
}

fn locked<T>(of: &Mutex<T>) -> MutexGuard<'_, T> {
    of.lock().unwrap_or_else(|e| e.into_inner())
}

/// Runs `f`, whose creatures come for this reason (one of Bukkit's spawn reasons).
pub fn because<T>(why: &'static str, f: impl FnOnce() -> T) -> T {
    let was = WHY.replace(why);
    let out = f();
    WHY.set(was);
    out
}

/// A creature was made.
pub fn born(shared: &Shared, id: i32) {
    if listens(BORN) {
        locked(&NEW).push(New { dim: shared.dim, id, why: Some(WHY.get()) });
    }
}

/// Something was thrown or shot.
pub fn launched(shared: &Shared, id: i32) {
    if listens(LAUNCH) {
        locked(&NEW).push(New { dim: shared.dim, id, why: None });
    }
}

/// Something thrown or shot hits: an entity, or a block. True if a plugin would have it go on.
pub fn landed(shared: &Shared, (id, kind, at): (i32, &str, (f64, f64, f64)), by: i32, victim: Option<i32>, block: Option<Pos>) -> bool {
    crate::vibrations::landed(shared, id, at, by);
    happening(LAND, "land", || {
        let mut about = format!("{} {id} {kind} {:.3} {:.3} {:.3} {by} {}", shared.dim, at.0, at.1, at.2, victim.unwrap_or(-1));
        if let Some(b) = block {
            about += &format!(" {} {} {}", b.0, b.1, b.2);
        }
        about
    }) == "no"
}

/// Every tick: what came into the world since the last.
pub fn tick(shared: &Arc<Shared>) {
    if listens(BORN | LAUNCH) {
        let new = std::mem::take(&mut *locked(&NEW));
        for n in new {
            let here = shared.dimension(n.dim);
            if happening(if n.why.is_some() { BORN } else { LAUNCH }, if n.why.is_some() { "born" } else { "launch" }, || format!("{} {}", n.id, n.why.unwrap_or("-"))) == "no" {
                if n.why.is_some() {
                    here.mobs.despawn(&here, n.id);
                } else {
                    crate::things::remove(&here, n.id);
                }
            }
        }
    }
    if listens(CHUNK) {
        chunks(shared);
    }
}

fn chunks(shared: &Arc<Shared>) {
    let dims = [0, 1, 2].map(|d| shared.dimension(d));
    let mut by: Vec<(u8, i32, i32)> = dims.iter().flat_map(|d| d.players.in_dim(d.dim).positions().into_iter().map(|p| (d.dim, p.0.floor() as i32 >> 4, p.2.floor() as i32 >> 4))).collect();
    by.sort_unstable();
    by.dedup();
    let mut round = locked(&ROUND);
    if round.by == by && !round.waiting {
        return;
    }
    let far = i32::from(shared.live.view_distance());
    let mut now = HashSet::new();
    let mut waiting = false;
    for (dim, x, z) in &by {
        for at in (x - far..=x + far).flat_map(|x| (z - far..=z + far).map(move |z| (x, z))) {
            if dims[usize::from(*dim)].world.is_resident(at.0, at.1) {
                now.insert((*dim, at.0, at.1));
            } else {
                waiting = true;
            }
        }
    }
    let before = round.loaded.replace(now.clone()).unwrap_or_default();
    (round.by, round.waiting) = (by, waiting);
    drop(round);
    for (what, some) in [("chunks_in", now.difference(&before).collect::<Vec<_>>()), ("chunks_out", before.difference(&now).collect())] {
        if !some.is_empty() {
            happening(CHUNK, what, || some.iter().map(|c| format!("{} {} {}", c.0, c.1, c.2)).collect::<Vec<_>>().join(" "));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paper_event_bits_are_distinct_and_near_the_other_heard_bits() {
        let bits = [STOP_USING_ITEM, LAUNCH_PROJECTILE, FAIL_MOVE, SHEAR_BLOCK, KNOCKBACK, ENTITY_MOVE, VELOCITY, AIR_CHANGE, BROADCAST, ANVIL_DAMAGED, PLUGIN_MESSAGE, COMMAND_PREPROCESS, CHANNEL_CHANGED, SERVER_LOAD];
        assert_eq!(bits.iter().copied().sum::<u64>(), ((1 << 59) - (1 << 45)));
        assert!(bits.iter().all(|b| *b & (1 << 44) == 0));
    }

    #[test]
    fn stop_using_and_launch_projectile_say_who_hand_and_item() {
        let who = Uuid::nil();
        let stack = Stack::EMPTY;
        assert_eq!(stop_using_item_about(who, true, &stack), format!("{who} true\n"));
        assert_eq!(launch_projectile_about(who, "arrow", false, &stack), format!("{who} arrow false\n"));
    }

    #[test]
    fn coords_are_written_to_three_decimals() {
        assert_eq!(coords((1.0, -2.5, 3.125)), "1.000 -2.500 3.125");
    }

    #[test]
    fn paper_events_pass_when_no_plugin_listens() {
        let who = Uuid::nil();
        let stack = Stack::EMPTY;
        assert!(!stopped_using_item(who, &stack, false));
        assert!(!launched_by(who, "snowball", &stack, false));
        failed_move(who, (0.0, 64.0, 0.0), (1.0, 64.0, 0.0));
        assert!(!velocity(who, (1.0, 2.0, 3.0)));
        assert_eq!(broadcasted("hello"), Some("hello".to_owned()));
        assert!(!plugin_told(who, "titan:msg", &[0x0a, 0xff]));
        assert_eq!(command_typed("", "help"), Some("help".to_owned()));
        channel_changed(who, "titan:msg", true);
        server_loaded(3);
    }
}
