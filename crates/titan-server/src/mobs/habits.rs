//! What creatures get up to when nothing is asked of them: cats on beds, chests and warm
//! furnaces, foxes asleep in the shade by day and after berries, a golem holding out a poppy,
//! horses rearing, a wandering trader unseen by night, skeletons running from the sun, zombies
//! stamping on turtle eggs, evokers turning blue sheep red, fish keeping in schools and
//! dolphins leaping (the game's goals of those names).

use super::copper::heard;
use super::*;

type V3 = (f64, f64, f64);
type Pos = (i32, i32, i32);
type Body = (i32, V3, Kind);

/// What such a creature has in mind.
#[derive(Default)]
pub(super) struct Habit {
    /// The block it is making for or is at, and the ticks before it looks for another (a cat
    /// looks for beds and for things to sit on apart).
    errand: Option<Errand>,
    next: u32,
    next_bed: u32,
    /// What players are shown of how it lies, sits or creeps.
    shown: u8,
    /// A cat: how long it has been on its owner's bed. A pet: whether it is on its way to its owner.
    on_bed: u8,
    heeling: bool,
    /// A fox: before it may sleep, whether it does; how often and how long yet it looks about sitting.
    nap: u16,
    sleeps: bool,
    looks: u8,
    look: u8,
    shelter: u8,
    sheltering: bool,
    /// A fox after a chicken or a rabbit: whether it stalks it, how long it has crouched, whether
    /// it is in the air, and for how long yet its head is in the snow.
    stalks: bool,
    crouch: u8,
    pounces: bool,
    planted: u8,
    /// A golem: how long yet it holds out its poppy, and to whom.
    poppy: u16,
    to: i32,
    /// A horse: the ticks since it last thought of rearing, and those it stands yet.
    restless: Option<i32>,
    reared: u8,
    /// A trader: how long yet it drinks, and whether that is milk.
    sips: u8,
    milk: bool,
    /// A vindicator that was once named Johnny.
    pub(super) johnny: bool,
    /// An evoker: the sheep it has its eye on, and when it may next.
    sheep: Option<i32>,
    next_sheep: i64,
    /// A fish: whom it follows, and how long before it looks for others.
    leader: Option<i32>,
    join: u16,
    /// A dolphin out of the water of its own accord.
    leaps: bool,
    /// A skeleton horse that is a trap: for how long it has been.
    pub(super) trap: Option<u32>,
}

/// A block a creature goes to (the game's `MoveToBlockGoal`).
struct Errand {
    at: Pos,
    /// Ticks on the way, less those spent there; and how long it stays.
    tried: i32,
    stay: i32,
    there: bool,
    /// Ticks it has been at what it came for.
    at_it: u32,
    bed: bool,
}

/// How it looks for one, and goes.
struct Way {
    /// How far across and up or down it looks, and from which height it starts.
    range: i32,
    up: i32,
    from: i32,
    /// How near the middle of the block above is near enough, how often it works out its way, how fast it goes.
    near: f64,
    again: i32,
    speed: f64,
}

fn d2(a: V3, b: V3) -> f64 {
    (a.0 - b.0).powi(2) + (a.1 - b.1).powi(2) + (a.2 - b.2).powi(2)
}

fn feet(m: &Mob) -> Pos {
    (cell(m.pos.0), cell(m.pos.1 + 0.01), cell(m.pos.2))
}

fn state(shared: &Shared, p: Pos) -> Option<u16> {
    shared.world.block_at_resident(p.0, p.1, p.2)
}

fn empty(shared: &Shared, p: Pos) -> bool {
    state(shared, p).is_some_and(|s| shared.world.blocks().is_air(s))
}

fn shows(shared: &Shared, m: &Mob, entries: Vec<DataEntry>) {
    shared.players.broadcast_near(frame(&SetEntityData { entity_id: m.id, entries }), cell(m.pos.0), cell(m.pos.2));
}

fn stays_put(m: &mut Mob) {
    m.target = None;
    m.path.clear();
    m.wait = m.wait.max(2);
}

/// Off to a spot at its own pace.
fn goes(m: &mut Mob, to: V3, speed: f64) {
    if m.view.goal != Some(to) || m.target.is_none() {
        m.repath = 0;
    }
    m.target = Some((to.0, to.2));
    m.view.goal = Some(to);
    m.view.speed_mod = Some(speed);
    m.wait = 0;
}

/// The nearest block of a kind, in the order the game looks: height by height, each from the middle out.
fn look_for(shared: &Shared, m: &Mob, way: &Way, named: impl Fn(&str) -> bool, fits: impl Fn(Pos, u16) -> bool) -> Option<Pos> {
    let here = feet(m);
    let mut heights = Vec::new();
    let mut y = way.from;
    while y <= way.up {
        heights.push(y - 1);
        y = if y > 0 { -y } else { 1 - y };
    }
    let r = way.range - 1;
    let mut best: Option<((usize, i32), Pos)> = None;
    for cx in (here.0 - r) >> 4..=(here.0 + r) >> 4 {
        for cz in (here.2 - r) >> 4..=(here.2 + r) >> 4 {
            for p in shared.world.find_in_chunk(cx, cz, &named) {
                let out = (p.0 - here.0).abs().max((p.2 - here.2).abs());
                let Some(rank) = heights.iter().position(|h| *h == p.1 - here.1).filter(|_| out <= r).map(|h| (h, out)) else { continue };
                if best.is_none_or(|b| rank < b.0) && state(shared, p).is_some_and(|s| fits(p, s)) {
                    best = Some((rank, p));
                }
            }
        }
    }
    best.map(|b| b.1)
}

fn sets_out(m: &mut Mob, at: Pos, bed: bool, rng: &mut Rng) {
    let stay = 1200 + (rng.next() % (1200 + rng.next() % 1200)) as i32;
    m.view.habit.errand = Some(Errand { at, tried: 0, stay, there: false, at_it: 0, bed });
}

/// Whether it is off to a block, which it goes right up to.
pub(super) fn on_way(m: &Mob) -> bool {
    m.view.habit.errand.is_some()
}

fn gives_up(m: &mut Mob) {
    if m.view.habit.errand.take().is_some() {
        stays_put(m);
    }
}

/// A tick of an errand: `Some(true)` once it is there, `None` when it is over.
fn on_errand(shared: &Shared, m: &mut Mob, way: &Way, fits: impl Fn(Pos, u16) -> bool) -> Option<bool> {
    let pos = m.pos;
    let e = m.view.habit.errand.as_mut()?;
    if !(-e.stay..=1200).contains(&e.tried) || !state(shared, e.at).is_some_and(|s| fits(e.at, s)) {
        gives_up(m);
        return None;
    }
    let to = (f64::from(e.at.0) + 0.5, f64::from(e.at.1) + 1.0, f64::from(e.at.2) + 0.5);
    e.there = d2((to.0, to.1 + 0.5, to.2), pos) < way.near * way.near;
    if e.there {
        e.tried -= 1;
        stays_put(m);
        return Some(true);
    }
    let set_off = e.tried % way.again == 0;
    e.tried += 1;
    if set_off {
        goes(m, to, way.speed);
        m.repath = 0;
    } else if m.target.is_some() {
        m.view.speed_mod = Some(way.speed);
    } else {
        m.wait = m.wait.max(2);
    }
    Some(false)
}

// ---- What goes on beside everything else ----

const REARS: u8 = 0x20;

fn has_rearing(kind: Kind) -> bool {
    matches!(kind, Kind::Horse | Kind::Donkey | Kind::Mule | Kind::SkeletonHorse | Kind::ZombieHorse)
}

/// A horse stands on its hind legs for a second.
pub(super) fn rears(shared: &Shared, m: &mut Mob) {
    if has_rearing(m.kind) && m.dead == 0 {
        m.view.habit.reared = 20;
        shows(shared, m, vec![DataEntry::Byte(HORSE_FLAGS, REARS | if m.tamed { HORSE_TAME } else { 0 })]);
    }
}

