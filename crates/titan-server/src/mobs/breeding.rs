//! Animals having young, as the game has it (`Animal`, `BreedGoal` and what each kind makes of
//! `canMate` and `getBreedOffspring`), and what sets one horse apart from another.

use super::touch::horse;
use super::*;
use titan_protocol::packets::play::{EntityEvent, EntitySound};

/// The game's numbers for the attributes a rider's game goes by.
const JUMP_STRENGTH: i32 = 19;
const MAX_HEALTH: i32 = 23;
const MOVEMENT_SPEED: i32 = 26;
const SCALE: i32 = 30;

/// Where a panda's data says how put out it is, for want of bamboo.
const PANDA_UNHAPPY: u8 = 18;

/// Gives a horse new to the world what it is to have (`randomizeAttributes`).
pub(super) fn roll(m: &mut Mob, rng: &mut Rng) {
    let mut thirds = |least: f64, each: f64| least + each * (rng.unit() + rng.unit() + rng.unit());
    if matches!(m.kind, Kind::Horse | Kind::SkeletonHorse) {
        m.marks.jump = Some(thirds(0.4, 0.2));
    }
    match m.kind {
        Kind::Horse => m.marks.speed = Some(thirds(0.45, 0.3) * 0.25),
        Kind::ZombieHorse => {
            m.marks.jump = Some(thirds(0.5, 0.2 / 3.0));
            m.marks.speed = Some(thirds(9.0, 1.0) / 42.16);
        }
        _ => {}
    }
    if matches!(m.kind, Kind::Horse | Kind::Donkey | Kind::Mule | Kind::Llama | Kind::TraderLlama) {
        let most = 15 + rng.next() % 8 + rng.next() % 9;
        m.marks.most_health = Some(most as f64);
        m.health = most as f32;
    }
}

/// The attributes games are told of: a horse's own, which its rider's game moves it by, and
/// the size of whatever is not its usual one.
pub(super) fn attributes(m: &Mob) -> Option<Vec<u8>> {
    let mut list = Vec::new();
    if horse(m.kind) {
        let attr = m.kind.attr();
        list.push((MAX_HEALTH, f64::from(m.most_health()), Vec::new()));
        list.push((MOVEMENT_SPEED, m.marks.speed.unwrap_or(attr.speed), Vec::new()));
        list.push((JUMP_STRENGTH, m.marks.jump.unwrap_or(attr.jump), Vec::new()));
    }
    list.extend(m.marks.scale.map(|s| (SCALE, s, Vec::new())));
    (!list.is_empty()).then(|| crate::effects::attribute_packet(m.id, &list))
}

/// One of a foal's attributes: about its parents' middle, and further from it the more they
/// differ (`createOffspringAttribute`).
fn between(a: f64, b: f64, (least, most): (f64, f64), rng: &mut Rng) -> f64 {
    let (a, b) = (a.clamp(least, most), b.clamp(least, most));
    let range = (a - b).abs() + 0.3 * (most - least);
    let made = (a + b) / 2.0 + range * ((rng.unit() + rng.unit() + rng.unit()) / 3.0 - 0.5);
    if made > most {
        2.0 * most - made
    } else if made < least {
        2.0 * least - made
    } else {
        made
    }
}

/// Whether two kinds can have young together. Horses and donkeys have mules.
pub(super) fn kinds_pair(a: Kind, b: Kind) -> bool {
    let family = |kind: Kind| match kind {
        Kind::Donkey => Kind::Horse,
        Kind::TraderLlama => Kind::Llama,
        other => other,
    };
    family(a) == family(b)
}

/// Whether it is in love and nothing keeps it from a mate.
pub(super) fn ready(m: &Mob) -> bool {
    m.love > 0
        && m.dead == 0
        && m.panic == 0
        && match m.kind {
            // Tamed, well and with nobody on its back (`canParent`).
            Kind::Horse | Kind::Donkey | Kind::Llama | Kind::TraderLlama => m.tamed && m.baby == 0 && m.rider.is_none() && m.mount.is_none() && m.health >= m.most_health(),
            Kind::Mule | Kind::SkeletonHorse | Kind::ZombieHorse => false,
            Kind::Wolf | Kind::Cat => m.tamed && !m.sitting,
            // It has eggs to lay first.
            Kind::Turtle | Kind::Frog => !m.view.quirk.egg,
            Kind::Panda => !m.view.quirk.no_bamboo,
            _ => true,
        }
}

