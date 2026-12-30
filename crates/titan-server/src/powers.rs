//! What enchantments do, by the game's own data for them (`data/enchantment_effects.txt`,
//! made by titan-datagen).

use std::cell::Cell;
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

use serde_json::Value;
use titan_protocol::packets::play::sound_source;
use uuid::Uuid;

use crate::attributes::{SLOTS, Sheet};
use crate::menu::Stack;
use crate::script::loot::{Case, all_of, by_level, holds, kind, listed, number};
use crate::script::{Being, Source, V3, Who, bare, select};
use crate::state::Shared;

/// What one enchantment does, and where it has to be for that.
pub struct Power {
    pub id: i32,
    pub slots: Vec<String>,
    pub effects: Value,
}

impl Power {
    fn fits(&self, slot: &str) -> bool {
        self.slots.iter().any(|s| crate::attributes::takes_in(s, slot))
    }
}

fn table() -> &'static HashMap<i32, Power> {
    static TABLE: OnceLock<HashMap<i32, Power>> = OnceLock::new();
    TABLE.get_or_init(|| {
        include_str!("../data/enchantment_effects.txt")
            .lines()
            .filter_map(|line| {
                let (name, json) = line.split_once(' ')?;
                Some((name.to_owned(), serde_json::from_str(json).ok()?))
            })
            .chain(crate::extras::of("enchantment").map(|(name, json)| (name.to_owned(), crate::extras::plain(json))))
            .filter_map(|(name, mut json): (String, Value)| {
                let slots = json["slots"].as_array()?.iter().filter_map(|s| s.as_str().map(str::to_owned)).collect();
                let id = crate::enchant::named(&name)?.id;
                Some((id, Power { id, slots, effects: json["effects"].take() }))
            })
            .collect()
    })
}

pub fn of(id: i32) -> Option<&'static Power> {
    table().get(&id)
}

/// Lays on what a stack's enchantments do to attributes, for one in this slot.
pub fn attributes(stack: &Stack, slot: &str, sheet: &mut Sheet) {
    for (id, level) in crate::enchant::on(stack) {
        let Some(power) = of(id).filter(|p| p.slots.iter().any(|s| crate::attributes::takes_in(s, slot))) else { continue };
        for a in power.effects["attributes"].as_array().into_iter().flatten() {
            lay(a, level, slot, sheet);
        }
    }
}

fn lay(a: &Value, level: i32, slot: &str, sheet: &mut Sheet) {
    let text = |key: &str| a[key].as_str().unwrap_or("");
    let how = match text("operation") {
        "add_value" => 0,
        "add_multiplied_base" => 1,
        _ => 2,
    };
    sheet.lay(bare(text("attribute")), (format!("{}/{slot}", crate::script::full(text("id"))), by_level(&a["amount"], level), how));
}

/// The game's own words for harm that this is: whether a damage type is in one of its tags.
pub fn harm_is(shared: &Shared, cause: &str, tag: &str) -> bool {
    shared.script.packs().tag("damage_type", tag).is_some_and(|l| l.iter().any(|n| bare(n) == cause))
}

/// One blow, as enchantments see it.
pub struct Strike<'a> {
    pub cause: &'a str,
    pub victim: Being,
    /// Who is behind it, and what struck where that is something else (an arrow).
    pub by: Option<Being>,
    pub direct: Option<Being>,
    pub weapon: &'a Stack,
}

/// Whoever has this entity id, as conditions see them.
pub fn being(shared: &Shared, id: i32) -> Option<Being> {
    match shared.players.uuid_of_entity(id) {
        Some(uuid) => select::player_of(shared, uuid),
        None => shared.mobs.seen_one(id).map(|m| select::creature(m, shared.dim)),
    }
}

/// The highest level a player has of an enchantment, in what they hold and wear where it works.
pub fn level_of(shared: &Shared, who: Uuid, name: &str) -> i32 {
    let (Some(e), Some(look)) = (crate::enchant::named(name), shared.players.look_of(who)) else { return 0 };
    let Some(power) = of(e.id) else { return 0 };
    look.gear.iter().zip(SLOTS).filter(|(_, (slot, _))| power.fits(slot)).map(|(stack, _)| crate::enchant::on(stack).iter().find(|(id, _)| *id == e.id).map_or(0, |(_, l)| *l)).max().unwrap_or(0)
}

/// Whether any enchantment on a stack has something to say on a matter.
pub fn has(stack: &Stack, component: &str) -> bool {
    crate::enchant::on(stack).iter().any(|(id, _)| of(*id).is_some_and(|p| !p.effects[component].is_null()))
}

fn meets(e: &Value, case: &Case<'_>) -> bool {
    e["requirements"].is_null() || holds(&e["requirements"], case)
}

/// What one effect makes of a number.
fn reckon(e: &Value, n: f64, case: &Case<'_>) -> f64 {
    let level = |k: &str| by_level(&e[k], case.level);
    match kind(e) {
        Some("add") => n + level("value"),
        Some("set") => level("value"),
        Some("multiply") => n * level("factor"),
        Some("remove_binomial") => {
            let chance = level("chance");
            n - f64::from((0..n.ceil().clamp(0.0, 65_536.0) as u32).filter(|_| case.unit() < chance).count() as u32)
        }
        Some("exponential") => n * level("base").powf(level("exponent")),
        Some("all_of") => e["effects"].as_array().into_iter().flatten().fold(n, |n, e| reckon(e, n, case)),
        _ => n,
    }
}

/// Puts a number through an enchantment's part in a matter.
fn through(component: &Value, n: f64, case: &Case<'_>) -> f64 {
    match component {
        Value::Array(all) => all.iter().filter(|e| meets(e, case)).fold(n, |n, e| reckon(&e["effect"], n, case)),
        Value::Null => n,
        alone => reckon(alone, n, case),
    }
}

/// Puts a number through a stack's enchantments, where only the item itself matters:
/// `tool` is the one their conditions ask about (the stack, unless told otherwise).
pub fn of_item(shared: &Shared, stack: &Stack, component: &str, n: f64, tool: Option<&Stack>) -> f64 {
    let mut n = n;
    let mut case: Option<Case<'_>> = None;
    for (id, level) in crate::enchant::on(stack) {
        let Some(c) = of(id).map(|p| &p.effects[component]).filter(|c| !c.is_null()) else { continue };
        let case = case.get_or_insert_with(|| Case { tool: Some(tool.unwrap_or(stack).to_raw()), ..Case::at(shared, (0.0, 0.0, 0.0)) });
        case.level = level;
        n = through(c, n, case);
    }
    n
}

