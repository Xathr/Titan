//! What some items do when a player uses them on a block or by themselves: honeycomb
//! waxes copper and signs, dyes and ink colour a sign's writing, a compass follows a
//! lodestone, a candle goes on a cake, a statue of a copper golem changes its pose.

use titan_protocol::packets::play::{LevelEvent, Sound, SystemChat, UseItemOn, sound_source};

use crate::blockentity::Sign;
use crate::books::{hand_over, show_hand, take_one};
use crate::farming::play;
use crate::menu::Stack;
use crate::nbt::{Tag, compound};
use crate::players::{PlayerSlot, frame};
use crate::state::Shared;

type Pos = (i32, i32, i32);
/// What an item does to a sign. False if it changed nothing.
type Change = Box<dyn FnOnce(&mut Sign) -> bool>;

fn event(shared: &Shared, event: i32, pos: Pos) {
    shared.players.broadcast_near(frame(&LevelEvent { event, pos, data: 0 }), pos.0, pos.2);
}

fn used(shared: &Shared, slot: &PlayerSlot<'_>, held: &str) {
    shared.statistics.item(slot.uuid(), crate::statistics::kind::USED, crate::drops::item_named(held), 1);
}

/// A block with the properties another had, where it has them too.
pub fn like(shared: &Shared, name: &str, old: u16) -> Option<u16> {
    let blocks = shared.world.blocks();
    let mut new = blocks.state_of(name)?;
    let Some(def) = blocks.def_of(old) else { return Some(new) };
    for property in def.properties() {
        if let Some(value) = def.get(old, property) {
            new = blocks.changed(new, &[(property, value)]);
        }
    }
    Some(new)
}

/// What honeycomb makes of a block of this name.
pub fn waxed(shared: &Shared, name: &str) -> Option<String> {
    let copper = name.contains("copper") || name.ends_with("lightning_rod");
    let to = format!("waxed_{name}");
    (copper && !name.starts_with("waxed_") && shared.world.blocks().state_of(&to).is_some()).then_some(to)
}

/// The other half of a double chest.
fn other_half(shared: &Shared, at: Pos) -> Option<Pos> {
    crate::container::chest_parts(shared, at).filter(|p| p.len() == 2)?.into_iter().find(|p| *p != at)
}

/// Waxes the block at a place, and the other half of a chest. True if it took.
pub fn wax(shared: &Shared, at: Pos) -> bool {
    let turn = |p: Pos| {
        let Some(state) = shared.world.block_at(p.0, p.1, p.2) else { return false };
        let Some(new) = waxed(shared, shared.world.blocks().name_of(state)).and_then(|n| like(shared, &n, state)) else { return false };
        shared.edit_block(p, new).unwrap_or(false)
    };
    let other = other_half(shared, at);
    if !turn(at) {
        return false;
    }
    event(shared, 3003, at);
    play(shared, "item.honeycomb.wax_on", at);
    if let Some(other) = other {
        turn(other);
        event(shared, 3003, other);
    }
    true
}

/// Using what is in hand on a block (after the block itself had no use for it).
pub fn use_on(shared: &Shared, slot: &PlayerSlot<'_>, click: &UseItemOn, state: u16, name: &str, held: &str) -> bool {
    match held {
        "honeycomb" if wax(shared, click.pos) => {
            take_one(shared, slot);
            true
        }
        "compass" if name == "lodestone" => {
            follow_lodestone(shared, slot, click.pos);
            true
        }
        "debug_stick" => {
            debug_stick(shared, slot, click.pos, state, true);
            true
        }
        _ => false,
    }
}

