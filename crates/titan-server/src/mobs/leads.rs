//! Leads: creatures held by players, tied to fences and to one another
//! (after the game's `Leashable` and `LeashFenceKnotEntity`).
//!
//! Boats go on leads as creatures do. What one is tied to is kept with it. The knot on a fence is there
//! only while something is tied to it, so it is never saved by itself.

use super::*;
use crate::things::{Core, Fields, Names, Thing, has_core};
use crate::vehicles::Vehicle;
use std::collections::HashMap;
use titan_protocol::packets::play::SetEntityLink;

type Pos = (i32, i32, i32);
type V3 = (f64, f64, f64);

/// How long a lead can be before it pulls, and before it breaks; a ghast's are longer.
const SLACK: (f64, f64) = (6.0, 12.0);
const GHAST_SLACK: (f64, f64) = (10.0, 16.0);
/// How long one just loaded waits for whoever held it before its lead falls off.
const WAITS: u8 = 100;

/// The other end of a lead.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum End {
    /// A player or creature.
    Being(Uuid),
    /// The knot on a fence.
    Fence(Pos),
}

impl End {
    /// As it is written in `creatures.txt`.
    pub(super) fn to_text(self) -> String {
        match self {
            End::Being(id) => id.simple().to_string(),
            End::Fence((x, y, z)) => format!("{x},{y},{z}"),
        }
    }

    pub(super) fn from_text(text: &str) -> Option<Self> {
        if let Ok(id) = Uuid::parse_str(text) {
            return Some(End::Being(id));
        }
        let n: Vec<i32> = text.split(',').map(str::parse).collect::<Result<_, _>>().ok()?;
        (n.len() == 3).then(|| End::Fence((n[0], n[1], n[2])))
    }

    /// As the game saves it.
    pub fn to_game(self) -> crate::nbt::Tag {
        use crate::nbt::Tag;
        match self {
            End::Being(id) => {
                let v = id.as_u128();
                crate::nbt::compound([("UUID", Tag::IntArray(vec![(v >> 96) as i32, (v >> 64) as i32, (v >> 32) as i32, v as i32]))])
            }
            End::Fence((x, y, z)) => Tag::IntArray(vec![x, y, z]),
        }
    }

    pub fn from_game(tag: &crate::nbt::Tag) -> Option<Self> {
        use crate::nbt::Tag;
        match (tag, tag.get("UUID")) {
            (Tag::IntArray(p), _) if p.len() == 3 => Some(End::Fence((p[0], p[1], p[2]))),
            (_, Some(Tag::IntArray(v))) if v.len() == 4 => Some(End::Being(Uuid::from_u128(v.iter().fold(0, |a, &p| (a << 32) | u128::from(p as u32))))),
            _ => None,
        }
    }
}

/// The lead a creature is on.
#[derive(Clone, Debug)]
pub struct Lead {
    pub to: End,
    /// How the pull of it turns the creature.
    spin: f64,
    /// Ticks it has waited for the other end since it was loaded; none once that was found.
    waited: Option<u8>,
}

impl Lead {
    /// One read from a file: the other end is still to be found.
    pub fn kept(to: End) -> Self {
        Self { to, spin: 0.0, waited: Some(0) }
    }
}

/// Whoever or whatever holds a lead, as it is this tick.
#[derive(Clone, Copy)]
struct Holder {
    id: i32,
    pos: V3,
    size: (f64, f64),
    yaw: f32,
    moved: V3,
    /// It holds a big creature by four leads (a happy ghast).
    four: bool,
}

/// What came of using something on a creature or knot, where leads had to do with it.
#[derive(Debug, PartialEq, Eq)]
pub enum Used {
    /// Tied or let go; nothing is used up.
    Done,
    /// The lead held is on the creature now.
    Lead,
    /// Shears cut it.
    Shears,
}

/// A knot on a fence.
pub(super) struct Knot {
    core: Core,
    /// Whether anything was ever tied to it: with the last of that it goes.
    used: bool,
}

has_core!(Knot);

impl Thing for Knot {
    fn core(&self) -> &Core {
        &self.core
    }

    fn core_mut(&mut self) -> &mut Core {
        &mut self.core
    }

    fn kind(&self) -> &'static str {
        "leash_knot"
    }

    fn size(&self) -> (f64, f64) {
        KNOT_SIZE
    }

    fn write(&self, _: &Shared, _: &Names, _: &mut Fields) {}

    fn read(&mut self, _: &Shared, _: &Names, _: &crate::nbt::Tag) {}

    fn looks(&self, _: &mut Vec<DataEntry>) -> u8 {
        0
    }
}

/// The knots on fences.
#[derive(Default)]
pub(super) struct Knots {
    pub at: HashMap<Pos, Knot>,
    /// Where the players holding leads were a tick ago.
    players: HashMap<Uuid, V3>,
}

impl Knots {
    fn tie(&mut self, shared: &Shared, pos: Pos) -> i32 {
        let knot = self.at.entry(pos).or_insert_with(|| {
            let knot = Knot { core: Core::new(shared, knot_spot(pos), (0.0, 0.0, 0.0)), used: true };
            let mut out = Vec::new();
            knot.show(&mut out);
            shared.players.broadcast(out.into());
            knot
        });
        knot.used = true;
        knot.id
    }