/// What the enchantment of a stack with the highest level says on a matter that is not a number.
pub fn highest(stack: &Stack, component: &str) -> Option<(&'static Value, i32)> {
    crate::enchant::on(stack).into_iter().filter_map(|(id, level)| Some((&of(id)?.effects[component], level))).filter(|(c, _)| !c.is_null()).max_by_key(|(_, l)| *l)
}

/// The same with one for each level, in a list (sounds): the one for the stack's level.
pub fn highest_of_list(stack: &Stack, component: &str) -> Option<&'static Value> {
    let (list, level) = highest(stack, component)?;
    let list = list.as_array()?;
    list.get((level.max(1) as usize - 1).min(list.len().checked_sub(1)?))
}

impl Strike<'_> {
    fn case<'s>(&'s self, shared: &'s Shared, src: Option<&'s Source>) -> Case<'s> {
        Case { cause: Some(self.cause), src, me: Some(self.victim.clone()), killer: self.by.clone(), direct: self.direct.clone(), ..Case::at(shared, self.victim.pos) }
    }

    /// Puts a number through the weapon's enchantments.
    pub fn weigh(&self, shared: &Shared, component: &str, n: f64) -> f64 {
        if !has(self.weapon, component) {
            return n;
        }
        let src = source(shared);
        let mut case = self.case(shared, src.as_ref());
        crate::enchant::on(self.weapon).into_iter().fold(n, |n, (id, level)| {
            case.level = level;
            of(id).map_or(n, |p| through(&p.effects[component], n, &case))
        })
    }

    /// How many points of protection what the victim wears gives against it.
    pub fn protection(&self, shared: &Shared, gear: &[Stack; 6]) -> f64 {
        let src = source(shared);
        let mut case = self.case(shared, src.as_ref());
        worn(gear, "damage_protection").fold(0.0, |n, (_, power, level)| {
            case.level = level;
            through(&power.effects["damage_protection"], n, &case)
        })
    }

    /// Whether what the victim wears keeps it off altogether.
    pub fn immune(&self, shared: &Shared, gear: &[Stack; 6]) -> bool {
        let src = source(shared);
        let mut case = self.case(shared, src.as_ref());
        worn(gear, "damage_immunity").any(|(_, power, level)| {
            case.level = level;
            power.effects["damage_immunity"].as_array().into_iter().flatten().any(|e| meets(e, &case))
        })
    }

    /// What enchantments do once a blow has landed: those the victim wears, and then the weapon's.
    pub fn landed(&self, shared: &Shared) {
        let gear = match self.victim.who {
            Who::Player => shared.players.look_of(self.victim.uuid).map(|l| l.gear),
            Who::Creature => shared.mobs.enchanted_gear(self.victim.id),
            _ => None,
        };
        let armed = has(self.weapon, "post_attack");
        if !armed && !gear.as_ref().is_some_and(|g| worn(g, "post_attack").next().is_some()) {
            return;
        }
        let src = source(shared);
        let mut case = self.case(shared, src.as_ref());
        let mut go = |power: &Power, level: i32, side: &str, item: &InUse<'_>| {
            case.level = level;
            for e in power.effects["post_attack"].as_array().into_iter().flatten().filter(|e| e["enchanted"].as_str() == Some(side)) {
                let on = match e["affected"].as_str() {
                    Some("attacker") => self.by.as_ref(),
                    Some("damaging_entity") => self.direct.as_ref().or(self.by.as_ref()),
                    _ => Some(&self.victim),
                };
                if let Some(on) = on.filter(|_| meets(e, &case)) {
                    act(&e["effect"], item, on, on.pos, &case);
                }
            }
        };
        for (slot, power, level) in gear.iter().flat_map(|g| worn(g, "post_attack")) {
            go(power, level, "victim", &InUse { owner: Some(&self.victim), key: SLOTS[slot].1, held: slot == 0, lit: Cell::new(0.0) });
        }
        if armed {
            for (id, level) in crate::enchant::on(self.weapon) {
                if let Some(power) = of(id) {
                    // (A thrown weapon is not in anybody's hand to be worn.)
                    let held = self.direct.is_none();
                    go(power, level, "attacker", &InUse { owner: self.by.as_ref(), key: None, held, lit: Cell::new(0.0) });
                }
            }
        }
    }
}

/// The enchantments at work in what somebody holds and wears, each where it should be.
fn worn<'g>(gear: &'g [Stack; 6], component: &'g str) -> impl Iterator<Item = (usize, &'static Power, i32)> + 'g {
    gear.iter().enumerate().flat_map(move |(slot, stack)| {
        crate::enchant::on(stack).into_iter().filter_map(move |(id, level)| {
            let power = of(id)?;
            (!power.effects[component].is_null() && power.fits(SLOTS[slot].0)).then_some((slot, power, level))
        })
    })
}

fn source(shared: &Shared) -> Option<Source> {
    shared.arc().map(|s| Source::server(&s, "Server"))
}

/// The enchanted item an effect comes from.
struct InUse<'a> {
    owner: Option<&'a Being>,
    /// Which of its owner's slots it is in, if known, or whether it is in their hand.
    key: Option<u8>,
    held: bool,
    /// Something in flight that is set alight burns for so many seconds.
    lit: Cell<f64>,
}

