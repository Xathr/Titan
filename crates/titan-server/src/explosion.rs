//! Explosions and TNT. An explosion sends rays out from its centre the way
//! the game does: each loses strength as it goes and more through tough
//! blocks, and every block it still reaches is destroyed.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Mutex;

use titan_protocol::WriteExt;
use titan_protocol::packets::play::{DataEntry, RemoveEntities};

use crate::nbt::Tag;
use crate::players::frame;
use crate::state::Shared;
use crate::things::{self, Core, Fields, Keeper, Names, Thing};

type Pos = (i32, i32, i32);

/// How long the fuse of TNT is.
const FUSE: i64 = 80;
/// The explosion packet, the big-explosion particle, and how strong TNT is.
const EXPLODE_PACKET: i32 = 0x25;
const EXPLOSION_EMITTER: i32 = 29;
pub const TNT_POWER: f32 = 4.0;

const TNT_SIZE: (f64, f64) = (0.98, 0.98);

/// TNT that has been lit (`PrimedTnt`).
pub struct Lit {
    core: Core,
    fuse: i32,
    /// What it looks like, and how hard it goes off.
    block: u16,
    power: f32,
    /// Whoever lit it.
    owner: (i32, Option<uuid::Uuid>),
}

crate::things::has_core!(Lit);

/// All of it in a dimension.
#[derive(Default)]
pub struct Primed(Mutex<Vec<Lit>>);

impl Primed {
    fn list(&self) -> std::sync::MutexGuard<'_, Vec<Lit>> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    #[cfg(test)]
    pub fn is_empty(&self) -> bool {
        self.list().is_empty()
    }
}

impl Thing for Lit {
    fn core(&self) -> &Core {
        &self.core
    }

    fn core_mut(&mut self) -> &mut Core {
        &mut self.core
    }

    fn kind(&self) -> &'static str {
        "tnt"
    }

    fn size(&self) -> (f64, f64) {
        TNT_SIZE
    }

    fn owner(&self) -> (i32, Option<uuid::Uuid>) {
        self.owner
    }

    fn write(&self, _: &Shared, who: &Names, f: &mut Fields) {
        f.push(("fuse".to_owned(), Tag::Short(self.fuse as i16)));
        f.push(("block_state".to_owned(), crate::anvil::States::get().entry(self.block)));
        if self.power != TNT_POWER {
            f.push(("explosion_power".to_owned(), Tag::Float(self.power)));
        }
        f.extend(self.owner.1.or_else(|| who.uuid(self.owner.0)).map(|u| ("owner".to_owned(), crate::script::uuid_tag(u))));
    }

    fn read(&mut self, _: &Shared, who: &Names, t: &Tag) {
        self.fuse = things::int(t, "fuse").map_or(FUSE as i32, |n| i32::from(n as i16));
        if let Some(b) = t.get("block_state") {
            self.block = crate::anvil::States::get().lookup(b);
        }
        self.power = things::double(t, "explosion_power").map_or(TNT_POWER, |n| n.clamp(0.0, 128.0) as f32);
        self.owner = who.owner(t, "owner");
    }

    fn looks(&self, out: &mut Vec<DataEntry>) -> u8 {
        if self.fuse != FUSE as i32 {
            out.push(DataEntry::Int(8, self.fuse));
        }
        out.push(things::block_entry(9, self.block));
        0
    }
}

impl Keeper for Primed {
    fn each(&self, f: &mut dyn FnMut(&mut dyn Thing) -> bool) {
        let _ = self.list().iter_mut().all(|t| f(t));
    }

    fn take(&self, _: &Shared, id: i32) -> bool {
        let mut list = self.list();
        list.iter().position(|t| t.id == id).map(|i| list.remove(i)).is_some()
    }

