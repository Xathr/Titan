//! Command blocks: impulse ones run when powered, repeating ones every tick,
//! and chains one after another behind them (`CommandBlock`).

use std::sync::Arc;

use super::{Cell, Source, state::middle};
use crate::players::{PlayerSlot, frame};
use crate::state::Shared;

pub fn is_command_block(name: &str) -> bool {
    matches!(name, "command_block" | "repeating_command_block" | "chain_command_block")
}

/// A block's name, the way it faces and whether it is conditional.
fn look(shared: &Shared, at: Cell) -> Option<(&'static str, Cell, bool)> {
    let blocks = shared.world.blocks();
    let state = shared.world.block_at_resident(at.0, at.1, at.2)?;
    let name = blocks.name_of(state);
    if !is_command_block(name) {
        return None;
    }
    let way = match blocks.property(state, "facing")? {
        "up" => (0, 1, 0),
        "down" => (0, -1, 0),
        "north" => (0, 0, -1),
        "south" => (0, 0, 1),
        "west" => (-1, 0, 0),
        _ => (1, 0, 0),
    };
    Some((name, way, blocks.property(state, "conditional") == Some("true")))
}

/// Whether the command block behind a conditional one worked, noted in it.
fn mark(shared: &Shared, at: Cell) -> bool {
    let Some((_, way, conditional)) = look(shared, at) else { return false };
    let back = (at.0 - way.0, at.1 - way.1, at.2 - way.2);
    let met = !conditional || (look(shared, back).is_some() && shared.world.entities().command(back).is_some_and(|c| c.success > 0));
    shared.world.entities().with_command(at, |c| c.condition_met = met);
    met
}

/// The redstone round a command block changed.
pub fn power(shared: &Shared, at: Cell, powered: bool) {
    let Some((name, ..)) = look(shared, at) else { return };
    let changed = shared.world.entities().command(at).filter(|c| c.powered != powered);
    let Some(c) = changed else { return };
    shared.world.entities().with_command(at, |c| c.powered = powered);
    if powered && !c.auto && name != "chain_command_block" {
        mark(shared, at);
        shared.schedule(1, at);
    }
}

/// Runs the command of one block. False if it has run this tick already.
fn perform(shared: &Arc<Shared>, at: Cell, way: Cell) -> bool {
    let now = shared.world_ticks();
    let kept = shared.world.entities();
    let Some(c) = kept.command(at) else { return false };
    if c.last == now {
        return false;
    }
    // Facing the way it points, level.
    let yaw = match way { (0, _, 1) => 0.0, (-1, _, 0) => 90.0, (0, _, -1) => 180.0, (1, _, 0) => -90.0, _ => 0.0 };
    let (success, said) = say(shared, c.name.as_deref().unwrap_or("@"), &c.command, middle(at), yaw);
    kept.with_command(at, |c| {
        c.success = success;
        c.last = now;
        if c.track {
            c.output = said.map(|s| format!("[{}] {s}", clock()));
        }
    });
    shared.redstone.changed(at);
    true
}

/// Runs the command of a minecart with a command block: how often it worked, and what it had to say.
pub fn perform_cart(shared: &Arc<Shared>, at: super::V3, yaw: f32, command: &str) -> (i32, Option<String>) {
    let (success, said) = say(shared, "@", command, at, yaw);
    (success, said.map(|s| format!("[{}] {s}", clock())))
}

/// The screen of a minecart with a command block was closed with Done.
pub fn set_cart(shared: &Shared, slot: &PlayerSlot<'_>, p: &titan_protocol::packets::play::SetCommandMinecart) {
    use crate::mapmaker::tell;
    if !may(slot) {
        tell(shared, slot, "advMode.notAllowed", Vec::new());
        return;
    }
    if shared.vehicles.command(shared, p.entity_id, &p.command, p.track_output) && !p.command.is_empty() {
        let works = shared.rules.on(crate::gamerules::rule::COMMAND_BLOCKS_WORK);
        tell(shared, slot, if works { "advMode.setCommand.success" } else { "advMode.setCommand.disabled" }, vec![p.command.clone()]);
    }
}