/// Things some do whatever else they are at. `dark` and `bright`: whether it is night, or day.
pub(super) fn beside(shared: &Shared, m: &mut Mob, (dark, bright): (bool, bool), rng: &mut Rng) {
    match m.kind {
        Kind::WanderingTrader if m.dead == 0 => sips(shared, m, dark, bright),
        Kind::Vindicator if !m.view.habit.johnny => m.view.habit.johnny = m.name.as_deref() == Some("Johnny"),
        kind if has_rearing(kind) => {
            if m.view.habit.reared > 0 {
                m.view.habit.reared -= 1;
                if m.view.habit.reared == 0 {
                    shows(shared, m, vec![DataEntry::Byte(HORSE_FLAGS, if m.tamed { HORSE_TAME } else { 0 })]);
                }
            }
            // (Ever likelier once twenty seconds have gone by, and then it does so one time in ten.)
            let restless = m.view.habit.restless.get_or_insert(-400);
            *restless += 1;
            if *restless > 0 && ((rng.next() % 1000) as i32) < *restless {
                *restless = -400;
                if rng.next() % 10 == 0 && m.rider.is_none() && m.dead == 0 {
                    rears(shared, m);
                    heard(shared, m, &format!("entity.{}.ambient", kind.name()));
                }
            }
        }
        _ => {}
    }
}

/// A wandering trader drinks a potion of invisibility at nightfall, and milk in the morning.
fn sips(shared: &Shared, m: &mut Mob, dark: bool, bright: bool) {
    use crate::effects::id::INVISIBILITY;
    let unseen = m.view.under.iter().any(|e| e.id == INVISIBILITY);
    if m.view.habit.sips == 0 {
        if !(dark && !unseen || bright && unseen) {
            return;
        }
        (m.view.habit.sips, m.view.habit.milk) = (32, unseen);
        let drink = if unseen { crate::drops::item_named("milk_bucket").map(|i| crate::menu::Stack::new(i, 1)) } else { crate::effects::potion_stack("potion", "invisibility", 1).map(|s| crate::menu::Stack::from_raw(&s)) };
        m.gear.retain(|g| g.0 != 0);
        m.gear.extend(drink.and_then(|d| Piece::of(0, d, 0.0)));
        script::show_gear(shared, m, &[0]);
        shows(shared, m, vec![DataEntry::Byte(LIVING_FLAGS, 1)]);
        return;
    }
    m.view.habit.sips -= 1;
    let left = m.view.habit.sips;
    let milk = m.view.habit.milk;
    if left > 0 {
        if left < 25 && left % 4 == 0 {
            heard(shared, m, if milk { "entity.wandering_trader.drink_milk" } else { "entity.wandering_trader.drink_potion" });
        }
        return;
    }
    if milk {
        m.view.under.clear();
    } else {
        m.view.under.retain(|e| e.id != INVISIBILITY);
        m.view.under.push(crate::effects::Effect { id: INVISIBILITY, amplifier: 0, ticks: 3600, how: 0 });
    }
    m.gear.retain(|g| g.0 != 0);
    script::show_gear(shared, m, &[0]);
    shows(shared, m, vec![DataEntry::Byte(0, flags(m)), DataEntry::Byte(LIVING_FLAGS, 0)]);
    heard(shared, m, if milk { "entity.wandering_trader.reappeared" } else { "entity.wandering_trader.disappeared" });
}

// ---- Cats, and pets at heel ----

const CAT_LIES: u8 = 21;
const CAT_RELAXES: u8 = 22;
const SITS: u8 = 1;
const LIES: u8 = 2;
const RELAXES: u8 = 4;

/// Whether a cat sits, told to or because it likes it there, or lies.
pub(super) fn rests(m: &Mob) -> bool {
    m.sitting || m.view.habit.shown & (SITS | LIES) != 0
}

fn cat_shows(shared: &Shared, m: &mut Mob, how: u8) {
    if m.view.habit.shown != how {
        m.view.habit.shown = how;
        shows(shared, m, cat_data(m));
    }
}

fn cat_data(m: &Mob) -> Vec<DataEntry> {
    let how = m.view.habit.shown;
    let tame = if m.tamed { TAMABLE_TAME } else { 0 };
    vec![DataEntry::Byte(TAMABLE_FLAGS, tame | if m.sitting || how & SITS != 0 { TAMABLE_SITTING } else { 0 }), DataEntry::Bool(CAT_LIES, how & LIES != 0), DataEntry::Bool(CAT_RELAXES, how & RELAXES != 0)]
}

/// What players joining are told of it besides the usual.
pub(super) fn data(m: &Mob) -> Vec<DataEntry> {
    match m.kind {
        Kind::Cat if m.view.habit.shown != 0 => cat_data(m),
        Kind::Fox if m.view.habit.shown != 0 => vec![DataEntry::Byte(FOX_FLAGS, m.view.habit.shown)],
        _ => Vec::new(),
    }
}

/// A pet more than ten blocks from its owner goes to them until it is two (a cat five) off.
/// Whether it is on its way.
pub(super) fn heels(m: &mut Mob, away: f64) -> bool {
    let near = if m.kind == Kind::Cat { 25.0 } else { 4.0 };
    let h = &mut m.view.habit;
    if h.heeling && away <= near {
        h.heeling = false;
        stays_put(m);
    } else if away >= 100.0 {
        h.heeling = true;
    }
    m.view.habit.heeling
}

fn is_bed(name: &str) -> bool {
    crate::script::packs::in_tag("block", "beds", name)
}

/// What a tamed cat not told to sit does of its own accord: `owner` is where its owner is, and
/// whether they are asleep. True while it is at it.
pub(super) fn cat(shared: &Shared, m: &mut Mob, owner: Option<(V3, bool)>, bodies: &[Body], rng: &mut Rng) -> bool {
    if m.sitting || !m.tamed || m.panic > 0 || m.view.lead.is_some() {
        m.view.habit.errand = None;
        m.view.habit.on_bed = 0;
        if m.view.habit.shown != 0 {
            cat_shows(shared, m, 0);
        }
        return false;
    }
    let blocks = shared.world.blocks();
    // Beside its owner in bed (`CatRelaxOnOwnerGoal`).
    if let Some((at, true)) = owner.filter(|o| d2(o.0, m.pos) <= 100.0 || m.view.habit.on_bed > 0) {
        let bed = (cell(at.0), cell(at.1), cell(at.2));
        if let Some(s) = state(shared, bed).filter(|s| is_bed(blocks.name_of(*s))) {
            let back = match blocks.property(s, "facing") {
                Some("north") => (0, 1),
                Some("south") => (0, -1),
                Some("west") => (1, 0),
                Some("east") => (-1, 0),
                _ => (0, 0),
            };
            let foot = (f64::from(bed.0 + back.0) + 0.5, f64::from(bed.1) + 0.5625, f64::from(bed.2 + back.1) + 0.5);
            let taken = |b: &Body| b.2 == Kind::Cat && b.0 != m.id && (b.1.0 - foot.0).abs() < 2.5 && (b.1.2 - foot.2).abs() < 2.5 && (b.1.1 - foot.1).abs() < 2.5 && d2(b.1, foot) < d2(m.pos, foot);
            if !bodies.iter().any(taken) {
                m.view.habit.errand = None;
                if d2(m.pos, foot) > 0.5 {
                    goes(m, foot, 1.1);
                } else {
                    stays_put(m);
                }
                if d2(m.pos, at) < 2.5 {
                    m.view.habit.on_bed = m.view.habit.on_bed.saturating_add(1);
                    cat_shows(shared, m, if m.view.habit.on_bed > 16 { LIES } else { RELAXES });
                } else {
                    cat_shows(shared, m, 0);
                }
                return true;
            }
        }
    }
    if m.view.habit.on_bed > 0 {
        m.view.habit.on_bed = 0;
        cat_shows(shared, m, 0);
        stays_put(m);
    }
    // A bed to lie on, then a chest, a lit furnace or the foot of a bed to sit on.
    let bed = Way { range: 8, up: 6, from: -2, near: 1.0, again: 40, speed: 1.1 };
    let seat = Way { range: 8, up: 1, from: 0, near: 1.0, again: 40, speed: 0.8 };
    let above = |p: Pos| (p.0, p.1 + 1, p.2);
    let lies_on = |p: Pos, s: u16| is_bed(blocks.name_of(s)) && empty(shared, above(p));
    let sits_on = |p: Pos, s: u16| {
        empty(shared, above(p))
            && match blocks.name_of(s) {
                "chest" => !crate::container::looked_into(shared, p),
                "furnace" => blocks.property(s, "lit") == Some("true"),
                name => is_bed(name) && blocks.property(s, "part") != Some("head"),
            }
    };
    // (Off to its owner first, from a seat; a bed holds it.)
    let far = owner.is_some_and(|o| d2(o.0, m.pos) >= 100.0);
    match m.view.habit.errand.as_ref().map(|e| e.bed) {
        Some(true) => {
            if let Some(there) = on_errand(shared, m, &bed, lies_on) {
                cat_shows(shared, m, if there { LIES } else { 0 });
                return true;
            }
            cat_shows(shared, m, 0);
        }
        Some(false) if !far && !m.view.habit.heeling => {
            if let Some(there) = on_errand(shared, m, &seat, sits_on) {
                cat_shows(shared, m, if there { SITS } else { 0 });
                return true;
            }
            cat_shows(shared, m, 0);
        }
        Some(false) => {
            m.view.habit.errand = None;
            cat_shows(shared, m, 0);
        }
        None => {}
    }
    let h = &mut m.view.habit;
    if h.next_bed > 0 {
        h.next_bed -= 1;
    } else {
        h.next_bed = 80;
        if let Some(at) = look_for(shared, m, &bed, is_bed, lies_on) {
            sets_out(m, at, true, rng);
            return true;
        }
    }
    if far || m.view.habit.heeling {
        return false;
    }
    if m.view.habit.next > 0 {
        m.view.habit.next -= 1;
        return false;
    }
    m.view.habit.next = 200 + (rng.next() % 200) as u32;
    let found = look_for(shared, m, &seat, |n| matches!(n, "chest" | "furnace") || is_bed(n), sits_on);
    if let Some(at) = found {
        sets_out(m, at, false, rng);
    }
    found.is_some()
}