    fn make(&self, shared: &Shared, kind: &'static str, core: Core, set: &mut dyn FnMut(&mut dyn Thing) -> bool) -> bool {
        if kind != "tnt" {
            return false;
        }
        let mut t = Lit { core, fuse: FUSE as i32, block: shared.world.blocks().state_of("tnt").unwrap_or(0), power: TNT_POWER, owner: (0, None) };
        if set(&mut t) {
            self.list().push(t);
        }
        true
    }
}

/// How much an explosion of `power` hurts, by how hard it caught them: how near they were (1 at
/// the middle of it, 0 at twice its power away), by how much of them was in the open.
pub fn damage_of(hard: f64, power: f32) -> f32 {
    ((hard * hard + hard) / 2.0 * 7.0 * f64::from(power) * 2.0 + 1.0) as f32
}

/// The blocks an explosion of `power` at `center` destroys
/// (or, with `immune`, those a gust reaches: nothing but those blocks stops it).
fn reached(shared: &Shared, center: (f64, f64, f64), power: f32, immune: Option<&[String]>) -> BTreeSet<Pos> {
    let blocks = shared.world.blocks();
    let mut out = BTreeSet::new();
    for i in 0..16 {
        for j in 0..16 {
            for k in 0..16 {
                // Only the rays through the faces of a 16 by 16 by 16 cube.
                if !(i == 0 || i == 15 || j == 0 || j == 15 || k == 0 || k == 15) {
                    continue;
                }
                let (mut dx, mut dy, mut dz) = (f64::from(i) / 15.0 * 2.0 - 1.0, f64::from(j) / 15.0 * 2.0 - 1.0, f64::from(k) / 15.0 * 2.0 - 1.0);
                let length = (dx * dx + dy * dy + dz * dz).sqrt();
                dx /= length;
                dy /= length;
                dz /= length;
                let mut strength = power * (0.7 + shared.drops.roll() as f32 * 0.6);
                let (mut x, mut y, mut z) = center;
                while strength > 0.0 {
                    let pos = (x.floor() as i32, y.floor() as i32, z.floor() as i32);
                    if !shared.world.is_resident(pos.0 >> 4, pos.2 >> 4) {
                        break;
                    }
                    let Some(state) = shared.world.block_at(pos.0, pos.1, pos.2) else { break };
                    if !blocks.is_air(state) {
                        let name = blocks.name_of(state);
                        strength -= match immune {
                            Some(list) => if list.iter().any(|n| crate::script::bare(n) == name) { f32::INFINITY } else { 0.0 },
                            None => (crate::mining::blast_resistance(name) + 0.3) * 0.3,
                        };
                        if strength > 0.0 && blocks.liquid_of(state).is_none() {
                            out.insert(pos);
                        }
                    }
                    x += dx * 0.3;
                    y += dy * 0.3;
                    z += dz * 0.3;
                    strength -= 0.225;
                }
            }
        }
    }
    out
}

/// The packet that makes clients show and hear an explosion.
pub fn packet(center: (f64, f64, f64), power: f32, block_count: i32) -> Vec<u8> {
    let mut body = Vec::new();
    body.write_f64(center.0);
    body.write_f64(center.1);
    body.write_f64(center.2);
    body.write_f32(power);
    body.write_i32(block_count);
    body.write_bool(true);
    body.write_varint(EXPLOSION_EMITTER);
    match crate::sounds::id("entity.generic.explode") {
        Some(sound) => {
            body.write_bool(true);
            // A sound from the registry: its number plus one (zero would mean one spelt out).
            body.write_varint(sound + 1);
        }
        None => body.write_bool(false),
    }
    body.write_varint(0);
    let mut out = Vec::new();
    let _ = titan_protocol::encode_frame(&mut out, EXPLODE_PACKET, &body);
    out
}

/// What set an explosion off, which decides whether blocks go and how much of them is left.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum By {
    /// An end crystal.
    Block,
    /// A bed or a respawn anchor used where it cannot be: its harm is its own kind
    /// (`bad_respawn_point`), so its victims are said to have been killed by intentional game design.
    Bed,
    /// A creeper, a ghast's fireball, a wither: these leave the blocks alone with mob
    /// griefing off, and hurt players more or less with the difficulty.
    Monster,
    Tnt,
    /// A TNT minecart, which leaves the rails whole.
    Cart,
    /// One that hurts and throws, and leaves the blocks alone (a plugin's).
    Air,
}

