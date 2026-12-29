//! Sulfur cubes: they swallow a block and become a ball of it, which rolls, bounces or
//! slides by what it is made of, and with TNT inside goes off.

use std::collections::{HashMap, HashSet};

use serde_json::Value;

use super::copper::heard;
use super::*;
use crate::menu::Stack;
use crate::script::bare;

const FROM_BUCKET: u8 = 19;
const MAX_FUSE: u8 = 20;

/// What a cube keeps for itself: ticks until it goes off, until it takes in another block,
/// and until it may be heard being pushed again.
#[derive(Debug, Clone, Copy, Default)]
pub(super) struct Cube {
    pub fuse: Option<u32>,
    pub pickup: u32,
    hush: u32,
    /// Where it was a tick ago, and whether on the ground.
    at: Option<((i32, i32, i32), bool)>,
}

/// How a cube goes with a block of some sort in it (the game's `sulfur_cube_archetype`).
struct Sort {
    /// Knockback resistance, bounciness, and what its friction and air drag are multiplied by.
    resist: f64,
    bounce: f64,
    friction: f64,
    drag: f64,
    floats: bool,
    /// How hard a blow sends it off, along and up.
    knock: (f64, f64),
    /// Seconds between the sounds of being pushed, and how fast it must be for one.
    push: (f64, f64),
    /// The sounds of being hit and of being pushed.
    sounds: [Option<String>; 2],
    /// How hard it goes off when it is lit, whether it leaves fire, and after how many ticks.
    blast: Option<(f32, bool, u32)>,
    /// What touching it does: how much harm (a number, or a way of drawing one), of what kind,
    /// and whether it is the cube's doing whoever it is.
    burns: Vec<(Value, String, bool)>,
    /// Whether it freezes the water it is over, and what else it does where it comes to.
    freezes: bool,
    does: Vec<&'static Value>,
}

const fn sort(name: &'static str, [resist, bounce, friction, drag]: [f64; 4], floats: bool, knock: (f64, f64), push: (f64, f64)) -> Usual {
    Usual { name, sounds: name, numbers: [resist, bounce, friction, drag], floats, knock, push }
}

/// One of the game's own sorts.
struct Usual {
    name: &'static str,
    /// Whose sounds it has, if not its own.
    sounds: &'static str,
    numbers: [f64; 4],
    floats: bool,
    knock: (f64, f64),
    push: (f64, f64),
}

const SORTS: [Usual; 13] = [
    sort("bouncy", [-2.0, 0.9, 0.3, 0.01], true, (0.4125, 0.105), (0.7, 0.3)),
    Usual { sounds: "fast_sliding", ..sort("cold", [0.5, 0.1, 0.05, 0.01], false, (0.6625, 0.09), (1.0, 0.05)) },
    sort("explosive", [-1.0, 0.5, 0.3, 0.3], true, (0.4125, 0.09), (0.7, 0.1)),
    sort("fast_flat", [-1.0, 0.5, 0.2, 0.01], false, (0.9125, 0.09), (0.9, 0.03)),
    sort("fast_sliding", [0.5, 0.1, 0.05, 0.01], false, (0.6625, 0.09), (1.0, 0.05)),
    sort("high_resistance", [0.7, 0.2, 1.0, 0.01], false, (0.4125, 0.09), (0.7, 0.03)),
    sort("hot", [-1.0, 0.5, 0.3, 0.1], true, (0.4125, 0.09), (0.7, 0.2)),
    sort("light", [-1.0, 1.0, 0.3, 1.8], true, (0.4125, 0.18), (0.7, 0.2)),
    sort("regular", [-1.0, 0.5, 0.3, 0.1], true, (0.4125, 0.09), (0.5, 0.2)),
    sort("slow_bouncy", [0.4, 0.6, 0.3, 0.05], false, (0.4125, 0.24), (0.5, 0.05)),
    sort("slow_flat", [0.5, 0.4, 0.4, 0.1], false, (0.4125, 0.105), (0.9, 0.03)),
    sort("slow_sliding", [0.8, 0.1, 0.05, 0.01], false, (0.4125, 0.09), (1.0, 0.02)),
    sort("sticky", [-2.0, 0.0, 2.0, 0.01], false, (0.4125, 0.09), (0.5, 0.05)),
];