/// Does what an effect says to somebody (or something), at a spot.
fn act(e: &Value, item: &InUse<'_>, on: &Being, at: V3, case: &Case<'_>) {
    let shared = case.shared;
    let level = |k: &str| by_level(&e[k], case.level);
    let between = |lo: f64, hi: f64| lo + case.unit() * (hi - lo);
    let text = |k: &str| e[k].as_str().unwrap_or("");
    let offset = |k: &str| [0, 1, 2].map(|i| e[k][i].as_f64().unwrap_or(0.0));
    let block = || {
        let off = offset("offset");
        (at.0.floor() as i32 + off[0] as i32, at.1.floor() as i32 + off[1] as i32, at.2.floor() as i32 + off[2] as i32)
    };
    match kind(e) {
        Some("all_of") => {
            for e in e["effects"].as_array().into_iter().flatten() {
                act(e, item, on, at, case);
            }
        }
        Some("ignite") => match on.who {
            Who::Player => shared.players.ignite(on.uuid, level("duration").ceil().max(0.0) as u32),
            Who::Creature => shared.mobs.ignite(shared, on.id, (level("duration") * 20.0) as u16),
            _ => item.lit.set(level("duration")),
        },
        Some("damage_entity") => {
            let amount = between(level("min_damage"), level("max_damage")) as f32;
            let Some(cause) = harm_named(text("damage_type")) else { return };
            let by = item.owner;
            match on.who {
                Who::Player => {
                    let push = by.filter(|b| b.id != on.id).map(|b| direction(b.pos, on.pos));
                    shared.players.strike(on.uuid, crate::players::Blow { amount, cause, by: by.map_or(0, |b| b.id), push, ..Default::default() });
                }
                Who::Creature => {
                    shared.mobs.harm(shared, on.id, amount, cause, by.filter(|b| b.who == Who::Player).map(|b| (b.uuid, b.id)), by.map(|b| b.pos));
                }
                _ => {}
            }
        }
        Some("apply_mob_effect") => {
            let all = all_of(&shared.script.packs(), "mob_effect", &e["to_apply"]);
            let Some(id) = pick(&all, case).and_then(|n| crate::effects::effect_id(bare(n))) else { return };
            let ticks = (between(level("min_duration"), level("max_duration")) * 20.0).round() as i32;
            let amplifier = between(level("min_amplifier"), level("max_amplifier")).round().clamp(0.0, 255.0) as u8;
            let effect = crate::effects::Effect { id, amplifier, ticks, how: 0 };
            match on.who {
                Who::Player => { shared.players.give_effect(on.uuid, effect); }
                Who::Creature => shared.mobs.give_effect(shared, on.id, effect),
                _ => {}
            }
        }
        Some("change_item_damage") => {
            let Some(owner) = item.owner else { return };
            if owner.who == Who::Creature {
                let slot = if item.held { Some(0) } else { SLOTS.iter().position(|s| s.1 == item.key && s.1.is_some()) };
                if let Some(slot) = slot {
                    shared.mobs.wear_gear(shared, owner.id, slot as u8, level("amount") as i32);
                }
                return;
            }
            if owner.who != Who::Player {
                return;
            }
            let key = if item.held { shared.players.held_key(owner.uuid) } else { item.key };
            if let Some(key) = key {
                crate::wear::change(shared, owner.uuid, key, level("amount") as i32);
            }
        }
        Some("apply_exhaustion") if on.who == Who::Player => shared.players.tire(on.uuid, level("amount") as f32),
        Some("apply_impulse") => {
            let (way, scale) = (offset("direction"), offset("coordinate_scale"));
            let look = turned(way, on.rot);
            let n = level("magnitude");
            let push = (look.0 * scale[0] * n, look.1 * scale[1] * n, look.2 * scale[2] * n);
            match on.who {
                Who::Player => shared.players.fling(on.uuid, push),
                Who::Creature => shared.mobs.fling(on.id, push),
                _ => {}
            }
        }
        Some("play_sound") => {
            let name = match &e["sound"] {
                Value::Array(all) => all.get((case.level.max(1) as usize - 1).min(all.len().saturating_sub(1))),
                one => Some(one),
            };
            let name = name.and_then(|n| n.as_str().or_else(|| n["sound_id"].as_str())).unwrap_or("");
            let source = if on.who == Who::Player { sound_source::PLAYERS } else { sound_source::NEUTRAL };
            crate::sounds::play(shared, bare(name), source, at, number(&e["volume"], case, false) as f32, number(&e["pitch"], case, false) as f32);
        }
        Some("spawn_particles") => {
            let Some(particle) = e["particle"]["type"].as_str().and_then(crate::particles::id) else { return };
            let options = particle_options(shared, &e["particle"]);
            let place = |how: &Value, at: f64, middle: f64, span: f64| {
                let off = how["offset"].as_f64().unwrap_or(0.0);
                off + if how["type"].as_str().map(bare) == Some("in_bounding_box") { middle + (case.unit() - 0.5) * span * how["scale"].as_f64().unwrap_or(1.0) } else { at }
            };
            let speed = |how: &Value, moving: f64| moving * how["movement_scale"].as_f64().unwrap_or(0.0) + if how["base"].is_null() { 0.0 } else { number(&how["base"], case, false) };
            let (flat, tall) = (&e["horizontal_position"], &e["vertical_position"]);
            let spot = (place(flat, at.0, at.0, on.size.0), place(tall, at.1, at.1 + on.size.1 / 2.0, on.size.1), place(flat, at.2, at.2, on.size.0));
            let (across, up) = (&e["horizontal_velocity"], &e["vertical_velocity"]);
            let v = (speed(across, on.goes.speed.0) as f32, speed(up, on.goes.speed.1) as f32, speed(across, on.goes.speed.2) as f32);
            crate::particles::show_with(shared, particle, options, spot, v, if e["speed"].is_null() { 0.0 } else { number(&e["speed"], case, false) as f32 }, 0);
        }
        Some("summon_entity") => {
            let all = all_of(&shared.script.packs(), "entity_type", &e["entity"]);
            match pick(&all, case).map(|n| bare(n)) {
                Some("lightning_bolt") => { crate::weather::strike(shared, at, false); }
                Some(name) => {
                    if let Some(src) = case.src {
                        if let Ok(b) = crate::script::deeds::make(src, name, at, None) {
                            if let Some(team) = shared.scoreboard.team_of(&on.holder()).filter(|_| e["join_team"].as_bool() == Some(true)) {
                                let _ = shared.scoreboard.join(&shared.players, Some(&team.0), &[b.holder()]);
                            }
                        }
                    }
                }
                None => {}
            }
        }
        Some("replace_block") => {
            let pos = block();
            if allows(&e["predicate"], shared, pos) {
                put(&e["block_state"], case, pos);
            }
        }
        Some("replace_disk") => {
            if on.who == Who::Creature && !shared.rules.on(crate::gamerules::rule::MOB_GRIEFING) {
                return;
            }
            let c = block();
            let (far, tall) = (level("radius") as i32, level("height") as i32);
            for y in c.1 + (tall - 1).min(0)..=c.1 {
                for z in c.2 - far..=c.2 + far {
                    for x in c.0 - far..=c.0 + far {
                        let (dx, dz) = (f64::from(x) + 0.5 - at.0, f64::from(z) + 0.5 - at.2);
                        if dx * dx + dz * dz < f64::from(far * far) && allows(&e["predicate"], shared, (x, y, z)) {
                            put(&e["block_state"], case, (x, y, z));
                        }
                    }
                }
            }
        }
        Some("set_block_properties") => {
            let pos = block();
            let Some(state) = shared.world.block_at_resident(pos.0, pos.1, pos.2) else { return };
            let set: Vec<(&str, String)> = e["properties"].as_object().into_iter().flatten().map(|(k, v)| (k.as_str(), v.as_str().map_or_else(|| v.to_string(), str::to_owned))).collect();
            let set: Vec<(&str, &str)> = set.iter().map(|(k, v)| (*k, v.as_str())).collect();
            let _ = shared.edit_block(pos, shared.world.blocks().changed(state, &set));
        }
        Some("run_function") => {
            let Some(src) = case.src else { return };
            let mut there = src.clone();
            (there.being, there.name, there.pos, there.rot, there.level) = (Some(on.clone()), on.name.clone(), at, on.rot, 2);
            if let Err(line) = crate::script::function::call(&there, text("function"), None) {
                tracing::warn!("An enchantment's function did not run: {}", line.trim_start_matches("! "));
            }
        }
        Some("explode") => {
            let off = offset("offset");
            let at = (at.0 + off[0], at.1 + off[1], at.2 + off[2]);
            let by = item.owner.filter(|_| e["attribute_to_user"].as_bool() == Some(true)).map(|b| (b.uuid, b.id));
            let how = crate::explosion::Burst {
                soft: false,
                harms: harm_named(text("damage_type")),
                push: if e["knockback_multiplier"].is_null() { 1.0 } else { level("knockback_multiplier") },
                immune: if e["immune_blocks"].is_null() { Vec::new() } else { all_of(&shared.script.packs(), "block", &e["immune_blocks"]) },
                blocks: match text("block_interaction") {
                    "trigger" => crate::explosion::Touch::Trigger,
                    "none" => crate::explosion::Touch::Nothing,
                    _ => crate::explosion::Touch::Break,
                },
                fire: e["create_fire"].as_bool() == Some(true),
                particle: e["small_particle"]["type"].as_str().map(|n| bare(n).to_owned()),
                large: e["large_particle"]["type"].as_str().map(|n| bare(n).to_owned()),
                sound: e["sound"].as_str().or_else(|| e["sound"]["sound_id"].as_str()).map(|n| bare(n).to_owned()),
                by,
                cause: None,
            };
            crate::explosion::burst(shared, at, level("radius").max(0.0) as f32, &how);
        }
        _ => {}
    }
}