/// An explosion: blocks go (dropping what they drop), TNT caught in it is
/// lit, and players and creatures near it are hurt and thrown back.
pub fn explode(shared: &Shared, center: (f64, f64, f64), power: f32, by: By) {
    explode_by(shared, center, power, by, None);
}

/// One that somebody set off: harm it does is theirs.
pub fn explode_by(shared: &Shared, center: (f64, f64, f64), power: f32, by: By, who: Option<(uuid::Uuid, i32)>) {
    let kind = match by {
        By::Block => "end_crystal",
        By::Bed => "",
        By::Monster => "creeper",
        By::Tnt => "tnt",
        By::Cart => "tnt_minecart",
        By::Air => "",
    };
    explode_as(shared, center, power, by, who.map_or(Setter::Nobody, Setter::Player), kind);
}

/// Whose explosion one is: a player's (their TNT, or a fireball they turned back), or a
/// creature's, by its id (its own blast, or what it shot).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Setter {
    Nobody,
    Player((uuid::Uuid, i32)),
    Creature(i32),
}

/// One whose kind of entity is said (nothing for a block), for plugins that ask what went off.
pub fn explode_as(shared: &Shared, center: (f64, f64, f64), power: f32, by: By, setter: Setter, kind: &str) {
    // (A bed's, or a respawn anchor's, leaves fires behind.)
    explode_lit(shared, center, power, by == By::Bed, by, setter, kind);
}

