//! What commands do to players, creatures and their things.

use super::execute::holders;
use super::select::Range;
use super::snbt::{self, Reader};
use super::state::Marker;
use super::{Being, Cell, Res, Source, V3, Who, bare, beings, done, end, full, maybe, number, one, players, position, rotation, take, whom, word};
use crate::nbt::Tag;
use crate::players::frame;

type Deed = Res<(i32, String)>;

fn count(list: &[Being], line: String) -> (i32, String) {
    (list.len() as i32, line)
}

/// `/tag <targets> <add|remove|list> [tag]`.
pub fn tag(src: &Source, r: &mut Reader<'_>) -> Deed {
    let who = beings(src, r)?;
    let what = word(r, "add, remove or list")?;
    if what == "list" {
        let mut all: Vec<String> = who.iter().flat_map(|b| b.tags.clone()).collect();
        all.sort();
        all.dedup();
        return Ok((all.len() as i32, if all.is_empty() { format!("{} has no tags", whom(&who)) } else { format!("{} has {} tag(s): {}", whom(&who), all.len(), all.join(", ")) }));
    }
    let add = match what {
        "add" => true,
        "remove" => false,
        other => return Err(format!("! {other}? Use add, remove or list")),
    };
    let name = word(r, "The tag")?;
    end(r)?;
    let changed = who.iter().filter(|b| match b.who {
        Who::Player => src.shared.script.tag_player(b.uuid, name, add),
        Who::Creature => b.home(src).mobs.tag(b.id, name, add),
        Who::Prop => b.home(src).props.tag(b.id, name, add),
        Who::Marker => src.shared.script.change_marker(b.uuid, |m| {
            let mut tags = m.tags();
            let new = crate::mobs::script::retag(&mut tags, name, add);
            if let Tag::Compound(f) = &mut m.nbt {
                snbt::put(f, "Tags", Tag::List(tags.into_iter().map(Tag::String).collect()));
            }
            new
        }).unwrap_or(false),
        Who::Thing => crate::things::tag(&b.home(src), b.id, name, add),
    }).count();
    match (changed, add) {
        (0, true) => Err("! Target either already has the tag or has too many tags".to_owned()),
        (0, false) => Err("! Target does not have this tag".to_owned()),
        (n, true) => Ok((n as i32, format!("Added tag '{name}' to {}", whom(&who)))),
        (n, false) => Ok((n as i32, format!("Removed tag '{name}' from {}", whom(&who)))),
    }
}

/// Moves a being, to another dimension if need be.
fn send(src: &Source, b: &Being, to: V3, rot: Option<(f32, f32)>) {
    let there = &src.shared;
    let home = b.home(src);
    match b.who {
        Who::Player if b.dim != there.dim => {
            there.players.send_to_dimension(b.uuid, there.dim, to);
        }
        Who::Player => {
            home.mobs.dismount(&home, b.uuid);
            home.vehicles.dismount(&home, b.uuid);
            home.props.dismount(&home, b.uuid);
            home.players.place(b.uuid, to, rot);
        }
        Who::Creature if b.dim != there.dim => {
            // Taken away there and made here, the same in all but its number.
            if let Some(mut nbt) = home.mobs.nbt_of(b.id) {
                home.mobs.despawn(&home, b.id);
                if let Tag::Compound(f) = &mut nbt {
                    f.retain(|(k, _)| k != "Pos");
                }
                there.mobs.summon_with(there, b.kind, to, Some(&nbt));
            }
        }
        Who::Creature => {
            home.mobs.put_at(&home, b.id, to, rot.map(|r| r.0));
        }
        Who::Marker => {
            src.shared.script.change_marker(b.uuid, |m| (m.pos, m.dim, m.rot) = (to, there.dim, rot.unwrap_or(m.rot)));
        }
        Who::Prop if b.dim != there.dim => {
            if let (Some(mut nbt), Some(kind)) = (home.props.nbt_of(b.id), crate::props::Kind::named(b.kind)) {
                home.props.remove(&home, b.id);
                if let Tag::Compound(f) = &mut nbt {
                    f.retain(|(k, _)| !matches!(k.as_str(), "Pos" | "block_pos") && (k != "Rotation" || rot.is_none()));
                    f.extend(rot.map(|r| ("Rotation".to_owned(), Tag::List(vec![Tag::Float(r.0), Tag::Float(r.1)]))));
                }
                there.props.summon(there, kind, to, &nbt);
            }
        }
        Who::Prop => {
            home.props.move_to(&home, b.id, to, rot);
        }
        Who::Thing if b.dim != there.dim => {
            if let (Some(mut nbt), Some(kind)) = (crate::things::nbt_of(&home, b.id), crate::things::named(b.kind)) {
                if let Some((store, _)) = home.vehicles.storage(b.id) {
                    // (What it holds goes with it.)
                    home.world.entities().set_chest(store, Vec::new());
                }
                crate::things::remove(&home, b.id);
                if let Tag::Compound(f) = &mut nbt {
                    f.retain(|(k, _)| k != "Pos" && (k != "Rotation" || rot.is_none()));
                    f.extend(rot.map(|r| ("Rotation".to_owned(), Tag::List(vec![Tag::Float(r.0), Tag::Float(r.1)]))));
                }
                crate::things::summon(there, kind, to, &nbt);
            }
        }
        Who::Thing => {
            crate::things::move_to(&home, b.id, to, rot);
        }
    }
}

/// `/tp <place>`, `<target>`, `<targets> <place> [rotation | facing ...]` or `<targets> <target>`.
pub fn teleport(src: &Source, r: &mut Reader<'_>) -> Deed {
    const USAGE: &str = "! Usage: /tp <x> <y> <z>, /tp <player>, /tp <targets> <x> <y> <z> [facing ...] or /tp <targets> <player>";
    if done(r) {
        return Err(USAGE.to_owned());
    }
    let place = |r: &Reader<'_>| r.rest().trim_start().starts_with(|c: char| c.is_ascii_digit() || matches!(c, '~' | '^' | '-' | '.' | '+')) && super::words(r.rest()).len() >= 3 && super::words(r.rest())[0].parse::<uuid::Uuid>().is_err();
    let who = if place(r) { vec![src.me()?.clone()] } else {
        let first = beings(src, r)?;
        if done(r) {
            let [to] = &first[..] else { return Err("! Only one entity is allowed here, but that means several".to_owned()) };
            let to = to.clone();
            let me = src.me()?.clone();
            let there = Source { shared: to.home(src), ..src.clone() };
            send(&there, &me, to.pos, Some(to.rot));
            return Ok((1, format!("Teleported {} to §f{}§r", whom(&[me]), to.name)));
        }
        first
    };
    if !place(r) {
        let to = one(src, r)?;
        end(r)?;
        let there = Source { shared: to.home(src), ..src.clone() };
        for b in &who {
            send(&there, b, to.pos, Some(to.rot));
        }
        return Ok(count(&who, format!("Teleported {} to §f{}§r", whom(&who), to.name)));
    }
    let to = position(src, r)?;
    if to.0.abs() > 3.0e7 || to.2.abs() > 3.0e7 || to.1.abs() > 2.0e7 {
        return Err("! That is too far out".to_owned());
    }
    // `~` in the rotation counts from the one moved where there is one.
    let mut face: Option<V3> = None;
    let mut rot = None;
    if !done(r) {
        if take(r, "facing") {
            face = Some(if take(r, "entity") {
                let b = one(src, r)?;
                let eyes = !done(r) && word(r, "eyes or feet")? == "eyes";
                (b.pos.0, b.pos.1 + if eyes { b.eye } else { 0.0 }, b.pos.2)
            } else {
                position(src, r)?
            });
        } else {
            rot = Some(rotation(src, r)?);
        }
        end(r)?;
    }
    for b in &who {
        let rot = face.map(|f| super::facing((to.0, to.1 + if src.eyes { b.eye } else { 0.0 }, to.2), f)).or(rot);
        send(src, b, to, rot);
    }
    Ok(count(&who, format!("Teleported {} to §a{:.1} {:.1} {:.1}", whom(&who), to.0, to.1, to.2)))
}

/// `/kill [targets]`.
pub fn kill(src: &Source, r: &mut Reader<'_>) -> Deed {
    let who = if done(r) { vec![src.me()?.clone()] } else { beings(src, r)? };
    end(r)?;
    for b in &who {
        let home = b.home(src);
        match b.who {
            Who::Player => home.players.harm_player(b.uuid, 1.0e30, "generic_kill"),
            Who::Creature => {
                home.mobs.slay(&home, b.id);
            }
            Who::Marker => {
                src.shared.script.drop_marker(b.uuid);
            }
            Who::Prop => {
                home.props.remove(&home, b.id);
            }
            Who::Thing => {
                crate::things::remove(&home, b.id);
            }
        }
    }
    Ok(count(&who, format!("Killed {}", whom(&who))))
}

/// `[name=nbt,...]` after an item, each with its namespace.
pub fn components(r: &mut Reader<'_>, bare: bool) -> Res<Vec<(String, Tag)>> {
    r.expect('[')?;
    let mut out = Vec::new();
    loop {
        r.space();
        if r.eat(']') {
            return Ok(out);
        }
        let key = r.id();
        if key.is_empty() {
            return Err("! An item's components are written [name=value,...]".to_owned());
        }
        r.space();
        // A bare name (in an item test: `*[damage]`) asks only that the component is there.
        if bare && !matches!(r.peek(), Some('=' | '~')) {
            out.push((full(key), Tag::Compound(Vec::new())));
            r.space();
            if !r.eat(',') {
                r.expect(']')?;
                return Ok(out);
            }
            continue;
        }
        if !r.eat('=') {
            r.expect('~').map_err(|_| "! An item's components are written [name=value,...]".to_owned())?;
        }
        r.space();
        out.push((full(key), r.tag()?));
        r.space();
        if !r.eat(',') {
            r.expect(']')?;
            return Ok(out);
        }
    }
}