fn pick<'v>(all: &'v [String], case: &Case<'_>) -> Option<&'v String> {
    all.get(((case.unit() * all.len() as f64) as usize).min(all.len().saturating_sub(1)))
}

/// What a particle carries after its id, from how a pack writes it.
fn particle_options(shared: &Shared, p: &Value) -> Vec<u8> {
    let colour = |v: &Value| match v {
        Value::Number(n) => format!("{:06x}", n.as_i64().unwrap_or(0) & 0xFF_FFFF),
        Value::Array(rgb) => rgb.iter().take(3).map(|c| format!("{:02x}", (c.as_f64().unwrap_or(1.0) * 255.0) as u8)).collect(),
        _ => "ffffff".to_owned(),
    };
    let state = |v: &Value| v.as_str().or_else(|| v["id"].as_str()).or_else(|| v["Name"].as_str()).unwrap_or("stone").to_owned();
    let number = |k: &str, or: f64| p[k].as_f64().unwrap_or(or).to_string();
    let words = match kind(p) {
        Some("dust") => vec![colour(&p["color"]), number("scale", 1.0)],
        Some("dust_color_transition") => vec![colour(&p["from_color"]), colour(&p["to_color"]), number("scale", 1.0)],
        Some("effect" | "instant_effect") => vec![colour(&p["color"]), number("power", 1.0)],
        Some("entity_effect" | "tinted_leaves" | "flash") => vec![colour(&p["color"])],
        Some("block" | "block_marker" | "falling_dust" | "dust_pillar" | "block_crumble") => vec![state(&p["block_state"])],
        Some("item") => vec![state(&p["item"])],
        Some("sculk_charge") => vec![number("roll", 0.0)],
        Some("shriek") => vec![number("delay", 0.0)],
        _ => Vec::new(),
    };
    crate::particles::options(shared, kind(p).unwrap_or(""), &words.iter().map(String::as_str).collect::<Vec<_>>()).unwrap_or_default()
}

/// The damage type a pack names.
pub fn harm_named(name: &str) -> Option<&'static str> {
    crate::script::deeds::harm_named(name).ok()
}

/// From one spot to another along the ground, a length of one.
pub fn direction(from: V3, to: V3) -> (f64, f64) {
    let (dx, dz) = (to.0 - from.0, to.2 - from.2);
    let far = dx.hypot(dz).max(0.01);
    (dx / far, dz / far)
}

/// A direction told from where somebody looks (z ahead, y up, x to the left), in the world's.
fn turned([x, y, z]: [f64; 3], (yaw, pitch): (f32, f32)) -> V3 {
    let (yaw, pitch) = (f64::from(yaw).to_radians(), f64::from(pitch).to_radians());
    let (up, ahead) = (y * pitch.cos() - z * pitch.sin(), y * pitch.sin() + z * pitch.cos());
    (x * yaw.cos() - ahead * yaw.sin(), up, x * yaw.sin() + ahead * yaw.cos())
}

/// Does what a list of effects with conditions has for somebody where they have come to
/// (a sulfur cube's `location_based_effects`).
pub fn come_to(shared: &Shared, effects: &Value, on: &Being) {
    let src = source(shared);
    let case = Case { src: src.as_ref(), me: Some(on.clone()), level: 1, ..Case::at(shared, on.pos) };
    let item = InUse { owner: Some(on), key: None, held: false, lit: Cell::new(0.0) };
    for e in effects.as_array().into_iter().flatten().filter(|e| meets(e, &case)) {
        act(&e["effect"], &item, on, on.pos, &case);
    }
}

/// Puts down the block a pack's provider gives.
fn put(provider: &Value, case: &Case<'_>, pos: (i32, i32, i32)) {
    let shared = case.shared;
    let Some(state) = provided(provider, shared, pos, &|| case.unit()) else { return };
    let frost = shared.world.blocks().name_of(state) == "frosted_ice";
    if frost
        && let Some(me) = &case.me
        && crate::happen::tell(crate::happen::Of::Frost, || about![shared.dim, me.id, pos.0, pos.1, pos.2, shared.world.blocks().describe(state)]).no()
    {
        return;
    }
    if shared.edit_block(pos, state).unwrap_or(false) && frost {
        shared.schedule(60 + i64::from(crate::enchant::chance(61)), pos);
    }
}