/// The same, leaving fires where it has been if `fire`.
pub fn explode_lit(shared: &Shared, center: (f64, f64, f64), power: f32, fire: bool, by: By, setter: Setter, kind: &str) {
    use crate::gamerules::rule;
    let Some(power) = crate::happen::tell(crate::happen::Of::Prime, || about![shared.dim, kind, center.0, center.1, center.2, power]).number(power) else { return };
    crate::vibrations::emit(shared, "explode", center, crate::vibrations::Who::Nobody);
    let by_monster = by == By::Monster;
    let who = if let Setter::Player(p) = setter { Some(p) } else { None };
    let breaks_blocks = by != By::Air && (!by_monster || shared.rules.on(rule::MOB_GRIEFING));
    // With decay, only one item in `power` is left.
    let decays = shared.rules.on(match by {
        By::Block | By::Bed | By::Air => rule::BLOCK_EXPLOSION_DROP_DECAY,
        By::Monster => rule::MOB_EXPLOSION_DROP_DECAY,
        By::Tnt | By::Cart => rule::TNT_EXPLOSION_DROP_DECAY,
    });
    let blocks = shared.world.blocks();
    let mut hit = if breaks_blocks { reached(shared, center, power, None) } else { BTreeSet::new() };
    if by == By::Cart {
        // A TNT minecart spares the rails, and what they lie on.
        let rail = |p: Pos| shared.world.block_at_resident(p.0, p.1, p.2).is_some_and(|s| crate::vehicles::is_rail(blocks.name_of(s)));
        hit.retain(|p| !rail(*p) && !rail((p.0, p.1 + 1, p.2)));
    }
    if let Some(kept) = crate::java::exploding(shared.dim, kind, center, power, &hit) {
        hit = kept;
    }
    shared.players.broadcast_near(packet(center, power, hit.len() as i32).into(), center.0.floor() as i32, center.2.floor() as i32);
    // Everyone near enough is hurt and pushed away, while the blocks still stand.
    // (`player_explosion` is what the game calls anyone's, a creeper's too: `DamageSources.explosion`.)
    let harm = if by == By::Bed { "bad_respawn_point" } else if setter == Setter::Nobody { "explosion" } else { "player_explosion" };
    blow(shared, center, power, Some(harm), 1.0, setter, false, None);
    if breaks_blocks {
        shared.props.blast(shared, center, power);
    }
    // What falls out is gathered into a few stacks rather than one item per block.
    let mut loot: BTreeMap<i32, u32> = BTreeMap::new();
    for pos in &hit {
        let Some(state) = shared.world.block_at(pos.0, pos.1, pos.2) else { continue };
        let name = blocks.name_of(state);
        if !crate::mining::breakable(name) {
            continue;
        }
        if name == "tnt" {
            let _ = shared.edit_block(*pos, 0);
            prime_by(shared, *pos, 10 + (shared.drops.roll() * 20.0) as i64, who.map_or(0, |w| w.1), Some("explosion"));
            continue;
        }
        let kept = crate::building::kept_by(shared, *pos, Some(state));
        let bees = shared.world.entities().bees(*pos);
        let contents = shared.world.entities().contents(*pos);
        if shared.edit_block(*pos, 0).is_err() {
            continue;
        }
        if crate::mobs::hive::is_hive(name) {
            shared.mobs.empty_hive(shared, *pos, state, bees, None);
            shared.mobs.anger_near_hive(shared, *pos);
        }
        let at = (f64::from(pos.0) + 0.5, f64::from(pos.1) + 0.5, f64::from(pos.2) + 0.5);
        crate::nature::creeping::broken_open(shared, *pos, shared.world.blocks().name_of(state), None);
        // (A creaking heart that grew in the world gives the player who blew it up its experience.)
        if name == "creaking_heart" && who.is_some() && blocks.property(state, "natural") == Some("true") {
            shared.orbs.drop_xp(shared, at, 20 + crate::enchant::chance(5));
        }
        for stack in crate::script::loot::block(shared, *pos, state, None, kept, decays.then_some(power)) {
            // What is all alike goes together.
            if let Some(item) = crate::container::item_of(&stack).filter(|i| stack == crate::drops::stack_of(*i, crate::drops::count_of(&stack))) {
                *loot.entry(item).or_default() += crate::drops::count_of(&stack);
            } else {
                shared.drops.spawn(&shared.players, shared.next_entity_id(), at, stack);
            }
        }
        // (A shulker box keeps what is in it.)
        for stack in contents.filter(|_| !name.ends_with("shulker_box")).into_iter().flatten().filter(|s| s.first().is_some_and(|c| *c != 0)) {
            shared.drops.spawn(&shared.players, shared.next_entity_id(), at, stack);
        }
    }
    for pos in hit.iter().filter(|_| fire && crate::enchant::chance(3) == 0) {
        crate::fire::put(shared, *pos, "EXPLOSION");
    }
    for (item, mut count) in loot {
        let most = crate::iteminfo::max_stack(item);
        while count > 0 {
            let n = count.min(most);
            let at = (center.0 + shared.drops.roll() * 2.0 - 1.0, center.1 + 0.5, center.2 + shared.drops.roll() * 2.0 - 1.0);
            shared.drops.spawn(&shared.players, shared.next_entity_id(), at, crate::drops::stack_of(item, n));
            count -= n;
        }
    }
}

/// How much of a body from `lo` to `hi` an explosion at `center` has a clear way to
/// (`ServerExplosion.getSeenPercent`): spots all through it are tried.
fn seen_part(shared: &Shared, center: (f64, f64, f64), lo: (f64, f64, f64), hi: (f64, f64, f64)) -> f64 {
    let step = |a: f64, b: f64| 1.0 / ((b - a) * 2.0 + 1.0);
    let (sx, sy, sz) = (step(lo.0, hi.0), step(lo.1, hi.1), step(lo.2, hi.2));
    let (off_x, off_z) = ((1.0 - (1.0 / sx).floor() * sx) / 2.0, (1.0 - (1.0 / sz).floor() * sz) / 2.0);
    let along = |s: f64| (0..).map(move |i| f64::from(i) * s).take_while(|t| *t <= 1.0);
    let (mut clear, mut all) = (0u32, 0u32);
    for x in along(sx) {
        for y in along(sy) {
            for z in along(sz) {
                let spot = (lo.0 + (hi.0 - lo.0) * x + off_x, lo.1 + (hi.1 - lo.1) * y, lo.2 + (hi.2 - lo.2) * z + off_z);
                clear += u32::from(open_way(shared, spot, center));
                all += 1;
            }
        }
    }
    f64::from(clear) / f64::from(all.max(1))
}