// ---- Iron golems ----

/// Now and then by day a golem holds out a poppy to a villager, for twenty seconds
/// (`OfferFlowerGoal`). True while it does; a copper golem it was held out to, and that is
/// still near at the end, goes in `gifts`.
pub(super) fn poppy(shared: &Shared, m: &mut Mob, bright: bool, bodies: &[Body], gifts: &mut Vec<i32>, rng: &mut Rng) -> bool {
    let near = |at: V3| (at.0 - m.pos.0).abs() < 7.0 && (at.2 - m.pos.2).abs() < 7.0 && at.1 > m.pos.1 - 4.0 && at.1 < m.pos.1 + 4.7;
    let to = m.view.habit.to;
    if m.view.habit.poppy > 0 {
        let who = bodies.iter().find(|b| b.0 == to).copied();
        m.view.habit.poppy -= 1;
        if m.view.habit.poppy == 0 {
            shared.players.broadcast_near(frame(&EntityEvent { entity_id: m.id, event: 34 }), cell(m.pos.0), cell(m.pos.2));
            gifts.extend(who.filter(|w| w.2 == Kind::CopperGolem && near(w.1)).map(|w| w.0));
            return false;
        }
        stays_put(m);
        if let Some((_, at, kind)) = who {
            (m.view.gaze, m.view.gaze_player, m.view.gaze_at) = (2, false, (at.0, at.1 + kind.attr().eye, at.2));
        }
        return true;
    }
    if !bright || rng.next() % 16_000 != 0 {
        return false;
    }
    let taker = bodies.iter().filter(|b| matches!(b.2, Kind::Villager | Kind::CopperGolem) && near(b.1) && d2(b.1, m.pos) <= 36.0).min_by(|a, b| d2(a.1, m.pos).total_cmp(&d2(b.1, m.pos)));
    let Some(taker) = taker else { return false };
    (m.view.habit.poppy, m.view.habit.to) = (400, taker.0);
    shared.players.broadcast_near(frame(&EntityEvent { entity_id: m.id, event: 11 }), cell(m.pos.0), cell(m.pos.2));
    true
}

/// It is after somebody: the poppy goes away.
pub(super) fn drops_poppy(shared: &Shared, m: &mut Mob) {
    if std::mem::take(&mut m.view.habit.poppy) > 0 {
        shared.players.broadcast_near(frame(&EntityEvent { entity_id: m.id, event: 34 }), cell(m.pos.0), cell(m.pos.2));
    }
}

/// Copper golems given a poppy wear it on their antenna, if there is nothing there.
pub(super) fn wear_poppies(shared: &Shared, list: &mut [Mob], gifts: &[i32]) {
    for m in list.iter_mut().filter(|m| gifts.contains(&m.id) && m.dead == 0 && !m.gear.iter().any(|g| g.0 == SADDLE_SLOT)) {
        m.gear.extend(crate::drops::item_named("poppy").and_then(|i| Piece::of(SADDLE_SLOT, crate::menu::Stack::new(i, 1), gear::KEPT)));
        script::show_gear(shared, m, &[]);
    }
}

// ---- Foxes ----

const FOX_FLAGS: u8 = 19;
const FOX_SITS: u8 = 1;
const FOX_CROUCHES: u8 = 4;
const FOX_INTERESTED: u8 = 8;
const FOX_POUNCES: u8 = 16;
const FOX_SLEEPS: u8 = 32;
const FOX_PLANTED: u8 = 64;

fn fox_shows(shared: &Shared, m: &mut Mob) {
    let h = &m.view.habit;
    let how = if h.looks > 0 { FOX_SITS } else { 0 }
        | if h.crouch > 0 && !h.pounces { FOX_CROUCHES | FOX_INTERESTED } else { 0 }
        | if h.pounces { FOX_POUNCES | FOX_CROUCHES } else { 0 }
        | if h.sleeps { FOX_SLEEPS } else { 0 }
        | if h.planted > 0 { FOX_PLANTED } else { 0 };
    if h.shown != how {
        m.view.habit.shown = how;
        shows(shared, m, vec![DataEntry::Byte(FOX_FLAGS, how)]);
    }
}

/// Those about a fox that keep it awake: chickens, rabbits, monsters, and players that do not creep.
fn alert(m: &Mob, eyes: &Eyes<'_>) -> bool {
    let near = |at: V3| (at.0 - m.pos.0).abs() < 12.5 && (at.2 - m.pos.2).abs() < 12.5 && (at.1 - m.pos.1).abs() < 7.0 && d2(at, m.pos) <= 144.0;
    eyes.bodies.iter().any(|b| (matches!(b.2, Kind::Chicken | Kind::Rabbit) || b.2.hostile()) && near(b.1)) || eyes.targets.iter().any(|(who, at)| near(*at) && !eyes.sneaking.contains(who) && !m.view.trusts.contains(who))
}

/// What a creature with a habit can see.
pub(super) struct Eyes<'a> {
    pub bodies: &'a [Body],
    pub targets: &'a [(Uuid, V3)],
    pub sneaking: &'a std::collections::HashSet<Uuid>,
    pub bright: bool,
}

/// A fox with nobody to run from or after: asleep in the shade by day, off to shelter, at the
/// berries, or sitting looking about. True while it is at one of those.
pub(super) fn fox(shared: &Shared, m: &mut Mob, eyes: &Eyes<'_>, rng: &mut Rng) -> bool {
    let up_to = fox_does(shared, m, eyes, rng);
    fox_shows(shared, m);
    up_to
}