/// What food does for an animal grown or not: one that is grown looks for a mate, a young one
/// grows by a tenth of what it has left. False if it did not take it.
pub(super) fn fed(shared: &Shared, m: &mut Mob, player: Uuid, lovers: &mut std::collections::HashMap<i32, Uuid>) -> bool {
    if m.baby == 0 && m.rest == 0 && m.love == 0 {
        m.love = LOVE_TICKS;
        lovers.insert(m.id, player);
        crate::happen::later(crate::happen::Of::Love, || about![m.id, player]);
        shared.players.broadcast_near(frame(&EntityEvent { entity_id: m.id, event: 18 }), cell(m.pos.0), cell(m.pos.2));
        return true;
    }
    if m.baby > 0 && m.baby != ALWAYS_A_BABY && !m.marks.has(AGE_LOCKED) {
        // (Whole seconds only. The last tick is left for it to grow up in.)
        let seconds = ((m.baby / 20) as f32 * 0.1) as u32;
        m.baby = m.baby.saturating_sub(seconds * 20).max(1);
        return true;
    }
    false
}

/// Young on the way.
struct Young {
    kind: Kind,
    at: (f64, f64, f64),
    look: i32,
    owner: Option<Uuid>,
    collar: u8,
    marks: Marks,
    trusts: Vec<Uuid>,
    /// Its two, and whoever fed them.
    by: (i32, i32, Option<Uuid>),
}

/// Which look the young of two has, and what else it has of them.
fn takes_after(shared: &Shared, a: &Mob, b: &Mob, trusts: Vec<Uuid>, rng: &mut Rng) -> Young {
    let mut young = Young { kind: a.kind, at: a.pos, look: if rng.next() % 2 == 0 { a.look } else { b.look }, owner: None, collar: RED, marks: Marks::default(), trusts, by: (0, 0, None) };
    match a.kind {
        // A lamb's wool is its parents' colours mixed.
        Kind::Sheep => young.look = i32::from(mixed_colour((a.look & 15) as u8, (b.look & 15) as u8, rng)),
        Kind::Wolf | Kind::Cat => {
            young.owner = a.owner;
            young.collar = mixed_colour(a.collar, b.collar, rng);
        }
        // Blue once in 1200.
        Kind::Axolotl => {
            if rng.next() % 1200 == 0 {
                young.look = 4;
            }
            young.marks.set |= STAYS;
        }
        Kind::Rabbit if rng.next() % 20 == 0 => young.look = variety_for(shared, Kind::Rabbit, a.pos, rng),
        // Two of a colour have one of the other once in 1024.
        Kind::Mooshroom if a.look == b.look && rng.next() % 1024 == 0 => young.look = 1 - a.look.clamp(0, 1),
        Kind::Goat => {
            let loud = if rng.next() % 2 == 0 { a } else { b };
            if loud.marks.has(SCREAMING) || rng.unit() < 0.02 {
                young.marks.set |= SCREAMING;
            }
        }
        Kind::Panda => {
            let mut one_of = |m: &Mob| if rng.next() % 2 == 0 { m.look & 0xFF } else { (m.look >> 8) & 0xFF };
            let (from_a, from_b) = (one_of(a), one_of(b));
            let (mut main, mut hidden) = if rng.next() % 2 == 0 { (from_a, from_b) } else { (from_b, from_a) };
            // Now and then a gene is neither's.
            if rng.next() % 32 == 0 {
                main = variety_for(shared, Kind::Panda, a.pos, rng) & 0xFF;
            }
            if rng.next() % 32 == 0 {
                hidden = variety_for(shared, Kind::Panda, a.pos, rng) & 0xFF;
            }
            young.look = main | hidden << 8;
        }
        Kind::Horse | Kind::Donkey | Kind::Llama | Kind::TraderLlama => {
            if a.kind != b.kind && matches!(a.kind, Kind::Horse | Kind::Donkey) {
                (young.kind, young.look) = (Kind::Mule, 0);
            } else if a.kind == Kind::Horse {
                // Its coat and its markings are either parent's, or now and then any.
                let coat = match rng.next() % 9 {
                    0..4 => a.look & 0xFF,
                    4..8 => b.look & 0xFF,
                    _ => (rng.next() % 7) as i32,
                };
                let markings = match rng.next() % 5 {
                    0..2 => (a.look >> 8) & 0xFF,
                    2..4 => (b.look >> 8) & 0xFF,
                    _ => (rng.next() % 5) as i32,
                };
                young.look = coat | markings << 8;
            } else if a.kind != Kind::Donkey {
                let strongest = ((a.look >> 8) & 0xFF).max((b.look >> 8) & 0xFF).max(1) as u64;
                let strength = (1 + (rng.next() % strongest) as i32 + i32::from(rng.unit() < 0.03)).min(5);
                young.look = (young.look & 0xFF) | strength << 8;
            }
            let own = |m: &Mob| (f64::from(m.most_health()), m.marks.speed.unwrap_or(m.kind.attr().speed), m.marks.jump.unwrap_or(m.kind.attr().jump));
            let (one, two) = (own(a), own(b));
            young.marks.most_health = Some(between(one.0, two.0, (15.0, 30.0), rng));
            young.marks.speed = Some(between(one.1, two.1, (0.1125, 0.3375), rng));
            young.marks.jump = Some(between(one.2, two.2, (0.4, 1.0), rng));
        }
        _ => {}
    }
    young
}