/// Runs a command as a command block does: how often it worked, and what it had to say.
fn say(shared: &Arc<Shared>, name: &str, command: &str, at: super::V3, yaw: f32) -> (i32, Option<String>) {
    let mut success = 0;
    let mut said = None;
    if command.eq_ignore_ascii_case("Searge") {
        success = 1;
        said = Some("#itzlipofutzli".to_owned());
    } else if !command.trim().is_empty() && shared.rules.on(crate::gamerules::rule::COMMAND_BLOCKS_WORK) {
        let mut src = Source::server(shared, name);
        src.pos = at;
        src.rot = (yaw, 0.0);
        src.level = 2;
        let out = super::run(&src, command);
        success = out.successes();
        said = out.lines.last().map(|l| titan_protocol::text::strip_codes(l.trim_start_matches("! ")));
        if shared.rules.on(crate::gamerules::rule::COMMAND_BLOCK_OUTPUT) && success > 0 {
            if let Some(line) = &said {
                crate::commands::tell_operators(shared, &src.name, line, None);
            }
        }
    }
    (success, said)
}

/// The time of day where the server is, as far as it knows: by UTC.
fn clock() -> String {
    let s = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs()) % 86_400;
    format!("{:02}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
}

/// A command block's time came: it runs, and the chain it starts.
pub fn tick(shared: &Arc<Shared>, at: Cell) {
    let Some((name, way, conditional)) = look(shared, at) else { return };
    let kept = shared.world.entities();
    let Some(c) = kept.command(at) else { return };
    let met = c.condition_met;
    let repeating = name == "repeating_command_block";
    if repeating {
        mark(shared, at);
    }
    if name != "chain_command_block" {
        if met {
            if c.command.is_empty() {
                kept.with_command(at, |c| c.success = 0);
            } else {
                perform(shared, at, way);
            }
            chain(shared, at, way);
        } else if conditional {
            kept.with_command(at, |c| c.success = 0);
        }
        if repeating && kept.command(at).is_some_and(|c| c.powered || c.auto) {
            shared.schedule(1, at);
        }
    }
}

fn chain(shared: &Arc<Shared>, from: Cell, way: Cell) {
    let (mut at, mut way) = (from, way);
    for _ in 0..shared.rules.number(crate::gamerules::rule::MAX_COMMAND_SEQUENCE_LENGTH).max(0) {
        at = (at.0 + way.0, at.1 + way.1, at.2 + way.2);
        let Some(("chain_command_block", next, conditional)) = look(shared, at) else { return };
        let Some(c) = shared.world.entities().command(at) else { return };
        if c.powered || c.auto {
            if mark(shared, at) {
                if !perform(shared, at, next) {
                    return;
                }
            } else if conditional {
                shared.world.entities().with_command(at, |c| c.success = 0);
            }
        }
        way = next;
    }
}

/// Whether a player may open, change, place and break command blocks.
pub fn may(slot: &PlayerSlot<'_>) -> bool {
    slot.game_mode() == 1 && crate::access::op_level(slot.name()) >= 2
}

/// A player clicked a command block: their game opens its screen with what they are sent.
pub fn open(shared: &Shared, slot: &PlayerSlot<'_>, at: Cell) {
    if !may(slot) {
        return;
    }
    let name = shared.world.block_at(at.0, at.1, at.2).map_or("", |s| shared.world.blocks().name_of(s));
    shared.world.entities().create_command(at, name == "chain_command_block", true);
    if let Some(nbt) = super::data::block_nbt(shared, at) {
        shared.players.send_to(slot.entity_id(), frame(&titan_protocol::packets::play::BlockEntityData { pos: at, kind: crate::blockentity::COMMAND_TYPE, nbt: crate::nbt::write_network(&nbt) }));
    }
}