fn fox_does(shared: &Shared, m: &mut Mob, eyes: &Eyes<'_>, rng: &mut Rng) -> bool {
    if m.view.habit.planted > 0 {
        m.view.habit.planted -= 1;
        stays_put(m);
        return true;
    }
    if m.hunting && (m.view.habit.stalks || m.view.habit.pounces) {
        return false;
    }
    let h = &mut m.view.habit;
    (h.stalks, h.crouch, h.pounces) = (false, 0, false);
    let game = |b: &Body| matches!(b.2, Kind::Chicken | Kind::Rabbit) && m.baby == 0 && d2(b.1, m.pos) < 256.0;
    let calm = m.panic == 0 && m.view.flee.is_none() && m.love == 0 && !m.view.tempted && m.angry == 0 && !m.hunting && m.view.lead.is_none() && m.rider.is_none() && m.mount.is_none();
    if !calm || eyes.bodies.iter().any(game) || dread_of(m, eyes.bodies, eyes.targets, eyes.sneaking).is_some() {
        let h = &mut m.view.habit;
        if h.sleeps {
            h.nap = (rng.next() % 140) as u16;
        }
        (h.sleeps, h.looks, h.errand, h.sheltering) = (false, 0, None, false);
        return false;
    }
    let here = feet(m);
    let shaded = |p: Pos| !open_sky(shared, p.0, p.1, p.2);
    // Asleep by day, with something overhead and nobody about.
    if m.view.habit.nap > 0 {
        m.view.habit.nap -= 1;
    } else if m.view.habit.sleeps || m.target.is_none() && m.on_ground {
        let head = (here.0, cell(m.pos.1 + m.kind.attr().height), here.2);
        let sleeps = eyes.bright && shaded(head) && walk_value(shared, m, head.0, head.1, head.2) >= 0.0 && !alert(m, eyes) && block_here(shared, here.0, here.1, here.2) != "powder_snow";
        if m.view.habit.sleeps && !sleeps {
            m.view.habit.nap = (rng.next() % 140) as u16;
        }
        m.view.habit.sleeps = sleeps;
        if sleeps {
            (m.view.habit.looks, m.view.habit.errand) = (0, None);
            stays_put(m);
            return true;
        }
    }
    // Out of the open by day, and out of a thunderstorm at once.
    if m.view.habit.sheltering {
        if m.target.is_some() {
            m.view.speed_mod = Some(1.25);
            return true;
        }
        m.view.habit.sheltering = false;
    }
    if m.view.habit.looks == 0 && m.view.habit.errand.is_none() {
        let thunder = shared.weather() == 2;
        let turn = if m.view.habit.shelter > 0 { m.view.habit.shelter -= 1; false } else { m.view.habit.shelter = 200; true };
        if (thunder && rng.next() % 2 == 0 || turn && eyes.bright) && !shaded(here)
            && let Some(to) = shade(shared, m, rng)
        {
            goes(m, to, 1.25);
            m.view.habit.sheltering = true;
            return true;
        }
    }
    // Sweet berries, or glow berries.
    let way = Way { range: 12, up: 1, from: 0, near: 2.0, again: 100, speed: 1.2 };
    let blocks = shared.world.blocks();
    let ripe = |_: Pos, s: u16| match blocks.name_of(s) {
        "sweet_berry_bush" => matches!(blocks.property(s, "age"), Some("2" | "3")),
        "cave_vines" | "cave_vines_plant" => blocks.property(s, "berries") == Some("true"),
        _ => false,
    };
    if m.view.habit.errand.is_some() {
        match on_errand(shared, m, &way, ripe) {
            Some(true) => {
                let e = m.view.habit.errand.as_mut().expect("it is there");
                e.at_it += 1;
                if e.at_it > 40 && shared.rules.on(crate::gamerules::rule::MOB_GRIEFING) {
                    let at = e.at;
                    gives_up(m);
                    picks(shared, m, at, rng);
                }
                return true;
            }
            Some(false) => {
                if rng.unit() < 0.05 {
                    heard(shared, m, "entity.fox.sniff");
                }
                return true;
            }
            None => {}
        }
    } else if m.view.habit.next > 0 {
        m.view.habit.next -= 1;
    } else {
        m.view.habit.next = 200 + (rng.next() % 200) as u32;
        let found = look_for(shared, m, &way, |n| matches!(n, "sweet_berry_bush" | "cave_vines" | "cave_vines_plant"), ripe);
        if let Some(at) = found {
            m.view.habit.looks = 0;
            sets_out(m, at, false, rng);
            return true;
        }
    }
    // Sitting, looking this way and that.
    if m.view.habit.looks == 0 && m.target.is_none() && m.on_ground && rng.unit() < 0.01 && !alert(m, eyes) {
        (m.view.habit.looks, m.view.habit.look) = (3 + (rng.next() % 3) as u8, 0);
    }
    if m.view.habit.looks == 0 {
        return false;
    }
    if m.view.habit.look == 0 {
        m.view.habit.looks -= 1;
        m.view.habit.look = 80 + (rng.next() % 20) as u8;
        let turn = rng.range(0.0, std::f64::consts::TAU);
        m.view.gaze_at = (m.pos.0 + turn.cos(), m.pos.1 + m.kind.attr().eye, m.pos.2 + turn.sin());
    }
    m.view.habit.look -= 1;
    if m.view.habit.looks == 0 {
        return false;
    }
    (m.view.gaze, m.view.gaze_player) = (2, false);
    stays_put(m);
    true
}

/// A fox takes the berries: one in its mouth if that is empty, and the rest fall.
fn picks(shared: &Shared, m: &mut Mob, at: Pos, rng: &mut Rng) {
    let blocks = shared.world.blocks();
    let Some(s) = state(shared, at) else { return };
    let sweet = blocks.name_of(s) == "sweet_berry_bush";
    let bare = if sweet { blocks.changed(s, &[("age", "1")]) } else { blocks.changed(s, &[("berries", "false")]) };
    let Some(item) = crate::drops::item_named(if sweet { "sweet_berries" } else { "glow_berries" }) else { return };
    let mut count = if sweet { 1 + (rng.next() % 2) as i32 + i32::from(blocks.property(s, "age") == Some("3")) } else { 1 };
    if sweet && m.held().is_none() {
        m.gear.extend(Piece::of(0, crate::menu::Stack::new(item, 1), gear::KEPT));
        m.view.eaten = 0;
        script::show_gear(shared, m, &[]);
        count -= 1;
    }
    shared.mobs.would(shared, m, at, bare, move |shared| {
        let _ = shared.edit_block(at, bare);
        crate::redstone::sound(shared, if sweet { "block.sweet_berry_bush.pick_berries" } else { "block.cave_vines.pick_berries" }, at, 1.0, 1.0);
        if count > 0 {
            shared.drops.spawn(&shared.players, shared.next_entity_id(), (f64::from(at.0) + 0.5, f64::from(at.1) + 0.5, f64::from(at.2) + 0.5), crate::drops::stack_of(item, count as u32));
        }
    });
}

/// A fox after a chicken or a rabbit it saw from more than six blocks off: it steals up on it,
/// crouches, and leaps on it from above (`StalkPreyGoal`, `FoxPounceGoal`); one that misses may
/// end head first in the snow. True while it does; else it runs at it and bites.
pub(super) fn stalks(shared: &Shared, m: &mut Mob, prey: Body, blows: &mut Vec<Blow>) -> bool {
    let done = stalking(shared, m, prey, blows);
    fox_shows(shared, m);
    done
}

fn stalking(shared: &Shared, m: &mut Mob, (id, at, kind): Body, blows: &mut Vec<Blow>) -> bool {
    let away = d2(at, m.pos);
    let h = &mut m.view.habit;
    if h.pounces {
        if away <= 4.0 {
            if m.cooldown == 0 {
                m.cooldown = 20;
                blows.push((id, 2.0, m.pos, ("mob_attack", Some(m.id))));
                heard(shared, m, "entity.fox.bite");
            }
        } else if m.on_ground && block_here(shared, cell(m.pos.0), cell(m.pos.1), cell(m.pos.2)) == "snow" {
            m.view.habit.planted = 40;
        }
        if m.on_ground {
            let h = &mut m.view.habit;
            (h.pounces, h.crouch, h.stalks) = (false, 0, false);
        }
        m.target = None;
        m.path.clear();
        m.hunting = true;
        return true;
    }
    if h.crouch == 0 && away > 36.0 {
        h.stalks = true;
        m.view.speed_mod = Some(1.5);
        return true;
    }
    if !h.stalks {
        return false;
    }
    m.hunting = true;
    m.target = None;
    m.path.clear();
    (m.view.gaze, m.view.gaze_player, m.view.gaze_at) = (2, false, (at.0, at.1 + kind.attr().eye, at.2));
    // (It takes three quarters of a second to get right down.)
    h.crouch += 1;
    if h.crouch < 15 || !m.on_ground {
        h.crouch = h.crouch.min(15);
        return true;
    }
    if !clear_leap(shared, m.pos, at) {
        (h.crouch, h.stalks) = (0, false);
        return false;
    }
    let far = away.sqrt().max(0.01);
    m.vel = (m.vel.0 + (at.0 - m.pos.0) / far * 0.8, m.vel.1 + 0.9, m.vel.2 + (at.2 - m.pos.2) / far * 0.8);
    m.on_ground = false;
    m.yaw = (-(at.0 - m.pos.0)).atan2(at.2 - m.pos.2).to_degrees() as f32;
    h.pounces = true;
    true
}