    /// `/summon leash_knot`: a knot in the block a spot is in. Off a fence it comes undone.
    pub(super) fn make(&mut self, core: Core, set: &mut dyn FnMut(&mut dyn Thing) -> bool) {
        let mut knot = Knot { core, used: false };
        // (Commands may have given it another place: it hangs in the block that is in.)
        let at = knot.cell();
        knot.core.pos = knot_spot(at);
        if set(&mut knot) {
            self.at.insert(knot.cell(), knot);
        }
    }

    pub(super) fn join_packets(&self, out: &mut Vec<u8>) {
        self.at.values().for_each(|knot| knot.show(out));
    }
}

fn knot_spot((x, y, z): Pos) -> V3 {
    (f64::from(x) + 0.5, f64::from(y) + 0.375, f64::from(z) + 0.5)
}

const KNOT_SIZE: (f64, f64) = (0.375, 0.5);

pub(super) fn size_of(m: &Mob) -> (f64, f64) {
    let attr = m.kind.attr();
    let grown = if m.baby > 0 { 0.5 } else { 1.0 };
    (attr.width * grown, attr.height * grown)
}

fn apart(a: V3, a_height: f64, b: V3, b_height: f64) -> f64 {
    ((a.0 - b.0).powi(2) + (a.1 + a_height / 2.0 - b.1 - b_height / 2.0).powi(2) + (a.2 - b.2).powi(2)).sqrt()
}

/// Something on a lead, as the pull of it goes.
struct Towed {
    pos: V3,
    size: (f64, f64),
    yaw: f32,
    slack: (f64, f64),
    four: bool,
    moved: V3,
}

fn slack(m: &Mob) -> (f64, f64) {
    if matches!(m.kind, Kind::Ghast | Kind::HappyGhast) { GHAST_SLACK } else { SLACK }
}

/// Whether a lead goes on it (`canBeLeashed`): no monster, villager, fish, bat, panda or turtle.
fn takes_lead(m: &Mob) -> bool {
    match m.kind {
        Kind::Villager | Kind::WanderingTrader | Kind::Bat | Kind::Panda | Kind::Turtle | Kind::Tadpole => false,
        Kind::Hoglin | Kind::Zoglin | Kind::Squid | Kind::GlowSquid | Kind::Dolphin | Kind::Axolotl | Kind::ZombieHorse | Kind::CamelHusk => true,
        Kind::Wolf | Kind::Nautilus | Kind::ZombieNautilus => m.angry == 0 && m.prey.is_none(),
        Kind::SulfurCube => m.gear.iter().any(|g| g.0 == 6),
        kind => !matches!(kind.category(), Category::Monster | Category::Fish),
    }
}

/// Whether four leads hold it under a happy ghast (`supportQuadLeash`).
fn held_by_four(kind: Kind) -> bool {
    matches!(kind, Kind::Horse | Kind::Donkey | Kind::Mule | Kind::SkeletonHorse | Kind::ZombieHorse | Kind::Camel | Kind::CamelHusk | Kind::Sniffer)
}

/// Whether it can be tied to something there.
fn reaches(m: &Mob, holder: V3, height: f64) -> bool {
    takes_lead(m) && apart(m.pos, size_of(m).1, holder, height) <= slack(m).1
}

fn hears(shared: &Shared, name: &str, at: V3) {
    crate::sounds::play(shared, name, sound_source::NEUTRAL, at, 1.0, 1.0);
}

fn put_on(shared: &Shared, m: &mut Mob, to: End, holder: i32) {
    m.view.lead = Some(Lead { to, spin: 0.0, waited: None });
    shared.players.broadcast(frame(&SetEntityLink { entity: m.id, holder: Some(holder) }));
}

/// Takes the lead off a creature, and drops it if told.
fn take_off(shared: &Shared, m: &mut Mob, drops: bool) {
    if m.view.lead.take().is_none() {
        return;
    }
    m.view.tow = None;
    shared.players.broadcast(frame(&SetEntityLink { entity: m.id, holder: None }));
    if let Some(item) = crate::drops::item_named("lead").filter(|_| drops) {
        shared.drops.spawn(&shared.players, shared.next_entity_id(), m.pos, crate::drops::stack_of(item, 1));
    }
}

fn turned(p: V3, yaw: f64) -> V3 {
    let (sin, cos) = yaw.to_radians().sin_cos();
    (p.0 * cos - p.2 * sin, p.1, p.2 * cos + p.0 * sin)
}