impl Sort {
    /// One of nothing in particular.
    fn plain() -> Self {
        let regular = |what: &str| Some(format!("entity.sulfur_cube.regular.{what}"));
        Self { resist: 0.0, bounce: 0.0, friction: 1.0, drag: 1.0, floats: false, knock: (0.33, 0.06), push: (0.5, 0.2), sounds: [regular("hit"), regular("push")], blast: None, burns: Vec::new(), freezes: false, does: Vec::new() }
    }

    /// Takes on one of the game's sorts.
    fn usual(&mut self, u: &Usual) {
        let [resist, bounce, friction, drag] = u.numbers;
        self.resist += resist;
        self.bounce += bounce;
        self.friction *= friction;
        self.drag *= drag;
        self.floats |= u.floats;
        (self.knock, self.push) = (u.knock, u.push);
        self.sounds = ["hit", "push"].map(|what| Some(format!("entity.sulfur_cube.{}.{what}", u.sounds)));
        match u.name {
            "explosive" => self.blast = Some((3.0, false, 120)),
            "hot" => self.burns.push((Value::from(1.0), "sulfur_cube_hot".to_owned(), false)),
            "cold" => self.freezes = true,
            _ => {}
        }
    }

    /// Takes on one a pack writes.
    fn written(&mut self, v: &'static Value) {
        for change in v["attribute_modifiers"].as_array().into_iter().flatten() {
            let by = change["amount"].as_f64().unwrap_or(0.0);
            let (n, usual) = match change["attribute"].as_str().map(bare) {
                Some("knockback_resistance") => (&mut self.resist, 0.0),
                Some("bounciness") => (&mut self.bounce, 0.0),
                Some("friction_modifier") => (&mut self.friction, 1.0),
                Some("air_drag_modifier") => (&mut self.drag, 1.0),
                _ => continue,
            };
            match change["operation"].as_str() {
                Some("add_multiplied_total") => *n *= 1.0 + by,
                Some("add_multiplied_base") => *n += usual * by,
                _ => *n += by,
            }
        }
        self.floats |= v["buoyant"] == true;
        if v["explosion"].is_object() {
            let e = &v["explosion"];
            self.blast = Some((e["power"].as_f64().unwrap_or(3.0) as f32, e["causes_fire"] == true, e["fuse"].as_u64().unwrap_or(120) as u32));
        }
        if let Some(kind) = v["contact_damage"]["damage_type"].as_str() {
            self.burns.push((v["contact_damage"]["amount"].clone(), bare(kind).to_owned(), v["contact_damage"]["attribute_to_source"] == true));
        }
        let of = |v: &Value, or: f64| v.as_f64().unwrap_or(or);
        let (knock, sounds) = (&v["knockback_modifiers"], &v["sound_settings"]);
        self.knock = (of(&knock["horizontal_power"], 0.33), of(&knock["vertical_power"], 0.06));
        self.push = (of(&sounds["push_sound_cooldown"], 0.5), of(&sounds["push_sound_impulse_threshold"], 0.2));
        self.sounds = ["hit_sound", "push_sound"].map(|k| sounds[k].as_str().or_else(|| sounds[k]["sound_id"].as_str()).map(|s| bare(s).to_owned()));
        self.does.extend(Some(&v["location_based_effects"]).filter(|l| l.is_array()));
    }
}

/// What cubes swallow, and what each makes of them.
struct Sorts {
    /// The sort each item makes of one.
    all: HashMap<&'static str, Sort>,
    swallowed: HashSet<&'static str>,
}