/// An item as commands give one: `diamond_sword[enchantments={sharpness:5}]`.
pub fn item_stack(r: &mut Reader<'_>, count: u32) -> Res<Vec<u8>> {
    r.space();
    let name = r.id().to_owned();
    if name.is_empty() {
        return Err("! The item is missing".to_owned());
    }
    let id = crate::drops::item_named(bare(&name)).ok_or_else(|| format!("! There is no item called {name}"))?;
    if r.peek() != Some('[') {
        return if r.peek().is_some_and(|c| !c.is_whitespace()) { Err(format!("! Not expected after the item: {}", r.rest())) } else { Ok(crate::drops::stack_of(id, count)) };
    }
    let with = components(r, false)?;
    let tag = crate::nbt::compound([("id", Tag::String(name)), ("count", Tag::Int(count as i32)), ("components", Tag::Compound(with))]);
    crate::playerdata::item_from_tag(&tag).ok_or_else(|| "! That item could not be made".to_owned())
}

/// Gives a player a stack, what does not fit falling at their feet.
fn hand_over(src: &Source, b: &Being, stack: &[u8]) {
    let home = b.home(src);
    if crate::container::item_of(stack).is_some() {
        let (mut left, most) = (crate::drops::count_of(stack), crate::iteminfo::most(&crate::menu::Stack::from_raw(stack)).max(1));
        while left > 0 {
            let n = left.min(most);
            left -= n;
            let Some(part) = crate::drops::with_count(stack, n) else { return };
            if !home.players.give(b.uuid, &part) {
                home.drops.spawn(&home.players, home.next_entity_id(), (b.pos.0, b.pos.1 + 1.0, b.pos.2), part);
            }
        }
    }
}

/// `/give <targets> <item> [count]`.
pub fn give(src: &Source, r: &mut Reader<'_>) -> Deed {
    if done(r) {
        return Err("! Usage: /give <player> <item> [count]".to_owned());
    }
    let who = players(src, r)?;
    let from = r.at;
    item_stack(r, 1)?;
    let n: u32 = maybe(r, "The count", 1)?;
    end(r)?;
    let item = crate::container::item_of(&item_stack(&mut Reader { text: r.text, at: from }, 1)?).ok_or("! The item is missing")?;
    let most = crate::iteminfo::max_stack(item).max(1) * 100;
    if n < 1 || n > most {
        return Err(format!("! The count must be between 1 and {most}"));
    }
    let stack = item_stack(&mut Reader { text: r.text, at: from }, n)?;
    for b in &who {
        hand_over(src, b, &stack);
    }
    Ok(count(&who, format!("Gave §a{n} §f{}§r to {}", crate::drops::item_name(item).unwrap_or("?"), whom(&who))))
}

/// `/xp <add|set|query> <targets> ...`, and Titan's own `/xp <player> <points>`.
pub fn experience(src: &Source, r: &mut Reader<'_>) -> Deed {
    if done(r) {
        return Err("! Usage: /xp <add|set> <targets> <amount> [points|levels], or /xp query <player> <points|levels>".to_owned());
    }
    let from = r.at;
    let what = match word(r, "add, set or query")? {
        w @ ("add" | "set" | "query") => w,
        _ => {
            r.at = from;
            "add"
        }
    };
    let who = players(src, r)?;
    let levels = |r: &mut Reader<'_>| -> Res<bool> {
        if done(r) {
            return Ok(false);
        }
        match word(r, "points or levels")? {
            "points" => Ok(false),
            "levels" => Ok(true),
            other => Err(format!("! {other}? Use points or levels")),
        }
    };
    use crate::xp::{level_of, points_at};
    if what == "query" {
        let [b] = &who[..] else { return Err("! Only one player is allowed here, but that means several".to_owned()) };
        let level = level_of(b.xp);
        return Ok(if levels(r)? { (level as i32, format!("§f{}§r has {level} experience levels", b.name)) } else {
            let points = b.xp - points_at(level);
            (points as i32, format!("§f{}§r has {points} experience points", b.name))
        });
    }
    let n: i64 = number(r, "The amount")?;
    let by_level = levels(r)?;
    end(r)?;
    if n.abs() > 100_000_000 || (what == "set" && n < 0) {
        return Err("! That amount does not fit".to_owned());
    }
    for b in &who {
        let level = level_of(b.xp);
        let within = b.xp - points_at(level);
        let at_level = |l: i64, share: f32| {
            let l = l.clamp(0, 21_862) as u32;
            points_at(l) + (share * crate::xp::needed_for_next(l) as f32) as u32
        };
        let new = match (what, by_level) {
            ("add", false) => (i64::from(b.xp) + n).clamp(0, i64::from(u32::MAX)) as u32,
            ("add", true) => at_level(i64::from(level) + n, crate::xp::progress_of(b.xp)),
            (_, true) => at_level(n, crate::xp::progress_of(b.xp)),
            _ => {
                if n >= i64::from(crate::xp::needed_for_next(level)) {
                    return Err("! Cannot set experience points above the maximum points for the player's current level".to_owned());
                }
                b.xp - within + n as u32
            }
        };
        src.shared.players.set_xp(b.uuid, new);
    }
    let unit = if by_level { "levels" } else { "points" };
    Ok(count(&who, if what == "add" { format!("Gave §a{n}§r experience {unit} to {}", whom(&who)) } else { format!("Set §a{n}§r experience {unit} on {}", whom(&who)) }))
}

/// `/effect give <targets> <effect> [seconds|infinite] [amplifier] [hideParticles]`, `/effect clear [targets] [effect]`.
pub fn effect(src: &Source, r: &mut Reader<'_>) -> Deed {
    let known = |name: &str| crate::effects::effect_id(bare(name)).ok_or_else(|| format!("! No effect called {name}"));
    match word(r, "give or clear")? {
        "give" => {
            // Players and creatures alike.
            let who: Vec<Being> = beings(src, r)?.into_iter().filter(|b| matches!(b.who, Who::Player | Who::Creature)).collect();
            if who.is_empty() {
                return Err("! Nothing there can be given an effect".to_owned());
            }
            let id = known(word(r, "The effect")?)?;
            let ticks = if take(r, "infinite") { -1 } else {
                let seconds: i32 = maybe(r, "The seconds", 30)?;
                if !(1..=1_000_000).contains(&seconds) {
                    return Err("! The seconds go from 1 to 1000000, or are infinite".to_owned());
                }
                seconds * 20
            };
            // (As the game counts it: 0 for level I, 1 for level II.)
            let amplifier: u8 = maybe(r, "The amplifier", 0)?;
            let how = match done(r) || !maybe(r, "Whether to hide the particles", false)? {
                true => 0,
                false => crate::effects::Effect::UNSEEN | crate::effects::Effect::NO_ICON,
            };
            end(r)?;
            for b in &who {
                let effect = crate::effects::Effect { id, amplifier, ticks, how };
                match b.who {
                    Who::Player => {
                        src.shared.players.give_effect(b.uuid, effect);
                    }
                    _ => src.shared.dimension(b.dim).mobs.give_effect(&src.shared.dimension(b.dim), b.id, effect),
                }
            }
            Ok(count(&who, format!("Gave {} {} to {}", crate::effects::EFFECTS[usize::from(id)], u16::from(amplifier) + 1, whom(&who))))
        }
        "clear" => {
            let who: Vec<Being> = if done(r) { vec![src.me()?.clone()] } else { beings(src, r)?.into_iter().filter(|b| matches!(b.who, Who::Player | Who::Creature)).collect() };
            let id = if done(r) { 255 } else { known(word(r, "The effect")?)? };
            for b in &who {
                match b.who {
                    Who::Player => {
                        src.shared.players.give_effect(b.uuid, crate::effects::Effect { id, amplifier: 0, ticks: 0, how: 0 });
                    }
                    _ => src.shared.dimension(b.dim).mobs.clear_effects(b.id, (id != 255).then_some(id)),
                }
            }
            Ok(count(&who, format!("Took effects away from {}", whom(&who))))
        }
        other => Err(format!("! {other}? Use give or clear")),
    }
}

/// `/gamemode <mode> [targets]`, and its short forms.
pub fn game_mode(src: &Source, used: &str, r: &mut Reader<'_>) -> Deed {
    let wanted = match used {
        "gmc" => "c",
        "gms" => "s",
        "gmsp" => "sp",
        "gma" => "a",
        _ if done(r) => return Err("! Usage: /gamemode <creative|survival|spectator|adventure> [player], or /gm c|s|sp|a".to_owned()),
        _ => word(r, "The game mode")?,
    };
    let (mode, label) = match wanted.to_ascii_lowercase().as_str() {
        "creative" | "c" => (1, "Creative"),
        "survival" | "s" => (0, "Survival"),
        "spectator" | "sp" => (3, "Spectator"),
        "adventure" | "a" => (2, "Adventure"),
        other => return Err(format!("! Unknown game mode: {other} (use creative or c, survival or s, spectator or sp, adventure or a)")),
    };
    let who = if done(r) { vec![src.me()?.clone()] } else { players(src, r)? };
    end(r)?;
    for b in &who {
        if !crate::java::heard::mode(&src.shared, &b.name, mode) {
            src.shared.players.set_game_mode(&b.name, mode);
        }
    }
    Ok(count(&who, format!("Set {}'s game mode to §a{label}§r", whom(&who))))
}

/// A kind of harm by its name, as the server keeps it.
pub fn harm_named(name: &str) -> Res<&'static str> {
    static NAMES: std::sync::Mutex<Vec<&'static str>> = std::sync::Mutex::new(Vec::new());
    let name = bare(name);
    if crate::config_data::registry_entry_id("damage_type", name).is_none() {
        return Err(format!("! There is no damage type {name}"));
    }
    let mut names = NAMES.lock().unwrap_or_else(|e| e.into_inner());
    // Each of the game's few dozen kinds is kept once, for good.
    Ok(names.iter().find(|n| **n == name).copied().unwrap_or_else(|| {
        let kept: &'static str = Box::leak(name.to_owned().into_boxed_str());
        names.push(kept);
        kept
    }))
}