/// The pull of a taut lead on a creature: what it adds to its speed and its turning
/// (`checkElasticInteractions`). None where it hangs slack.
fn pull(m: &Towed, holder: &Holder) -> Option<(V3, f64)> {
    const ONE: ([V3; 1], [V3; 1]) = ([(0.0, 0.5, 0.5)], [(0.0, 0.5, 0.0)]);
    const FOUR: [V3; 4] = [(-0.5, 0.5, 0.5), (-0.5, 0.5, -0.5), (0.5, 0.5, -0.5), (0.5, 0.5, 0.5)];
    let four = holder.four && m.four;
    let (on_it, on_holder): (&[V3], &[V3]) = if four { (&FOUR, &FOUR) } else { (&ONE.0, &ONE.1) };
    let ((width, height), moved) = (m.size, m.moved);
    let (mut force, mut turn, mut taut) = ((0.0, 0.0, 0.0), 0.0, false);
    for (a, b) in on_it.iter().zip(on_holder) {
        let lever = turned((a.0 * width, a.1 * height, a.2 * width), f64::from(m.yaw));
        let hand = turned((b.0 * holder.size.0, b.1 * holder.size.1, b.2 * holder.size.0), f64::from(holder.yaw));
        let d = (holder.pos.0 + hand.0 - m.pos.0 - lever.0, holder.pos.1 + hand.1 - m.pos.1 - lever.1, holder.pos.2 + hand.2 - m.pos.2 - lever.2);
        let far = (d.0 * d.0 + d.1 * d.1 + d.2 * d.2).sqrt();
        let past = far - m.slack.0;
        if past < 0.0 {
            continue;
        }
        taut = true;
        let k = past / far.max(1.0e-9);
        let mut f = (d.0 * k, d.1 * k, d.2 * k);
        turn += lever.2 * f.0 - lever.0 * f.2;
        // It gives where the creature is coming along by itself.
        if moved.0 * f.0 + moved.1 * f.1 + moved.2 * f.2 >= 0.0 {
            f = (f.0 * 0.3, f.1 * 0.3, f.2 * 0.3);
        }
        force = (force.0 + f.0, force.1 + f.1, force.2 + f.2);
    }
    let share = if four { 0.25 } else { 1.0 };
    taut.then(|| {
        let along = |f: f64, stretch: f64, theirs: f64, its: f64| f * share * stretch + (theirs - its) * 0.11;
        ((along(force.0, 0.8, holder.moved.0, moved.0), along(force.1, 0.2, holder.moved.1, moved.1), along(force.2, 0.8, holder.moved.2, moved.2)), turn * share * 10.0)
    })
}

/// Once a tick, before the creatures have their turns: leads pull, lead, and break.
pub(super) fn tick(shared: &Shared, list: &mut [Mob], knots: &mut Knots, ticks: i64) {
    let boats = shared.vehicles.list().iter().any(|v| v.lead.is_some());
    if knots.at.is_empty() && !boats && !list.iter().any(|m| m.view.lead.is_some()) {
        knots.players.clear();
        return;
    }
    // A knot whose fence is gone comes undone.
    if ticks % 20 == 0 {
        let blocks = shared.world.blocks();
        let undone: Vec<Pos> = knots.at.keys().copied().filter(|p| shared.world.block_at_resident(p.0, p.1, p.2).is_some_and(|s| !blocks.name_of(s).ends_with("_fence"))).collect();
        for pos in undone {
            untie(shared, list, knots, pos);
        }
    }
    let mut held: HashMap<End, Option<Holder>> = list.iter().filter_map(|m| m.view.lead.as_ref()).map(|l| (l.to, None)).collect();
    if boats {
        held.extend(shared.vehicles.list().iter().filter_map(|v| v.lead.as_ref()).map(|l| (l.to, None)));
    }
    for v in shared.vehicles.list().iter().filter(|v| v.is_boat()) {
        if let Some(h) = held.get_mut(&End::Being(v.uuid)) {
            *h = Some(Holder { id: v.id, pos: v.pos, size: BOAT, yaw: v.rot.0, moved: v.vel, four: false });
        }
    }
    let moved = |m: &Mob| if m.view.started && !m.marks.has(NO_AI) { (m.pos.0 - m.view.last.0, m.pos.1 - m.view.last.1, m.pos.2 - m.view.last.2) } else { (0.0, 0.0, 0.0) };
    for m in list.iter().filter(|m| m.dead == 0) {
        if let Some(h) = held.get_mut(&End::Being(m.uuid)) {
            *h = Some(Holder { id: m.id, pos: m.pos, size: size_of(m), yaw: m.yaw, moved: moved(m), four: m.kind == Kind::HappyGhast });
        }
    }
    let mut players = HashMap::new();
    for (id, pos) in shared.players.targets_all() {
        if let Some(h) = held.get_mut(&End::Being(id)) {
            let was = knots.players.get(&id).copied().unwrap_or(pos);
            players.insert(id, pos);
            *h = shared.players.entity_id_of(id).map(|entity| Holder { id: entity, pos, size: (0.6, 1.8), yaw: 0.0, moved: (pos.0 - was.0, pos.1 - was.1, pos.2 - was.2), four: false });
        }
    }
    knots.players = players;
    let drops = shared.rules.on(crate::gamerules::rule::ENTITY_DROPS);
    let mut used = std::collections::HashSet::new();
    for m in list.iter_mut() {
        let Some(lead) = m.view.lead.clone() else { continue };
        let holder = match lead.to {
            End::Fence(pos) => Some(Holder { id: knots.tie(shared, pos), pos: knot_spot(pos), size: KNOT_SIZE, yaw: 0.0, moved: (0.0, 0.0, 0.0), four: false }),
            to => held.get(&to).copied().flatten(),
        };
        let Some(holder) = holder else {
            match lead.waited {
                Some(n) if n < WAITS => m.view.lead = Some(Lead { waited: Some(n + 1), ..lead }),
                _ => take_off(shared, m, drops || lead.waited.is_some()),
            }
            continue;
        };
        if m.dead > 0 || m.mount.is_some() {
            take_off(shared, m, drops);
            continue;
        }
        if lead.waited.is_some() {
            put_on(shared, m, lead.to, holder.id);
        }
        let far = apart(m.pos, size_of(m).1, holder.pos, holder.size.1);
        let (taut, breaks) = slack(m);
        if far > breaks {
            hears(shared, "item.lead.break", holder.pos);
            take_off(shared, m, true);
            continue;
        }
        if let End::Fence(pos) = lead.to {
            used.insert(pos);
        }
        let its = moved(m);
        let mut spin = lead.spin;
        let pulled = (far > taut - holder.size.0 - size_of(m).0).then(|| pull(&Towed { pos: m.pos, size: size_of(m), yaw: m.yaw, slack: slack(m), four: held_by_four(m.kind), moved: its }, &holder)).flatten();
        m.view.tow = None;
        if let Some((force, turn)) = pulled {
            m.vel = (m.vel.0 + force.0, m.vel.1 + force.1, m.vel.2 + force.2);
            if m.vel.1 > 0.0 {
                m.on_ground = false;
            }
            camel::pulled(shared, m);
            // Hanging from it is not falling.
            if m.vel.1 > -0.5 && m.fall > 1.0 {
                m.fall = 1.0;
            }
            spin += turn;
        } else if m.panic == 0 && m.rider.is_none() && !matches!(m.kind, Kind::Allay | Kind::HappyGhast) {
            // It comes along, up to two blocks from whoever leads it.
            let d = (holder.pos.0 - m.pos.0, holder.pos.1 - m.pos.1, holder.pos.2 - m.pos.2);
            let far = (d.0 * d.0 + d.1 * d.1 + d.2 * d.2).sqrt();
            let k = (far - 2.0).max(0.0) / far.max(1.0e-9);
            m.view.tow = Some((m.pos.0 + d.0 * k, m.pos.1 + d.1 * k, m.pos.2 + d.2 * k));
        }
        m.yaw -= spin as f32;
        spin *= if m.on_ground { 0.546 } else if m.view.wet { 0.8 } else { 0.91 };
        if let Some(lead) = &mut m.view.lead {
            lead.spin = if spin.abs() < 1.0e-3 { 0.0 } else { spin };
        }
    }
    if boats {
        for v in shared.vehicles.list().iter_mut() {
            tow(shared, v, &held, knots, &mut used, drops);
        }
    }
    let loose: Vec<i32> = knots.at.iter().filter(|(p, k)| k.used && !used.contains(p)).map(|(_, k)| k.id).collect();
    if !loose.is_empty() {
        knots.at.retain(|p, k| !k.used || used.contains(p));
        shared.players.broadcast(frame(&RemoveEntities { entity_ids: loose }));
    }
}

