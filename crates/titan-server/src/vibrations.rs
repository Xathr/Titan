//! What can be heard: the game's "game events", from a step to an explosion, and how sculk
//! sensors hear them (`VibrationSystem`, `SculkSensorBlock`). Wherever something happens it is
//! only put on a list, and nothing at all is done while nobody listens; once a tick the sensors
//! hear what is on it, and wardens (see `mobs/warden.rs`) are left theirs.

use std::collections::HashMap;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

use titan_protocol::WriteExt;
use uuid::Uuid;

use crate::state::Shared;

type Pos = (i32, i32, i32);
type V3 = (f64, f64, f64);

/// The game's events in the order of its registry, and the frequency of each (0 for those that
/// are no vibration).
pub const EVENTS: [(&str, u8); 61] = [
    ("block_activate", 10), ("block_attach", 10), ("block_change", 11), ("block_close", 9), ("block_deactivate", 9), ("block_destroy", 12), ("block_detach", 9), ("block_open", 10), ("block_place", 13), ("bounce", 2),
    ("container_close", 9), ("container_open", 10), ("drink", 8), ("eat", 8), ("elytra_glide", 4), ("entity_action", 4), ("entity_damage", 7), ("entity_die", 15), ("entity_dismount", 5), ("entity_interact", 6),
    ("entity_mount", 6), ("entity_place", 14), ("equip", 5), ("explode", 15), ("flap", 1), ("fluid_pickup", 12), ("fluid_place", 13), ("hit_ground", 2), ("instrument_play", 3), ("item_interact_finish", 3),
    ("item_interact_start", 0), ("jukebox_play", 0), ("jukebox_stop_play", 0), ("lightning_strike", 14), ("note_block_play", 10), ("prime_fuse", 10), ("projectile_land", 2), ("projectile_shoot", 3), ("sculk_sensor_tendrils_clicking", 0), ("shear", 6),
    ("shriek", 0), ("splash", 2), ("step", 1), ("swim", 1), ("teleport", 14), ("unequip", 4),
    ("resonate_1", 1), ("resonate_2", 2), ("resonate_3", 3), ("resonate_4", 4), ("resonate_5", 5), ("resonate_6", 6), ("resonate_7", 7), ("resonate_8", 8), ("resonate_9", 9), ("resonate_10", 10),
    ("resonate_11", 11), ("resonate_12", 12), ("resonate_13", 13), ("resonate_14", 14), ("resonate_15", 15),
];

/// The most kept of one tick.
const MOST: usize = 1024;

/// Who made a sound.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Who {
    #[default]
    Nobody,
    Player(Uuid),
    Creature(i32),
}

impl Who {
    /// By an entity id, 0 for nobody.
    pub fn of(shared: &Shared, id: i32) -> Self {
        match shared.players.uuid_of_entity(id) {
            Some(player) => Self::Player(player),
            None if id != 0 => Self::Creature(id),
            None => Self::Nobody,
        }
    }