/// A block as a pack writes it: its name, or its name and properties.
fn written(v: &Value, blocks: &crate::world::WorldBlocks) -> Option<u16> {
    let name = v["id"].as_str().or_else(|| v["Name"].as_str()).or_else(|| v.as_str())?;
    let set = if v["properties"].is_null() { &v["Properties"] } else { &v["properties"] };
    let set: Vec<(&str, &str)> = set.as_object().into_iter().flatten().filter_map(|(k, v)| Some((k.as_str(), v.as_str()?))).collect();
    Some(blocks.changed(blocks.state_of(bare(name))?, &set))
}

/// The block a provider gives for a place (`BlockStateProvider.getOptionalState`), if any.
pub fn provided(provider: &Value, shared: &Shared, pos: (i32, i32, i32), roll: &dyn Fn() -> f64) -> Option<u16> {
    let blocks = shared.world.blocks();
    let inner = |p: &Value| provided(p, shared, pos, roll);
    let one_of = |list: &Value| {
        let list = list.as_array()?;
        written(list.get((roll() * list.len() as f64) as usize)?, blocks)
    };
    // How the noises lie at a place, by the names they are written under.
    let noise = |key: &str, scale: &str, (x, y, z): (i32, i32, i32)| -> Option<f32> {
        let json = Some(&provider[key]).filter(|n| n["base_octave"].is_i64())?;
        let scale = provider[scale].as_f64()? as f32;
        let mut random = titan_worldgen::random::LegacyRandom::new(provider["seed"].as_i64().unwrap_or(0));
        Some(titan_worldgen::noise::NormalNoise::from_json(json).create_legacy(&mut random).get(f64::from(x as f32 * scale), f64::from(y as f32 * scale), f64::from(z as f32 * scale)))
    };
    match kind(provider).map(|k| k.trim_end_matches("_state_provider")) {
        Some("simple") => written(&provider["state"], blocks),
        Some("weighted") => {
            let all = provider["entries"].as_array()?;
            let mut left = roll() * all.iter().filter_map(|e| e["weight"].as_f64()).sum::<f64>();
            let entry = all.iter().find(|e| {
                left -= e["weight"].as_f64().unwrap_or(0.0);
                left < 0.0
            })?;
            written(&entry["data"], blocks)
        }
        Some("rule_based") => provider["rules"].as_array().into_iter().flatten().filter(|r| allows(&r["if_true"], shared, pos)).find_map(|r| inner(&r["then"])).or_else(|| Some(&provider["fallback"]).filter(|f| !f.is_null()).and_then(inner)),
        Some("copy_properties") => crate::hands::like(shared, blocks.name_of(inner(&provider["source"])?), shared.world.block_at(pos.0, pos.1, pos.2)?),
        Some("random_block") => {
            let names = all_of(&shared.script.packs(), "block", &provider["blocks"]);
            blocks.state_of(bare(names.get((roll() * names.len() as f64) as usize)?))
        }
        Some("rotated") => {
            const SIDES: [&str; 6] = ["down", "up", "north", "south", "west", "east"];
            let state = inner(&provider["state"])?;
            let side = provider["direction"].as_str().unwrap_or_else(|| SIDES[(roll() * 6.0) as usize % 6]);
            let axis = match side {
                "down" | "up" => "y",
                "north" | "south" => "z",
                _ => "x",
            };
            // (A block that cannot face that way stays as it was.)
            Some(blocks.changed(blocks.changed(state, &[("axis", axis)]), &[("facing", side)]))
        }
        Some("randomized_int") => {
            let n = crate::environment::sampled(&provider["values"], &mut || roll()).to_string();
            Some(blocks.changed(inner(&provider["source"])?, &[(provider["property"].as_str()?, &n)]))
        }
        Some("noise") => {
            let states = provider["states"].as_array()?;
            written(states.get(spread(noise("noise", "scale", pos)?, states.len()))?, blocks)
        }
        Some("noise_threshold") => {
            if f64::from(noise("noise", "scale", pos)?) < provider["threshold"].as_f64()? {
                one_of(&provider["low_states"])
            } else if roll() < provider["high_chance"].as_f64()? {
                one_of(&provider["high_states"])
            } else {
                written(&provider["default_state"], blocks)
            }
        }
        // As `noise`, but a second, slower one says how many of the blocks are in use round here.
        Some("dual_noise") => {
            let (states, variety) = (provider["states"].as_array()?, &provider["variety"]);
            let end = |i: usize, key: &str| variety.as_i64().or_else(|| variety[i].as_i64()).or_else(|| variety[key].as_i64());
            let (few, many) = (end(0, "min_inclusive")?, end(1, "max_inclusive")?);
            let slow = |p: (i32, i32, i32)| noise("slow_noise", "slow_scale", p);
            let along = ((f64::from(slow(pos)?) + 1.0) / 2.0).clamp(0.0, 1.0);
            let used = (few as f64 + along * (many + 1 - few) as f64).clamp(1.0, 64.0) as usize;
            let which = spread(noise("noise", "scale", pos)?, used) as i32;
            written(states.get(spread(slow((pos.0 + which * 54_545, pos.1, pos.2 + which * 34_234))?, states.len()))?, blocks)
        }
        Some(_) => None,
        // A provider by its name, or just a block.
        None => {
            let theirs = provider.as_str().and_then(|name| crate::extras::get().land.get("block_state_provider")?.get(&crate::script::full(name)));
            theirs.map_or_else(|| written(provider, blocks), inner)
        }
    }
}

/// Which of so many a noise picks.
fn spread(noise: f32, of: usize) -> usize {
    (((1.0 + f64::from(noise)) / 2.0).clamp(0.0, 0.9999) as f32 * of as f32) as usize
}