/// Whether nothing solid is on the line between two spots.
fn open_way(shared: &Shared, from: (f64, f64, f64), to: (f64, f64, f64)) -> bool {
    let d = (to.0 - from.0, to.1 - from.1, to.2 - from.2);
    let steps = ((d.0 * d.0 + d.1 * d.1 + d.2 * d.2).sqrt() * 5.0).ceil().max(1.0) as i32;
    let cell = |p: (f64, f64, f64)| (p.0.floor() as i32, p.1.floor() as i32, p.2.floor() as i32);
    let mut last = None;
    (0..=steps).all(|i| {
        let f = f64::from(i) / f64::from(steps);
        let at = cell((from.0 + d.0 * f, from.1 + d.1 * f, from.2 + d.2 * f));
        if last.replace(at) == Some(at) || !shared.world.is_resident(at.0 >> 4, at.2 >> 4) {
            return true;
        }
        crate::mobs::passable(shared, at.0, at.1, at.2)
    })
}

/// Hurts and throws players and creatures as an explosion does (`ServerExplosion.hurtEntities`).
#[allow(clippy::too_many_arguments)]
fn blow(shared: &Shared, center: (f64, f64, f64), power: f32, harm: Option<&'static str>, push: f64, setter: Setter, soft: bool, cause: Option<&'static str>) {
    let (by, striker) = match setter {
        Setter::Player(p) => (Some(p), p.1),
        Setter::Creature(id) => (None, id),
        Setter::Nobody => (None, 0),
    };
    let reach = f64::from(power) * 2.0;
    if reach <= 0.0 {
        return;
    }
    // How near they are, how much of them is in the open, and which way they go.
    let caught = |at: (f64, f64, f64), eye: f64, width: f64, height: f64| {
        let near = ((at.0 - center.0).powi(2) + (at.1 - center.1).powi(2) + (at.2 - center.2).powi(2)).sqrt() / reach;
        if near > 1.0 {
            return None;
        }
        let d = (at.0 - center.0, at.1 + eye - center.1, at.2 - center.2);
        let far = (d.0 * d.0 + d.1 * d.1 + d.2 * d.2).sqrt().max(1.0e-4);
        let half = width / 2.0;
        let part = seen_part(shared, center, (at.0 - half, at.1, at.2 - half), (at.0 + half, at.1 + height, at.2 + half));
        let hard = (1.0 - near) * part;
        Some((damage_of(hard, power), (d.0 / far * hard * push, d.1 / far * hard * push, d.2 / far * hard * push)))
    };
    for (uuid, at) in shared.players.targets_all() {
        let Some((damage, thrown)) = caught(at, 1.62, 0.6, 1.8) else { continue };
        let Some(me) = crate::script::select::player_of(shared, uuid).filter(|p| p.mode != 3) else { continue };
        shared.players.note_explosion_impact(uuid, at, cause);
        if let Some(harm) = harm {
            // An explosion hurts more or less with the difficulty, whoever set it off.
            let damage = if matches!(harm, "explosion" | "player_explosion" | "bad_respawn_point") { shared.rules.monster_damage(damage) } else { damage };
            shared.players.strike(uuid, crate::players::Blow { amount: damage, cause: harm, by: striker, ..Default::default() });
        }
        // (Whoever flies in creative is not thrown.)
        if !(me.mode == 1 && me.goes.flying) {
            let keeps = 1.0 - shared.players.attribute(uuid, "explosion_knockback_resistance");
            if soft {
                shared.players.soften(uuid);
            }
            shared.players.push(uuid, (thrown.0 * keeps, thrown.1 * keeps, thrown.2 * keeps));
        }
    }
    let all = shared.mobs.seen();
    // (Nothing a wither sets off, its first blast or a skull, harms it or another wither.)
    let withers = all.iter().any(|m| m.id == striker && m.kind == "wither");
    for m in all {
        let Some((damage, thrown)) = caught(m.pos, m.eye, m.size.0, m.size.1) else { continue };
        if let Some(harm) = harm.filter(|_| !(withers && m.kind == "wither")) {
            shared.mobs.harm(shared, m.id, damage, harm, by, Some(center));
        }
        shared.mobs.fling(m.id, thrown);
    }
    if harm.is_some() {
        shared.fight.blast(shared, &|at, eye, width, height| caught(at, eye, width, height).map(|c| c.0), by);
    }
    things::blown(shared, &|at, eye, width, height| caught(at, eye, width, height), harm.is_some());
}