    pub fn player(self) -> Option<Uuid> {
        if let Self::Player(who) = self { Some(who) } else { None }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Heard {
    pub name: &'static str,
    pub at: V3,
    pub who: Who,
    /// It was something thrown or shot, by this one.
    pub thrown: Option<Who>,
    /// Done to a block that makes no sound, wool or a carpet.
    dampened: bool,
}

/// A vibration on its way to a sensor.
struct Coming {
    due: i64,
    frequency: u8,
    far: f64,
    who: Who,
}

/// How one that moves about was last tick.
#[derive(Clone, Copy)]
struct Gait {
    at: V3,
    went: f64,
    grounded: bool,
    wet: bool,
    top: f64,
    glided: u32,
    /// How far it rose, or fell, in its last tick.
    rose: f64,
    seen: i64,
}

/// Somebody who moves about.
pub struct Mover {
    pub id: i32,
    pub who: Who,
    pub at: V3,
    pub grounded: bool,
    pub gliding: bool,
    pub sneaking: bool,
    /// It beats its wings.
    pub flaps: bool,
}

#[derive(Default)]
pub struct Vibrations {
    now: Mutex<Vec<Heard>>,
    wardens: AtomicBool,
    for_wardens: Mutex<Vec<Heard>>,
    /// The blocks players had their hands on this tick.
    hands: Mutex<Vec<(Pos, Uuid)>>,
    coming: Mutex<HashMap<Pos, Coming>>,
    gaits: Mutex<HashMap<i32, Gait>>,
}

fn locked<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// Whether anybody listens.
pub fn wanted(shared: &Shared) -> bool {
    shared.vibrations.wardens.load(Ordering::Relaxed) || shared.redstone.has_sensors() || crate::overlays::wanted(crate::overlays::kind::EVENTS)
}

/// Something happened. (Takes no lock but its own, so it may be told from anywhere.)
pub fn emit(shared: &Shared, name: &'static str, at: V3, who: Who) {
    push(shared, Heard { name, at, who, thrown: None, dampened: false });
}

pub fn at_block(shared: &Shared, name: &'static str, at: Pos, who: Who) {
    emit(shared, name, middle(at), who);
}

/// A player did something where they are.
pub fn by(shared: &Shared, slot: &crate::players::PlayerSlot<'_>, name: &'static str) {
    emit(shared, name, slot.position(), Who::Player(slot.uuid()));
}

/// Something thrown or shot landed; `by` is the entity id of whoever let it fly.
pub fn landed(shared: &Shared, id: i32, at: V3, by: i32) {
    if wanted(shared) {
        push(shared, Heard { name: "projectile_land", at, who: Who::Creature(id), thrown: Some(Who::of(shared, by)), dampened: false });
    }
}

fn push(shared: &Shared, what: Heard) {
    if !wanted(shared) {
        return;
    }
    let mut now = locked(&shared.vibrations.now);
    if now.len() < MOST {
        now.push(what);
    }
}

/// A player has their hands on a block: what happens to it (or beside it) this tick is their doing.
pub fn handled(shared: &Shared, at: Pos, who: Uuid) {
    if wanted(shared) {
        let mut hands = locked(&shared.vibrations.hands);
        if hands.len() < MOST {
            hands.push((at, who));
        }
    }
}

fn middle(p: Pos) -> V3 {
    (f64::from(p.0) + 0.5, f64::from(p.1) + 0.5, f64::from(p.2) + 0.5)
}

fn under(p: V3) -> Pos {
    (p.0.floor() as i32, p.1.floor() as i32, p.2.floor() as i32)
}

fn tagged(shared: &Shared, state: u16, tag: &str) -> bool {
    crate::script::packs::in_tag("block", tag, shared.world.blocks().name_of(state))
}

/// What a block going from one state to another sounds like, if it is anything.
fn change(shared: &Shared, old: u16, new: u16) -> Option<&'static str> {
    let blocks = shared.world.blocks();
    let (from, to) = (blocks.name_of(old), blocks.name_of(new));
    let own = |name: &str| matches!(name, "piston_head" | "moving_piston" | "fire" | "soul_fire" | "bubble_column");
    if from != to {
        if own(from) || own(to) || blocks.liquid_of(new).is_some() || blocks.liquid_of(old).is_some() && blocks.is_air(new) {
            return None;
        }
        return Some(if blocks.is_air(new) { "block_destroy" } else if blocks.is_air(old) || blocks.liquid_of(old).is_some() { "block_place" } else { "block_change" });
    }
    // The lower half of a door speaks for both.
    if blocks.property(new, "half") == Some("upper") {
        return None;
    }
    let turned = |key: &str| blocks.property(new, key).filter(|now| Some(*now) != blocks.property(old, key));
    if let Some(open) = turned("open").filter(|_| to != "barrel") {
        return Some(if open == "true" { "block_open" } else { "block_close" });
    }
    if let Some(out) = turned("extended") {
        return Some(if out == "true" { "block_activate" } else { "block_deactivate" });
    }
    if to == "tripwire_hook" {
        if let Some(on) = turned("attached") {
            return Some(if on == "true" { "block_attach" } else { "block_detach" });
        }
    }
    if to == "lever" || to == "tripwire_hook" || to.ends_with("_button") || to.ends_with("_pressure_plate") {
        let pressed = |s: u16| blocks.property(s, "powered") == Some("true") || blocks.property(s, "power").is_some_and(|p| p != "0");
        return (pressed(old) != pressed(new)).then_some(if pressed(new) { "block_activate" } else { "block_deactivate" });
    }
    let changes = match to {
        "composter" | "water_cauldron" | "powder_snow_cauldron" => "level",
        "respawn_anchor" => "charges",
        "end_portal_frame" => "eye",
        "lectern" => "has_book",
        "cake" => "bites",
        "turtle_egg" => "eggs",
        "campfire" | "soul_campfire" => "lit",
        n if n == "candle" || n.ends_with("_candle") || n.ends_with("candle_cake") => "lit",
        _ => return None,
    };
    turned(changes).map(|_| "block_change")
}

/// A block changed.
pub fn block(shared: &Shared, pos: Pos, old: u16, new: u16) {
    // (Land growing and snow falling are nobody's noise.)
    if !wanted(shared) || crate::world::growing() {
        return;
    }
    if let Some(name) = change(shared, old, new) {
        let of = if name == "block_destroy" { old } else { new };
        push(shared, Heard { name, at: middle(pos), who: Who::Nobody, thrown: None, dampened: tagged(shared, of, "dampens_vibrations") });
    }
}

/// Wool anywhere on the way between two places stops what is heard.
pub fn muffled(shared: &Shared, from: V3, to: V3) -> bool {
    let (a, b) = (middle(under(from)), middle(under(to)));
    let far = ((a.0 - b.0).powi(2) + (a.1 - b.1).powi(2) + (a.2 - b.2).powi(2)).sqrt();
    let steps = (far * 4.0).ceil() as i32;
    (0..=steps.max(1)).any(|i| {
        let t = f64::from(i) / f64::from(steps.max(1));
        let p = under((a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t, a.2 + (b.2 - a.2) * t));
        p != under(from) && p != under(to) && shared.world.block_at_resident(p.0, p.1, p.2).is_some_and(|s| tagged(shared, s, "occludes_vibration_signals"))
    })
}

/// The vibration that is seen going to a sensor (`Ok`) or a creature (`Err`: its id and how high its ear is).
pub fn show(shared: &Shared, from: V3, to: Result<Pos, (i32, f32)>, ticks: i32) {
    let Some(particle) = crate::particles::id("vibration") else { return };
    let mut how = Vec::new();
    match to {
        Ok(p) => {
            how.write_varint(0);
            how.write_i64(titan_protocol::packets::play::pack_position(p.0, p.1, p.2));
        }
        Err((id, high)) => {
            how.write_varint(1);
            how.write_varint(id);
            how.write_f32(high);
        }
    }
    how.write_varint(ticks);
    crate::particles::show_with(shared, particle, how, from, (0.0, 0.0, 0.0), 0.0, 1);
}

impl Vibrations {
    /// Whether any warden is about, to listen.
    pub fn wardens(&self, any: bool) {
        self.wardens.store(any, Ordering::Relaxed);
        if !any {
            locked(&self.for_wardens).clear();
        }
    }