/// `/damage <target> <amount> [type] [at <place> | by <entity> [from <cause>]]`.
pub fn damage(src: &Source, r: &mut Reader<'_>) -> Deed {
    let b = one(src, r)?;
    let amount: f32 = number(r, "The amount")?;
    if amount < 0.0 || !amount.is_finite() {
        return Err("! The amount must not be below 0".to_owned());
    }
    let cause = if done(r) { "generic" } else { harm_named(word(r, "The kind of harm")?)? };
    let (mut from, mut by) = (None, None);
    if take(r, "at") {
        from = Some(position(src, r)?);
    } else if take(r, "by") {
        let who = one(src, r)?;
        from = Some(who.pos);
        by = Some(if take(r, "from") { one(src, r)? } else { who });
    }
    end(r)?;
    let home = b.home(src);
    match b.who {
        Who::Player => {
            if b.mode == 1 || b.mode == 3 {
                return Err("! Target is invulnerable to the given damage type".to_owned());
            }
            match (&by, from) {
                (Some(by), Some(at)) => {
                    let (dx, dz) = (b.pos.0 - at.0, b.pos.2 - at.2);
                    let far = dx.hypot(dz).max(0.01);
                    home.players.strike(b.uuid, crate::players::Blow { amount, cause, by: by.id, push: Some((dx / far, dz / far)), ..Default::default() });
                }
                _ => home.players.harm_player(b.uuid, amount, cause),
            }
        }
        Who::Creature => {
            let by = by.filter(|b| b.who == Who::Player).map(|b| (b.uuid, b.id));
            home.mobs.harm(&home, b.id, amount, cause, by, from);
        }
        Who::Prop if home.props.harm(&home, b.id) => {}
        _ => return Err("! Target is invulnerable to the given damage type".to_owned()),
    }
    Ok((1, format!("Applied {amount:.1} damage to {}", b.name)))
}

/// `/ride <target> mount <vehicle>` or `dismount`.
pub fn ride(src: &Source, r: &mut Reader<'_>) -> Deed {
    let b = one(src, r)?;
    let home = b.home(src);
    match word(r, "mount or dismount")? {
        "mount" => {
            let on = one(src, r)?;
            end(r)?;
            if on.who == Who::Player {
                return Err("! Players can't be ridden".to_owned());
            }
            if on.uuid == b.uuid || b.riders.contains(&on.id) {
                return Err("! Can't mount entity on itself or any of its passengers".to_owned());
            }
            if on.dim != b.dim {
                return Err("! Can't mount entity in different dimension".to_owned());
            }
            let seated = match b.who {
                Who::Player if on.who == Who::Prop => home.props.seat(&home, (b.uuid, b.id), on.id),
                Who::Prop if matches!(on.who, Who::Creature | Who::Prop | Who::Thing) => home.props.mount(&home, b.id, on.id),
                Who::Player | Who::Creature if on.who == Who::Thing => home.vehicles.seat(&home, (b.id, (b.who == Who::Player).then_some(b.uuid)), on.id),
                Who::Player => home.mobs.seat(&home, Some((b.uuid, b.id)), None, on.id),
                Who::Creature => home.mobs.seat(&home, None, Some(b.id), on.id),
                _ => false,
            };
            if seated { Ok((1, format!("{} started riding {}", b.name, on.name))) } else { Err(format!("! {} couldn't start riding {}", b.name, on.name)) }
        }
        "dismount" => {
            end(r)?;
            let off = match b.who {
                Who::Player => home.mobs.dismount(&home, b.uuid).is_some() || home.vehicles.dismount(&home, b.uuid).is_some() || home.props.dismount(&home, b.uuid).is_some(),
                Who::Prop => home.props.climb_down(&home, b.id),
                _ => home.vehicles.unseat(&home, b.id) || home.mobs.unseat(&home, b.id),
            };
            if off { Ok((1, format!("{} stopped riding", b.name))) } else { Err(format!("! {} is not riding any vehicle", b.name)) }
        }
        other => Err(format!("! {other}? Use mount or dismount")),
    }
}

/// `/rotate <target> <rotation>` or `facing ...`.
pub fn rotate(src: &Source, r: &mut Reader<'_>) -> Deed {
    let b = one(src, r)?;
    let mut look = None;
    let rot = if take(r, "facing") {
        let (at, entity) = if take(r, "entity") {
            let to = one(src, r)?;
            let eyes = !done(r) && word(r, "eyes or feet")? == "eyes";
            ((to.pos.0, to.pos.1 + if eyes { to.eye } else { 0.0 }, to.pos.2), Some((to.id, eyes)))
        } else {
            (position(src, r)?, None)
        };
        look = Some(titan_protocol::packets::play::LookAt { eyes: src.eyes, at, entity });
        // (From the feet, unless `/execute anchored eyes` says otherwise.)
        super::facing((b.pos.0, b.pos.1 + if src.eyes { b.eye } else { 0.0 }, b.pos.2), at)
    } else {
        rotation(&Source { rot: b.rot, ..src.clone() }, r)?
    };
    end(r)?;
    let there = Source { shared: b.home(src), ..src.clone() };
    if b.who == Who::Player {
        there.shared.players.turn(b.uuid, rot, look);
    } else {
        send(&there, &b, b.pos, Some(rot));
    }
    Ok((1, format!("Rotated {}", b.name)))
}

/// `/random <value|roll> <range> [sequence]`, `/random reset <*|sequence> [seed] [with the world's seed] [with its name]`.
pub fn random(src: &Source, r: &mut Reader<'_>) -> Deed {
    let how = word(r, "value, roll or reset")?;
    if how == "reset" {
        let name = word(r, "* or a sequence")?;
        let start = if done(r) {
            None
        } else {
            let seed = word(r, "The seed")?;
            let seed = seed.parse::<i32>().map_err(|_| format!("! {seed} is not a whole number"))?;
            let mut flag = || if done(r) { Ok(true) } else { match word(r, "true or false")? { "true" => Ok(true), "false" => Ok(false), other => Err(format!("! {other}? Use true or false")) } };
            Some((seed, flag()?, flag()?))
        };
        end(r)?;
        if name == "*" {
            let n = src.shared.script.sequences(|s| s.clear(start));
            return Ok((n as i32, format!("Reset {n} random sequence(s)")));
        }
        let name = full(name);
        src.shared.script.sequences(|s| s.reset(&name, src.shared.world.seed() as i64, start));
        return Ok((1, format!("Reset random sequence {name}")));
    }
    if !matches!(how, "value" | "roll") {
        return Err(format!("! {how}? Use value, roll or reset"));
    }
    let range = Range::parse(word(r, "The range")?)?;
    let (lo, hi) = (range.0.map_or(i64::from(i32::MIN), |n| n as i64), range.1.map_or(i64::from(i32::MAX), |n| n as i64));
    let wide = hi - lo;
    if wide < 1 {
        return Err("! The range of the random value must be at least 2".to_owned());
    }
    if wide >= i64::from(i32::MAX) {
        return Err("! The range of the random value must be at most 2147483646".to_owned());
    }
    let n = if done(r) {
        (lo + i64::from(crate::enchant::chance(wide as u32 + 1))) as i32
    } else {
        let name = full(word(r, "The sequence")?);
        end(r)?;
        src.shared.script.sequences(|s| s.between(&name, src.shared.world.seed() as i64, lo as i32, hi as i32))
    };
    if how == "roll" {
        let line = format!("{} rolled {n} (from {lo} to {hi})", src.name);
        src.shared.players.broadcast_everywhere(frame(&titan_protocol::packets::play::SystemChat::new(line)));
        return Ok((n, String::new()));
    }
    Ok((n, format!("Random value: {n}")))
}

const SOUND_SOURCES: [&str; 11] = ["master", "music", "record", "weather", "block", "hostile", "neutral", "player", "ambient", "voice", "ui"];

fn sound_source(name: &str) -> Res<i32> {
    SOUND_SOURCES.iter().position(|s| *s == name).map(|i| i as i32).ok_or_else(|| format!("! {name}? Use one of: {}", SOUND_SOURCES.join(", ")))
}

/// `/playsound <sound> [source] [targets] [place] [volume] [pitch] [least volume]`.
pub fn play_sound(src: &Source, r: &mut Reader<'_>) -> Deed {
    let name = full(word(r, "The sound")?);
    let source = if done(r) { 0 } else { sound_source(word(r, "The source")?)? };
    let who = if done(r) { vec![src.me()?.clone()] } else { players(src, r)? };
    let at = if done(r) { src.pos } else { position(src, r)? };
    let volume: f32 = maybe(r, "The volume", 1.0)?;
    let pitch: f32 = maybe(r, "The pitch", 1.0f32)?.clamp(0.0, 2.0);
    let least: f32 = maybe(r, "The least volume", 0.0f32)?.clamp(0.0, 1.0);
    end(r)?;
    let reach = f64::from(volume.max(1.0)) * 16.0;
    let mut heard = Vec::new();
    for b in who.into_iter().filter(|b| b.dim == src.shared.dim) {
        let d = (at.0 - b.pos.0, at.1 - b.pos.1, at.2 - b.pos.2);
        let far = (d.0 * d.0 + d.1 * d.1 + d.2 * d.2).sqrt();
        let (mut pos, mut loud) = (at, volume);
        if far > reach {
            // Too far off to hear, unless told a volume it never falls under: then from that side.
            if least <= 0.0 {
                continue;
            }
            pos = (b.pos.0 + d.0 / far * 2.0, b.pos.1 + d.1 / far * 2.0, b.pos.2 + d.2 / far * 2.0);
            loud = least;
        }
        src.shared.players.send_to(b.id, frame(&titan_protocol::packets::play::NamedSound { name: name.clone(), source, pos, volume: loud, pitch }));
        heard.push(b);
    }
    if heard.is_empty() {
        return Err("! The sound is too far away to be heard".to_owned());
    }
    Ok(count(&heard, format!("Played sound {name} to {}", whom(&heard))))
}