/// A compass used on a lodestone points at it from now on.
fn follow_lodestone(shared: &Shared, slot: &PlayerSlot<'_>, at: Pos) {
    play(shared, "item.lodestone_compass.lock", at);
    let held = slot.held_stack();
    let mut parts = crate::components::to_nbt(&held.data);
    parts.retain(|(k, _)| k.trim_start_matches("minecraft:") != "lodestone_tracker");
    let target = compound([("dimension", Tag::String(crate::playerdata::dimension_name(shared.dim).to_owned())), ("pos", Tag::IntArray(vec![at.0, at.1, at.2]))]);
    parts.push(("minecraft:lodestone_tracker".to_owned(), compound([("target", target), ("tracked", Tag::Byte(1))])));
    let compass = Stack { item: held.item, count: 1, data: crate::components::from_nbt(Some(&Tag::Compound(parts))) };
    if slot.game_mode() != 1 && held.count == 1 {
        slot.record_stack(36 + i16::from(slot.selected_hotbar()), &compass.to_raw());
        show_hand(shared, slot);
    } else {
        take_one(shared, slot);
        hand_over(shared, slot, &compass);
    }
    used(shared, slot, "compass");
}

/// The compasses a player carries that follow a lodestone in this world that is gone forget
/// it. Returns the slots that changed.
pub fn lost_lodestones(shared: &Shared, inventory: &[Vec<u8>]) -> Vec<(u8, Stack)> {
    let Some(compass) = crate::drops::item_named("compass") else { return Vec::new() };
    let mut out = Vec::new();
    for (key, raw) in inventory.iter().enumerate().filter(|(_, r)| r.len() > 5 && crate::container::item_of(r) == Some(compass)) {
        let stack = Stack::from_raw(raw);
        let mut parts = crate::components::to_nbt(&stack.data);
        let Some((_, tracker)) = parts.iter_mut().find(|(k, _)| k.trim_start_matches("minecraft:") == "lodestone_tracker") else { continue };
        if tracker.get("tracked").and_then(Tag::as_int) == Some(0) {
            continue;
        }
        let Some(target) = tracker.get("target") else { continue };
        let here = target.get("dimension").and_then(Tag::as_str).is_some_and(|d| d == crate::playerdata::dimension_name(shared.dim));
        let pos = target.get("pos").map(crate::script::snbt::entries).unwrap_or_default();
        let [Some(x), Some(y), Some(z)] = [0, 1, 2].map(|i| pos.get(i).and_then(Tag::as_int)) else { continue };
        // (Where the land is not loaded nothing can have happened to it.)
        let gone = here && shared.world.block_at_resident(x, y, z).is_some_and(|s| shared.world.blocks().name_of(s) != "lodestone");
        if gone {
            *tracker = compound([("tracked", Tag::Byte(1))]);
            out.push((key as u8, Stack { data: crate::components::from_nbt(Some(&Tag::Compound(parts))), ..stack }));
        }
    }
    out
}

// Signs, cakes and statues, which take something held before a bare hand does its part.

/// What a player holds used on a sign, cake, candle or statue. `None` if the block is none
/// of these or the click is not for it.
pub fn use_block(shared: &Shared, slot: &PlayerSlot<'_>, click: &UseItemOn, state: u16) -> bool {
    let name = shared.world.blocks().name_of(state);
    let stack = slot.held_stack();
    let held = crate::drops::item_name(stack.item).filter(|_| !stack.is_empty()).unwrap_or("");
    match name {
        n if n.ends_with("_sign") => sign_used(shared, slot, click, state, held),
        "cake" => candle_on_cake(shared, slot, click, state, held),
        n if n.ends_with("candle_cake") => candle_cake(shared, slot, click, state, held),
        n if n.ends_with("candle") && held.is_empty() && !click.off_hand && slot.game_mode() < 2 => put_out(shared, click.pos, state),
        n if n.ends_with("copper_golem_statue") => statue_used(shared, slot, click, state, name, held),
        _ => false,
    }
}