    /// What wardens could have heard since they last asked.
    pub fn for_wardens(&self) -> Vec<Heard> {
        std::mem::take(&mut *locked(&self.for_wardens))
    }
}

/// Steps, strokes, falls and the like, by how everyone moved since the last tick.
fn moves(shared: &Shared, now: i64) {
    let mut movers = shared.players.movers();
    movers.extend(shared.mobs.movers());
    let blocks = shared.world.blocks();
    let mut gaits = locked(&shared.vibrations.gaits);
    for m in &movers {
        let p = under(m.at);
        let wet = shared.world.block_at_resident(p.0, p.1, p.2).is_some_and(|s| blocks.fluid_of(s).is_some_and(|f| f.0 == crate::fluid::Fluid::Water));
        let Some(was) = gaits.get_mut(&m.id) else {
            gaits.insert(m.id, Gait { at: m.at, went: 0.0, grounded: m.grounded, wet, top: m.at.1, glided: 0, rose: 0.0, seen: now });
            continue;
        };
        let far = (m.at.0 - was.at.0).hypot(m.at.2 - was.at.2);
        let climbed = (m.at.1 - was.at.1).abs();
        let below = shared.world.block_at_resident(p.0, (m.at.1 - 0.2).floor() as i32, p.2);
        let on = shared.world.block_at_resident(p.0, p.1, p.2);
        let soft = [below, on].into_iter().flatten().any(|s| tagged(shared, s, "dampens_vibrations"));
        let tell = |name: &'static str, quiet: bool| {
            // One who sneaks is not heard; what would have heard them says so.
            if quiet && m.sneaking {
                if let Some(player) = m.who.player() {
                    avoided(shared, player, m.at);
                }
                return;
            }
            push(shared, Heard { name, at: m.at, who: m.who, thrown: None, dampened: soft && matches!(name, "step" | "hit_ground") });
        };
        if far < 8.0 && climbed < 8.0 {
            if wet && !was.wet {
                tell("splash", false);
            }
            if m.grounded && !was.grounded && was.top - m.at.1 > 1e-3 && !wet {
                tell("hit_ground", true);
            }
            // Thrown back up by slime or a bed.
            if was.rose < -0.1 && m.at.1 > was.at.1 && [below, on].into_iter().flatten().map(|s| blocks.name_of(s)).any(|n| n == "slime_block" || n.ends_with("_bed")) {
                tell("bounce", false);
            }
            if m.gliding {
                was.glided += 1;
                if was.glided % 10 == 0 {
                    tell("elytra_glide", false);
                }
            }
            was.went += 0.6 * if wet || m.flaps && !m.grounded { far.hypot(climbed) } else { far };
            if was.went > 1.0 {
                was.went = 0.0;
                if wet {
                    tell("swim", true);
                } else if m.grounded {
                    tell("step", true);
                } else if m.flaps {
                    tell("flap", false);
                }
            }
        }
        let top = if m.grounded || wet || m.gliding { m.at.1 } else { was.top.max(m.at.1) };
        *was = Gait { at: m.at, went: was.went, grounded: m.grounded, wet, top, glided: if m.gliding { was.glided } else { 0 }, rose: m.at.1 - was.at.1, seen: now };
    }
    gaits.retain(|_, g| g.seen == now);
}