/// `/stopsound <targets> [source|*] [sound]`.
pub fn stop_sound(src: &Source, r: &mut Reader<'_>) -> Deed {
    let who = players(src, r)?;
    let source = if done(r) || take(r, "*") { None } else { Some(sound_source(word(r, "The source")?)?) };
    let name = if done(r) { None } else { Some(full(word(r, "The sound")?)) };
    end(r)?;
    for b in &who {
        src.shared.players.send_to(b.id, frame(&titan_protocol::packets::play::StopSound { source, name: name.clone() }));
    }
    Ok(count(&who, name.map_or_else(|| "Stopped sounds".to_owned(), |n| format!("Stopped sound '{n}'"))))
}

/// `/dialog show <targets> <dialog>` and `/dialog clear <targets>`: one of the game's own
/// screens (or a pack's, or one written out in full) put before players, or taken away.
pub fn dialog(src: &Source, r: &mut Reader<'_>) -> Deed {
    use titan_protocol::packets::play::{ClearDialog, ShowDialog};
    let what = word(r, "show or clear")?;
    let who = players(src, r)?;
    let said = |one: &str, many: &str| if let [only] = &who[..] { format!("{one} {}", only.name) } else { format!("{many} {} players", who.len()) };
    match what {
        "show" => {
            r.space();
            let text = r.rest().trim();
            // Written out in full, or one there is by name.
            let dialog = if text.starts_with('{') {
                let tag = super::snbt::parse(text).map_err(|e| format!("! {e}"))?;
                ShowDialog { known: None, written: crate::nbt::write_network(&tag) }
            } else {
                let name = bare(text);
                let id = crate::config_data::registry_entry_id("dialog", name).ok_or_else(|| format!("! There is no dialog called {text}"))?;
                ShowDialog { known: Some(id), written: Vec::new() }
            };
            for b in &who {
                src.shared.players.send_to(b.id, frame(&dialog));
            }
            Ok(count(&who, said("Displayed dialog to", "Displayed dialog to")))
        }
        "clear" => {
            end(r)?;
            for b in &who {
                src.shared.players.send_to(b.id, frame(&ClearDialog));
            }
            Ok(count(&who, said("Cleared dialog for", "Cleared dialog for")))
        }
        other => Err(format!("! {other}? Use show or clear")),
    }
}

/// `/swing [targets] [mainhand|offhand]`.
pub fn swing(src: &Source, r: &mut Reader<'_>) -> Deed {
    let who = if done(r) { vec![src.me()?.clone()] } else { beings(src, r)? };
    let action = match if done(r) { "mainhand" } else { word(r, "mainhand or offhand")? } {
        "mainhand" => 0,
        "offhand" => 3,
        other => return Err(format!("! {other}? Use mainhand or offhand")),
    };
    let who: Vec<Being> = who.into_iter().filter(|b| matches!(b.who, Who::Player | Who::Creature)).collect();
    if who.is_empty() {
        return Err("! Nobody there has arms to swing".to_owned());
    }
    for b in &who {
        b.home(src).players.broadcast(frame(&titan_protocol::packets::play::Animate { entity_id: b.id, action }));
    }
    Ok(count(&who, format!("Swung the arm of {}", whom(&who))))
}

/// A number worked out as loot tables work theirs out (`/compute`, and `data modify … compute`):
/// about nothing in particular (`default`), a block (`block <pos>`) or somebody (`entity <who>`),
/// as a whole number or not (`integer`, `float`), from a number provider: one written out, or a
/// data pack's by name. Gives the number and what it came from.
pub fn computed(src: &Source, r: &mut Reader<'_>) -> Res<(f64, bool, String)> {
    use super::loot::Case;
    let about = word(r, "default, block or entity")?;
    let case = match about {
        "default" => Case::of(src),
        "block" => {
            let at = position(src, r)?;
            let cell = (at.0.floor() as i32, at.1.floor() as i32, at.2.floor() as i32);
            Case { pos: at, state: src.shared.world.block_at(cell.0, cell.1, cell.2), ..Case::of(src) }
        }
        "entity" => {
            let who = one(src, r)?;
            Case { pos: who.pos, me: Some(who), ..Case::of(src) }
        }
        other => return Err(format!("! {other}? Use default, block or entity")),
    };
    let whole = match word(r, "integer or float")? {
        "integer" => true,
        "float" => false,
        other => return Err(format!("! {other}? Use integer or float")),
    };
    r.space();
    let (provider, label) = if r.peek() == Some('{') {
        (super::packs::to_json(&r.tag()?), "It".to_owned())
    } else {
        let name = word(r, "The number")?;
        match name.parse::<f64>() {
            Ok(n) => (serde_json::json!(n), "It".to_owned()),
            Err(_) => match src.shared.script.packs().number(whole, name) {
                Some(theirs) => ((*theirs).clone(), full(name)),
                None => return Err(format!("! There is no number provider called {name}")),
            },
        }
    };
    let value = super::loot::number(&provider, &case, whole);
    if !value.is_finite() {
        return Err(format!("! {label} came to {value}, which is no number to use"));
    }
    Ok((value, whole, label))
}

/// `/compute <default|block <pos>|entity <who>> <integer|float> <number> [scale]`: says what
/// a number provider comes to, and gives it (a float times `scale`, rounded down) for
/// `/execute store` to keep.
pub fn compute(src: &Source, r: &mut Reader<'_>) -> Deed {
    let (value, whole, label) = computed(src, r)?;
    let scale = if whole || done(r) { 1.0 } else { number::<f64>(r, "The scale")? };
    end(r)?;
    let result = (value * scale).floor();
    Ok((result as i32, if result == value { format!("{label} comes to §a{result}") } else { format!("{label} comes to §a{value}§r, taken as §a{result}") }))
}

/// The screen effects each player's game has been told to draw with.
static POST_EFFECTS: std::sync::Mutex<Option<std::collections::HashMap<uuid::Uuid, Vec<String>>>> = std::sync::Mutex::new(None);

/// `/posteffect <add|remove> <players> <effect>`, `/posteffect clear <players>`, `/posteffect
/// list <player>`: the screen effects (the game's shaders, by name) a player's game draws with.
pub fn post_effect(src: &Source, r: &mut Reader<'_>) -> Deed {
    let what = word(r, "add, remove, clear or list")?;
    if !matches!(what, "add" | "remove" | "clear" | "list") {
        return Err(format!("! {what}? Use add, remove, clear or list"));
    }
    let who: Vec<Being> = players(src, r)?;
    let effect = if matches!(what, "add" | "remove") {
        let name = word(r, "The post effect")?;
        Some(if name.contains(':') { name.to_owned() } else { format!("minecraft:{name}") })
    } else {
        None
    };
    end(r)?;
    let mut all = POST_EFFECTS.lock().unwrap_or_else(|e| e.into_inner());
    let all = all.get_or_insert_with(Default::default);
    if what == "list" {
        let Some(one) = who.first() else { return Err("! No player was found".to_owned()) };
        let has = all.get(&one.uuid).cloned().unwrap_or_default();
        return Ok((has.len() as i32, if has.is_empty() { format!("Player {} does not have any post effects", one.name) } else { format!("Player {} has {} post effect(s): {}", one.name, has.len(), has.join(", ")) }));
    }
    let mut changed = Vec::new();
    for b in &who {
        let has = all.entry(b.uuid).or_default();
        let did = match (what, &effect) {
            ("add", Some(effect)) if !has.contains(effect) => {
                has.push(effect.clone());
                true
            }
            ("remove", Some(effect)) if has.contains(effect) => {
                has.retain(|e| e != effect);
                true
            }
            ("clear", _) if !has.is_empty() => {
                has.clear();
                true
            }
            _ => false,
        };
        if did {
            b.home(src).players.send_to(b.id, frame(&titan_protocol::packets::play::PostEffects { effects: has.clone() }));
            changed.push(b.clone());
        }
    }
    if changed.is_empty() {
        return Err(match what {
            "add" => "! Player already has the specified post effect",
            "remove" => "! Player does not have the specified post effect",
            _ => "! Player does not have any post effects to remove",
        }.to_owned());
    }
    let whom = whom(&changed);
    let effect = effect.unwrap_or_default();
    Ok(count(&changed, match what {
        "add" => format!("Added post effect {effect} to {whom}"),
        "remove" => format!("Removed post effect {effect} from {whom}"),
        _ => format!("Removed all post effects from {whom}"),
    }))
}

/// `/spectate [target] [player]`: a spectator sees with another's eyes, or stops.
pub fn spectate(src: &Source, r: &mut Reader<'_>) -> Deed {
    let to = if done(r) { None } else { Some(one(src, r)?) };
    let who = if done(r) { src.me()?.clone() } else { one(src, r)? };
    end(r)?;
    if who.who != Who::Player {
        return Err("! Only a player can spectate".to_owned());
    }
    if who.mode != 3 {
        return Err(format!("! {} is not in spectator mode", who.name));
    }
    let camera = |id: Option<i32>| src.shared.players.look_through(who.uuid, id);
    match to {
        Some(to) if to.uuid == who.uuid => Err("! Cannot spectate yourself".to_owned()),
        Some(to) if !matches!(to.who, Who::Player | Who::Creature | Who::Prop) => Err(format!("! {} cannot be spectated", to.name)),
        Some(to) => {
            let there = Source { shared: to.home(src), ..src.clone() };
            send(&there, &who, to.pos, Some(to.rot));
            camera(Some(to.id));
            Ok((1, format!("Now spectating {}", to.name)))
        }
        None => {
            camera(None);
            Ok((1, "No longer spectating an entity".to_owned()))
        }
    }
}