impl Sorts {
    /// The game's sorts with the packs' over and beside them. A block in more than one has something of each.
    fn read(extras: &'static crate::extras::Extras) -> Self {
        let items = |v: &Value| -> Vec<&'static str> { extras.names_in("item", v).iter().filter_map(|n| crate::drops::item_name(crate::drops::item_named(bare(n))?)).collect() };
        let tag = |name: &str| items(&Value::String(format!("#minecraft:{name}")));
        let mut all: HashMap<&'static str, Sort> = HashMap::new();
        // (In the order the game has them: by name, whoever's they are.)
        let key = |n: &str| n.split_once(':').map_or_else(|| (n.to_owned(), "minecraft".to_owned()), |(from, n)| (n.to_owned(), from.to_owned()));
        let theirs: Vec<(&String, &Value)> = extras.entries("sulfur_cube_archetype").collect();
        let usual = SORTS.iter().filter(|u| !theirs.iter().any(|(n, _)| *n == u.name)).map(|u| (key(u.name), Ok(u)));
        let mut lists: Vec<_> = theirs.iter().map(|(n, v)| (key(n), Err(*v))).chain(usual).collect();
        lists.sort_by(|a, b| a.0.cmp(&b.0));
        for (_, one) in lists {
            let of = match one {
                Ok(usual) => tag(&format!("sulfur_cube_archetype/{}", usual.name)),
                Err(theirs) => items(&theirs["items"]),
            };
            for item in of {
                let sort = all.entry(item).or_insert_with(Sort::plain);
                match one {
                    Ok(usual) => sort.usual(usual),
                    Err(theirs) => sort.written(theirs),
                }
            }
        }
        let swallowed: HashSet<&'static str> = tag("sulfur_cube_swallowable").into_iter().collect();
        // (One that is swallowed and of no sort is still a ball.)
        for item in &swallowed {
            all.entry(item).or_insert_with(Sort::plain);
        }
        Self { all, swallowed }
    }

    fn get() -> &'static Self {
        static ALL: std::sync::OnceLock<Sorts> = std::sync::OnceLock::new();
        ALL.get_or_init(|| Self::read(crate::extras::get()))
    }
}

/// The sort a block makes of a cube that has it in it.
fn sort_of(block: &str) -> Option<&'static Sort> {
    Sorts::get().all.get(block)
}

/// Whether cubes swallow this block.
pub(super) fn swallows(item: &str) -> bool {
    Sorts::get().swallowed.contains(item)
}

/// How hard one goes off with what it has in it, and whether it leaves fire.
pub(super) fn blast(m: &Mob) -> Option<(f32, bool)> {
    inside(m).and_then(sort_of)?.blast.map(|(power, fire, _)| (power, fire))
}

/// The block in one that has just come to another place (or down to the ground), if it does
/// something about it.
pub(super) fn moved(m: &mut Mob) -> Option<&'static str> {
    let now = Some(((cell(m.pos.0), cell(m.pos.1), cell(m.pos.2)), m.on_ground));
    let was = std::mem::replace(&mut m.view.cube.at, now);
    let fresh = was.is_none_or(|(at, ground)| Some(at) != now.map(|n| n.0) || m.on_ground && !ground);
    inside(m).filter(|b| fresh && sort_of(b).is_some_and(|s| s.freezes || !s.does.is_empty()))
}

/// Does what a cube with that in it does where it has come to.
pub(super) fn come_to(shared: &Shared, id: i32, block: &str) {
    let (Some(sort), Some(me)) = (sort_of(block), crate::powers::being(shared, id)) else { return };
    if sort.freezes && me.goes.on_ground && shared.rules.on(crate::gamerules::rule::MOB_GRIEFING) {
        freeze(shared, me.pos);
    }
    for effects in &sort.does {
        crate::powers::come_to(shared, effects, &me);
    }
}

/// What a cube has in it.
fn inside(m: &Mob) -> Option<&'static str> {
    (m.kind == Kind::SulfurCube).then(|| m.gear.iter().find(|g| g.0 == BODY_SLOT).map(|g| g.1)).flatten()
}

pub(super) fn full(m: &Mob) -> bool {
    inside(m).is_some()
}

/// How it moves with a block in it, for the physics.
pub(super) fn ball(m: &Mob) -> Option<physics::Ball> {
    let sort = inside(m).map(sort_of)??;
    Some(physics::Ball { bounce: sort.bounce, friction: sort.friction, drag: sort.drag, floats: sort.floats })
}

/// What players are told of a cube.
pub(super) fn look(m: &Mob) -> Vec<DataEntry> {
    m.view.cube.fuse.map(|f| DataEntry::Int(MAX_FUSE, f as i32)).into_iter().collect()
}

/// How big one is: a grown one two, a small one one.
pub(super) fn size_of(baby: bool) -> u8 {
    if baby { 1 } else { 2 }
}

/// Swallows one of a block; what was in it before comes out.
pub(super) fn swallow(shared: &Shared, m: &mut Mob, block: &Stack) -> bool {
    let name = crate::drops::item_name(block.item).unwrap_or("");
    if m.kind != Kind::SulfurCube || m.baby > 0 || m.view.cube.fuse.is_some() || !swallows(name) || inside(m) == Some(name) {
        return false;
    }
    if let Some(i) = m.gear.iter().position(|g| g.0 == BODY_SLOT) {
        let old = m.gear.remove(i).stack();
        spit(shared, m, &old);
    }
    m.gear.extend(Piece::of(BODY_SLOT, Stack { count: 1, ..block.clone() }, gear::KEPT));
    m.view.cube.at = None;
    m.marks.set |= STAYS;
    m.target = None;
    m.path.clear();
    script::show_gear(shared, m, &[]);
    heard(shared, m, "entity.sulfur_cube.absorb");
    true
}