/// Whether nothing stands in the way of a leap (`Fox.isPathClear`).
fn clear_leap(shared: &Shared, from: V3, to: V3) -> bool {
    let (dx, dz) = (to.0 - from.0, to.2 - from.2);
    (0..6).all(|i| {
        let part = f64::from(i) / 6.0;
        (1..4).all(|j| passable(shared, cell(from.0 + dx * part), cell(from.1) + j, cell(from.2 + dz * part)))
    })
}

/// Somewhere near under cover that is bright enough yet not to be sought by a monster (`FleeSunGoal.getHidePos`).
fn shade(shared: &Shared, m: &Mob, rng: &mut Rng) -> Option<V3> {
    let here = feet(m);
    (0..10).find_map(|_| {
        let mut off = |n: u64| (rng.next() % n) as i32 - n as i32 / 2;
        let p = (here.0 + off(20), here.1 + off(6), here.2 + off(20));
        (!open_sky(shared, p.0, p.1, p.2) && walk_value(shared, m, p.0, p.1, p.2) < 0.0).then(|| (f64::from(p.0) + 0.5, f64::from(p.1), f64::from(p.2) + 0.5))
    })
}

// ---- Monsters with nobody to go for ----

/// Skeletons keep out of the sun when they are not in it already (`RestrictSunGoal`).
pub(super) fn shuns_sun(m: &Mob) -> bool {
    matches!(m.kind, Kind::Skeleton | Kind::Stray | Kind::Bogged | Kind::Parched | Kind::WitherSkeleton) && !m.gear.iter().any(|g| g.0 == 5)
}

/// Its way is cut short where it would come out under the open sky by day. Whether it was.
pub(super) fn keeps_to_shade(shared: &Shared, m: &mut Mob) -> bool {
    let here = feet(m);
    if !crate::environment::bright_outside(shared) || open_sky(shared, here.0, here.1, here.2) {
        return false;
    }
    // (The way is kept last step first.)
    if let Some(i) = m.path.iter().rposition(|p| open_sky(shared, p.0, p.1, p.2)) {
        m.path.drain(..=i);
        return true;
    }
    false
}

/// `blue`: where the blue sheep are. Sheep to turn red go in `dyed`.
#[allow(clippy::too_many_arguments)]
pub(super) fn idles(shared: &Shared, m: &mut Mob, bright: bool, blue: &[(i32, V3)], dyed: &mut Vec<i32>, ticks: i64, rng: &mut Rng) {
    match m.kind {
        Kind::Skeleton | Kind::Stray | Kind::Bogged | Kind::Parched | Kind::WitherSkeleton => {
            let here = feet(m);
            if m.view.habit.sheltering {
                m.view.habit.sheltering = m.target.is_some();
            } else if bright && m.burning > 0 && shuns_sun(m) && open_sky(shared, here.0, here.1, here.2)
                && let Some(to) = shade(shared, m, rng)
            {
                goes(m, to, 1.0);
                m.view.habit.sheltering = true;
            }
        }
        Kind::Zombie | Kind::Husk | Kind::ZombieVillager | Kind::Drowned | Kind::ZombifiedPiglin | Kind::Frostbite => stamps(shared, m, rng),
        Kind::Evoker => wololo(shared, m, blue, dyed, ticks, rng),
        _ => {}
    }
}

/// A zombie goes to turtle eggs it finds, hops on them, and after three seconds they are gone.
fn stamps(shared: &Shared, m: &mut Mob, rng: &mut Rng) {
    let way = Way { range: 24, up: 3, from: 0, near: 1.14, again: 40, speed: 1.0 };
    let blocks = shared.world.blocks();
    let eggs = |p: Pos, s: u16| blocks.name_of(s) == "turtle_egg" && empty(shared, (p.0, p.1 + 1, p.2)) && empty(shared, (p.0, p.1 + 2, p.2));
    if m.view.habit.errand.is_none() {
        if m.view.habit.next > 0 {
            m.view.habit.next -= 1;
            return;
        }
        m.view.habit.next = 200 + (rng.next() % 200) as u32;
        if shared.rules.on(crate::gamerules::rule::MOB_GRIEFING)
            && let Some(at) = look_for(shared, m, &way, |n| n == "turtle_egg", eggs)
        {
            m.view.habit.next = 20;
            sets_out(m, at, false, rng);
        }
        return;
    }
    if on_errand(shared, m, &way, eggs) != Some(true) {
        return;
    }
    let e = m.view.habit.errand.as_mut().expect("it is there");
    let (at, done) = (e.at, e.at_it);
    e.at_it += 1;
    if done % 2 == 1 {
        m.vel.1 = 0.3;
        m.on_ground = false;
    } else if done > 0 {
        m.vel.1 = -0.3;
    }
    if done % 6 == 0 {
        crate::redstone::sound(shared, "entity.zombie.destroy_egg", at, 0.5, 0.9 + rng.unit() as f32 * 0.2);
    }
    if done > 60 {
        m.view.habit.errand = None;
        shared.mobs.would(shared, m, at, 0, move |shared| {
            // (The whole clutch at once.)
            if shared.take_block(at).unwrap_or(false) {
                crate::redstone::sound(shared, "entity.turtle.egg_break", at, 0.7, 1.0);
                crate::particles::show(shared, "poof", (f64::from(at.0) + 0.5, f64::from(at.1), f64::from(at.2) + 0.5), (0.02, 0.02, 0.02), 0.15, 20);
            }
        });
    }
}

const WOLOLO: u8 = 3;

/// An evoker with nobody to go for turns a blue sheep red (`EvokerWololoSpellGoal`).
fn wololo(shared: &Shared, m: &mut Mob, blue: &[(i32, V3)], dyed: &mut Vec<i32>, ticks: i64, rng: &mut Rng) {
    if m.view.casting > 0 && m.view.spell == WOLOLO {
        stays_put(m);
        let sheep = blue.iter().find(|b| Some(b.0) == m.view.habit.sheep);
        if let Some((_, at)) = sheep {
            (m.view.gaze, m.view.gaze_player, m.view.gaze_at) = (2, false, (at.0, at.1 + 1.2, at.2));
        }
        m.view.casting -= 1;
        if m.view.warmup > 0 {
            m.view.warmup -= 1;
            if m.view.warmup == 0 {
                dyed.extend(m.view.habit.sheep.take());
                says(shared, m, "entity.evoker.cast_spell");
            }
        }
        if m.view.casting == 0 {
            shows(shared, m, vec![DataEntry::Byte(ILLAGER_SPELL, 0)]);
        }
        return;
    }
    if m.view.casting > 0 || blue.is_empty() || ticks < m.view.habit.next_sheep || !shared.rules.on(crate::gamerules::rule::MOB_GRIEFING) {
        return;
    }
    let eye = (m.pos.0, m.pos.1 + m.kind.attr().eye, m.pos.2);
    let near: Vec<i32> = blue.iter().filter(|(_, at)| (at.1 - m.pos.1).abs() < 5.0 && d2(*at, m.pos) <= 256.0 && in_sight(shared, eye, (at.0, at.1 + 1.2, at.2))).map(|b| b.0).collect();
    if near.is_empty() {
        return;
    }
    m.view.habit.sheep = Some(near[(rng.next() % near.len() as u64) as usize]);
    m.view.habit.next_sheep = ticks + 140;
    (m.view.spell, m.view.casting, m.view.warmup) = (WOLOLO, 60, 40);
    shows(shared, m, vec![DataEntry::Byte(ILLAGER_SPELL, WOLOLO)]);
    says(shared, m, "entity.evoker.prepare_wololo");
}