/// `/advancement <grant|revoke> <targets> <everything|only|from|through|until> ...`.
pub fn advancement(src: &Source, r: &mut Reader<'_>) -> Deed {
    let grant = match word(r, "grant or revoke")? {
        "grant" => true,
        "revoke" => false,
        other => return Err(format!("! {other}? Use grant or revoke")),
    };
    let who = players(src, r)?;
    let how = word(r, "everything, only, from, through or until")?;
    let (list, part) = if how == "everything" { (src.shared.advancements.branch("", true, true), None) } else {
        let id = bare(word(r, "The advancement")?).to_owned();
        if !src.shared.advancements.known(&id) {
            return Err(format!("! There is no advancement {id}"));
        }
        let part = if how == "only" && !done(r) { Some(r.rest().trim().to_owned()) } else { None };
        if part.is_none() {
            end(r)?;
        }
        (match how {
            "only" => vec![id],
            "from" => src.shared.advancements.branch(&id, false, true),
            "until" => src.shared.advancements.branch(&id, true, false),
            "through" => src.shared.advancements.branch(&id, true, true),
            other => return Err(format!("! {other}? Use everything, only, from, through or until")),
        }, part)
    };
    let mut changed = 0;
    for b in &who {
        changed += crate::advancements::change(&src.shared, b.uuid, &list, part.as_deref(), grant);
    }
    let what = match (&list[..], &part) {
        ([one], Some(p)) => format!("criterion '{p}' of {one}"),
        ([one], None) => format!("the advancement {one}"),
        _ => format!("{} advancements", list.len()),
    };
    if changed == 0 {
        return Err(if grant { format!("! Couldn't grant {what} to {} as they already have it", whom(&who)) } else { format!("! Couldn't revoke {what} from {} as they don't have it", whom(&who)) });
    }
    Ok((changed as i32, format!("{} {what} {} {}", if grant { "Granted" } else { "Revoked" }, if grant { "to" } else { "from" }, whom(&who))))
}

/// `/say <message>` and `/me <action>`, with selectors in them named.
pub fn say(src: &Source, used: &str, r: &mut Reader<'_>) -> Deed {
    r.space();
    let text = r.rest();
    if text.is_empty() {
        return Err("! Usage: /say <message>".to_owned());
    }
    let mut said = String::new();
    let mut at = Reader::new(text);
    while let Some(c) = at.peek() {
        if c == '@' && src.level >= 2 {
            let from = at.at;
            // A selector, up to the end of its brackets.
            let whole = &super::words(&text[from..]).first().copied().unwrap_or("");
            let cut = if whole.contains('[') { whole.rfind(']').map_or(whole.len(), |i| i + 1) } else { 2.min(whole.len()) };
            if let Ok(found) = whole.get(..cut).ok_or(String::new()).and_then(|w| super::select::read(src, &mut Reader::new(w))) {
                said.push_str(&found.iter().map(|b| b.name.as_str()).collect::<Vec<_>>().join(", "));
                at.at = from + cut;
                continue;
            }
        }
        said.extend(at.next());
    }
    let line = if used == "me" { format!("* {} {said}", src.name) } else { format!("[{}] {said}", src.name) };
    tracing::info!("{line}");
    let kind = if used == "me" { "emote_command" } else { "say_command" };
    let text_of = |s: &str| crate::nbt::write_network(&crate::nbt::Tag::String(s.to_owned()));
    let plain = frame(&titan_protocol::packets::play::DisguisedChat { message: text_of(&said), chat_type: crate::config_data::registry_entry_id("chat_type", kind).unwrap_or(0), name: text_of(&src.name) });
    // Signed by the game, and nothing in it changed: it goes on signed.
    match crate::signed::carried(text, &src.name, kind, None).filter(|_| said == text) {
        Some(signed) => src.shared.players.broadcast_signed(plain, signed),
        None => src.shared.players.broadcast_everywhere(plain),
    }
    Ok((1, String::new()))
}

/// `/trigger <objective> [add|set <value>]`: the one score a player may change themselves.
pub fn trigger(src: &Source, r: &mut Reader<'_>) -> Deed {
    let me = src.me()?.clone();
    let board = &src.shared.scoreboard;
    let name = word(r, "The objective")?;
    if !board.objectives().iter().any(|(n, o)| n == name && o.criteria == "trigger") {
        return Err("! You can only trigger objectives that are 'trigger' type".to_owned());
    }
    let (how, n) = if done(r) { ("add", 1) } else {
        let how = word(r, "add or set")?;
        if !matches!(how, "add" | "set") {
            return Err(format!("! {how}? Use add or set"));
        }
        (how, number::<i32>(r, "The value")?)
    };
    if !board.take_leave(&me.holder(), name) {
        return Err("! You cannot trigger this objective yet".to_owned());
    }
    let value = board.update(&src.shared.players, &me.holder(), name, |old| if how == "add" { old.saturating_add(n) } else { n })?;
    Ok((value, match (how, n) {
        ("add", 1) => format!("Triggered [{name}]"),
        ("add", _) => format!("Triggered [{name}] (added {n} to value)"),
        _ => format!("Triggered [{name}] (set value to {n})"),
    }))
}

/// `/scoreboard players ...`, by selectors that find creatures too.
pub fn scores(src: &Source, r: &mut Reader<'_>) -> Deed {
    let board = &src.shared.scoreboard;
    let players = &src.shared.players;
    word(r, "players")?;
    let objective = |r: &mut Reader<'_>| -> Res<String> {
        let name = word(r, "The objective")?;
        if board.has_objective(name) { Ok(name.to_owned()) } else { Err(format!("! There is no objective called {name}")) }
    };
    match word(r, "list, get, set, add, remove, reset, enable, display or operation")? {
        "list" if done(r) => {
            let all = board.holders();
            Ok((all.len() as i32, if all.is_empty() { "There are no tracked entities".to_owned() } else { format!("There are {} tracked entities: {}", all.len(), all.join(", ")) }))
        }
        "list" => {
            let who = holders(src, r)?.into_iter().next().ok_or("! Nobody was found")?;
            let scores = board.scores_of(&who);
            Ok((scores.len() as i32, if scores.is_empty() { format!("{who} has no scores") } else { format!("{who} has {} score(s): {}", scores.len(), scores.iter().map(|(o, s)| format!("{o} = {s}")).collect::<Vec<_>>().join(", ")) }))
        }
        "get" => {
            let who = holders(src, r)?.into_iter().next().ok_or("! Nobody was found")?;
            let what = objective(r)?;
            board.get(&who, &what).map(|s| (s, format!("{who} has {s} [{what}]"))).ok_or_else(|| format!("! {who} has no score for {what}"))
        }
        how @ ("set" | "add" | "remove") => {
            let who = holders(src, r)?;
            let what = objective(r)?;
            board.may_set(&what)?;
            let n: i32 = number(r, "The number")?;
            let mut sum = 0i32;
            let mut last = 0;
            for name in &who {
                last = board.update(players, name, &what, |old| match how {
                    "set" => n,
                    "add" => old.wrapping_add(n),
                    _ => old.wrapping_sub(n),
                })?;
                sum = sum.wrapping_add(last);
            }
            let value = if how == "set" { n.wrapping_mul(who.len() as i32) } else { sum };
            Ok((value, match &who[..] {
                [one] => format!("Set [{what}] for {one} to {last}"),
                _ => format!("Changed [{what}] for {} entities", who.len()),
            }))
        }
        // What a line shows of its own: words in place of the holder's name, or how its number
        // shows. With nothing after the objective it is as it was.
        "display" => {
            let what = word(r, "name or numberformat")?;
            if !matches!(what, "name" | "numberformat") {
                return Err("! Usage: /scoreboard players display <name|numberformat> <targets> <objective> [what to show]".to_owned());
            }
            let who = holders(src, r)?;
            let on = objective(r)?;
            let rest = r.rest().trim().to_owned();
            r.at = r.text.len();
            let (name, format) = match (what, rest.is_empty()) {
                ("name", true) => (Some(None), None),
                ("name", false) => (Some(Some(crate::admin::text_of(&rest))), None),
                (_, true) => (None, Some(None)),
                (_, false) => (None, Some(Some(crate::scoreboard::Shown::read(&rest)?))),
            };
            for holder in &who {
                board.style_line(players, holder, &on, name.clone(), format.clone())?;
            }
            let whom = match who.as_slice() {
                [one] => one.clone(),
                many => format!("{} entities", many.len()),
            };
            let thing = if what == "name" { "display name" } else { "number format" };
            Ok((who.len() as i32, if rest.is_empty() { format!("Cleared the {thing} for {whom} in [{on}]") } else { format!("Changed the {thing} for {whom} in [{on}]") }))
        }
        "reset" => {
            let who = holders(src, r)?;
            let what = if done(r) { None } else { Some(objective(r)?) };
            for name in &who {
                board.reset(players, name, what.as_deref());
            }
            Ok((who.len() as i32, format!("Reset scores for {} holder(s)", who.len())))
        }
        "enable" => {
            let who = holders(src, r)?;
            let what = objective(r)?;
            if !board.objectives().iter().any(|(n, o)| *n == what && o.criteria == "trigger") {
                return Err("! Enable only works on trigger-objectives".to_owned());
            }
            let mut changed = 0;
            for name in &who {
                // It is there to be triggered from then on, at 0 if it had no score.
                if board.get(name, &what).is_none() {
                    board.update(players, name, &what, |old| old)?;
                }
                changed += i32::from(board.give_leave(name, &what));
            }
            if changed == 0 { Err("! Nothing changed: that trigger is already enabled".to_owned()) } else { Ok((changed, format!("Enabled trigger [{what}] for {} holder(s)", who.len()))) }
        }
        "operation" => {
            let who = holders(src, r)?;
            let what = objective(r)?;
            board.may_set(&what)?;
            let how = word(r, "The operation")?;
            let from = holders(src, r)?;
            let other = objective(r)?;
            let mut sum = 0i32;
            for name in &who {
                // The game takes the first holder the source argument means, once for each target.
                let Some(source) = from.first() else { continue };
                let b = board.get(source, &other).unwrap_or(0);
                let a = board.get(name, &what).unwrap_or(0);
                let new = match how {
                    "=" => b,
                    "+=" => a.wrapping_add(b),
                    "-=" => a.wrapping_sub(b),
                    "*=" => a.wrapping_mul(b),
                    // Rounded down, and by nothing it stays as it is.
                    "/=" => if b == 0 { return Err("! Cannot divide by zero".to_owned()) } else { { let (a, b) = (i64::from(a), i64::from(b)); (a / b - i64::from(a % b != 0 && (a < 0) != (b < 0))) as i32 } },
                    "%=" => if b == 0 { return Err("! Cannot divide by zero".to_owned()) } else { ((i64::from(a) % i64::from(b) + i64::from(b)) % i64::from(b)) as i32 },
                    "<" => a.min(b),
                    ">" => a.max(b),
                    "><" => {
                        board.update(players, source, &other, |_| a)?;
                        b
                    }
                    other => return Err(format!("! {other}? Use =, +=, -=, *=, /=, %=, <, > or ><")),
                };
                board.update(players, name, &what, |_| new)?;
                sum = sum.wrapping_add(board.get(name, &what).unwrap_or(0));
            }
            Ok((sum, match &who[..] {
                [one] => format!("Set [{what}] for {one} to {sum}"),
                _ => format!("Updated [{what}] for {} entities", who.len()),
            }))
        }
        other => Err(format!("! {other}? Use list, get, set, add, remove, reset, enable or operation")),
    }
}