fn spit(shared: &Shared, m: &Mob, stack: &Stack) {
    shared.drops.spawn(&shared.players, shared.next_entity_id(), (m.pos.0, m.pos.1 + 0.95, m.pos.2), stack.to_raw());
}

/// Shears take the block out again.
pub(super) fn shorn(shared: &Shared, m: &mut Mob) -> bool {
    if m.kind != Kind::SulfurCube || m.view.cube.fuse.is_some() {
        return false;
    }
    let Some(i) = m.gear.iter().position(|g| g.0 == BODY_SLOT) else { return false };
    let stack = m.gear.remove(i).stack();
    spit(shared, m, &stack);
    script::show_gear(shared, m, &[BODY_SLOT]);
    heard(shared, m, "entity.sulfur_cube.eject");
    m.view.cube.pickup = 100;
    true
}

/// Sets off the TNT in it (sooner, if another explosion did).
pub(super) fn prime(shared: &Shared, m: &mut Mob, soon: bool) -> bool {
    let Some((_, _, fuse)) = inside(m).and_then(sort_of).and_then(|s| s.blast) else { return false };
    if m.view.cube.fuse.is_some() || m.dead > 0 || !shared.rules.on(crate::gamerules::rule::TNT_EXPLODES) {
        return false;
    }
    let fuse = if soon { fuse / 8 + crate::enchant::chance((fuse / 4).max(1)) } else { fuse };
    m.view.cube.fuse = Some(fuse);
    shared.players.broadcast_near(frame(&SetEntityData { entity_id: m.id, entries: vec![DataEntry::Int(MAX_FUSE, fuse as i32)] }), cell(m.pos.0), cell(m.pos.2));
    heard(shared, m, "entity.tnt.primed");
    true
}

/// A cube's own tick. True when it goes off.
pub(super) fn tick(shared: &Shared, m: &mut Mob) -> bool {
    let cube = &mut m.view.cube;
    cube.pickup = cube.pickup.saturating_sub(1);
    cube.hush = cube.hush.saturating_sub(1);
    if let Some(fuse) = &mut cube.fuse {
        *fuse = fuse.saturating_sub(1);
        return *fuse == 0;
    }
    match inside(m) {
        Some(block) if sort_of(block).is_some_and(|s| s.blast.is_some()) && crate::redstone::fed(shared, (cell(m.pos.0), cell(m.pos.1), cell(m.pos.2))) => {
            prime(shared, m, false);
        }
        Some(_) => {}
        // An empty one makes for blocks lying about, and takes one in.
        None if m.baby == 0 && m.view.cube.pickup == 0 => {
            if let Some((id, at)) = shared.drops.nearest_wanted(m.pos, 8.0, swallows) {
                m.target = Some((at.0, at.2));
                m.high = at.1;
                m.hunting = true;
                if (at.0 - m.pos.0).abs() < 1.5 && (at.2 - m.pos.2).abs() < 1.5 && (at.1 - m.pos.1).abs() < 1.5 {
                    let thrower = shared.drops.lying(m.pos, 1.5, 2.0).into_iter().find(|(i, _, _)| *i == id).and_then(|(_, _, thrower)| thrower);
                    if let Some(one) = shared.drops.take_one(&shared.players, id) {
                        let stack = Stack::from_raw(&one);
                        if swallow(shared, m, &stack)
                            && let Some(who) = thrower
                            && let Some(item) = crate::drops::item_name(stack.item)
                        {
                            shared.mobs.did(Deed { who, trigger: "thrown_item_picked_up_by_entity", creature: Some("sulfur_cube"), variety: None, item: Some(item), baby: m.baby != 0, passenger: None });
                        }
                    }
                }
            }
        }
        None => {}
    }
    false
}