/// What a burst does with the blocks it reaches.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Touch {
    Nothing,
    /// Works doors, levers and buttons, rings bells and blows candles out.
    Trigger,
    Break,
}

/// An explosion made to order: a wind charge's, or an enchantment's.
pub struct Burst {
    /// The kind of harm it does, if it does any.
    pub harms: Option<&'static str>,
    pub push: f64,
    /// The blocks that stop it, where the rest do not (none: all do as they usually would).
    pub immune: Vec<String>,
    pub blocks: Touch,
    pub fire: bool,
    pub particle: Option<String>,
    pub large: Option<String>,
    pub sound: Option<String>,
    pub by: Option<(uuid::Uuid, i32)>,
    /// Whether those it throws come down unharmed, to where they were.
    pub soft: bool,
    /// The entity type that set it off, for `fall_after_explosion`.
    pub cause: Option<&'static str>,
}

impl Burst {
    /// A wind charge's, which pushes this hard.
    pub fn of_wind(push: f64, sound: &str) -> Self {
        let immune = crate::script::game_block_tag("blocks_wind_charge_explosions").into_iter().collect();
        Self { harms: None, push, immune, blocks: Touch::Trigger, fire: false, particle: Some("gust_emitter_small".to_owned()), large: Some("gust_emitter_large".to_owned()), sound: Some(sound.to_owned()), by: None, soft: false, cause: None }
    }
}

pub fn burst(shared: &Shared, center: (f64, f64, f64), power: f32, how: &Burst) {
    let hit = if how.blocks == Touch::Nothing { BTreeSet::new() } else { reached(shared, center, power, (!how.immune.is_empty()).then_some(&how.immune)) };
    let big = power >= 2.0 && how.blocks != Touch::Nothing;
    if let Some(name) = if big { how.large.as_ref().or(how.particle.as_ref()) } else { how.particle.as_ref() } {
        crate::particles::show(shared, name, center, (0.0, 0.0, 0.0), 0.0, 1);
    }
    if let Some(sound) = &how.sound {
        let pitch = (1.0 + (shared.drops.roll() - shared.drops.roll()) as f32 * 0.2) * 0.7;
        crate::sounds::play(shared, sound, titan_protocol::packets::play::sound_source::BLOCKS, center, 4.0, pitch);
    }
    blow(shared, center, power, how.harms, how.push, how.by.map_or(Setter::Nobody, Setter::Player), how.soft, how.cause);
    let blocks = shared.world.blocks();
    for pos in &hit {
        let Some(state) = shared.world.block_at_resident(pos.0, pos.1, pos.2).filter(|s| !blocks.is_air(*s)) else { continue };
        let name = blocks.name_of(state);
        if how.blocks == Touch::Trigger {
            if name == "bell" {
                shared.mobs.ring_bell(shared, *pos, 2);
            } else if name.ends_with("candle") || name.ends_with("candle_cake") {
                if blocks.property(state, "lit") == Some("true") {
                    let _ = shared.edit_block(*pos, blocks.changed(state, &[("lit", "false")]));
                }
            } else if blocks.property(state, "half") != Some("upper") && blocks.property(state, "powered") != Some("true") || name == "lever" {
                // (A door is worked by its lower half, once; one held open by redstone is not.)
                crate::building::flip(shared, *pos, state);
            }
        } else if crate::mining::breakable(name) {
            if name == "tnt" {
                let _ = shared.edit_block(*pos, 0);
                prime_by(shared, *pos, 10 + (shared.drops.roll() * 20.0) as i64, 0, Some("explosion"));
                continue;
            }
            let fallen = crate::script::loot::block(shared, *pos, state, None, None, Some(power));
            if shared.edit_block(*pos, 0).is_ok() {
                for stack in fallen {
                    shared.drops.spawn(&shared.players, shared.next_entity_id(), (f64::from(pos.0) + 0.5, f64::from(pos.1) + 0.5, f64::from(pos.2) + 0.5), stack);
                }
            }
        }
    }
    if how.fire {
        for pos in hit {
            if crate::enchant::chance(3) == 0 {
                crate::fire::put(shared, pos, "EXPLOSION");
            }
        }
    }
}