pub fn dress_marker(m: &mut Marker, tag: &Tag) {
    let nums = |k: &str| -> Vec<f64> { tag.get(k).and_then(Tag::as_list).unwrap_or(&[]).iter().filter_map(snbt::number).filter(|n| n.is_finite()).collect() };
    if let [x, y, z] = nums("Pos")[..] {
        m.pos = (x, y, z);
    }
    if let [yaw, pitch] = nums("Rotation")[..] {
        m.rot = (yaw as f32, pitch as f32);
    }
    if let Tag::Compound(f) = tag {
        m.nbt = Tag::Compound(f.iter().filter(|(k, _)| matches!(k.as_str(), "Tags" | "data" | "CustomName")).cloned().collect());
    }
}

/// Makes a creature or a marker.
pub fn make(src: &Source, kind: &str, at: V3, nbt: Option<&Tag>) -> Res<Being> {
    let kind = bare(kind);
    let shared = &src.shared;
    if !crate::world::World::in_bounds(at.0.floor() as i32, (at.1.floor() as i32).clamp(shared.limits().0, shared.limits().1), at.2.floor() as i32) {
        return Err("! Invalid position for summon".to_owned());
    }
    if kind == "marker" {
        let uuid = uuid::Uuid::new_v4();
        let mut m = Marker { id: shared.next_entity_id(), uuid, dim: shared.dim, pos: at, rot: (0.0, 0.0), nbt: Tag::Compound(Vec::new()) };
        if let Some(nbt) = nbt {
            dress_marker(&mut m, nbt);
        }
        shared.script.add_marker(m);
        return super::select::again(src, uuid).ok_or_else(|| "! It could not be made".to_owned());
    }
    let placed = crate::props::Kind::named(kind);
    let loose = crate::things::named(kind);
    if placed.is_none() && loose.is_none() && crate::mobs::entity_type_of(kind).is_none() {
        return Err(format!("! Titan cannot make a {kind} (creatures, items, orbs, projectiles, TNT, falling blocks, minecarts, boats, armor stands, frames, paintings, displays, interactions and markers, by the game's name, e.g. zombie)"));
    }
    // What the text of a display or a name stands for is told now, for whoever runs this.
    let nbt = nbt.map(|t| words_of(src, t)).transpose()?;
    let empty = Tag::Compound(Vec::new());
    let id = match (placed, loose) {
        (Some(k), _) => shared.props.summon(shared, k, at, nbt.as_ref().unwrap_or(&empty)),
        (_, Some(k)) => crate::things::summon(shared, k, at, nbt.as_ref().unwrap_or(&empty)).ok_or("! It could not be made")?,
        _ => shared.mobs.summon_with(shared, kind, at, nbt.as_ref()).ok_or("! It could not be made")?,
    };
    // Those that ride it, and those that ride them.
    for t in nbt.as_ref().and_then(|t| t.get("Passengers")).and_then(Tag::as_list).unwrap_or(&[]) {
        let Some(kind) = t.get("id").and_then(Tag::as_str) else { continue };
        if let Ok(on) = make(src, kind, at, Some(t)) {
            match on.who {
                Who::Prop => { shared.props.mount(shared, on.id, id); }
                Who::Creature if loose.is_some() => { shared.vehicles.seat(shared, (on.id, None), id); }
                Who::Creature if placed.is_none() => { shared.mobs.seat(shared, None, Some(on.id), id); }
                _ => {}
            }
        }
    }
    super::select::by_id(src, shared.dim, id).ok_or_else(|| "! It could not be made".to_owned())
}

/// An entity's NBT with its texts gone through: an error where the game would not take one.
pub fn words_of(src: &Source, tag: &Tag) -> Res<Tag> {
    let Tag::Compound(f) = tag else { return Ok(tag.clone()) };
    let eyes = super::rich::Eyes { src: Some(src), reader: None };
    f.iter().map(|(k, v)| Ok((k.clone(), if matches!(k.as_str(), "text" | "CustomName") { super::rich::tidy(v, eyes)? } else { v.clone() }))).collect::<Res<_>>().map(Tag::Compound)
}

/// `/summon <entity> [place] [nbt]`.
pub fn summon(src: &Source, r: &mut Reader<'_>) -> Deed {
    let kind = word(r, "What to summon")?;
    let at = if done(r) { src.pos } else { position(src, r)? };
    let nbt = if done(r) { None } else { Some(r.tag()?) };
    end(r)?;
    if bare(kind) == "lightning_bolt" {
        crate::weather::strike(&src.shared, at, false);
        return Ok((1, "Summoned new Lightning Bolt".to_owned()));
    }
    // A crystal and fangs are not creatures but each has its own place: made where they are put.
    if bare(kind) == "end_crystal" {
        if !src.shared.fight.summon_crystal(&src.shared, at) {
            return Err("! The end_crystal could not be summoned here".to_owned());
        }
        return Ok((1, format!("Summoned new End Crystal at {:.1} {:.1} {:.1}", at.0, at.1, at.2)));
    }
    if bare(kind) == "evoker_fangs" {
        if !crate::mobs::summon_fangs(&src.shared, at) {
            return Err("! The evoker_fangs could not be summoned here".to_owned());
        }
        return Ok((1, format!("Summoned new Evoker Fangs at {:.1} {:.1} {:.1}", at.0, at.1, at.2)));
    }
    if bare(kind) == "eye_of_ender" {
        if !src.shared.eyes.summon(&src.shared, at) {
            return Err("! The eye_of_ender could not be summoned here".to_owned());
        }
        return Ok((1, format!("Summoned new Eye of Ender at {:.1} {:.1} {:.1}", at.0, at.1, at.2)));
    }
    if bare(kind) == "leash_knot" {
        if !crate::mobs::summon_knot(&src.shared, at) {
            return Err("! The leash_knot could not be summoned here".to_owned());
        }
        return Ok((1, format!("Summoned new Leash Knot at {:.1} {:.1} {:.1}", at.0, at.1, at.2)));
    }
    // The dragon is the end's fight, not a creature: summoning it starts that
    // fight, in the end only (as the egg does).
    if bare(kind) == "ender_dragon" {
        if !src.shared.fight.summon(&src.shared) {
            return Err("! The ender dragon could not be summoned here".to_owned());
        }
        return Ok((1, "Summoned new Ender Dragon".to_owned()));
    }
    match crate::java::heard::because("COMMAND", || make(src, kind, at, nbt.as_ref())) {
        Ok(b) => Ok((1, format!("Summoned new {} at {:.1} {:.1} {:.1}", b.name, at.0, at.1, at.2))),
        Err(line) => Err(line),
    }
}

/// `/spreadplayers <x z> <apart> <range> [under <height>] <together> <targets>`.
pub fn spread(src: &Source, r: &mut Reader<'_>) -> Deed {
    let x = word(r, "x")?;
    let z = word(r, "z")?;
    let centre = position(src, &mut Reader::new(&format!("{x} ~ {z}")))?;
    let apart: f64 = number(r, "How far apart")?;
    let range: f64 = number(r, "The range")?;
    let under: i32 = if take(r, "under") { number(r, "The height")? } else { src.shared.limits().1 + 1 };
    let together = match word(r, "true or false (whether teams stay together)")? {
        "true" => true,
        "false" => false,
        other => return Err(format!("! {other}? Use true or false")),
    };
    let who = beings(src, r)?;
    end(r)?;
    if range < apart + 1.0 {
        return Err("! The range must be more than the distance apart".to_owned());
    }
    let world = &src.shared.world;
    let blocks = world.blocks();
    // Each team, or each on their own, gets a spot.
    let group = |b: &Being| if together { src.shared.scoreboard.team_of(&b.holder()).map_or_else(|| b.uuid.to_string(), |t| t.0) } else { b.uuid.to_string() };
    let mut spots: Vec<(String, V3)> = Vec::new();
    for b in &who {
        let of = group(b);
        if spots.iter().any(|s| s.0 == of) {
            continue;
        }
        let found = (0..10_000).find_map(|_| {
            let unit = || f64::from(crate::enchant::chance(1 << 24)) / f64::from(1 << 24) * 2.0 - 1.0;
            let (x, z) = ((centre.0 + unit() * range).floor(), (centre.2 + unit() * range).floor());
            if spots.iter().any(|s| (s.1.0 - x).hypot(s.1.2 - z) < apart) {
                return None;
            }
            world.block_at(x as i32, 64, z as i32);
            let (y, state) = world.top_block(x as i32, z as i32)?;
            let safe = y + 1 < under && blocks.liquid_of(state).is_none() && !matches!(blocks.name_of(state), "fire" | "magma_block" | "cactus" | "powder_snow");
            safe.then_some((x + 0.5, f64::from(y + 1), z + 0.5))
        });
        spots.push((of, found.ok_or("! Couldn't spread them: there is too little room; try a wider range")?));
    }
    for b in &who {
        if let Some(s) = spots.iter().find(|s| s.0 == group(b)) {
            send(src, b, s.1, None);
        }
    }
    Ok((spots.len() as i32, format!("Spread {} around {:.1}, {:.1}", whom(&who), centre.0, centre.2)))
}