/// Ice over still water, three blocks round (as frost walker makes it).
fn freeze(shared: &Shared, at: (f64, f64, f64)) {
    let blocks = shared.world.blocks();
    let (x, y, z) = (cell(at.0), cell(at.1) - 1, cell(at.2));
    let Some(ice) = blocks.state_of("frosted_ice") else { return };
    for (dx, dz) in (-3..=3).flat_map(|dx| (-3..=3).map(move |dz| (dx, dz))).filter(|(dx, dz)| dx * dx + dz * dz <= 9) {
        let p = (x + dx, y, z + dz);
        let still = |s: u16| blocks.name_of(s) == "water" && blocks.liquid_of(s).is_some_and(|l| l.1 == 0);
        if shared.world.block_at_resident(p.0, p.1, p.2).is_some_and(still) && shared.world.block_at_resident(p.0, y + 1, p.2).is_some_and(|s| blocks.is_air(s)) && !shared.players.occupies(p) && shared.edit_block(p, ice).unwrap_or(false) {
            shared.schedule(60 + i64::from(crate::enchant::chance(61)), p);
        }
    }
}

/// Who struck a cube: where they stand, how high their eyes are, and which way they look.
pub(super) struct Striker {
    pub at: (f64, f64, f64),
    pub eye: f64,
    pub look: (f32, f32),
}

/// A blow on a cube with a block in it. `None` where it hurts as it would any creature.
pub(super) fn struck(shared: &Shared, m: &mut Mob, cause: &str, damage: f32, push: f64, by: Option<&Striker>, from: (f64, f64, f64)) -> Option<Hurt> {
    let sort = inside(m).map(sort_of)??;
    let is = |tag: &str| crate::powers::harm_is(shared, cause, tag);
    if m.view.cube.fuse.is_some() && !is("bypasses_invulnerability") {
        return Some(Hurt::No);
    }
    if is("is_fire") {
        prime(shared, m, false);
    } else if is("is_explosion") {
        prime(shared, m, true);
    }
    if !is("sulfur_cube_with_block_immune_to") {
        return None;
    }
    if is("no_knockback") {
        return Some(Hurt::Yes);
    }
    match by {
        Some(by) => {
            let mut go = kicked(m, sort, by, damage, 1.0);
            if push > 0.0 {
                let more = kicked(m, sort, by, damage, push * 0.25);
                go = (go.0 + more.0, go.1 + more.1, go.2 + more.2);
            }
            m.vel = (m.vel.0 + go.0, m.vel.1 + go.1, m.vel.2 + go.2);
            if let Some(sound) = &sort.sounds[0] {
                heard(shared, m, sound);
            }
        }
        None => {
            let mut body = physics::Body { pos: m.pos, vel: m.vel, on_ground: m.on_ground, ..Default::default() };
            physics::knockback(&mut body, 0.4, m.pos.0 - from.0, m.pos.2 - from.2, sort.resist);
            m.vel = body.vel;
        }
    }
    if m.vel.1 > 0.0 {
        m.on_ground = false;
    }
    Some(Hurt::Yes)
}

/// Which way and how fast a blow sends it: hit off its middle it goes off to the side, hit
/// low it goes high, and from above it goes flat.
fn kicked(m: &Mob, sort: &Sort, by: &Striker, damage: f32, strength: f64) -> (f64, f64, f64) {
    let tall = m.kind.attr().height;
    let eyes = (by.at.0, by.at.1 + by.eye, by.at.2);
    let (yaw, pitch) = (f64::from(by.look.0).to_radians(), f64::from(by.look.1).to_radians());
    let look = (-yaw.sin() * pitch.cos(), -pitch.sin(), yaw.cos() * pitch.cos());
    let unit = |v: (f64, f64, f64)| {
        let l = (v.0 * v.0 + v.1 * v.1 + v.2 * v.2).sqrt().max(1e-4);
        (v.0 / l, v.1 / l, v.2 / l)
    };
    let to = |up: f64| unit((m.pos.0 - eyes.0, m.pos.1 + up - eyes.1, m.pos.2 - eyes.2));
    let turn = |(x, y): (f64, f64), a: f64| (x * a.cos() - y * a.sin(), x * a.sin() + y * a.cos());
    // How far to the side of it they aimed.
    let middle = to(tall / 2.0);
    let off = (look.0 * middle.2 - look.2 * middle.0).atan2(look.0 * middle.0 + look.2 * middle.2);
    let away = turn((by.at.0 - m.pos.0, by.at.2 - m.pos.2), off * 1.6);
    // How far above or below its middle they aimed.
    let (top, foot) = (to(tall).1, to(0.0).1);
    let height = if top == foot { 0.0 } else { ((look.1 - top) / (foot - top)).clamp(0.0, 1.0) * 2.0 - 1.0 };
    let (along, up) = (sort.knock.0 * (1.0 - height * 0.5), sort.knock.1 * (1.0 + height * 0.5));
    // From above or below it, the push turns with the slope.
    let slope = (by.at.1 - m.pos.1).atan2((m.pos.0 - by.at.0).hypot(m.pos.2 - by.at.2));
    let (mut along, mut up) = turn((along, up), -slope * 0.8);
    let most = (along.abs() / sort.knock.0).max(up.abs() / sort.knock.1);
    if most > 1.0 {
        (along, up) = (along / most, up / most);
    }
    let power = f64::from(damage).max(0.0).sqrt() * strength * (1.0 - sort.resist);
    let along = (along * power * 0.4).clamp(-128.0, 128.0);
    let far = away.0.hypot(away.1).max(1e-4);
    (-away.0 / far * along, (up * power).clamp(-128.0, 128.0) * 1.2, -away.1 / far * along)
}