/// How big a boat is.
const BOAT: (f64, f64) = (1.375, 0.5625);

/// A boat on a lead is pulled along, or breaks loose.
fn tow(shared: &Shared, v: &mut Vehicle, held: &HashMap<End, Option<Holder>>, knots: &mut Knots, used: &mut std::collections::HashSet<Pos>, drops: bool) {
    let Some(lead) = v.lead.clone() else { return };
    let holder = match lead.to {
        End::Fence(pos) => Some(Holder { id: knots.tie(shared, pos), pos: knot_spot(pos), size: KNOT_SIZE, yaw: 0.0, moved: (0.0, 0.0, 0.0), four: false }),
        to => held.get(&to).copied().flatten(),
    };
    let Some(holder) = holder else {
        match lead.waited {
            Some(n) if n < WAITS => v.lead = Some(Lead { waited: Some(n + 1), ..lead }),
            _ => let_go(shared, v, drops || lead.waited.is_some()),
        }
        return;
    };
    if v.held_by != Some(holder.id) {
        moor(shared, v, lead.to, holder.id);
    }
    let far = apart(v.pos, BOAT.1, holder.pos, holder.size.1);
    if far > SLACK.1 {
        hears(shared, "item.lead.break", holder.pos);
        let_go(shared, v, true);
        return;
    }
    if let End::Fence(pos) = lead.to {
        used.insert(pos);
    }
    if v.steered() || !v.awake(shared) {
        return;
    }
    let mut spin = lead.spin;
    let towed = Towed { pos: v.pos, size: BOAT, yaw: v.rot.0, slack: SLACK, four: true, moved: v.vel };
    if let Some((force, turn)) = (far > SLACK.0 - holder.size.0 - BOAT.0).then(|| pull(&towed, &holder)).flatten() {
        v.vel = (v.vel.0 + force.0, v.vel.1 + force.1, v.vel.2 + force.2);
        v.stir();
        spin += turn;
    }
    if spin.abs() > 0.01 {
        v.rot.0 = crate::script::wrap(v.rot.0 - spin as f32);
        v.turned();
        v.stir();
    }
    spin *= if v.on_ground { 0.546 } else { 0.8 };
    if let Some(lead) = &mut v.lead {
        lead.spin = if spin.abs() < 1.0e-3 { 0.0 } else { spin };
    }
}

fn moor(shared: &Shared, v: &mut Vehicle, to: End, holder: i32) {
    v.lead = Some(Lead { to, spin: 0.0, waited: None });
    v.held_by = Some(holder);
    shared.players.broadcast(frame(&SetEntityLink { entity: v.id, holder: Some(holder) }));
}

fn let_go(shared: &Shared, v: &mut Vehicle, drops: bool) {
    if v.lead.take().is_none() {
        return;
    }
    v.held_by = None;
    shared.players.broadcast(frame(&SetEntityLink { entity: v.id, holder: None }));
    if let Some(item) = crate::drops::item_named("lead").filter(|_| drops) {
        shared.drops.spawn(&shared.players, shared.next_entity_id(), v.pos, crate::drops::stack_of(item, 1));
    }
}

/// Boats tied to one end are tied to another, those within reach of it. Whether any was.
fn moor_all(shared: &Shared, from: End, (to, id): (End, i32), spot: V3, height: f64) -> bool {
    let mut any = false;
    for v in shared.vehicles.list().iter_mut().filter(|v| v.id != id && v.lead.as_ref().is_some_and(|l| l.to == from) && apart(v.pos, BOAT.1, spot, height) <= SLACK.1) {
        moor(shared, v, to, id);
        any = true;
    }
    any
}