/// A player's slot by the name commands give it: its window number.
pub fn slot_named(name: &str) -> Res<Vec<usize>> {
    let bad = || format!("! There is no slot {name}");
    let (group, which) = name.split_once('.').map_or((name, None), |(a, b)| (a, Some(b)));
    let n = |least: usize, count: usize| -> Res<Vec<usize>> {
        match which {
            Some("*") => Ok((least..least + count).collect()),
            Some(i) => i.parse::<usize>().ok().filter(|i| *i < count).map(|i| vec![least + i]).ok_or_else(bad),
            None => Err(bad()),
        }
    };
    match group {
        "container" => n(0, 54),
        "hotbar" => n(100, 9),
        "inventory" => n(109, 27),
        "enderchest" => n(200, 27),
        "contents" => Ok(vec![300]),
        "weapon" => match which {
            None | Some("mainhand") => Ok(vec![300]),
            Some("offhand") => Ok(vec![301]),
            Some("*") => Ok(vec![300, 301]),
            _ => Err(bad()),
        },
        "armor" => match which {
            Some("feet") => Ok(vec![302]),
            Some("legs") => Ok(vec![303]),
            Some("chest") => Ok(vec![304]),
            Some("head") => Ok(vec![305]),
            Some("body") => Ok(vec![306]),
            Some("*") => Ok((302..=306).collect()),
            _ => Err(bad()),
        },
        "saddle" => Ok(vec![307]),
        _ => Err(bad()),
    }
}

/// The stacks of a block or an entity, by slot number (see [`slot_named`]).
pub type Stacks = std::collections::BTreeMap<usize, Vec<u8>>;

pub fn stacks_of(src: &Source, b: &Being) -> Stacks {
    let home = b.home(src);
    let mut out = Stacks::new();
    match b.who {
        Who::Player => {
            let slot = |k: u8| home.players.slot_of(b.uuid, k);
            for i in 0..9u8 {
                out.extend(slot(36 + i).map(|s| (100 + usize::from(i), s)));
            }
            for i in 0..27u8 {
                out.extend(slot(9 + i).map(|s| (109 + usize::from(i), s)));
            }
            out.extend(home.players.held_key(b.uuid).and_then(slot).map(|s| (300, s)));
            for (at, key) in [(301, 45), (302, 8), (303, 7), (304, 6), (305, 5)] {
                out.extend(slot(key).map(|s| (at, s)));
            }
            for (i, s) in home.world.entities().ender(&b.uuid.to_string()).into_iter().enumerate().filter(|(_, s)| crate::drops::count_of(s) > 0) {
                out.insert(200 + i, s);
            }
        }
        Who::Creature => {
            let worn = home.mobs.nbt_of(b.id).and_then(|t| t.get("equipment").cloned());
            for (i, name) in ["mainhand", "offhand", "feet", "legs", "chest", "head", "body", "saddle"].iter().enumerate() {
                out.extend(worn.as_ref().and_then(|w| w.get(name)).and_then(crate::playerdata::item_from_tag).map(|s| (300 + i, s)));
            }
        }
        Who::Prop => {
            let slots = if b.kind == "armor_stand" { (0..6).map(|i| (300 + i, i)).collect() } else { vec![(0, 0), (300, 0)] };
            out.extend(slots.into_iter().map(|(at, i)| (at, home.props.stack(b.id, i))).filter(|(_, s)| crate::drops::count_of(s) > 0));
        }
        Who::Thing if b.kind == "item" => out.extend(home.drops.stack(b.id).map(|s| (300, s))),
        Who::Thing => {
            let kept = home.vehicles.storage(b.id).and_then(|s| home.world.entities().chest(s.0));
            out.extend(kept.into_iter().flatten().enumerate().filter(|(_, s)| crate::drops::count_of(s) > 0));
        }
        Who::Marker => {}
    }
    out
}

pub fn put_stack(src: &Source, b: &Being, slot: usize, stack: &[u8]) -> bool {
    let home = b.home(src);
    let empty = crate::drops::count_of(stack) == 0;
    match (b.who, slot) {
        (Who::Player, 100..=135 | 300..=305) => {
            let key = match slot {
                100..=108 => (slot - 100 + 36) as u8,
                109..=135 => (slot - 109 + 9) as u8,
                300 => match home.players.held_key(b.uuid) {
                    Some(k) => k,
                    None => return false,
                },
                301 => 45,
                s => (8 - (s - 302)) as u8,
            };
            home.players.set_slot(b.uuid, key, if empty { vec![0] } else { stack.to_vec() });
            true
        }
        (Who::Player, 200..=226) => {
            let who = b.uuid.to_string();
            let mut all = home.world.entities().ender(&who);
            all[slot - 200] = if empty { crate::blockentity::EMPTY.to_vec() } else { stack.to_vec() };
            home.world.entities().set_ender(&who, all);
            true
        }
        (Who::Creature, 300..=307) => home.mobs.equip(&home, b.id, (slot - 300) as u8, if empty { &[0] } else { stack }),
        (Who::Prop, 300..=305) if b.kind == "armor_stand" => home.props.set_stack(&home, b.id, slot - 300, if empty { &[0] } else { stack }),
        (Who::Prop, 0 | 300) if b.kind != "armor_stand" => home.props.set_stack(&home, b.id, 0, if empty { &[0] } else { stack }),
        (Who::Thing, 0..=26) => {
            let Some((store, _)) = home.vehicles.storage(b.id) else { return false };
            let mut all = home.world.entities().chest(store).unwrap_or_default();
            let Some(there) = all.get_mut(slot) else { return false };
            *there = if empty { crate::blockentity::EMPTY.to_vec() } else { stack.to_vec() };
            home.world.entities().set_chest(store, all);
            true
        }
        (Who::Thing, 300) if !empty && b.kind == "item" => home.drops.replace(&home.players, b.id, stack.to_vec()),
        _ => false,
    }
}

/// The stacks of a block that holds things.
pub fn block_stacks(src: &Source, at: Cell) -> Res<Vec<Vec<u8>>> {
    let kept = src.shared.world.entities();
    kept.chest(at).or_else(|| kept.furnace(at).map(|f| f.items.to_vec())).ok_or_else(|| "! The block there holds no items".to_owned())
}

pub fn put_block_stack(src: &Source, at: Cell, slot: usize, stack: &[u8]) -> bool {
    let kept = src.shared.world.entities();
    let stack = if crate::drops::count_of(stack) == 0 { crate::blockentity::EMPTY.to_vec() } else { stack.to_vec() };
    let done = if let Some(mut all) = kept.chest(at) {
        let fits = slot < all.len();
        if fits {
            all[slot] = stack;
            kept.set_chest(at, all);
        }
        fits
    } else if let Some(mut f) = kept.furnace(at) {
        let fits = slot < 3;
        if fits {
            f.items[slot] = stack;
            kept.set_furnace_items(at, f.items);
        }
        fits
    } else {
        false
    };
    src.shared.redstone.changed(at);
    done
}

/// `block <place> <slots>` or `entity <target> <slots>`: the stacks there, and which slots are meant.
pub fn item_slots(src: &Source, kind: &str, r: &mut Reader<'_>) -> Res<(Stacks, Vec<usize>)> {
    let stacks = match kind {
        "block" => {
            let at = super::loaded_pos(src, r)?;
            block_stacks(src, at)?.into_iter().enumerate().filter(|(_, s)| crate::drops::count_of(s) > 0).collect()
        }
        "entity" => stacks_of(src, &one(src, r)?),
        other => return Err(format!("! {other}? Use block or entity")),
    };
    Ok((stacks, slot_named(word(r, "The slot")?)?))
}

/// `block <place> <slots>` or `entity <target> <slots>`: how many slots there are of those
/// named, whether or not anything is in them (a chest has 27 of the 54 `container.*` names).
pub fn slot_count(src: &Source, kind: &str, r: &mut Reader<'_>) -> Res<i32> {
    let most = match kind {
        "block" => block_stacks(src, super::loaded_pos(src, r)?)?.len(),
        "entity" => {
            one(src, r)?;
            usize::MAX
        }
        other => return Err(format!("! {other}? Use block or entity")),
    };
    Ok(slot_named(word(r, "The slot")?)?.into_iter().filter(|slot| *slot < most).count() as i32)
}