/// Whether a spot is as a pack's block predicate asks.
fn allows(p: &Value, shared: &Shared, pos: (i32, i32, i32)) -> bool {
    if p.is_null() {
        return true;
    }
    let all = || p["predicates"].as_array().into_iter().flatten();
    let off = [0, 1, 2].map(|i| p["offset"][i].as_i64().unwrap_or(0) as i32);
    let spot = (pos.0 + off[0], pos.1 + off[1], pos.2 + off[2]);
    let blocks = shared.world.blocks();
    let state = || shared.world.block_at_resident(spot.0, spot.1, spot.2);
    let fluid = |s: u16| match blocks.fluid_of(s) {
        Some((crate::fluid::Fluid::Lava, 0)) => "lava",
        Some((crate::fluid::Fluid::Lava, _)) => "flowing_lava",
        Some((_, 0)) => "water",
        Some(_) => "flowing_water",
        None if crate::fluid::holds_water(blocks, s) => "water",
        None => "empty",
    };
    match kind(p) {
        Some("all_of") => all().all(|p| allows(p, shared, pos)),
        Some("any_of") => all().any(|p| allows(p, shared, pos)),
        Some("not") => !allows(&p["predicate"], shared, pos),
        Some("true") => true,
        Some("matching_blocks") => state().is_some_and(|s| listed(&shared.script.packs(), "block", &p["blocks"], blocks.name_of(s)) && crate::script::loot::state_is(&p["state"], blocks, s)),
        Some("matching_block_tag") => state().is_some_and(|s| p["tag"].as_str().is_some_and(|t| listed(&shared.script.packs(), "block", &Value::String(format!("#{t}")), blocks.name_of(s)))),
        // (Of a fluid's own state only `source` is asked: whether it stands still.)
        Some("matching_fluids") => state().is_some_and(|s| {
            let have = fluid(s);
            listed(&shared.script.packs(), "fluid", &p["fluids"], have) && p["state"]["source"].as_str().is_none_or(|w| (w == "true") == (have != "empty" && !have.starts_with("flowing")))
        }),
        Some("replaceable") => state().is_some_and(|s| crate::building::replaceable(blocks.name_of(s))),
        Some("solid") => state().is_some_and(|s| !blocks.is_air(s) && blocks.liquid_of(s).is_none() && !crate::mobs::passable(shared, spot.0, spot.1, spot.2)),
        Some("has_sturdy_face") => {
            let side = match p["direction"].as_str() {
                Some("down") => (0, -1, 0),
                Some("north") => (0, 0, -1),
                Some("south") => (0, 0, 1),
                Some("west") => (-1, 0, 0),
                Some("east") => (1, 0, 0),
                _ => (0, 1, 0),
            };
            state().is_some_and(|s| crate::support::sturdy(s, side))
        }
        Some("would_survive") => written(&p["state"], blocks).is_some_and(|s| crate::support::may_stand(shared, spot, s)),
        Some("matching_biomes") => {
            let here = shared.world.biome_at(pos.0, pos.1, pos.2);
            listed(&shared.script.packs(), "worldgen/biome", &p["biomes"], bare(&here))
        }
        Some("height_range") => {
            let (low, high) = shared.limits();
            let anchor = |v: &Value| v["absolute"].as_i64().or_else(|| Some(i64::from(low) + v["above_bottom"].as_i64()?)).or_else(|| Some(i64::from(high) - v["below_top"].as_i64()?));
            anchor(&p["min_inclusive"]).is_some_and(|n| i64::from(pos.1) >= n) && anchor(&p["max_inclusive"]).is_some_and(|n| i64::from(pos.1) <= n)
        }
        Some("below_heightmap") => shared.world.top_block(pos.0, pos.2).is_some_and(|(top, _)| pos.1 <= top),
        Some("volume_match") => {
            let end = |key: &str| [0, 1, 2].map(|i| p[key][i].as_i64().unwrap_or(0).clamp(-16, 16) as i32);
            let (lo, hi) = (end("min"), end("max"));
            (lo[0]..=hi[0]).all(|x| (lo[1]..=hi[1]).all(|y| (lo[2]..=hi[2]).all(|z| allows(&p["match"], shared, (pos.0 + x, pos.1 + y, pos.2 + z)))))
        }
        Some("inside_world_bounds") => (shared.limits().0..=shared.limits().1).contains(&spot.1),
        // Nobody in the way of a block there.
        Some("unobstructed") => {
            let (lo, hi) = ((f64::from(spot.0), f64::from(spot.1), f64::from(spot.2)), (f64::from(spot.0) + 1.0, f64::from(spot.1) + 1.0, f64::from(spot.2) + 1.0));
            shared.mobs.touching(lo, hi).is_empty() && !shared.players.targets_all().iter().any(|(_, p)| p.0 + 0.3 > lo.0 && p.0 - 0.3 < hi.0 && p.2 + 0.3 > lo.2 && p.2 - 0.3 < hi.2 && p.1 + 1.8 > lo.1 && p.1 < hi.1 - 1.0e-6)
        }
        _ => false,
    }
}

/// An arrow or trident of an enchanted weapon's was let go. Returns whether that sets it alight.
pub fn sent(shared: &Shared, weapon: &Stack, by: Option<i32>, flying: &Being) -> bool {
    if !has(weapon, "projectile_spawned") {
        return false;
    }
    in_flight(shared, weapon, by, flying, "projectile_spawned", None) > 0.0
}

/// One hit a block.
pub fn hit_block(shared: &Shared, weapon: &Stack, by: Option<i32>, flying: &Being, at: V3, state: u16) {
    if has(weapon, "hit_block") {
        in_flight(shared, weapon, by, &Being { pos: at, ..flying.clone() }, "hit_block", Some(state));
    }
}

fn in_flight(shared: &Shared, weapon: &Stack, by: Option<i32>, flying: &Being, component: &str, state: Option<u16>) -> f64 {
    let (src, owner) = (source(shared), by.and_then(|id| being(shared, id)));
    let item = InUse { owner: owner.as_ref(), key: None, held: false, lit: Cell::new(0.0) };
    let mut case = Case { src: src.as_ref(), me: Some(flying.clone()), state, ..Case::at(shared, flying.pos) };
    for (id, level) in crate::enchant::on(weapon) {
        case.level = level;
        for e in of(id).and_then(|p| p.effects[component].as_array()).into_iter().flatten() {
            if meets(e, &case) {
                act(&e["effect"], &item, flying, flying.pos, &case);
            }
        }
    }
    item.lit.get()
}

/// Somebody thrust with a spear: what its enchantments do for them.
pub fn thrust(shared: &Shared, who: i32, weapon: &Stack) {
    if !has(weapon, "post_piercing_attack") {
        return;
    }
    let Some(me) = being(shared, who) else { return };
    let src = source(shared);
    let mut case = Case { src: src.as_ref(), me: Some(me.clone()), ..Case::at(shared, me.pos) };
    let item = InUse { owner: Some(&me), key: None, held: true, lit: Cell::new(0.0) };
    for (id, level) in crate::enchant::on(weapon) {
        case.level = level;
        for e in of(id).and_then(|p| p.effects["post_piercing_attack"].as_array()).into_iter().flatten() {
            if meets(e, &case) {
                act(&e["effect"], &item, &me, me.pos, &case);
            }
        }
    }
}