/// Two animals in love that have been at it for three seconds, and are close together, have their young.
pub(super) fn run(shared: &Shared, list: &mut Vec<Mob>, lovers: &mut std::collections::HashMap<i32, Uuid>, earned: &mut Vec<Earned>, rng: &mut Rng) {
    let mut born: Vec<Young> = Vec::new();
    for i in 0..list.len() {
        let a = &list[i];
        if a.love == 0 || a.view.courting < 60 || !ready(a) {
            continue;
        }
        let far = |m: &Mob| (m.pos.0 - a.pos.0).powi(2) + (m.pos.1 - a.pos.1).powi(2) + (m.pos.2 - a.pos.2).powi(2);
        let mate = list.iter().enumerate().filter(|(j, b)| *j != i && b.love > 0 && kinds_pair(a.kind, b.kind) && far(b) < 9.0 && ready(b)).min_by(|x, y| far(x.1).total_cmp(&far(y.1)));
        let Some((j, b)) = mate else { continue };
        let (kind, at, id) = (a.kind, a.pos, a.id);
        let (mine, theirs) = (lovers.remove(&a.id), lovers.remove(&b.id));
        // A fox cub trusts whoever fed its parents.
        let mut trusts: Vec<Uuid> = [mine, theirs].into_iter().flatten().filter(|_| kind == Kind::Fox).collect();
        trusts.dedup();
        let young = Young { by: (a.id, b.id, mine.or(theirs)), ..takes_after(shared, a, b, trusts, rng) };
        // It counts for whoever fed the one that started it, or else its mate.
        if let Some(who) = mine.or(theirs) {
            shared.statistics.one(who, "animals_bred");
            earned.push((who, "bred_animals", young.kind.name(), None));
        }
        for k in [i, j] {
            list[k].love = 0;
            list[k].rest = REST_TICKS;
            list[k].view.courting = 0;
        }
        if shared.rules.on(crate::gamerules::rule::MOB_DROPS) {
            shared.orbs.drop_xp(shared, at, 1 + (rng.next() % 7) as u32);
        }
        match kind {
            // These two have eggs to lay, each in its own place.
            Kind::Turtle => quirks::with_egg(&mut list[i]),
            Kind::Frog => {
                quirks::with_egg(&mut list[i]);
                shared.players.broadcast_near(frame(&EntityEvent { entity_id: id, event: 18 }), cell(at.0), cell(at.2));
            }
            _ => {
                shared.players.broadcast_near(frame(&EntityEvent { entity_id: id, event: 18 }), cell(at.0), cell(at.2));
                if kind != Kind::Sniffer {
                    born.push(young);
                    continue;
                }
                // A sniffer lays its egg there and then.
                if let Some(egg) = crate::drops::item_named("sniffer_egg") {
                    shared.drops.spawn(&shared.players, shared.next_entity_id(), at, crate::drops::stack_of(egg, 1));
                }
                if let Some(sound) = crate::sounds::id("block.sniffer_egg.plop") {
                    shared.players.broadcast_near(frame(&EntitySound { sound, source: sound_source::NEUTRAL, entity_id: id, volume: 1.0, pitch: rng.range(0.3, 0.7) as f32 }), cell(at.0), cell(at.2));
                }
            }
        }
    }
    for y in born {
        let mut m = crate::java::heard::because("BREEDING", || make(shared, y.kind, y.at, None, rng));
        crate::happen::later(crate::happen::Of::Breed, || about![m.id, y.by.0, y.by.1, y.by.2.map(|u| u.to_string()).unwrap_or_default()]);
        // (Nothing it might have had, had it come by itself: these are not dealt anything.)
        let had: Vec<u8> = m.gear.drain(..).map(|p| p.0).collect();
        if !had.is_empty() {
            script::show_gear(shared, &m, &had);
        }
        let picks_up = m.marks.set & PICKS_UP;
        (m.look, m.collar, m.marks, m.view.trusts, m.baby, m.on_ground) = (y.look, y.collar, y.marks, y.trusts, GROW_TICKS, true);
        m.marks.set |= picks_up;
        m.health = m.most_health();
        shared.players.broadcast(frame(&SetEntityData { entity_id: m.id, entries: vec![baby_data(&m)] }));
        show_variety(shared, &m);
        // A tamed pair's young is their owner's too.
        if let Some(owner) = y.owner {
            m.tamed = true;
            m.owner = Some(owner);
            m.home = Some((cell(m.pos.0) >> 4, cell(m.pos.2) >> 4));
            if m.kind == Kind::Wolf {
                m.health = 40.0;
            }
            shared.players.broadcast_near(frame(&tame_data(&m)), cell(m.pos.0), cell(m.pos.2));
        }
        list.push(m);
    }
}