/// A knot comes off its fence, and all that is tied to it is free.
fn untie(shared: &Shared, list: &mut [Mob], knots: &mut Knots, pos: Pos) {
    let Some(Knot { core: Core { id, .. }, .. }) = knots.at.remove(&pos) else { return };
    hears(shared, "item.lead.untied", knot_spot(pos));
    let drops = shared.rules.on(crate::gamerules::rule::ENTITY_DROPS);
    for m in list.iter_mut().filter(|m| m.view.lead.as_ref().is_some_and(|l| l.to == End::Fence(pos))) {
        take_off(shared, m, drops);
    }
    for v in shared.vehicles.list().iter_mut().filter(|v| v.lead.as_ref().is_some_and(|l| l.to == End::Fence(pos))) {
        let_go(shared, v, drops);
    }
    shared.players.broadcast(frame(&RemoveEntities { entity_ids: vec![id] }));
}

/// Where a creature on a lead walks this tick, whatever else it had in mind.
pub(super) fn follow(m: &mut Mob) {
    let Some(to) = m.view.tow.take() else { return };
    if (to.0 - m.pos.0).hypot(to.2 - m.pos.2) < 0.3 {
        m.target = None;
        m.path.clear();
        m.hunting = false;
        m.wait = 2;
        return;
    }
    m.target = Some((to.0, to.2));
    m.high = to.1;
    m.hunting = true;
    m.view.speed_mod = Some(if matches!(m.kind, Kind::Llama | Kind::TraderLlama) { 2.0 } else { 1.0 });
}

/// Ties one creature to another, as a trader's llamas come.
pub(super) fn tie_together(shared: &Shared, m: &mut Mob, to: &Mob) {
    put_on(shared, m, End::Being(to.uuid), to.id);
}

/// The packets that show who is on whose lead, for a player arriving.
pub(super) fn links(state: &State, players: &crate::players::Players, boats: &[(i32, Uuid)], out: &mut Vec<u8>) -> Result<(), titan_protocol::ProtocolError> {
    for m in state.list.iter().filter(|m| m.dead == 0) {
        if let Some(holder) = holder_id(state, players, boats, m) {
            titan_protocol::encode_typed(out, &SetEntityLink { entity: m.id, holder: Some(holder) })?;
        }
    }
    Ok(())
}

fn holder_id(state: &State, players: &crate::players::Players, boats: &[(i32, Uuid)], m: &Mob) -> Option<i32> {
    match m.view.lead.as_ref()?.to {
        End::Fence(pos) => state.knots.at.get(&pos).map(|k| k.id),
        End::Being(id) => state.list.iter().find(|o| o.uuid == id && o.dead == 0).map(|o| o.id).or_else(|| players.entity_id_of(id)).or_else(|| boats.iter().find(|b| b.1 == id).map(|b| b.0)),
    }
}

impl Mobs {
    /// A dispenser's shears cut the leads of whatever is in front of it.
    pub fn cut_leads(&self, shared: &Shared, at: Pos) -> bool {
        let mut state = self.state();
        let inside = |p: V3, half: f64, tall: f64| p.0 + half > f64::from(at.0) && p.0 - half < f64::from(at.0) + 1.0 && p.2 + half > f64::from(at.2) && p.2 - half < f64::from(at.2) + 1.0 && p.1 + tall > f64::from(at.1) && p.1 < f64::from(at.1) + 1.0;
        let held: Vec<(End, V3)> = state.list.iter().filter(|m| m.dead == 0 && inside(m.pos, m.kind.attr().width / 2.0, m.kind.attr().height)).map(|m| (End::Being(m.uuid), m.pos)).collect();
        let mut cut = None;
        for m in state.list.iter_mut().filter(|m| m.dead == 0) {
            let of = held.iter().any(|h| h.0 == End::Being(m.uuid) || on_lead_of(m, h.0));
            if of && m.view.lead.is_some() {
                take_off(shared, m, true);
                cut = Some(m.pos);
            }
        }
        if let Some(pos) = cut {
            shears(shared, pos);
        }
        cut.is_some()
    }

    /// Who or what holds a creature's lead, by entity id.
    pub fn leasher(&self, shared: &Shared, id: i32) -> Option<i32> {
        let state = self.state();
        let Some(m) = state.list.iter().find(|m| m.id == id) else {
            return shared.vehicles.list().iter().find(|v| v.id == id).and_then(|v| v.held_by);
        };
        holder_id(&state, &shared.players, &shared.vehicles.boats(), m)
    }

    /// A player who may be holding leads clicks a fence: what they lead is tied to it
    /// (`LeadItem.bindPlayerMobs`). Whether anything was.
    pub fn tie_to_fence(&self, shared: &Shared, who: Uuid, pos: Pos) -> bool {
        let mut state = self.state();
        let State { list, knots, .. } = &mut *state;
        let spot = knot_spot(pos);
        let mut any = false;
        for m in list.iter_mut().filter(|m| m.dead == 0 && on_lead_of(m, End::Being(who)) && reaches(m, spot, KNOT_SIZE.1)) {
            let knot = knots.tie(shared, pos);
            put_on(shared, m, End::Fence(pos), knot);
            any = true;
        }
        if shared.vehicles.list().iter().any(|v| v.lead.as_ref().is_some_and(|l| l.to == End::Being(who))) {
            let knot = knots.tie(shared, pos);
            any |= moor_all(shared, End::Being(who), (End::Fence(pos), knot), spot, KNOT_SIZE.1);
        }
        if any {
            hears(shared, "item.lead.tied", spot);
            crate::vibrations::emit(shared, "block_attach", spot, crate::vibrations::Who::Player(who));
        }
        any
    }