/// Lights TNT at `pos` (the block is already gone): it flashes, then goes off after `fuse` ticks.
pub fn prime(shared: &Shared, pos: Pos, fuse: i64) {
    prime_by(shared, pos, fuse, 0, None);
}

/// The same, lit by somebody (by their entity id), and by what, for plugins to have a say.
pub fn prime_by(shared: &Shared, pos: Pos, fuse: i64, owner: i32, why: Option<&str>) {
    // With the rule off TNT does nothing; it is put back.
    if !shared.rules.on(crate::gamerules::rule::TNT_EXPLODES) || why.is_some_and(|why| crate::happen::tell(crate::happen::Of::TntLit, || about![shared.dim, pos.0, pos.1, pos.2, why]).no()) {
        if let Some(tnt) = shared.world.blocks().state_of("tnt") {
            let _ = shared.edit_block(pos, tnt);
        }
        return;
    }
    let at = (f64::from(pos.0) + 0.5, f64::from(pos.1), f64::from(pos.2) + 0.5);
    // It hops as it is lit, a hair to one side.
    let turn = shared.drops.roll() * std::f64::consts::TAU;
    let core = Core::new(shared, at, (-turn.sin() * 0.02, 0.2, -turn.cos() * 0.02));
    let owner = (owner, shared.players.uuid_of_entity(owner));
    let mut lit = Lit { core, fuse: fuse as i32, block: shared.world.blocks().state_of("tnt").unwrap_or(0), power: TNT_POWER, owner };
    things::born(shared, &mut lit);
    crate::sounds::play(shared, "entity.tnt.primed", titan_protocol::packets::play::sound_source::BLOCKS, at, 1.0, 1.0);
    shared.primed.list().push(lit);
    crate::vibrations::emit(shared, "prime_fuse", at, crate::vibrations::Who::of(shared, owner.0));
}

/// Flint and steel (or a fire charge) on TNT lights it. True if that is what the click was.
pub fn ignite(shared: &Shared, held: &str, pos: Pos) -> bool {
    let is_tnt = shared.world.block_at(pos.0, pos.1, pos.2).is_some_and(|s| shared.world.blocks().name_of(s) == "tnt");
    if !is_tnt || !matches!(held, "flint_and_steel" | "fire_charge") {
        return false;
    }
    if !shared.rules.on(crate::gamerules::rule::TNT_EXPLODES) {
        return true;
    }
    if shared.edit_block(pos, 0).is_ok() {
        prime_by(shared, pos, FUSE, 0, Some("player"));
    }
    true
}