fn says(shared: &Shared, m: &Mob, name: &str) {
    if let Some(sound) = crate::sounds::id(name) {
        shared.players.broadcast_near(frame(&EntitySound { sound, source: sound_source::HOSTILE, entity_id: m.id, volume: 1.0, pitch: 1.0 }), cell(m.pos.0), cell(m.pos.2));
    }
}

// ---- In the water ----

fn schools_of(kind: Kind) -> Option<u8> {
    match kind {
        Kind::Salmon => Some(5),
        Kind::Cod | Kind::TropicalFish => Some(8),
        _ => None,
    }
}

/// Fish of a kind near each other swim together after one of them (`FollowFlockLeaderGoal`).
/// Asked twice a second.
pub(super) fn schools(list: &mut [Mob], rng: &mut Rng) {
    let fish: Vec<usize> = (0..list.len()).filter(|&i| list[i].dead == 0 && schools_of(list[i].kind).is_some()).collect();
    if fish.is_empty() {
        return;
    }
    let at: std::collections::HashMap<i32, (V3, Kind)> = fish.iter().map(|&i| (list[i].id, (list[i].pos, list[i].kind))).collect();
    // Those whose leader is gone or far off are on their own again.
    let mut sizes: std::collections::HashMap<i32, u8> = std::collections::HashMap::new();
    for &i in &fish {
        let m = &mut list[i];
        let pos = m.pos;
        m.view.habit.leader = m.view.habit.leader.filter(|l| at.get(l).is_some_and(|(p, _)| d2(*p, pos) <= 121.0));
        if let Some(leader) = m.view.habit.leader {
            *sizes.entry(leader).or_insert(1) += 1;
        }
    }
    for &i in &fish {
        let m = &mut list[i];
        let (id, pos, kind) = (m.id, m.pos, m.kind);
        if m.view.habit.leader.is_some() || sizes.contains_key(&id) {
            continue;
        }
        if m.view.habit.join > 0 {
            m.view.habit.join -= 1;
            continue;
        }
        m.view.habit.join = 20 + (rng.next() % 2) as u16;
        let most = schools_of(kind).unwrap_or(1);
        let near: Vec<usize> = fish.iter().copied().filter(|&o| {
            let o = &list[o].pos;
            (o.0 - pos.0).abs() < 8.5 && (o.1 - pos.1).abs() < 8.5 && (o.2 - pos.2).abs() < 8.5
        }).filter(|&o| list[o].kind == kind).collect();
        let leader = near.iter().map(|&o| list[o].id).find(|o| sizes.get(o).is_some_and(|s| *s < most)).unwrap_or(id);
        for o in near {
            let size = sizes.get(&leader).copied().unwrap_or(1);
            let o = &mut list[o];
            if size < most && o.id != leader && o.view.habit.leader.is_none() && !sizes.contains_key(&o.id) {
                o.view.habit.leader = Some(leader);
                sizes.insert(leader, size + 1);
            }
        }
    }
    for &i in &fish {
        let m = &mut list[i];
        if let Some((to, _)) = m.view.habit.leader.and_then(|l| at.get(&l)) {
            // (Right behind it, it keeps still; it does not wander off by itself.)
            let near = d2(*to, m.pos) < 1.0;
            m.hunting = !near;
            m.high = to.1 - 0.5;
            m.target = (!near).then_some((to.0, to.2));
            m.wait = 12;
        } else if m.hunting {
            (m.hunting, m.target) = (false, None);
        }
    }
}

/// Whether a dolphin is in the middle of a leap.
pub(super) fn leaping(m: &Mob) -> bool {
    m.view.habit.leaps
}

pub(super) fn lands(m: &mut Mob) {
    m.view.habit.leaps = false;
}

/// A dolphin swimming along just under the surface leaps out of the water now and then, where
/// there is room ahead (`DolphinJumpGoal`).
pub(super) fn leaps(shared: &Shared, m: &mut Mob, rng: &mut Rng) {
    if m.kind != Kind::Dolphin || m.view.habit.leaps || m.rider.is_some() || m.view.lead.is_some() || rng.next() % 10 != 0 {
        return;
    }
    let here = feet(m);
    let ahead = [(0, 1), (-1, 0), (0, -1), (1, 0)][(f64::from(m.yaw) / 90.0 + 0.5).floor().rem_euclid(4.0) as usize];
    let clear = |i: i32| {
        let p = (here.0 + ahead.0 * i, here.1, here.2 + ahead.1 * i);
        water_at(shared, p.0, p.1, p.2) && empty(shared, (p.0, p.1 + 1, p.2)) && empty(shared, (p.0, p.1 + 2, p.2))
    };
    if [0, 1, 4, 5, 6, 7].into_iter().all(clear) {
        m.vel = (m.vel.0 + f64::from(ahead.0) * 0.6, m.vel.1 + 0.7, m.vel.2 + f64::from(ahead.1) * 0.6);
        m.view.habit.leaps = true;
        heard(shared, m, "entity.dolphin.jump");
    }
}

// ---- Skeleton horses ----

impl Mobs {
    /// Makes a skeleton horse a trap.
    pub fn set_trap(&self, id: i32) {
        self.with(id, |m| m.view.habit.trap = Some(0));
    }

    /// A horse and its rider from a trap: tame, there to stay, the rider with an iron helmet
    /// if its head is bare, and that and its bow enchanted.
    pub fn trap_riders(&self, shared: &Shared, horse: i32, rider: i32) {
        let mut state = self.state();
        let State { list, rng, .. } = &mut *state;
        for m in list.iter_mut().filter(|m| m.id == horse || m.id == rider) {
            m.marks.set |= STAYS;
            m.baby = 0;
            if m.id == horse {
                m.tamed = true;
                shows(shared, m, vec![DataEntry::Byte(HORSE_FLAGS, HORSE_TAME)]);
                continue;
            }
            gear::for_trap(m, crate::dwell::hard_at(shared, m.pos.0, m.pos.2), rng);
            script::show_gear(shared, m, &[]);
        }
    }

    /// The traps a player has come within ten blocks of: which, and where. One nobody came to
    /// for a quarter of an hour is gone.
    pub fn sprung(&self, shared: &Shared, players: &[V3]) -> Vec<(i32, V3)> {
        let mut state = self.state();
        let mut gone = Vec::new();
        let mut found = Vec::new();
        for m in state.list.iter_mut().filter(|m| m.dead == 0 && m.view.habit.trap.is_some()) {
            let time = m.view.habit.trap.unwrap_or(0);
            if players.iter().any(|p| d2(*p, m.pos) < 100.0) {
                m.view.habit.trap = None;
                m.tamed = true;
                m.baby = 0;
                shows(shared, m, vec![DataEntry::Byte(HORSE_FLAGS, HORSE_TAME)]);
                found.push((m.id, m.pos));
            } else if time >= 18_000 && !m.marks.has(STAYS) {
                gone.push(m.id);
            } else {
                m.view.habit.trap = Some(time + 1);
            }
        }
        if !gone.is_empty() {
            state.list.retain(|m| !gone.contains(&m.id));
            shared.players.broadcast(frame(&RemoveEntities { entity_ids: gone }));
        }
        found
    }
}

#[cfg(test)]
mod tests {
    use super::super::make;
    use super::super::tests::flat_with_a_player;
    use super::*;

    fn put(shared: &Shared, kind: Kind, at: V3) -> i32 {
        let mut m = make(shared, kind, at, Some((0, 0)), &mut Rng(3));
        m.baby = 0;
        let id = m.id;
        shared.mobs.state().list.push(m);
        id
    }