/// `/item replace <block|entity> ... <slot> with <item> [count]` or `from ...`.
pub fn item(src: &Source, r: &mut Reader<'_>) -> Deed {
    // How what is given goes into the slots: one after another until it runs out (`replace`),
    // round and round until every slot has something (`fill`), or one after another with the
    // slots left over emptied (`override`); `modify` changes what is there.
    let how = word(r, "replace, fill, override or modify")?;
    if !matches!(how, "replace" | "fill" | "override" | "modify") {
        return Err(format!("! {how}? Use replace, fill, override or modify"));
    }
    let modify = how == "modify";
    enum To {
        Block(Cell),
        Beings(Vec<Being>),
    }
    let to = match word(r, "block or entity")? {
        "block" => To::Block(super::loaded_pos(src, r)?),
        "entity" => To::Beings(beings(src, r)?),
        other => return Err(format!("! {other}? Use block or entity")),
    };
    let name = word(r, "The slot")?;
    let slots = slot_named(name)?;
    if modify {
        r.space();
        let f = super::loot::modifier(src, r.rest())?;
        return match to {
            To::Block(at) => {
                let case = super::loot::Case::of(src);
                let have = block_stacks(src, at)?;
                let done = slots.iter().filter(|s| have.get(**s).is_some_and(|old| crate::drops::count_of(old) > 0 && put_block_stack(src, at, **s, &super::loot::change(old, &f, &case)))).count();
                if done == 0 { Err(format!("! The block there has nothing in slot {name}")) } else { Ok((done as i32, format!("Modified a slot at {}, {}, {}", at.0, at.1, at.2))) }
            }
            To::Beings(who) => {
                let done: Vec<Being> = who.into_iter().filter(|b| {
                    let have = stacks_of(src, b);
                    let here = Source { pos: src.pos, ..src.at(b) };
                    let case = super::loot::Case::of(&here);
                    slots.iter().filter(|s| have.get(s).is_some_and(|old| crate::drops::count_of(old) > 0 && put_stack(src, b, **s, &super::loot::change(old, &f, &case)))).count() > 0
                }).collect();
                if done.is_empty() { Err(format!("! None of them has an item in slot {name}")) } else { Ok(count(&done, format!("Modified a slot on {}", whom(&done)))) }
            }
        };
    }
    let given: Vec<Vec<u8>> = match word(r, "with or from")? {
        "with" => {
            let from = r.at;
            item_stack(r, 1)?;
            let n: u32 = maybe(r, "The count", 1)?;
            end(r)?;
            vec![item_stack(&mut Reader { text: r.text, at: from }, n.clamp(1, 99))?]
        }
        "from" => {
            let kind = word(r, "block or entity")?;
            let (stacks, from) = item_slots(src, kind, r)?;
            // (What is in the slots named, the empty ones passed over; each changed by a modifier, if one follows.)
            let mut found: Vec<Vec<u8>> = from.iter().filter_map(|s| stacks.get(s)).filter(|stack| crate::drops::count_of(stack) > 0).cloned().collect();
            if !done(r) {
                let f = super::loot::modifier(src, r.rest())?;
                r.at = r.text.len();
                let case = super::loot::Case::of(src);
                found = found.iter().map(|stack| super::loot::change(stack, &f, &case)).collect();
            }
            if found.is_empty() && how != "override" {
                return Err("! The source does not have the specified slots".to_owned());
            }
            found
        }
        other => return Err(format!("! {other}? Use with or from")),
    };
    // What each slot is to hold, by the way asked for; a slot with nothing said of it is left alone.
    let wanted = |n: usize| -> Option<Vec<u8>> {
        match how {
            "fill" => given.get(n % given.len().max(1)).cloned(),
            "override" => Some(given.get(n).cloned().unwrap_or_else(|| vec![0])),
            _ => given.get(n).cloned(),
        }
    };
    match to {
        To::Block(at) => {
            block_stacks(src, at)?;
            let done = slots.iter().enumerate().filter(|(n, s)| wanted(*n).is_some_and(|stack| put_block_stack(src, at, **s, &stack))).count();
            if done == 0 { Err(format!("! The block there has no slot {name}")) } else { Ok((done as i32, format!("Replaced {done} slot(s) at {}, {}, {}", at.0, at.1, at.2))) }
        }
        To::Beings(who) => {
            let mut most = 0;
            let done: Vec<Being> = who
                .into_iter()
                .filter(|b| {
                    let put = slots.iter().enumerate().filter(|(n, s)| wanted(*n).is_some_and(|stack| put_stack(src, b, **s, &stack))).count();
                    most = most.max(put);
                    put > 0
                })
                .collect();
            if done.is_empty() { Err(format!("! None of them has a slot {name}")) } else { Ok(count(&done, format!("Replaced {most} slot(s) on {}", whom(&done)))) }
        }
    }
}

/// `/loot <give|insert|spawn|replace> ... <fish|loot|kill|mine> ...`.
pub fn loot(src: &Source, r: &mut Reader<'_>) -> Deed {
    enum To {
        Give(Vec<Being>),
        Insert(Cell),
        Spawn(V3),
        Entity(Vec<Being>, Vec<usize>),
        Block(Cell, Vec<usize>),
    }
    // A slot, and after it how many from there on are to be filled.
    let run = |r: &mut Reader<'_>| -> Res<Vec<usize>> {
        let first = *slot_named(word(r, "The slot")?)?.first().ok_or("! There is no such slot")?;
        let from = r.at;
        let n = number::<usize>(r, "The count").unwrap_or_else(|_| {
            r.at = from;
            usize::MAX
        });
        Ok((first..first.saturating_add(n.min(54))).collect())
    };
    let to = match word(r, "give, insert, spawn or replace")? {
        "give" => To::Give(players(src, r)?),
        "insert" => {
            let at = super::loaded_pos(src, r)?;
            block_stacks(src, at)?;
            To::Insert(at)
        }
        "spawn" => To::Spawn(position(src, r)?),
        "replace" => match word(r, "block or entity")? {
            "block" => {
                let at = super::loaded_pos(src, r)?;
                block_stacks(src, at)?;
                To::Block(at, run(r)?)
            }
            "entity" => {
                let who = beings(src, r)?;
                To::Entity(who, run(r)?)
            }
            other => return Err(format!("! {other}? Use block or entity")),
        },
        other => return Err(format!("! {other}? Use give, insert, spawn or replace")),
    };
    let case = super::loot::Case::of(src);
    let stacks: Vec<Vec<u8>> = match word(r, "fish, loot, kill or mine")? {
        how @ ("loot" | "fish") => {
            let name = word(r, "The loot table")?;
            if how == "fish" {
                position(src, r)?;
            }
            super::loot::named(name, &case).ok_or_else(|| format!("! There is no loot table {name}"))?
        }
        "kill" => {
            let b = one(src, r)?;
            if b.who != Who::Creature {
                return Err(format!("! {} has no loot table", b.name));
            }
            let there = src.at(&b);
            super::loot::named(&format!("entities/{}", b.kind), &super::loot::Case { killer: src.being.clone(), ..super::loot::Case::of(&there) }).unwrap_or_default()
        }
        "mine" => {
            let at = super::loaded_pos(src, r)?;
            let blocks = src.shared.world.blocks();
            let state = src.shared.world.block_at(at.0, at.1, at.2).unwrap_or(0);
            let tool = src.being.as_ref().and_then(|b| stacks_of(src, b).get(&300).cloned()).or_else(|| Some(vec![0]));
            super::loot::named(&format!("blocks/{}", blocks.name_of(state)), &super::loot::Case { state: Some(state), tool, ..super::loot::Case::of(src) }).unwrap_or_default()
        }
        other => return Err(format!("! {other}? Use fish, loot, kill or mine")),
    };
    let empty = vec![0u8];
    match to {
        To::Give(who) => for b in &who {
            for s in &stacks {
                hand_over(src, b, s);
            }
        },
        To::Spawn(at) => for s in &stacks {
            src.shared.drops.spawn_moving(&src.shared.players, src.shared.next_entity_id(), at, (0.0, 0.0, 0.0), s.clone(), 10);
        },
        To::Insert(at) => for s in &stacks {
            insert(src, at, s);
        },
        To::Entity(who, slots) => for b in &who {
            for (i, slot) in slots.iter().enumerate() {
                put_stack(src, b, *slot, stacks.get(i).unwrap_or(&empty));
            }
        },
        To::Block(at, slots) => for (i, slot) in slots.iter().enumerate() {
            put_block_stack(src, at, *slot, stacks.get(i).unwrap_or(&empty));
        },
    }
    let line = match &stacks[..] {
        [one] => format!("Dropped {} {}", crate::drops::count_of(one), crate::container::item_of(one).and_then(crate::drops::item_name).unwrap_or("?")),
        all => format!("Dropped {} items", all.len()),
    };
    Ok((stacks.len() as i32, line))
}

/// Puts a stack where there is room for it in a block that holds things.
fn insert(src: &Source, at: Cell, stack: &[u8]) {
    let Ok(all) = block_stacks(src, at) else { return };
    let mut left = stack.to_vec();
    for (i, have) in all.iter().enumerate() {
        if crate::drops::count_of(&left) == 0 {
            return;
        }
        if crate::drops::count_of(have) == 0 {
            put_block_stack(src, at, i, &left);
            return;
        }
        if let Some(both) = crate::drops::merged(have, &left) {
            put_block_stack(src, at, i, &both);
            left = vec![0];
        }
    }
}

/// `/recipe <give|take> <players> <recipe|*>`.
pub fn recipe(src: &Source, r: &mut Reader<'_>) -> Deed {
    let give = match word(r, "give or take")? {
        "give" => true,
        "take" => false,
        other => return Err(format!("! {other}? Use give or take")),
    };
    let who = players(src, r)?;
    let name = word(r, "The recipe, or *")?;
    end(r)?;
    let table = crate::crafting::table();
    let which: Vec<usize> = if name == "*" { (0..table.list.len()).collect() } else { vec![table.named(name).ok_or_else(|| format!("! Unknown recipe: {name}"))?] };
    let mut changed = Vec::new();
    for b in &who {
        let n = if give { crate::recipebook::learn(&src.shared, b.uuid, which.iter().copied()) } else { crate::recipebook::forget(&src.shared, b.uuid, &which) };
        if n > 0 {
            changed.push((n, b));
        }
    }
    let total: usize = changed.iter().map(|c| c.0).sum();
    let (did, to) = if give { ("Unlocked", "for") } else { ("Took", "from") };
    match changed[..] {
        [] => Err(if give { "! No new recipes were learned" } else { "! No recipes could be forgotten" }.to_owned()),
        [(n, b)] => Ok((n as i32, format!("{did} {n} recipe(s) {to} {}", b.name))),
        _ => Ok((total as i32, format!("{did} {total} recipe(s) {to} {} players", changed.len()))),
    }
}

/// `/attribute <target> <attribute> ...`.
pub fn attribute(src: &Source, r: &mut Reader<'_>) -> Deed {
    let b = one(src, r)?;
    super::state::attribute(src, &b, r)
}

#[cfg(test)]
mod tests {
    #[test]
    fn scoreboard_operation_uses_only_the_first_source_holder() {
        let shared = crate::script::tests::flat(None);
        crate::script::tests::player(&shared, "Amy", (0.5, -60.0, 0.5));
        crate::script::tests::player(&shared, "Boris", (40.5, -60.0, 0.5));
        let say = |line: &str| crate::script::tests::say(&shared, line).unwrap();
        say("scoreboard players set a n 10");
        say("scoreboard players set @a n 2");
        // `@a` means both players, but the game applies the operation with just the first one.
        say("scoreboard players operation a n += @a n");
        assert_eq!(shared.scoreboard.get("a", "n"), Some(12));
        assert_eq!(shared.scoreboard.get("Amy", "n"), Some(2));
        assert_eq!(shared.scoreboard.get("Boris", "n"), Some(2));
    }
}