/// Lit TNT falls, slides and floats along (`PrimedTnt.tick`), and goes off when its fuse has
/// run out.
pub fn tick(shared: &Shared) {
    let mut due = Vec::new();
    {
        let mut list = shared.primed.list();
        if list.is_empty() {
            return;
        }
        let world = crate::physics::World { shared, on_lava: false };
        list.retain_mut(|t| {
            if !t.awake(shared) {
                return true;
            }
            if !t.floats() {
                t.vel.1 -= 0.04;
            }
            t.slide(shared, TNT_SIZE, 0.0);
            t.vel = (t.vel.0 * 0.98, t.vel.1 * 0.98, t.vel.2 * 0.98);
            if t.on_ground {
                t.vel = (t.vel.0 * 0.7, t.vel.1 * -0.5, t.vel.2 * 0.7);
            }
            t.fuse -= 1;
            if t.fuse <= 0 || t.lost(shared) {
                due.push((t.id, t.pos, t.power, t.owner, t.lost(shared)));
                return false;
            }
            let push = world.current(&t.area(TNT_SIZE), t.vel).1;
            t.vel = (t.vel.0 + push.0, t.vel.1 + push.1, t.vel.2 + push.2);
            if t.fuse % 10 == 0 {
                t.tell(shared);
            }
            true
        });
    }
    if due.is_empty() {
        return;
    }
    shared.players.broadcast(frame(&RemoveEntities { entity_ids: due.iter().map(|p| p.0).collect() }));
    for (_, at, power, owner, lost) in due {
        if !lost && shared.rules.on(crate::gamerules::rule::TNT_EXPLODES) {
            let who = owner.1.and_then(|u| Some((u, shared.players.entity_id_of(u)?)));
            explode_by(shared, (at.0, at.1 + TNT_SIZE.1 * 0.0625, at.2), power, By::Tnt, who);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lit_tnt_falls_and_one_blast_throws_the_next() {
        let shared = crate::script::tests::flat(None);
        prime(&shared, (0, -55, 0), 40);
        prime(&shared, (2, -60, 0), 60);
        for _ in 0..30 {
            tick(&shared);
        }
        let places: Vec<_> = shared.primed.list().iter().map(|t| t.pos).collect();
        assert!((places[0].1 + 60.0).abs() < 0.05, "it fell to the ground: {places:?}");
        for _ in 0..14 {
            tick(&shared);
        }
        let left: Vec<_> = shared.primed.list().iter().map(|t| t.pos).collect();
        assert!(left.len() == 1 && left[0].0 > 3.5, "thrown by the first: {left:?}");
    }

    #[test]
    fn an_explosion_hurts_most_at_its_centre_and_not_at_all_beyond_twice_its_power() {
        assert_eq!(damage_of(1.0, 4.0), 57.0);
        assert!(damage_of(0.5, 4.0) < damage_of(0.875, 4.0));
        assert_eq!(damage_of(0.0, 4.0), 1.0);
    }

    #[test]
    fn what_is_left_of_the_blocks_goes_by_the_rules() {
        let left = |by: By, rule: &str, on: &str| {
            let shared = crate::script::tests::flat(None);
            let _ = shared.rules.set(rule, on);
            explode(&shared, (0.5, -60.0, 0.5), 4.0, by);
            let gone = (-8..8).flat_map(|x| (-64..-60).flat_map(move |y| (-8..8).map(move |z| (x, y, z)))).filter(|p| shared.world.block_at(p.0, p.1, p.2) == Some(0)).count();
            (gone, shared.drops.seen().iter().filter_map(|d| shared.drops.stack(d.0)).map(|s| crate::drops::count_of(&s) as usize).sum::<usize>())
        };
        let (gone, whole) = left(By::Tnt, "tnt_explosion_drop_decay", "false");
        assert!(gone > 20 && whole == gone, "{whole} of {gone}");
        let (gone, some) = left(By::Block, "block_explosion_drop_decay", "true");
        assert!(gone > 20 && some * 2 < gone, "{some} of {gone}");
        assert_eq!(left(By::Monster, "mob_griefing", "false"), (0, 0));
    }
}