/// A sneaking player would have been heard here (`avoid_vibration`).
fn avoided(shared: &Shared, player: Uuid, at: V3) {
    let heard = shared.mobs.nearby(at, 16.0).iter().any(|(_, kind, _)| *kind == "warden") || shared.redstone.listening(shared).into_iter().any(|(p, reach)| (0.5..=reach).contains(&distance(middle(p), at)));
    if heard {
        crate::advancements::award(shared, player, "avoid_vibration", &Default::default());
    }
}

pub fn distance(a: V3, b: V3) -> f64 {
    ((a.0 - b.0).powi(2) + (a.1 - b.1).powi(2) + (a.2 - b.2).powi(2)).sqrt()
}

/// One tick: everyone's steps, and what sensors hear.
pub fn tick(shared: &Shared, now: i64) {
    let v = &shared.vibrations;
    if !wanted(shared) {
        // (Nobody listens any more: what was under way is let go.)
        locked(&v.gaits).clear();
        locked(&v.hands).clear();
        locked(&v.now).clear();
        return;
    }
    moves(shared, now);
    let mut heard = std::mem::take(&mut *locked(&v.now));
    let hands = std::mem::take(&mut *locked(&v.hands));
    for h in heard.iter_mut().filter(|h| h.who == Who::Nobody && (h.name.starts_with("block_") || h.name.starts_with("container_"))) {
        let p = under(h.at);
        let near = |q: &Pos| (p.0 - q.0).abs().max((p.1 - q.1).abs()).max((p.2 - q.2).abs());
        if let Some((_, who)) = hands.iter().filter(|(q, _)| near(q) <= 1).min_by_key(|(q, _)| near(q)) {
            h.who = Who::Player(*who);
        }
    }
    for h in &heard {
        if let Some(id) = EVENTS.iter().position(|e| e.0 == h.name) {
            crate::overlays::heard(shared, h.at, id as i32);
        }
    }
    sensors(shared, &heard, now);
    arrive(shared, now);
    if v.wardens.load(Ordering::Relaxed) {
        let mut waiting = locked(&v.for_wardens);
        let left = MOST.saturating_sub(waiting.len());
        waiting.extend(heard.into_iter().filter(|h| !h.dampened && (frequency(h.name) > 0 && h.name != "flap" || matches!(h.name, "shriek" | "sculk_sensor_tendrils_clicking"))).take(left));
    }
}