/// How likely a creature is to drop what it holds or wears, killed by somebody.
pub fn drop_chance(shared: &Shared, killer: &Being, victim: &Being, chance: f64) -> f64 {
    let Some(gear) = shared.players.look_of(killer.uuid).map(|l| l.gear).filter(|_| killer.who == Who::Player) else { return chance };
    let src = source(shared);
    let mut case = Case { src: src.as_ref(), me: Some(victim.clone()), killer: Some(killer.clone()), cause: Some("player_attack"), ..Case::at(shared, victim.pos) };
    worn(&gear, "equipment_drops").fold(chance, |n, (_, power, level)| {
        case.level = level;
        power.effects["equipment_drops"].as_array().into_iter().flatten().filter(|e| e["enchanted"] == "attacker" && meets(e, &case)).fold(n, |n, e| reckon(&e["effect"], n, &case))
    })
}

/// Experience for a player. What they hold or wear that mends with it, picked at random, takes it first.
pub fn award_xp(shared: &Shared, uuid: Uuid, amount: u32) {
    let Some(mut left) = crate::happen::tell(crate::happen::Of::Experience, || about![uuid, amount]).number(amount) else { return };
    while left > 0 {
        let Some(look) = shared.players.look_of(uuid) else { return };
        let mending: Vec<usize> = (0..6).filter(|i| {
            let stack = &look.gear[*i];
            crate::enchant::damage(stack) > 0 && crate::enchant::on(stack).iter().any(|(id, _)| of(*id).is_some_and(|p| !p.effects["repair_with_xp"].is_null() && p.fits(SLOTS[*i].0)))
        }).collect();
        if mending.is_empty() {
            break;
        }
        let slot = mending[crate::enchant::chance(mending.len() as u32) as usize];
        let stack = &look.gear[slot];
        let mends = of_item(shared, stack, "repair_with_xp", f64::from(left), None).max(0.0) as u32;
        let mended = mends.min(crate::enchant::damage(stack));
        if mended == 0 {
            break;
        }
        let Some(key) = SLOTS[slot].1.or_else(|| shared.players.held_key(uuid)) else { break };
        let Some(mended) = crate::happen::tell(crate::happen::Of::Mend, || about![uuid, key, crate::java::looks::item(&stack.to_raw()), mended]).number(mended).map(|n| n.min(crate::enchant::damage(stack))) else { break };
        shared.players.mend(uuid, key, crate::enchant::with_damage(stack, crate::enchant::damage(stack) - mended).to_raw());
        let spent = (u64::from(mended) * u64::from(left) / u64::from(mends)) as u32;
        // (Too little to count for anything: it is all gone into the mending.)
        if spent == 0 {
            break;
        }
        left -= spent.min(left);
    }
    shared.players.award_xp(uuid, left);
}

/// What enchantments that go by where somebody is (soul speed, frost walker) have going for them.
#[derive(Default)]
pub struct Powers {
    state: Mutex<HashMap<Uuid, Worn>>,
}

struct Worn {
    on: Vec<On>,
    cell: (i32, i32, i32),
    grounded: bool,
    /// Put on or taken off since they were last looked at.
    fresh: bool,
}

#[derive(Clone)]
struct On {
    slot: usize,
    id: i32,
    level: i32,
    /// Which of its effects are at work.
    active: Vec<usize>,
}

impl Powers {
    fn state(&self) -> std::sync::MutexGuard<'_, HashMap<Uuid, Worn>> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Takes note of what a player holds and wears now.
    pub fn wears(&self, who: Uuid, gear: &[Stack; 6]) {
        let mut on: Vec<On> = worn(gear, "location_changed").map(|(slot, power, level)| (slot, power.id, level)).chain(worn(gear, "tick").map(|(slot, power, level)| (slot, power.id, level))).map(|(slot, id, level)| On { slot, id, level, active: Vec::new() }).collect();
        on.sort_by_key(|o| (o.slot, o.id));
        on.dedup_by_key(|o| (o.slot, o.id));
        let mut state = self.state();
        if on.is_empty() {
            state.remove(&who);
            return;
        }
        let known = state.entry(who).or_insert(Worn { on: Vec::new(), cell: (i32::MIN, 0, 0), grounded: false, fresh: true });
        for o in &mut on {
            match known.on.iter().find(|k| (k.slot, k.id, k.level) == (o.slot, o.id, o.level)) {
                Some(k) => o.active.clone_from(&k.active),
                None => known.fresh = true,
            }
        }
        known.on = on;
    }

    /// Lays on the attributes that where they are gives them.
    pub fn standing(&self, who: Uuid, sheet: &mut Sheet) {
        for o in self.state().get(&who).into_iter().flat_map(|w| &w.on) {
            let Some(power) = of(o.id) else { continue };
            for i in &o.active {
                lay_all(&power.effects["location_changed"][*i]["effect"], o.level, SLOTS[o.slot].0, sheet);
            }
        }
    }

    pub fn forget(&self, who: Uuid) {
        self.state().remove(&who);
    }
}

/// Lays on the attributes an effect gives, those within others too.
fn lay_all(e: &Value, level: i32, slot: &str, sheet: &mut Sheet) {
    match kind(e) {
        Some("all_of") => e["effects"].as_array().into_iter().flatten().for_each(|e| lay_all(e, level, slot, sheet)),
        Some("attribute") => lay(e, level, slot, sheet),
        _ => {}
    }
}