    fn see<T>(shared: &Shared, id: i32, f: impl FnOnce(&mut Mob) -> T) -> T {
        shared.mobs.with(id, f).expect("it is there")
    }

    /// Runs until something is so, at most so many ticks; whether it came to be.
    fn until(shared: &Shared, from: i64, ticks: i64, id: i32, f: impl Fn(&Mob) -> bool) -> bool {
        (from..from + ticks).any(|t| {
            shared.mobs.tick(shared, t);
            see(shared, id, |m| f(m))
        })
    }

    fn block(shared: &Shared, at: Pos, name: &str, props: &[(&str, &str)]) {
        let blocks = shared.world.blocks();
        shared.edit_block(at, blocks.changed(blocks.state_of(name).unwrap(), props)).unwrap();
    }

    fn name_at(shared: &Shared, at: Pos) -> String {
        shared.world.blocks().name_of(shared.world.block_at(at.0, at.1, at.2).unwrap()).to_owned()
    }

    /// Something overhead.
    fn roof(shared: &Shared, (x0, x1): (i32, i32), (z0, z1): (i32, i32)) {
        for (x, z) in (x0..=x1).flat_map(|x| (z0..=z1).map(move |z| (x, z))) {
            block(shared, (x, -56, z), "stone", &[]);
        }
    }

    #[test]
    fn johnny_goes_for_anything_but_his_own() {
        let shared = flat_with_a_player();
        let id = put(&shared, Kind::Vindicator, (4.5, -60.0, 4.5));
        put(&shared, Kind::Evoker, (5.5, -60.0, 6.5));
        let cow = put(&shared, Kind::Cow, (8.5, -60.0, 4.5));
        assert!(!until(&shared, 1, 60, id, |m| m.view.foe.is_some()));
        see(&shared, id, |m| m.name = Some("Johnny".to_owned()));
        assert!(until(&shared, 61, 100, id, |m| m.view.foe == Some(cow)));
        see(&shared, id, |m| m.name = Some("Tim".to_owned()));
        shared.mobs.tick(&shared, 200);
        let kept = see(&shared, id, |m| Mind::of(m));
        assert!(kept.johnny && Mind::from_text(&kept.to_text(Kind::Vindicator)).johnny, "for good, and it is saved");
    }

    #[test]
    fn an_evoker_with_nothing_to_do_turns_a_blue_sheep_red() {
        let shared = flat_with_a_player();
        let id = put(&shared, Kind::Evoker, (4.5, -60.0, 4.5));
        let (blue, white) = (put(&shared, Kind::Sheep, (8.5, -60.0, 4.5)), put(&shared, Kind::Sheep, (8.5, -60.0, 8.5)));
        see(&shared, blue, |m| m.look = 11);
        see(&shared, white, |m| m.look = 0);
        shared.mobs.tick(&shared, 1);
        assert_eq!(see(&shared, id, |m| (m.view.spell, m.view.casting)), (WOLOLO, 60));
        assert!(until(&shared, 2, 45, blue, |m| m.look == 14));
        assert_eq!(see(&shared, white, |m| m.look), 0);
        assert!(until(&shared, 47, 25, id, |m| m.view.casting == 0), "and that is that");
    }

    #[test]
    fn a_golem_holds_out_a_poppy_and_a_copper_golem_may_keep_it() {
        let shared = flat_with_a_player();
        let id = put(&shared, Kind::IronGolem, (4.5, -60.0, 4.5));
        let friend = put(&shared, Kind::CopperGolem, (6.5, -60.0, 4.5));
        // (Its turn comes once in many minutes.)
        see(&shared, id, |m| (m.view.habit.poppy, m.view.habit.to) = (3, friend));
        for t in 1..=3 {
            see(&shared, friend, |m| m.pos = (6.5, -60.0, 4.5));
            shared.mobs.tick(&shared, t);
        }
        assert!(see(&shared, friend, |m| m.gear.iter().any(|g| g.0 == SADDLE_SLOT)));
        assert_eq!(see(&shared, id, |m| m.view.habit.poppy), 0);
    }

    #[test]
    fn a_trader_goes_unseen_by_night() {
        let shared = flat_with_a_player();
        let id = put(&shared, Kind::WanderingTrader, (4.5, -60.0, 4.5));
        let unseen = |m: &Mob| m.view.under.iter().any(|e| e.id == crate::effects::id::INVISIBILITY);
        assert!(!until(&shared, 1, 60, id, unseen));
        shared.set_day_time(18_000);
        shared.mobs.tick(&shared, 61);
        assert!(see(&shared, id, |m| m.holds("potion")));
        assert!(until(&shared, 62, 40, id, unseen) && !see(&shared, id, |m| m.holds("potion")));
        shared.set_day_time(6_000);
        shared.mobs.tick(&shared, 102);
        assert!(see(&shared, id, |m| m.holds("milk_bucket")));
        assert!(until(&shared, 103, 40, id, |m| !unseen(m)));
    }

    #[test]
    fn a_zombie_stamps_on_turtle_eggs() {
        let shared = flat_with_a_player();
        block(&shared, (6, -60, 4), "turtle_egg", &[]);
        let id = put(&shared, Kind::Zombie, (2.5, -60.0, 4.5));
        see(&shared, id, |m| m.gear.extend(crate::drops::item_named("iron_helmet").and_then(|i| Piece::of(5, crate::menu::Stack::new(i, 1), 0.0))));
        let players = shared.players.lively().len();
        assert!((1..700).any(|t| {
            shared.mobs.tick(&shared, t);
            name_at(&shared, (6, -60, 4)) == "air"
        }), "{players} players, at {:?}", see(&shared, id, |m| m.pos));
    }

    #[test]
    fn a_burning_skeleton_runs_for_the_shade_and_one_in_it_stays() {
        let shared = flat_with_a_player();
        roof(&shared, (-12, 3), (-12, 20));
        let (out, inside) = (put(&shared, Kind::Skeleton, (6.5, -60.0, 4.5)), put(&shared, Kind::Skeleton, (-4.5, -60.0, 4.5)));
        for id in [out, inside] {
            see(&shared, id, |m| (m.health, m.gear) = (500.0, Vec::new()));
        }
        see(&shared, out, |m| m.burning = 400);
        let shade = |m: &Mob| m.pos.0 < 4.0;
        assert!(until(&shared, 1, 400, out, shade), "{:?}", see(&shared, out, |m| m.pos));
        see(&shared, inside, |m| goes(m, (9.5, -60.0, 4.5), 1.0));
        for t in 401..500 {
            shared.mobs.tick(&shared, t);
            assert!(see(&shared, inside, |m| m.pos.0 < 4.5), "it does not come out");
        }
    }

    fn tame(shared: &Shared, kind: Kind, at: V3) -> i32 {
        let id = put(shared, kind, at);
        see(shared, id, |m| (m.tamed, m.owner) = (true, Some(Uuid::from_u128(1))));
        id
    }

    #[test]
    fn a_cat_sits_on_a_chest_and_keeps_it_shut() {
        let shared = flat_with_a_player();
        block(&shared, (9, -60, 12), "chest", &[]);
        let id = tame(&shared, Kind::Cat, (7.5, -60.0, 12.5));
        assert!(until(&shared, 1, 900, id, |m| m.view.habit.shown == SITS), "{:?}", see(&shared, id, |m| m.pos));
        assert!(shared.mobs.cat_sits((9, -60, 12)));
        assert!(matches!(see(&shared, id, |m| data(m)).first(), Some(DataEntry::Byte(TAMABLE_FLAGS, f)) if f & TAMABLE_SITTING != 0));
        shared.edit_block((9, -60, 12), 0).unwrap();
        assert!(until(&shared, 901, 5, id, |m| m.view.habit.shown == 0), "up again once it is gone");
    }