/// The command block screen was closed with Done.
pub fn set(shared: &Shared, slot: &PlayerSlot<'_>, p: &titan_protocol::packets::play::SetCommandBlock) {
    let say = |line: String| shared.players.send_to(slot.entity_id(), frame(&titan_protocol::packets::play::SystemChat::styled(line)));
    if !may(slot) {
        say("§cMust be an opped player in creative mode".to_owned());
        return;
    }
    let (at, blocks) = (p.pos, shared.world.blocks());
    let Some((_, _, _)) = look(shared, at) else { return };
    let Some(state) = shared.world.block_at(at.0, at.1, at.2) else { return };
    let p = &if p.mode == 3 { as_it_is(shared, state, p) } else { p.clone() };
    let name = match p.mode {
        0 => "chain_command_block",
        1 => "repeating_command_block",
        _ => "command_block",
    };
    if let Some(usual) = blocks.state_of(name) {
        let facing = blocks.property(state, "facing").unwrap_or("north");
        let _ = shared.edit_block(at, blocks.changed(usual, &[("facing", facing), ("conditional", if p.conditional { "true" } else { "false" })]));
    }
    let command = p.command.trim().trim_start_matches('/').to_owned();
    let kept = shared.world.entities();
    kept.create_command(at, p.automatic, p.track_output);
    let runs = kept.with_command(at, |c| {
        let started = (p.automatic && !c.auto && !c.powered && p.mode != 0) || (p.mode == 1 && (c.powered || p.automatic));
        c.command.clone_from(&command);
        c.success = 0;
        c.auto = p.automatic;
        c.track = p.track_output;
        if !p.track_output {
            c.output = None;
        }
        started
    });
    if runs == Some(true) {
        mark(shared, at);
        shared.schedule(1, at);
    }
    shared.redstone.changed(at);
    say(if command.is_empty() { "Command cleared".to_owned() } else { format!("Command set: {command}") });
}

/// What a 1.8 client means: it knows one kind of command block, so what it cannot say stays as
/// the block has it.
fn as_it_is(shared: &Shared, state: u16, p: &titan_protocol::packets::play::SetCommandBlock) -> titan_protocol::packets::play::SetCommandBlock {
    let blocks = shared.world.blocks();
    let mode = ["chain_command_block", "repeating_command_block"].iter().position(|n| *n == blocks.name_of(state)).map_or(2, |i| i as i32);
    let automatic = shared.world.entities().with_command(p.pos, |c| c.auto).unwrap_or(false);
    titan_protocol::packets::play::SetCommandBlock { mode, conditional: blocks.property(state, "conditional") == Some("true"), automatic, ..p.clone() }
}

/// Shows everyone near what a block holds, where that is seen (signs, banners, spawners).
pub fn show(shared: &Shared, at: Cell) {
    let chunk = (at.0 >> 4, at.2 >> 4);
    shared.world.forget_encoding(chunk);
    for (pos, kind, nbt) in shared.world.entities().in_chunk(chunk) {
        if pos == at && kind != crate::blockentity::COMMAND_TYPE {
            shared.players.broadcast_near(frame(&titan_protocol::packets::play::BlockEntityData { pos, kind, nbt }), at.0, at.2);
        }
    }
}

/// Repeating command blocks go on where they were when the world was last saved.
pub fn wake(shared: &Shared) {
    for at in shared.world.entities().commands_at() {
        if shared.world.entities().command(at).is_some_and(|c| c.auto || c.powered) && look(shared, at).is_some_and(|l| l.0 == "repeating_command_block") {
            shared.schedule(1, at);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::script::tests::{flat, say};

    #[test]
    fn a_1_8_client_leaves_a_command_block_the_kind_it_is() {
        let shared = flat(None);
        say(&shared, "setblock 2 -60 0 chain_command_block[facing=east,conditional=true]{auto:1b,Command:\"say a\"}").unwrap();
        say(&shared, "setblock 3 -60 0 command_block").unwrap();
        let typed = |at: (i32, i32, i32)| {
            let p = titan_protocol::packets::play::SetCommandBlock { pos: at, command: "say b".to_owned(), mode: 3, track_output: true, conditional: false, automatic: false };
            let now = as_it_is(&shared, shared.world.block_at(at.0, at.1, at.2).unwrap(), &p);
            (now.mode, now.conditional, now.automatic, now.track_output, now.command)
        };
        assert_eq!(typed((2, -60, 0)), (0, true, true, true, "say b".to_owned()));
        assert_eq!(typed((3, -60, 0)), (2, false, false, true, "say b".to_owned()));
    }
}