/// Each tick, for the players in this dimension who wear something that goes by where they are.
pub fn tick(shared: &Shared) {
    let wearing: Vec<Uuid> = shared.powers.state().keys().copied().collect();
    for who in wearing {
        let Some(me) = select::player_of(shared, who) else {
            shared.powers.forget(who);
            continue;
        };
        if me.dim != shared.dim || me.mode == 3 {
            continue;
        }
        let cell = (me.pos.0.floor() as i32, me.pos.1.floor() as i32, me.pos.2.floor() as i32);
        let (mut on, moved) = {
            let mut state = shared.powers.state();
            let Some(w) = state.get_mut(&who) else { continue };
            let moved = w.cell != cell || (me.goes.on_ground && !w.grounded) || std::mem::take(&mut w.fresh);
            (w.cell, w.grounded) = (cell, me.goes.on_ground);
            (w.on.clone(), moved)
        };
        let src = source(shared);
        let mut case = Case { src: src.as_ref(), me: Some(me.clone()), ..Case::at(shared, me.pos) };
        let mut changed = false;
        for o in &mut on {
            let Some(power) = of(o.id) else { continue };
            let item = InUse { owner: Some(&me), key: SLOTS[o.slot].1, held: o.slot == 0, lit: Cell::new(0.0) };
            case.level = o.level;
            if moved {
                for (i, e) in power.effects["location_changed"].as_array().into_iter().flatten().enumerate() {
                    let at_work = o.active.contains(&i);
                    case.active = at_work;
                    if meets(e, &case) {
                        if !at_work {
                            o.active.push(i);
                            changed = true;
                        }
                        act(&e["effect"], &item, &me, me.pos, &case);
                    } else if at_work {
                        o.active.retain(|a| *a != i);
                        changed = true;
                    }
                }
            }
            for e in power.effects["tick"].as_array().into_iter().flatten().filter(|e| meets(e, &case)) {
                act(&e["effect"], &item, &me, me.pos, &case);
            }
        }
        if changed {
            if let Some(w) = shared.powers.state().get_mut(&who) {
                for o in &mut w.on {
                    if let Some(now) = on.iter().find(|n| (n.slot, n.id, n.level) == (o.slot, o.id, o.level)) {
                        o.active.clone_from(&now.active);
                    }
                }
            }
            crate::attributes::refresh(shared, who);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::script::tests::{flat, player, say};

    fn enchanted(item: &str, with: &[(&str, i32)]) -> Stack {
        let list: Vec<(i32, i32)> = with.iter().map(|(n, l)| (crate::enchant::named(n).unwrap().id, *l)).collect();
        crate::enchant::replace(&Stack::new(crate::drops::item_named(item).unwrap(), 1), &list)
    }

    fn summoned(shared: &Shared, kind: &str, at: V3) -> i32 {
        shared.mobs.summon(shared, kind, at);
        shared.mobs.seen().into_iter().filter(|m| m.kind == kind).map(|m| m.id).max().unwrap()
    }

    #[test]
    fn weapons_weigh_whom_they_strike() {
        let shared = flat(None);
        let (zombie, spider) = (summoned(&shared, "zombie", (0.5, -60.0, 3.5)), summoned(&shared, "spider", (4.5, -60.0, 3.5)));
        let more = |weapon: &Stack, id: i32| Strike { cause: "player_attack", victim: being(&shared, id).unwrap(), by: None, direct: None, weapon }.weigh(&shared, "damage", 7.0) - 7.0;
        let (sharp, holy, bane) = (enchanted("diamond_sword", &[("sharpness", 5)]), enchanted("diamond_sword", &[("smite", 5)]), enchanted("diamond_sword", &[("bane_of_arthropods", 5)]));
        assert_eq!([more(&sharp, zombie), more(&sharp, spider)], [3.0, 3.0]);
        assert_eq!([more(&holy, zombie), more(&holy, spider)], [12.5, 0.0]);
        assert_eq!([more(&bane, zombie), more(&bane, spider)], [0.0, 12.5]);
        // Bane slows a spider it hurts; fire aspect sets it alight.
        let strike = |weapon: &Stack| Strike { cause: "player_attack", victim: being(&shared, spider).unwrap(), by: being(&shared, zombie), direct: None, weapon }.landed(&shared);
        let before = shared.mobs.speed_factor(spider);
        strike(&bane);
        assert!(shared.mobs.speed_factor(spider) < before * 0.5);
        strike(&enchanted("diamond_sword", &[("fire_aspect", 2)]));
        assert!(shared.mobs.burning(spider) >= 160);
    }

    #[test]
    fn armour_keeps_off_what_it_is_made_for() {
        let shared = flat(None);
        let who = player(&shared, "Amy", (0.5, -60.0, 0.5));
        let mut gear: [Stack; 6] = std::array::from_fn(|_| Stack::EMPTY);
        let place = |slot: &str| SLOTS.iter().position(|s| s.0 == slot).unwrap();
        gear[place("chest")] = enchanted("diamond_chestplate", &[("protection", 4)]);
        gear[place("feet")] = enchanted("diamond_boots", &[("feather_falling", 4), ("frost_walker", 1)]);
        gear[place("legs")] = enchanted("diamond_leggings", &[("fire_protection", 4)]);
        let bare = Stack::EMPTY;
        let against = |cause: &'static str| {
            let s = Strike { cause, victim: select::player_of(&shared, who).unwrap(), by: None, direct: None, weapon: &bare };
            (s.protection(&shared, &gear), s.immune(&shared, &gear))
        };
        assert_eq!(against("mob_attack"), (4.0, false));
        assert_eq!(against("fall"), (16.0, false));
        assert_eq!(against("on_fire"), (12.0, false));
        assert!(against("hot_floor").1, "frost walkers stand on magma");
        // Nothing helps against the void.
        assert_eq!(against("generic_kill").0, 0.0);
    }

    #[test]
    fn mending_and_frost_walking() {
        let shared = flat(None);
        let who = player(&shared, "Amy", (0.5, -60.0, 0.5));
        let worn = crate::enchant::with_damage(&enchanted("diamond_sword", &[("mending", 1)]), 30);
        shared.players.set_slot(who, 36, worn.to_raw());
        award_xp(&shared, who, 10);
        let now = Stack::from_raw(&shared.players.slot_of(who, 36).unwrap());
        assert_eq!(crate::enchant::damage(&now), 10);
        award_xp(&shared, who, 10);
        let now = Stack::from_raw(&shared.players.slot_of(who, 36).unwrap());
        assert_eq!(crate::enchant::damage(&now), 0);
        // Over still water in frost walker boots: it freezes round them, and later melts.
        say(&shared, "fill -4 -61 -4 4 -61 4 water").unwrap();
        shared.players.set_slot(who, 8, enchanted("diamond_boots", &[("frost_walker", 2)]).to_raw());
        crate::attributes::tick(&shared);
        for _ in 0..3 {
            tick(&shared);
        }
        let name = |x: i32| shared.world.blocks().name_of(shared.world.block_at(x, -61, 0).unwrap());
        assert_eq!((name(0), name(1)), ("frosted_ice", "frosted_ice"));
    }

    #[test]
    fn a_wind_burst_throws_its_wielder_up() {
        let shared = flat(None);
        let who = player(&shared, "Amy", (0.5, -58.0, 0.5));
        let mace = enchanted("mace", &[("wind_burst", 3), ("density", 5)]);
        let id = summoned(&shared, "iron_golem", (0.5, -60.0, 1.5));
        shared.players.fallen(who, 10.0);
        let me = select::player_of(&shared, who).unwrap();
        let done = crate::melee::swing(&shared, &me, id, &crate::melee::Swing { damage: 6.0, ..crate::melee::Swing::with(&mace) });
        assert!(done.hurt && done.smashed);
        // 6, 24 for ten blocks of falling, and density's 2.5 for each.
        assert_eq!(done.plain, 6.0 + 24.0 + 25.0);
        assert!(shared.players.flung_of(who).is_some_and(|v| v.1 > 0.5));
    }

    #[test]
    fn every_enchantment_of_the_games_is_known() {
        assert_eq!(table().len(), crate::enchant::all().len());
    }
}