/// Which way a sign's front looks, in degrees as a player's own view is told.
fn sign_turn(shared: &Shared, state: u16) -> f32 {
    let blocks = shared.world.blocks();
    match blocks.property(state, "facing") {
        Some("south") => 0.0,
        Some("west") => 90.0,
        Some("north") => 180.0,
        Some("east") => 270.0,
        _ => blocks.property(state, "rotation").and_then(|r| r.parse::<f32>().ok()).unwrap_or(0.0) * 22.5,
    }
}

/// Whether someone at `from` is in front of a sign rather than behind it.
pub fn before_sign(shared: &Shared, at: Pos, state: u16, from: (f64, f64, f64)) -> bool {
    let (dx, dz) = (from.0 - f64::from(at.0) - 0.5, from.2 - f64::from(at.2) - 0.5);
    let toward = dz.atan2(dx).to_degrees() as f32 - 90.0;
    let off = (sign_turn(shared, state) - toward).rem_euclid(360.0);
    off.min(360.0 - off) <= 90.0
}

fn sign_used(shared: &Shared, slot: &PlayerSlot<'_>, click: &UseItemOn, state: u16, held: &str) -> bool {
    let at = click.pos;
    let kept = shared.world.entities();
    kept.create(at, shared.world.blocks().name_of(state).contains("hanging"));
    let Some(sign) = kept.get(at) else { return false };
    let front = before_sign(shared, at, state, slot.position());
    let side = usize::from(!front);
    let written = if front { &sign.front } else { &sign.back }.iter().any(|l| !l.is_empty());
    let busy = crate::building::being_written(shared, slot, at);
    if slot.game_mode() < 2 && !sign.waxed && !busy {
        let (change, sound): (Change, &str) = match held {
            "honeycomb" => (Box::new(|s| !std::mem::replace(&mut s.waxed, true)), "item.honeycomb.wax_on"),
            "glow_ink_sac" if written => (Box::new(move |s| !std::mem::replace(&mut s.glowing[side], true)), "item.glow_ink_sac.use"),
            "ink_sac" if written => (Box::new(move |s| std::mem::replace(&mut s.glowing[side], false)), "item.ink_sac.use"),
            dye if dye.ends_with("_dye") && written => {
                let to = crate::components::DYES.iter().position(|d| dye.strip_suffix("_dye") == Some(d)).filter(|d| *d != 15).map(|d| d as u8);
                (Box::new(move |s| std::mem::replace(&mut s.dye[side], to) != to), "item.dye.use")
            }
            _ => (Box::new(|_| false), ""),
        };
        if kept.change_sign(at, change) {
            if held == "honeycomb" {
                event(shared, 3003, at);
            }
            play(shared, sound, at);
            used(shared, slot, held);
            take_one(shared, slot);
            crate::script::blocks::show(shared, at);
            return true;
        }
    }
    if click.off_hand {
        return false;
    }
    // What its lines run is run as whoever clicked, from where the sign is, as a command block would.
    let commands = sign.commands(front);
    if !commands.is_empty()
        && let Some(here) = shared.arc()
        && let Some(being) = crate::script::select::everyone(&here).into_iter().find(|b| b.uuid == slot.uuid())
    {
        let mut src = crate::script::Source::server(&here, slot.name());
        (src.being, src.pos, src.rot, src.level) = (Some(being), (f64::from(at.0) + 0.5, f64::from(at.1) + 0.5, f64::from(at.2) + 0.5), (0.0, 0.0), 2);
        for command in &commands {
            crate::script::run(&src, command.trim_start_matches('/'));
        }
    }
    if sign.waxed {
        play(shared, if sign.hanging { "block.hanging_sign.waxed_interact_fail" } else { "block.sign.waxed_interact_fail" }, at);
        return true;
    }
    if !commands.is_empty() {
        return true;
    }
    if slot.game_mode() >= 2 {
        return false;
    }
    if !busy {
        crate::building::write_on(shared, slot, at, front);
    }
    true
}