pub fn frequency(name: &str) -> u8 {
    EVENTS.iter().find(|e| e.0 == name).map_or(0, |e| e.1)
}

/// Each sensor takes up the nearest it hears, the higher of two as near (`VibrationSelector`).
fn sensors(shared: &Shared, heard: &[Heard], now: i64) {
    let loud: Vec<(&Heard, u8)> = heard.iter().filter(|h| !h.dampened).map(|h| (h, frequency(h.name))).filter(|h| h.1 > 0).collect();
    if loud.is_empty() {
        return;
    }
    let deaf: Vec<i32> = shared.mobs.wardens_about();
    let mut coming = locked(&shared.vibrations.coming);
    for (s, reach) in shared.redstone.listening(shared) {
        if coming.contains_key(&s) {
            continue;
        }
        let tuned = shared.redstone.tuned(shared, s);
        let to = middle(s);
        let best = loud
            .iter()
            .filter(|(h, f)| tuned.is_none_or(|t| t == *f) && !(under(h.at) == s && matches!(h.name, "block_destroy" | "block_place")) && !matches!(h.who, Who::Creature(id) if deaf.contains(&id)))
            .map(|(h, f)| (distance(h.at, to), *h, *f))
            .filter(|(far, h, _)| *far <= reach && !muffled(shared, h.at, to))
            .min_by(|a, b| a.0.total_cmp(&b.0).then(b.2.cmp(&a.2)));
        if let Some((far, h, frequency)) = best {
            show(shared, h.at, Ok(s), far.floor() as i32);
            coming.insert(s, Coming { due: now + far.floor() as i64, frequency, far, who: h.thrown.filter(|w| *w != Who::Nobody).unwrap_or(h.who) });
        }
    }
}