    /// A player hits a knot: it comes undone. Whether there was one.
    pub fn cut_knot(&self, shared: &Shared, id: i32) -> bool {
        let mut state = self.state();
        let State { list, knots, .. } = &mut *state;
        let Some(pos) = knots.at.iter().find(|(_, k)| k.id == id).map(|(p, _)| *p) else { return false };
        untie(shared, list, knots, pos);
        true
    }

    /// A player clicks a creature or a knot with something: whatever leads have to do with it
    /// comes before all else it could do (`Entity.interact`). None where they have nothing to.
    pub fn use_lead(&self, shared: &Shared, (who, entity, at): (Uuid, i32, V3), (creative, sneaking): (bool, bool), held: Option<&str>, target: i32) -> Option<Used> {
        let mut state = self.state();
        let State { list, knots, .. } = &mut *state;
        let me = End::Being(who);
        if let Some(pos) = knots.at.iter().find(|(_, k)| k.id == target).map(|(p, _)| *p) {
            let (spot, there) = (knot_spot(pos), End::Fence(pos));
            if held == Some("shears") && !sneaking {
                shears(shared, spot);
                untie(shared, list, knots, pos);
                return Some(Used::Shears);
            }
            let mut any = false;
            for m in list.iter_mut().filter(|m| m.dead == 0 && on_lead_of(m, me) && reaches(m, spot, KNOT_SIZE.1)) {
                put_on(shared, m, there, target);
                any = true;
            }
            any |= moor_all(shared, me, (there, target), spot, KNOT_SIZE.1);
            // With nothing to tie, they take what is tied there.
            if !any && !sneaking {
                for m in list.iter_mut().filter(|m| m.dead == 0 && on_lead_of(m, there) && reaches(m, at, 1.8)) {
                    put_on(shared, m, me, entity);
                    any = true;
                }
                any |= moor_all(shared, there, (me, entity), at, 1.8);
            }
            if any {
                hears(shared, "item.lead.tied", spot);
                crate::vibrations::emit(shared, "entity_action", spot, crate::vibrations::Who::Player(who));
            }
            return Some(Used::Done);
        }
        let Some(i) = list.iter().position(|m| m.id == target && m.dead == 0) else {
            return use_on_boat(shared, list, (who, entity, at), (creative, sneaking), held, target);
        };
        let (uuid, pos, height) = (list[i].uuid, list[i].pos, size_of(&list[i]).1);
        let this = End::Being(uuid);
        // Sneaking, whatever they lead is tied to this one instead.
        if sneaking && takes_lead(&list[i]) && list[i].baby == 0 {
            let mut any = false;
            for m in list.iter_mut().filter(|m| m.dead == 0 && m.id != target && on_lead_of(m, me) && reaches(m, pos, height)) {
                put_on(shared, m, this, target);
                any = true;
            }
            any |= moor_all(shared, me, (this, target), pos, height);
            if any {
                hears(shared, "item.lead.tied", pos);
                return Some(Used::Done);
            }
        }
        if held == Some("shears") {
            let mut any = false;
            for m in list.iter_mut().filter(|m| m.view.lead.is_some() && (m.id == target || on_lead_of(m, this))) {
                take_off(shared, m, true);
                any = true;
            }
            for v in shared.vehicles.list().iter_mut().filter(|v| v.lead.as_ref().is_some_and(|l| l.to == this)) {
                let_go(shared, v, true);
                any = true;
            }
            if any {
                shears(shared, pos);
                return Some(Used::Shears);
            }
        }
        let m = &mut list[i];
        if on_lead_of(m, me) {
            take_off(shared, m, !creative);
            hears(shared, "item.lead.untied", pos);
            return Some(Used::Done);
        }
        let led = m.view.lead.as_ref().is_some_and(|l| matches!(l.to, End::Being(id) if shared.players.entity_id_of(id).is_some()));
        let kind = m.kind;
        if held == Some("lead") && !led && reaches(m, at, 1.8) {
            take_off(shared, m, true);
            put_on(shared, m, me, entity);
            shared.mobs.did(super::Deed { who, trigger: "player_interacted_with_entity", creature: Some(kind.name()), variety: super::variety_name(m), item: Some("lead"), baby: m.baby != 0, passenger: None });
            hears(shared, "item.lead.tied", pos);
            // A led llama gathers the unled ones near it into a caravan,
            // each tied to the one ahead of it.
            if kind == Kind::Llama || kind == Kind::TraderLlama {
                let mut tail = (this, target, pos);
                while let Some((i, uuid, id, pos)) = list.iter().enumerate().find(|(_, o)| o.dead == 0 && o.id != target && (o.kind == Kind::Llama || o.kind == Kind::TraderLlama) && o.view.lead.is_none() && (o.pos.0 - tail.2.0).powi(2) + (o.pos.2 - tail.2.2).powi(2) < 100.0).map(|(i, o)| (i, o.uuid, o.id, o.pos)) {
                    put_on(shared, &mut list[i], tail.0, tail.1);
                    tail = (End::Being(uuid), id, pos);
                }
            }
            return Some(Used::Lead);
        }
        None
    }
}