fn candle_on_cake(shared: &Shared, slot: &PlayerSlot<'_>, click: &UseItemOn, state: u16, held: &str) -> bool {
    let whole = shared.world.blocks().property(state, "bites") == Some("0");
    let Some(cake) = shared.world.blocks().state_of(&format!("{held}_cake")).filter(|_| whole && held.ends_with("candle")) else { return false };
    if shared.edit_block(click.pos, cake).is_ok() {
        play(shared, "block.cake.add_candle", click.pos);
        used(shared, slot, held);
        take_one(shared, slot);
    }
    true
}

fn candle_cake(shared: &Shared, slot: &PlayerSlot<'_>, click: &UseItemOn, state: u16, held: &str) -> bool {
    if click.off_hand || matches!(held, "flint_and_steel" | "fire_charge") {
        return false;
    }
    if held.is_empty() && click.cursor[1] > 0.5 && put_out(shared, click.pos, state) {
        return true;
    }
    if slot.food() >= 20 && slot.game_mode() != 1 {
        return false;
    }
    // The candle falls off as the first slice is eaten.
    slot.feed(2, 0.4);
    shared.statistics.add(slot.uuid(), crate::statistics::kind::CUSTOM, crate::statistics::custom::EAT_CAKE_SLICE, 1);
    if let Ok(cut) = shared.world.blocks().parse_state("cake[bites=1]") {
        let _ = shared.edit_block(click.pos, cut);
    }
    crate::building::let_fall(shared, click.pos, state);
    true
}

/// Puts out a lit candle by hand.
fn put_out(shared: &Shared, at: Pos, state: u16) -> bool {
    let blocks = shared.world.blocks();
    if blocks.property(state, "lit") != Some("true") {
        return false;
    }
    let _ = shared.edit_block(at, blocks.changed(state, &[("lit", "false")]));
    crate::particles::show(shared, "smoke", (f64::from(at.0) + 0.5, f64::from(at.1) + 0.5, f64::from(at.2) + 0.5), (0.05, 0.1, 0.05), 0.0, 2);
    play(shared, "block.candle.extinguish", at);
    true
}

/// A statue of a copper golem takes another pose; an axe on one that is all copper
/// brings the golem back.
fn statue_used(shared: &Shared, slot: &PlayerSlot<'_>, click: &UseItemOn, state: u16, name: &str, held: &str) -> bool {
    let blocks = shared.world.blocks();
    let at = click.pos;
    if held.ends_with("_axe") {
        if name != "copper_golem_statue" {
            return false;
        }
        let called = shared.world.entities().shown(at).and_then(|s| s.data.into_iter().find(|(k, _)| k == "components")).and_then(|(_, c)| c.get("minecraft:custom_name").cloned());
        if shared.take_block(at).is_ok() {
            shared.mobs.statue_wakes(shared, at, blocks.property(state, "facing").unwrap_or("north"), called.as_ref());
            if slot.spends() {
                crate::building::wear_held_tool(shared, slot, |_| 1);
            }
        }
        return true;
    }
    // Waxing locks the pose; honeycomb on an unwaxed statue is left to `use_on`.
    if name.starts_with("waxed_") {
        return true;
    }
    if held == "honeycomb" {
        return false;
    }
    let next = match blocks.property(state, "copper_golem_pose") {
        Some("standing") => "sitting",
        Some("sitting") => "running",
        Some("running") => "star",
        _ => "standing",
    };
    let _ = shared.edit_block(at, blocks.changed(state, &[("copper_golem_pose", next)]));
    play(shared, "entity.copper_golem.become_statue", at);
    true
}

// The debug stick.

/// Which property of each kind of block a debug stick was last set to.
fn chosen(stick: &Stack, block: &str) -> Option<String> {
    let parts = crate::components::to_nbt(&stick.data);
    let (_, state) = parts.iter().find(|(k, _)| k.trim_start_matches("minecraft:") == "debug_stick_state")?;
    state.get(&format!("minecraft:{block}")).and_then(Tag::as_str).map(str::to_owned)
}