/// What has come to its sensor sets it off, and the amethyst beside it ringing.
fn arrive(shared: &Shared, now: i64) {
    let due: Vec<(Pos, Coming)> = {
        let mut coming = locked(&shared.vibrations.coming);
        let at: Vec<Pos> = coming.iter().filter(|(_, c)| c.due <= now).map(|(p, _)| *p).collect();
        at.into_iter().filter_map(|p| Some((p, coming.remove(&p)?))).collect()
    };
    for (s, c) in due {
        if !shared.redstone.goes_off(shared, s, c.far, c.frequency) {
            continue;
        }
        at_block(shared, "sculk_sensor_tendrils_clicking", s, c.who);
        shared.sculk.heard(s, c.who.player());
        for d in [(0, -1, 0), (0, 1, 0), (0, 0, -1), (0, 0, 1), (-1, 0, 0), (1, 0, 0)] {
            let p = (s.0 + d.0, s.1 + d.1, s.2 + d.2);
            if shared.world.block_at_resident(p.0, p.1, p.2).is_some_and(|b| tagged(shared, b, "vibration_resonators")) {
                at_block(shared, EVENTS[45 + usize::from(c.frequency)].0, p, c.who);
                // (One pitch for each frequency, as `SculkSensorBlock.RESONANCE_PITCH_BEND` has them.)
                const TONES: [i32; 16] = [0, 0, 2, 4, 6, 7, 9, 10, 12, 14, 15, 18, 19, 21, 22, 24];
                crate::sounds::play(shared, "block.amethyst_block.resonate", titan_protocol::packets::play::sound_source::BLOCKS, middle(p), 1.0, 2f32.powf((TONES[usize::from(c.frequency)] - 12) as f32 / 12.0));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const S: Pos = (10, -60, 0);

    fn world() -> Shared {
        let config = crate::config::Config { world_dir: std::path::PathBuf::new(), world_type: "flat".to_owned(), online_mode: false, ..Default::default() };
        let shared = Shared::new(config, Default::default()).unwrap();
        put(&shared, S, "sculk_sensor[power=0,sculk_sensor_phase=inactive,waterlogged=false]");
        shared
    }

    fn put(shared: &Shared, p: Pos, name: &str) {
        shared.edit_block(p, shared.world.blocks().parse_state(name).unwrap()).unwrap();
    }

    fn run(shared: &Shared, ticks: i64) {
        for _ in 0..ticks {
            let now = shared.advance_world();
            shared.run_scheduled(now);
            crate::redstone::tick(shared, now);
        }
    }

    fn sensor(shared: &Shared) -> String {
        shared.world.blocks().describe(shared.world.block_at(S.0, S.1, S.2).unwrap()).to_string()
    }

    /// What the sensor heard since it was last quiet, by its frequency.
    fn hears(shared: &Shared, what: impl Fn()) -> Option<u8> {
        run(shared, 60);
        assert!(sensor(shared).contains("inactive"));
        what();
        run(shared, 10);
        sensor(shared).contains("phase=active").then(|| shared.redstone.output_heard(S))
    }

    #[test]
    fn a_sensor_hears_every_kind_of_thing_in_the_game_once_it_gets_there() {
        let shared = world();
        run(&shared, 2);
        for (name, frequency) in EVENTS {
            let heard = hears(&shared, || at_block(&shared, name, (13, -60, 0), Who::Nobody));
            assert_eq!(heard.unwrap_or(0), frequency, "{name}");
        }
        // Four blocks off it takes four ticks.
        run(&shared, 60);
        at_block(&shared, "explode", (14, -60, 0), Who::Nobody);
        run(&shared, 3);
        assert!(sensor(&shared).contains("inactive"));
        run(&shared, 3);
        assert!(sensor(&shared).contains("phase=active"));
    }

    #[test]
    fn doors_levers_and_what_is_put_down_have_sounds_of_their_own() {
        let shared = world();
        put(&shared, (12, -60, 0), "oak_trapdoor[open=false]");
        put(&shared, (12, -60, 2), "lever[face=floor,powered=false]");
        put(&shared, (12, -60, -2), "composter[level=0]");
        assert_eq!(hears(&shared, || put(&shared, (12, -60, 0), "oak_trapdoor[open=true]")), Some(10));
        assert_eq!(hears(&shared, || put(&shared, (12, -60, 0), "oak_trapdoor[open=false]")), Some(9));
        assert_eq!(hears(&shared, || put(&shared, (12, -60, 2), "lever[face=floor,powered=true]")), Some(10));
        assert_eq!(hears(&shared, || put(&shared, (12, -60, -2), "composter[level=1]")), Some(11));
        assert_eq!(hears(&shared, || put(&shared, (12, -60, -2), "air")), Some(12));
        assert_eq!(hears(&shared, || put(&shared, (12, -60, -2), "lever[face=floor]")), Some(13));
        // Wool is silent, put down or taken up.
        assert_eq!(hears(&shared, || put(&shared, (8, -60, 0), "white_wool")), None);
        assert_eq!(hears(&shared, || put(&shared, (8, -60, 0), "air")), None);
    }

    #[test]
    fn amethyst_beside_a_sensor_rings_on_to_the_next() {
        let shared = world();
        put(&shared, (10, -60, 1), "amethyst_block");
        // Too far for the sound itself, near enough for the amethyst.
        let far = (10, -60, 7);
        put(&shared, far, "sculk_sensor[power=0,sculk_sensor_phase=inactive,waterlogged=false]");
        run(&shared, 60);
        at_block(&shared, "eat", (10, -60, -5), Who::Nobody);
        run(&shared, 14);
        assert!(shared.world.blocks().describe(shared.world.block_at(far.0, far.1, far.2).unwrap()).to_string().contains("phase=active"));
        assert_eq!(shared.redstone.output_heard(far), 8);
    }

    #[test]
    fn what_a_player_does_to_a_block_is_known_to_be_theirs() {
        let shared = world();
        run(&shared, 2);
        shared.vibrations.wardens(true);
        let who = Uuid::from_u128(3);
        handled(&shared, (12, -60, 0), who);
        put(&shared, (12, -59, 0), "stone");
        put(&shared, (16, -60, 0), "stone");
        run(&shared, 1);
        let heard: Vec<_> = shared.vibrations.for_wardens().into_iter().map(|h| (h.name, h.who)).collect();
        assert_eq!(heard, [("block_place", Who::Player(who)), ("block_place", Who::Nobody)]);
    }
}