    #[test]
    fn a_cat_lies_on_a_bed_and_by_its_sleeping_owner() {
        let shared = flat_with_a_player();
        block(&shared, (9, -60, 12), "red_bed", &[("part", "foot"), ("facing", "south")]);
        block(&shared, (9, -60, 13), "red_bed", &[("part", "head"), ("facing", "south")]);
        // (On the same floor it only sits at the foot, as in the game: it looks for beds to lie on
        // three below and two above.)
        block(&shared, (7, -58, 12), "stone", &[]);
        let id = tame(&shared, Kind::Cat, (7.5, -57.0, 12.5));
        assert!(until(&shared, 1, 400, id, |m| m.view.habit.shown == LIES), "{:?}", see(&shared, id, |m| m.pos));
        see(&shared, id, |m| (m.pos, m.view.habit.shown, m.view.habit.errand) = ((6.5, -60.0, 12.5), 0, None));
        let owner = Some(((9.5, -59.4, 13.5), true));
        let mut seen = Vec::new();
        for _ in 0..200 {
            see(&shared, id, |m| {
                assert!(cat(&shared, m, owner, &[], &mut Rng(5)));
                step(&shared, m, &mut Rng(5));
                seen.push(m.view.habit.shown);
            });
        }
        assert!(seen.contains(&RELAXES) && seen.last() == Some(&LIES), "{:?} {seen:?}", see(&shared, id, |m| m.pos));
    }

    #[test]
    fn a_pet_comes_from_ten_blocks_off_and_then_stays_close() {
        let shared = flat_with_a_player();
        let id = tame(&shared, Kind::Wolf, (4.5, -60.0, 12.5));
        shared.mobs.tick(&shared, 1);
        assert!(!see(&shared, id, |m| m.view.habit.heeling));
        see(&shared, id, |m| m.pos = (1.5, -60.0, 12.5));
        assert!(until(&shared, 2, 200, id, |m| d2(m.pos, (12.0, -60.0, 12.0)) <= 4.0), "{:?}", see(&shared, id, |m| m.pos));
        shared.mobs.tick(&shared, 300);
        assert!(!see(&shared, id, |m| m.view.habit.heeling));
    }

    #[test]
    fn a_fox_sleeps_in_the_shade_by_day_and_wakes_to_a_step() {
        let shared = flat_with_a_player();
        roof(&shared, (-30, -10), (0, 20));
        let id = put(&shared, Kind::Fox, (-20.5, -60.0, 10.5));
        see(&shared, id, |m| m.wait = 5000);
        assert!(until(&shared, 1, 200, id, |m| m.view.habit.shown & FOX_SLEEPS != 0));
        put(&shared, Kind::Zombie, (-14.5, -60.0, 10.5));
        assert!(until(&shared, 201, 3, id, |m| m.view.habit.shown & FOX_SLEEPS == 0));
    }

    #[test]
    fn a_fox_picks_sweet_berries() {
        let shared = flat_with_a_player();
        shared.set_day_time(18_000);
        block(&shared, (-20, -60, 10), "sweet_berry_bush", &[("age", "3")]);
        let id = put(&shared, Kind::Fox, (-25.5, -60.0, 10.5));
        see(&shared, id, |m| m.gear.clear());
        let blocks = shared.world.blocks();
        let picked = || blocks.property(shared.world.block_at(-20, -60, 10).unwrap(), "age") == Some("1");
        assert!((1..900).any(|t| {
            shared.mobs.tick(&shared, t);
            picked()
        }), "{:?}", see(&shared, id, |m| m.pos));
        assert!(see(&shared, id, |m| m.holds("sweet_berries")));
        assert_eq!(shared.drops.positions().len(), 1);
    }

    #[test]
    fn a_fox_stalks_a_chicken_and_pounces() {
        let shared = flat_with_a_player();
        let id = put(&shared, Kind::Fox, (-25.5, -60.0, 10.5));
        let prey = put(&shared, Kind::Chicken, (-15.5, -60.0, 10.5));
        let mut seen = 0;
        let caught = (1..600).any(|t| {
            see(&shared, prey, |m| (m.pos, m.vel) = ((-15.5, -60.0, 10.5), (0.0, 0.0, 0.0)));
            shared.mobs.tick(&shared, t);
            seen |= see(&shared, id, |m| m.view.habit.shown);
            see(&shared, prey, |m| m.health < Kind::Chicken.health())
        });
        assert!(caught && seen & FOX_CROUCHES != 0 && seen & FOX_POUNCES != 0, "{caught} {seen} {:?}", see(&shared, id, |m| m.pos));
    }

    fn pool(shared: &Shared) {
        let water = shared.world.blocks().state_of("water").unwrap();
        for (x, y, z) in (-30..=10).flat_map(|x| (-60..=-56).flat_map(move |y| (-10..=10).map(move |z| (x, y, z)))) {
            shared.edit_block((x, y, z), water).unwrap();
        }
    }

    #[test]
    fn fish_of_a_kind_keep_together() {
        let shared = flat_with_a_player();
        pool(&shared);
        let cod: Vec<i32> = (0..4).map(|i| put(&shared, Kind::Cod, (-6.5 - f64::from(i) * 1.5, -58.0, 0.5))).collect();
        let salmon = put(&shared, Kind::Salmon, (-8.5, -57.0, 1.5));
        for t in 1..=400 {
            shared.mobs.tick(&shared, t);
        }
        let leaders: Vec<Option<i32>> = cod.iter().map(|&c| see(&shared, c, |m| m.view.habit.leader)).collect();
        assert_eq!(leaders.iter().filter(|l| l.is_none()).count(), 1, "{leaders:?}");
        assert!(see(&shared, salmon, |m| m.view.habit.leader).is_none());
        let at: Vec<V3> = cod.iter().map(|&c| see(&shared, c, |m| m.pos)).collect();
        assert!(at.iter().all(|a| d2(*a, at[0]) < 81.0), "{at:?}");
    }

    #[test]
    fn a_dolphin_leaps_out_of_the_water() {
        let shared = flat_with_a_player();
        pool(&shared);
        let id = put(&shared, Kind::Dolphin, (-20.5, -55.8, 0.5));
        let mut high = f64::MIN;
        for t in 1..400 {
            if t % 60 == 1 {
                see(&shared, id, |m| (m.pos, m.vel, m.yaw) = ((-20.5, -55.8, 0.5), (0.0, 0.0, 0.0), -90.0));
            }
            shared.mobs.tick(&shared, t);
            high = high.max(see(&shared, id, |m| m.pos.1));
        }
        assert!(high > -54.0, "{high}");
        assert!(see(&shared, id, |m| m.dead == 0));
    }

    #[test]
    fn a_horse_rears_for_a_second() {
        let shared = flat_with_a_player();
        let id = put(&shared, Kind::Horse, (4.5, -60.0, 4.5));
        see(&shared, id, |m| rears(&shared, m));
        assert!(!until(&shared, 1, 19, id, |m| m.view.habit.reared == 0));
        assert!(until(&shared, 20, 1, id, |m| m.view.habit.reared == 0));
    }

    #[test]
    fn a_skeleton_trap_is_saved_and_springs() {
        let shared = flat_with_a_player();
        let id = put(&shared, Kind::SkeletonHorse, (-20.5, -60.0, 4.5));
        shared.mobs.set_trap(id);
        assert!(shared.mobs.sprung(&shared, &[(12.0, -60.0, 12.0)]).is_empty());
        let kept = see(&shared, id, |m| Mind::of(m));
        assert_eq!(Mind::from_text(&kept.to_text(Kind::SkeletonHorse)).trap, Some(1));
        assert_eq!(shared.mobs.sprung(&shared, &[(-14.0, -60.0, 4.0)]).len(), 1);
        let rider = put(&shared, Kind::Skeleton, (-20.5, -60.0, 4.5));
        see(&shared, rider, |m| m.gear.clear());
        shared.mobs.trap_riders(&shared, id, rider);
        assert!(see(&shared, rider, |m| m.holds("bow") && m.gear.iter().any(|g| g.0 == 5)));
        assert!(see(&shared, id, |m| m.tamed && m.view.habit.trap.is_none()));
        // One nobody came to goes.
        let lone = put(&shared, Kind::SkeletonHorse, (-20.5, -60.0, 4.5));
        see(&shared, lone, |m| m.view.habit.trap = Some(18_000));
        shared.mobs.sprung(&shared, &[]);
        assert!(shared.mobs.with(lone, |_| ()).is_none());
    }
}