/// The same where a boat is clicked.
fn use_on_boat(shared: &Shared, list: &mut [Mob], (who, entity, at): (Uuid, i32, V3), (creative, sneaking): (bool, bool), held: Option<&str>, target: i32) -> Option<Used> {
    let me = End::Being(who);
    let (uuid, pos, led) = shared.vehicles.list().iter().find(|v| v.id == target && v.is_boat()).map(|v| (v.uuid, v.pos, v.lead.as_ref().map(|l| l.to)))?;
    let this = End::Being(uuid);
    if sneaking {
        let mut any = moor_all(shared, me, (this, target), pos, BOAT.1);
        for m in list.iter_mut().filter(|m| m.dead == 0 && on_lead_of(m, me) && reaches(m, pos, BOAT.1)) {
            put_on(shared, m, this, target);
            any = true;
        }
        if any {
            hears(shared, "item.lead.tied", pos);
            return Some(Used::Done);
        }
    }
    if held == Some("shears") {
        let mut any = false;
        for m in list.iter_mut().filter(|m| on_lead_of(m, this)) {
            take_off(shared, m, true);
            any = true;
        }
        for v in shared.vehicles.list().iter_mut().filter(|v| v.lead.as_ref().is_some_and(|l| v.id == target || l.to == this)) {
            let_go(shared, v, true);
            any = true;
        }
        if any {
            shears(shared, pos);
            return Some(Used::Shears);
        }
    }
    let mut boats = shared.vehicles.list();
    let v = boats.iter_mut().find(|v| v.id == target)?;
    if led == Some(me) {
        let_go(shared, v, !creative);
        hears(shared, "item.lead.untied", pos);
        return Some(Used::Done);
    }
    let by_player = matches!(led, Some(End::Being(id)) if shared.players.entity_id_of(id).is_some());
    if held == Some("lead") && !by_player && apart(pos, BOAT.1, at, 1.8) <= SLACK.1 {
        let_go(shared, v, true);
        moor(shared, v, me, entity);
        hears(shared, "item.lead.tied", pos);
        return Some(Used::Lead);
    }
    None
}

fn shears(shared: &Shared, at: V3) {
    crate::sounds::play(shared, "item.shears.snip", sound_source::PLAYERS, at, 1.0, 1.0);
}