fn beside<'a>(list: &[&'a str], now: Option<&str>, back: bool) -> Option<&'a str> {
    let n = list.len();
    let at = now.and_then(|now| list.iter().position(|v| *v == now));
    let i = match (at, back) {
        (None, false) => 0,
        (None, true) => n.checked_sub(1)?,
        (Some(i), false) => (i + 1) % n,
        (Some(i), true) => (i + n - 1) % n,
    };
    list.get(i).copied()
}

/// A debug stick used on a block (`change`: its property takes the next value) or hitting
/// one (the next property is chosen). Only for operators in creative mode.
pub fn debug_stick(shared: &Shared, slot: &PlayerSlot<'_>, at: Pos, state: u16, change: bool) {
    if !crate::script::blocks::may(slot) {
        return;
    }
    let say = |text: String| shared.players.send_to(slot.entity_id(), frame(&SystemChat { text, color: None, overlay: true }));
    let blocks = shared.world.blocks();
    let name = blocks.name_of(state);
    let Some(def) = blocks.def_of(state).filter(|d| d.properties().next().is_some()) else {
        return say(format!("minecraft:{name} has no properties"));
    };
    let stick = slot.held_stack();
    let properties: Vec<&str> = def.properties().collect();
    let now = chosen(&stick, name).filter(|p| properties.contains(&p.as_str()));
    if change {
        let property = now.unwrap_or_else(|| properties[0].to_owned());
        let values: Vec<&str> = def.values(&property).unwrap_or(&[]).iter().map(String::as_str).collect();
        let Some(next) = beside(&values, def.get(state, &property), slot.is_sneaking()) else { return };
        let _ = shared.edit_block(at, blocks.changed(state, &[(&property, next)]));
        say(format!("\"{property}\" to {next}"));
    } else {
        let Some(next) = beside(&properties, now.as_deref(), slot.is_sneaking()) else { return };
        let mut parts = crate::components::to_nbt(&stick.data);
        let mut kept = match parts.iter().position(|(k, _)| k.trim_start_matches("minecraft:") == "debug_stick_state").map(|i| parts.remove(i).1) {
            Some(Tag::Compound(kept)) => kept,
            _ => Vec::new(),
        };
        crate::script::snbt::put(&mut kept, &format!("minecraft:{name}"), Tag::String(next.to_owned()));
        parts.push(("minecraft:debug_stick_state".to_owned(), Tag::Compound(kept)));
        slot.record_stack(36 + i16::from(slot.selected_hotbar()), &Stack { data: crate::components::from_nbt(Some(&Tag::Compound(parts))), ..stick }.to_raw());
        show_hand(shared, slot);
        say(format!("selected \"{next}\" ({})", def.get(state, next).unwrap_or("")));
    }
}

// Horns and spyglasses.

/// A goat horn sounds: how long it is held and cannot be blown again, in ticks. (The player's
/// own game plays it for them.)
pub fn blow_horn(shared: &Shared, slot: &PlayerSlot<'_>) -> Option<i32> {
    let parts = crate::components::to_nbt(&slot.held_stack().data);
    let (_, said) = parts.into_iter().find(|(k, _)| k.trim_start_matches("minecraft:") == "instrument")?;
    let name = said.as_str()?.trim_start_matches("minecraft:").to_owned();
    const HORNS: [&str; 8] = ["ponder", "sing", "seek", "feel", "admire", "call", "yearn", "dream"];
    let own = crate::extras::of("instrument").find(|(n, _)| n.trim_start_matches("minecraft:") == name).map(|(_, i)| (i["sound_event"].as_str().unwrap_or("").to_owned(), i["range"].as_f64().unwrap_or(256.0), i["use_duration"].as_f64().unwrap_or(7.0)));
    let (sound, range, lasts) = own.or_else(|| HORNS.iter().position(|h| name.strip_suffix("_goat_horn") == Some(h)).map(|i| (format!("item.goat_horn.sound.{i}"), 256.0, 7.0)))?;
    if let Some(sound) = crate::sounds::id(sound.trim_start_matches("minecraft:")) {
        let pos = slot.position();
        shared.players.broadcast_except(frame(&Sound { sound, source: sound_source::RECORDS, pos, volume: (range / 16.0) as f32, pitch: 1.0 }), slot.entity_id());
    }
    crate::vibrations::by(shared, slot, "instrument_play");
    Some((lasts * 20.0) as i32)
}