/// A panda in love looks for bamboo about it, without which it will not have young: it shakes
/// its head over it now and then (`PandaBreedGoal`).
pub(super) fn panda_wants_bamboo(shared: &Shared, m: &mut Mob) {
    let wait = &mut m.view.quirk.unhappy;
    if *wait > 0 {
        *wait -= 1;
        let sad = match *wait {
            // (It shakes its head for thirty-two ticks, and lets out a cry twice.)
            597 | 582 => Some(true),
            568 => Some(false),
            _ => None,
        };
        match sad {
            Some(true) => {
                if let Some(sound) = crate::sounds::id("entity.panda.cant_breed") {
                    shared.players.broadcast_near(frame(&EntitySound { sound, source: sound_source::NEUTRAL, entity_id: m.id, volume: 1.0, pitch: 1.0 }), cell(m.pos.0), cell(m.pos.2));
                }
            }
            Some(false) => shared.players.broadcast_near(frame(&SetEntityData { entity_id: m.id, entries: vec![DataEntry::Int(PANDA_UNHAPPY, 0)] }), cell(m.pos.0), cell(m.pos.2)),
            None => {}
        }
    }
    if m.love == 0 {
        m.view.quirk.no_bamboo = false;
        return;
    }
    if m.love % 10 != 0 && m.love != LOVE_TICKS - 1 {
        return;
    }
    let (x, y, z) = (cell(m.pos.0), cell(m.pos.1), cell(m.pos.2));
    let found = (0..3).any(|up| (-7..=7).any(|dx| (-7..=7).any(|dz| block_here(shared, x + dx, y + up, z + dz) == "bamboo")));
    m.view.quirk.no_bamboo = !found;
    if !found && m.view.quirk.unhappy == 0 {
        m.view.quirk.unhappy = 600;
        shared.players.broadcast_near(frame(&SetEntityData { entity_id: m.id, entries: vec![DataEntry::Int(PANDA_UNHAPPY, 32)] }), x, z);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn world() -> std::sync::Arc<Shared> {
        crate::mobs::tests::flat_with_a_player()
    }

    /// Two of these a block apart, in love and ready to have young.
    fn pair(shared: &Shared, kinds: [&str; 2], change: impl Fn(&mut Mob)) {
        for (i, kind) in kinds.into_iter().enumerate() {
            shared.mobs.summon(shared, kind, (30.5 + i as f64, -60.0, 30.5));
        }
        for m in shared.mobs.state().list.iter_mut() {
            (m.love, m.baby, m.rest, m.view.courting) = (600, 0, 0, 60);
            change(m);
        }
    }

    fn count(shared: &Shared, kind: Kind) -> (usize, usize) {
        let state = shared.mobs.state();
        let of = |baby: bool| state.list.iter().filter(|m| m.kind == kind && (m.baby > 0) == baby).count();
        (of(false), of(true))
    }

    #[test]
    fn two_animals_have_one_young_and_leave_some_experience() {
        let shared = world();
        let who = Uuid::from_u128(1);
        pair(&shared, ["cow", "cow"], |_| {});
        let ids: Vec<i32> = shared.mobs.state().list.iter().map(|m| m.id).collect();
        for id in &ids {
            shared.mobs.state().lovers.insert(*id, who);
        }
        shared.mobs.tick(&shared, 1);
        assert_eq!(count(&shared, Kind::Cow), (2, 1));
        assert_eq!(shared.mobs.state().earned.iter().filter(|e| e.1 == "bred_animals").count(), 1, "once for the two");
        assert!(shared.mobs.state().list.iter().filter(|m| m.baby == 0).all(|m| m.love == 0 && m.rest > 5_990));
    }

    #[test]
    fn a_horse_and_a_donkey_have_a_mule_if_tamed_and_well() {
        let shared = world();
        pair(&shared, ["horse", "donkey"], |_| {});
        shared.mobs.tick(&shared, 1);
        assert_eq!(count(&shared, Kind::Mule), (0, 0), "not while wild");
        for m in shared.mobs.state().list.iter_mut() {
            (m.tamed, m.health, m.view.courting) = (true, m.most_health(), 60);
        }
        shared.mobs.tick(&shared, 2);
        assert_eq!(count(&shared, Kind::Mule), (0, 1));
        let state = shared.mobs.state();
        let mule = state.list.iter().find(|m| m.kind == Kind::Mule).unwrap();
        assert!((15.0..=30.0).contains(&mule.most_health()) && mule.health == mule.most_health());
        assert!((0.1125..=0.3375).contains(&mule.marks.speed.unwrap()) && (0.4..=1.0).contains(&mule.marks.jump.unwrap()));
        // Each is told apart when it is kept, as the game writes it.
        let back = Marks::from_game(&Kept::of(mule).to_game(), Kind::Mule);
        assert_eq!((back.speed, back.jump), (mule.marks.speed, mule.marks.jump));
    }

    #[test]
    fn horses_differ_and_foals_fall_between_their_parents() {
        let shared = world();
        let mut rng = Rng(7);
        let speeds: std::collections::BTreeSet<u64> = (0..20).map(|_| make(&shared, Kind::Horse, (30.5, -60.0, 30.5), None, &mut rng)).map(|m| {
            let (speed, jump) = (m.marks.speed.unwrap(), m.marks.jump.unwrap());
            assert!((0.1125..=0.3375).contains(&speed) && (0.4..=1.0).contains(&jump) && (15.0..=30.0).contains(&m.health));
            speed.to_bits()
        }).collect();
        assert!(speeds.len() > 15);
        for _ in 0..1000 {
            let made = between(0.3, 0.33, (0.1125, 0.3375), &mut rng);
            assert!((0.25..=0.3375).contains(&made), "{made}");
        }
    }

    #[test]
    fn sniffers_and_frogs_leave_eggs_and_not_young() {
        let shared = world();
        pair(&shared, ["sniffer", "sniffer"], |_| {});
        shared.mobs.tick(&shared, 1);
        assert_eq!(count(&shared, Kind::Sniffer), (2, 0));
        shared.mobs.state().list.clear();
        // A pool four blocks from two frogs: one goes and lays its spawn on it.
        let water = shared.world.blocks().state_of("water").unwrap();
        for x in 34..=36 {
            for z in 29..=32 {
                shared.edit_block((x, -61, z), water).unwrap();
            }
        }
        pair(&shared, ["frog", "frog"], |_| {});
        shared.mobs.tick(&shared, 2);
        assert_eq!(shared.mobs.state().list.iter().filter(|m| m.view.quirk.egg).count(), 1);
        assert_eq!(count(&shared, Kind::Tadpole), (0, 0));
        let kept = shared.mobs.state().list.iter().find(|m| m.view.quirk.egg).map(|m| Mind::from_game(&Kept::of(m).to_game())).unwrap();
        assert!(kept.egg && kept.rest > 5_990);
        for t in 3..1200 {
            shared.mobs.tick(&shared, t);
        }
        let blocks = shared.world.blocks();
        let spawn = (32..=38).flat_map(|x| (27..=34).map(move |z| (x, z))).filter(|(x, z)| shared.world.block_at(*x, -60, *z).is_some_and(|s| blocks.name_of(s) == "frogspawn")).count();
        assert_eq!(spawn, 1);
    }

    #[test]
    fn pandas_want_bamboo_and_a_blow_ends_love() {
        let shared = world();
        pair(&shared, ["panda", "panda"], |_| {});
        for t in 1..30 {
            shared.mobs.tick(&shared, t);
        }
        // (The first look for it comes within half a second.)
        shared.mobs.state().list.retain(|m| m.baby == 0);
        for m in shared.mobs.state().list.iter_mut() {
            (m.love, m.rest, m.view.courting, m.view.quirk.no_bamboo) = (600, 0, 60, true);
        }
        shared.mobs.tick(&shared, 30);
        assert_eq!(count(&shared, Kind::Panda), (2, 0), "no bamboo");
        shared.edit_block((30, -60, 33), shared.world.blocks().state_of("bamboo").unwrap()).unwrap();
        for t in 31..140 {
            shared.mobs.tick(&shared, t);
        }
        assert_eq!(count(&shared, Kind::Panda), (2, 1));
        shared.mobs.state().list.clear();
        pair(&shared, ["pig", "pig"], |m| m.view.courting = 0);
        let id = shared.mobs.state().list[0].id;
        shared.mobs.harm(&shared, id, 1.0, "player_attack", None, None);
        assert_eq!(shared.mobs.state().list[0].love, 0);
    }

    #[test]
    fn young_grow_by_a_tenth_and_wolf_pups_eat() {
        let shared = world();
        let who = Uuid::from_u128(1);
        shared.mobs.summon(&shared, "wolf", (30.5, -60.0, 30.5));
        let id = shared.mobs.state().list[0].id;
        {
            let m = &mut shared.mobs.state().list[0];
            (m.tamed, m.owner, m.health, m.baby) = (true, Some(who), 40.0, 24_000);
        }
        // Whoever feeds it.
        assert_eq!(shared.mobs.tame_or_sit(&shared, id, Uuid::from_u128(2), Some("beef")), Some(true));
        assert_eq!(shared.mobs.state().list[0].baby, 21_600);
        // One kept young by a golden dandelion does not grow: its owner tells it to sit instead.
        shared.mobs.state().list[0].marks.set |= AGE_LOCKED;
        assert_eq!(shared.mobs.tame_or_sit(&shared, id, who, Some("beef")), Some(false));
        assert_eq!(shared.mobs.state().list[0].baby, 21_600);
    }
}