fn within(m: &Mob, at: (i32, i32, i32)) -> bool {
    let (half, tall) = (m.kind.attr().width / 2.0, m.kind.attr().height);
    let (x, y, z) = (f64::from(at.0), f64::from(at.1), f64::from(at.2));
    m.dead == 0 && m.pos.0 + half > x && m.pos.0 - half < x + 1.0 && m.pos.2 + half > z && m.pos.2 - half < z + 1.0 && m.pos.1 + tall > y && m.pos.1 < y + 1.0
}

impl Mobs {
    /// A dispenser gives a cube in front of it a block to swallow.
    pub fn fed_cube(&self, shared: &Shared, at: (i32, i32, i32), stack: &Stack) -> bool {
        if !swallows(crate::drops::item_name(stack.item).unwrap_or("")) {
            return false;
        }
        self.state().list.iter_mut().filter(|m| m.kind == Kind::SulfurCube && within(m, at)).any(|m| swallow(shared, m, stack))
    }

    /// Flint and steel from a dispenser sets off the TNT in a cube.
    pub fn light_cube(&self, shared: &Shared, at: (i32, i32, i32)) -> bool {
        self.state().list.iter_mut().filter(|m| m.kind == Kind::SulfurCube && within(m, at)).any(|m| prime(shared, m, false))
    }

    /// Players who walk into a cube with a block in it push it along; a hot one burns them.
    pub fn push_cubes(&self, shared: &Shared) {
        let mut burnt = Vec::new();
        let mut scorched = Vec::new();
        {
            let mut state = self.state();
            if !state.list.iter().any(full) {
                return;
            }
            let players = shared.players.strides();
            // Other creatures against one that burns are burnt as players are.
            for m in state.list.iter().filter(|m| m.dead == 0) {
                let Some(sort) = inside(m).and_then(sort_of).filter(|s| !s.burns.is_empty()) else { continue };
                let (half, tall) = (m.kind.attr().width / 2.0, m.kind.attr().height);
                for other in state.list.iter().filter(|o| o.id != m.id && o.dead == 0) {
                    let (wide, high) = (other.kind.attr().width / 2.0, other.kind.attr().height);
                    if (other.pos.0 - m.pos.0).abs() < half + wide && (other.pos.2 - m.pos.2).abs() < half + wide && other.pos.1 < m.pos.1 + tall && other.pos.1 + high > m.pos.1 {
                        scorched.extend(sort.burns.iter().map(|burn| (other.id, m.pos, burn)));
                    }
                }
            }
            for m in state.list.iter_mut().filter(|m| m.dead == 0) {
                let Some(sort) = inside(m).and_then(sort_of) else { continue };
                let tall = m.kind.attr().height;
                for (who, at, stride) in &players {
                    let (dx, dz) = (m.pos.0 - at.0, m.pos.2 - at.2);
                    let far = dx.hypot(dz);
                    if !(1e-4..1.3).contains(&far) || at.1 > m.pos.1 + tall || at.1 + 1.8 <= m.pos.1 {
                        continue;
                    }
                    let knock = (1.0 - sort.resist).max(0.0);
                    let speed = ((stride.0 * stride.0 + stride.1 * stride.1 + stride.2 * stride.2).sqrt() * 2.0 * 0.3).clamp(0.0, 0.5);
                    let go = (dx / far * knock * speed, if m.on_ground { knock * 0.3 * speed } else { 0.0 }, dz / far * knock * speed);
                    if go.0 * go.0 + go.1 * go.1 + go.2 * go.2 > sort.push.1 * sort.push.1 && m.view.cube.hush == 0 {
                        m.view.cube.hush = (sort.push.0 * 20.0) as u32;
                        if let Some(sound) = &sort.sounds[1] {
                            heard(shared, m, sound);
                        }
                    }
                    m.vel = (m.vel.0 + go.0, m.vel.1 + go.1, m.vel.2 + go.2);
                    burnt.extend(sort.burns.iter().map(|burn| (*who, m.id, burn)));
                }
            }
        }
        let much = |v: &Value| crate::environment::sampled_float(v, 1.0, &|| shared.drops.roll()) as f32;
        for (who, by, (amount, kind, _)) in burnt {
            shared.players.harm_player_by(who, shared.rules.monster_damage(much(amount)), kind, by);
        }
        for (id, from, (amount, kind, blamed)) in scorched {
            self.harm(shared, id, much(amount), kind, None, blamed.then_some(from));
        }
    }
}