fn on_lead_of(m: &Mob, end: End) -> bool {
    m.view.lead.as_ref().is_some_and(|l| l.to == end)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn flat() -> std::sync::Arc<Shared> {
        let config = crate::config::Config { world_dir: std::path::PathBuf::new(), world_type: "flat".into(), ..Default::default() };
        let shared = std::sync::Arc::new(Shared::new(config, crate::state::PlayTiming::default()).unwrap());
        for (x, z) in [(-1, -1), (-1, 0), (0, -1), (0, 0), (1, 0), (1, -1)] {
            let _ = shared.world.block_at(x * 16, -60, z * 16);
        }
        shared
    }

    fn run(shared: &Shared, ticks: i64) {
        for t in 0..ticks {
            let State { list, knots, rng, .. } = &mut *shared.mobs.state();
            tick(shared, list, knots, t);
            for m in list.iter_mut() {
                follow(m);
                step(shared, m, rng);
                sync(shared, m);
            }
        }
    }

    fn add(shared: &Shared, name: &str, at: V3) -> i32 {
        let id = shared.next_entity_id();
        assert!(shared.mobs.summon_as(shared, name, at, id));
        id
    }

    fn at(shared: &Shared, id: i32) -> V3 {
        shared.mobs.position_of(id).unwrap()
    }

    fn tie(shared: &Shared, id: i32, fence: Pos) {
        shared.edit_block(fence, shared.world.blocks().parse_state("oak_fence").unwrap()).unwrap();
        shared.mobs.with(id, |m| m.view.lead = Some(Lead::kept(End::Fence(fence))));
    }

    #[test]
    fn a_tied_cow_comes_to_its_fence_and_stays() {
        let shared = flat();
        let cow = add(&shared, "cow", (8.5, -60.0, 0.5));
        tie(&shared, cow, (0, -60, 0));
        run(&shared, 300);
        let p = at(&shared, cow);
        assert!((p.0 - 0.5).hypot(p.2 - 0.5) < 4.0, "{p:?}");
        assert!(shared.mobs.leasher(&shared, cow).is_some());
        assert_eq!(shared.mobs.state().knots.at.len(), 1);
        // Its fence broken, the lead is off.
        shared.edit_block((0, -60, 0), 0).unwrap();
        run(&shared, 30);
        assert!(shared.mobs.leasher(&shared, cow).is_none());
        assert!(shared.mobs.state().knots.at.is_empty());
    }

    #[test]
    fn a_player_leads_ties_takes_and_lets_go() {
        let shared = flat();
        let me = Uuid::from_u128(77);
        let slot = shared.players.reserve(me, "Ann", 99).unwrap();
        let _ = slot.announce();
        slot.apply_move(&titan_protocol::packets::play::PlayerMove { position: Some((0.5, -60.0, 0.5)), rotation: None, on_ground: true });
        let who = (me, slot.entity_id(), (0.5, -60.0, 0.5));
        let cow = add(&shared, "cow", (4.5, -60.0, 0.5));
        let pig = add(&shared, "pig", (3.5, -60.0, 2.5));
        let click = |sneaking, held, id| shared.mobs.use_lead(&shared, who, (false, sneaking), held, id);
        assert_eq!(click(false, None, cow), None, "nothing to do with a lead");
        assert_eq!(click(false, Some("lead"), cow), Some(Used::Lead));
        assert_eq!(shared.mobs.leasher(&shared, cow), Some(slot.entity_id()));
        // Onto a fence, off it again, and onto the pig.
        assert!(shared.mobs.tie_to_fence(&shared, me, (0, -60, 3)));
        let knot = shared.mobs.leasher(&shared, cow).unwrap();
        assert!(!shared.mobs.tie_to_fence(&shared, me, (0, -60, 3)), "none left to tie");
        assert_eq!(click(false, None, knot), Some(Used::Done));
        assert_eq!(shared.mobs.leasher(&shared, cow), Some(slot.entity_id()));
        assert_eq!(click(true, None, pig), Some(Used::Done));
        assert_eq!(shared.mobs.leasher(&shared, cow), Some(pig));
        assert_eq!(click(false, Some("shears"), pig), Some(Used::Shears));
        assert_eq!(shared.mobs.leasher(&shared, cow), None);
        // A click lets go, and the lead lies there.
        assert_eq!(click(false, Some("lead"), pig), Some(Used::Lead));
        assert_eq!(click(false, None, pig), Some(Used::Done));
        assert_eq!(shared.mobs.leasher(&shared, pig), None);
    }

    #[test]
    fn a_boat_is_led_tied_up_and_cut_loose() {
        let shared = flat();
        let me = Uuid::from_u128(77);
        let slot = shared.players.reserve(me, "Ann", 99).unwrap();
        let _ = slot.announce();
        let stand = |x: f64| slot.apply_move(&titan_protocol::packets::play::PlayerMove { position: Some((x, -60.0, 0.5)), rotation: None, on_ground: true });
        stand(0.5);
        let who = |x: f64| (me, slot.entity_id(), (x, -60.0, 0.5));
        assert!(shared.vehicles.launch(&shared, "oak_boat", None, (4.5, -60.0, 0.5), 0.0));
        let boat = shared.vehicles.list()[0].id;
        let click = |x: f64, sneaking, held, id| shared.mobs.use_lead(&shared, who(x), (false, sneaking), held, id);
        assert_eq!(click(0.5, false, Some("lead"), boat), Some(Used::Lead));
        assert_eq!(shared.mobs.leasher(&shared, boat), Some(slot.entity_id()));
        // It is dragged along.
        stand(-6.0);
        for _ in 0..60 {
            run(&shared, 1);
            shared.vehicles.tick(&shared);
        }
        let at = shared.vehicles.list()[0].pos;
        assert!(at.0 < 1.5, "{at:?}");
        // Onto a fence, a cow onto it, and all cut loose.
        shared.edit_block((0, -60, 3), shared.world.blocks().parse_state("oak_fence").unwrap()).unwrap();
        assert!(shared.mobs.tie_to_fence(&shared, me, (0, -60, 3)));
        run(&shared, 1);
        assert_eq!(shared.mobs.state().knots.at.len(), 1);
        let cow = add(&shared, "cow", (at.0, -60.0, 3.5));
        assert_eq!(click(at.0, false, Some("lead"), cow), Some(Used::Lead));
        assert_eq!(click(at.0, true, None, boat), Some(Used::Done));
        assert_eq!(shared.mobs.leasher(&shared, cow), Some(boat));
        assert_eq!(click(at.0, false, Some("shears"), boat), Some(Used::Shears));
        assert_eq!((shared.mobs.leasher(&shared, cow), shared.mobs.leasher(&shared, boat)), (None, None));
    }

    #[test]
    fn a_lead_breaks_when_too_long() {
        let shared = flat();
        let pig = add(&shared, "pig", (14.5, -60.0, 0.5));
        tie(&shared, pig, (0, -60, 0));
        run(&shared, 2);
        assert!(shared.mobs.leasher(&shared, pig).is_none());
    }

    #[test]
    fn one_whose_leader_never_comes_is_let_go() {
        let shared = flat();
        let pig = add(&shared, "pig", (1.5, -60.0, 0.5));
        shared.mobs.with(pig, |m| m.view.lead = Some(Lead::kept(End::Being(Uuid::from_u128(7)))));
        run(&shared, 50);
        assert!(shared.mobs.with(pig, |m| m.view.lead.is_some()).unwrap());
        run(&shared, 60);
        assert!(shared.mobs.with(pig, |m| m.view.lead.is_none()).unwrap());
    }

    #[test]
    fn who_takes_a_lead() {
        let shared = flat();
        for (name, takes) in [("cow", true), ("wolf", true), ("iron_golem", true), ("hoglin", true), ("villager", false), ("zombie", false), ("cod", false), ("squid", true), ("bat", false), ("panda", false), ("creeper", false), ("allay", true), ("enderman", false), ("happy_ghast", true), ("strider", true), ("bee", true)] {
            let id = add(&shared, name, (1.5, -60.0, 1.5));
            assert_eq!(shared.mobs.with(id, |m| takes_lead(m)), Some(takes), "{name}");
        }
    }

    #[test]
    fn ends_are_written_and_read_back() {
        for end in [End::Fence((3, -60, -9)), End::Being(Uuid::from_u128(0x1234_5678_9abc_def0_1122_3344_5566_7788))] {
            assert_eq!(End::from_text(&end.to_text()), Some(end));
            assert_eq!(End::from_game(&end.to_game()), Some(end));
        }
        assert_eq!(End::from_text("-"), None);
    }
}