/// So many stacks fall out of the bundle a player holds up.
pub fn shake_out(shared: &Shared, slot: &PlayerSlot<'_>, count: usize) {
    for _ in 0..count {
        let mut bundle = slot.held_stack();
        let Some(out) = crate::bundle::is(&bundle).then(|| crate::bundle::take(&mut bundle, -1)).flatten() else { return };
        slot.record_stack(36 + i16::from(slot.selected_hotbar()), &bundle.to_raw());
        show_hand(shared, slot);
        shared.drops.throw(shared, slot, out.to_raw());
        let at = slot.position();
        play(shared, "item.bundle.drop_contents", (at.0.floor() as i32, at.1.floor() as i32, at.2.floor() as i32));
        others_hear(shared, slot, "item.bundle.remove_one", 0.8, 1.0);
        shared.statistics.item(slot.uuid(), crate::statistics::kind::USED, Some(bundle.item), 1);
    }
}

/// A sound a player makes, for everyone near but them.
pub fn others_hear(shared: &Shared, slot: &PlayerSlot<'_>, name: &str, volume: f32, pitch: f32) {
    if let Some(sound) = crate::sounds::id(name) {
        shared.players.broadcast_except(frame(&Sound { sound, source: sound_source::PLAYERS, pos: slot.position(), volume, pitch }), slot.entity_id());
    }
}

/// A knowledge book teaches the recipes in it and is used up.
pub fn knowledge_book(shared: &Shared, slot: &PlayerSlot<'_>) {
    let book = take_one(shared, slot);
    let parts = crate::components::to_nbt(&book.data);
    let recipes: Vec<String> = parts.iter().find(|(k, _)| k.trim_start_matches("minecraft:") == "recipes").map(|(_, r)| crate::script::snbt::entries(r)).unwrap_or_default().iter().filter_map(|r| r.as_str().map(|r| r.trim_start_matches("minecraft:").to_owned())).collect();
    if !recipes.is_empty() {
        crate::recipebook::learn_named(shared, slot.uuid(), &recipes);
        used(shared, slot, "knowledge_book");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_waxed_copper_golem_statue_keeps_its_pose_when_clicked() {
        let shared = crate::script::tests::flat(None);
        let slot = shared.players.reserve(uuid::Uuid::from_u128(2), "Amy", 99).unwrap();
        let _ = slot.announce();
        slot.apply_move(&titan_protocol::packets::play::PlayerMove { position: Some((0.5, -60.0, 0.5)), rotation: None, on_ground: true });
        let at: Pos = (2, -60, 0);
        let click = UseItemOn { off_hand: false, pos: at, face: 1, cursor: [0.5, 1.0, 0.5], inside: false, sequence: 0 };
        let put = |name: &str| {
            let state = shared.world.blocks().parse_state(name).unwrap();
            shared.edit_block(at, state).unwrap();
            state
        };
        let pose = || shared.world.blocks().property(shared.world.block_at(at.0, at.1, at.2).unwrap(), "copper_golem_pose");
        let waxed = put("waxed_copper_golem_statue[copper_golem_pose=standing]");
        assert!(use_block(&shared, &slot, &click, waxed));
        assert_eq!(pose(), Some("standing"), "waxing locks the statue's pose");
        let plain = put("copper_golem_statue[copper_golem_pose=standing]");
        assert!(use_block(&shared, &slot, &click, plain));
        assert_eq!(pose(), Some("sitting"), "an unwaxed statue still changes pose");
    }
}