/// Told of one let out of a bucket.
pub(super) fn from_bucket() -> DataEntry {
    DataEntry::Bool(FROM_BUCKET, true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_games_sorts_and_a_packs() {
        let tnt = sort_of("tnt").unwrap();
        assert_eq!((tnt.blast, tnt.floats, tnt.friction), (Some((3.0, false, 120)), true, 0.3));
        assert!(sort_of("blue_ice").unwrap().freezes && sort_of("magma_block").unwrap().burns.len() == 1);
        assert!(swallows("tnt") && !swallows("stick") && sort_of("stick").is_none());
        // One of a pack's own, one of the game's written over, and a block in two at once.
        let dir = std::env::temp_dir().join(format!("titan-cubes-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let write = |path: &str, text: &str| {
            let at = dir.join("datapacks/cubes").join(path);
            std::fs::create_dir_all(at.parent().unwrap()).unwrap();
            std::fs::write(at, text).unwrap();
        };
        write("pack.mcmeta", "{}");
        write("data/minecraft/sulfur_cube_archetype/explosive.json", r##"{"items":"#minecraft:sulfur_cube_archetype/explosive","explosion":{"power":6,"causes_fire":true,"fuse":40},"knockback_modifiers":{"horizontal_power":0.5,"vertical_power":0.1},"sound_settings":{"push_sound_impulse_threshold":0.1,"push_sound_cooldown":2.0}}"##);
        write("data/cubes/sulfur_cube_archetype/spiky.json", r#"{"items":["minecraft:cactus","minecraft:tnt"],"buoyant":true,"attribute_modifiers":[{"id":"cubes:a","attribute":"minecraft:bounciness","amount":0.25,"operation":"add_value"},{"id":"cubes:b","attribute":"minecraft:friction_modifier","amount":-0.5,"operation":"add_multiplied_total"}],"contact_damage":{"damage_type":"minecraft:cactus","amount":2.0,"attribute_to_source":true},"knockback_modifiers":{"horizontal_power":0.2,"vertical_power":0.3},"sound_settings":{"hit_sound":"minecraft:block.wool.hit","push_sound_impulse_threshold":0.1,"push_sound_cooldown":1.0}}"#);
        write("data/minecraft/tags/item/sulfur_cube_swallowable.json", r#"{"values":["minecraft:cactus"]}"#);
        let sorts = Sorts::read(Box::leak(Box::new(crate::extras::Extras::read(&dir))));
        let _ = std::fs::remove_dir_all(&dir);
        let tnt = &sorts.all["tnt"];
        assert_eq!((tnt.blast, tnt.floats, tnt.bounce, tnt.friction, tnt.knock), (Some((6.0, true, 40)), true, 0.25, 0.5, (0.2, 0.3)));
        let cactus = &sorts.all["cactus"];
        assert_eq!((cactus.burns.len(), cactus.blast, cactus.sounds[0].as_deref(), cactus.sounds[1].is_none()), (1, None, Some("block.wool.hit"), true));
        assert!(sorts.swallowed.contains("cactus") && sorts.swallowed.contains("tnt") && sorts.all.contains_key("blue_ice"));
    }
}
