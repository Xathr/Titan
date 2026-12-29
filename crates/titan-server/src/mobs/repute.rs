//! What villagers think of players: what they saw them do and heard from one another
//! (`GossipContainer`), which their prices go by and iron golems defend them by, and when
//! they restock.

use super::{ANGRY_TICKS, DataEntry, EntityEvent, EntitySound, Kind, Mob, Mobs, PLAYER_MADE, Rng, SetEntityData, Shared, Uuid, cell, frame, in_sight, sound_source};

/// The kinds of gossip.
pub(super) const MAJOR_NEGATIVE: u8 = 0;
pub(super) const MINOR_NEGATIVE: u8 = 1;
pub(super) const MINOR_POSITIVE: u8 = 2;
pub(super) const MAJOR_POSITIVE: u8 = 3;
pub(super) const TRADING: u8 = 4;

/// A kind of gossip (`GossipType`): its name, what each point of it is worth, the most of it
/// there is, and how much of it goes in a day and on the way to another villager.
struct Talk(&'static str, i32, i32, i32, i32);
const TALK: [Talk; 5] = [Talk("major_negative", -5, 100, 10, 10), Talk("minor_negative", -1, 200, 20, 20), Talk("minor_positive", 1, 25, 1, 5), Talk("major_positive", 5, 20, 0, 20), Talk("trading", 1, 25, 2, 20)];

/// Less than this is forgotten.
const FORGOTTEN: i32 = 2;
/// What a player's name must sink to for the golems to go for them.
const HATED: i32 = -100;

/// A villager's dealings with players.
#[derive(Clone, Debug, PartialEq, Default)]
pub(super) struct Dealings {
    /// What it has heard: of whom, which kind, how much.
    heard: Vec<(Uuid, u8, i32)>,
    /// When its gossip last faded, and when it last restocked and how often since the day began.
    faded: i64,
    restocked: i64,
    pub(super) restocks: u8,
    /// The day it last looked whether to restock (not saved), and when it last said yes or no.
    looked: i64,
    voiced: Option<i64>,
}

impl Dealings {
    pub(super) fn reputation(&self, who: Uuid) -> i32 {
        self.heard.iter().filter(|h| h.0 == who).map(|h| h.2 * TALK[usize::from(h.1)].1).sum()
    }

    pub(super) fn add(&mut self, who: Uuid, kind: u8, more: i32) {
        let most = TALK[usize::from(kind)].2;
        match self.heard.iter_mut().find(|h| h.0 == who && h.1 == kind) {
            Some(h) => h.2 = (h.2 + more).min(most),
            None => self.heard.push((who, kind, more.min(most))),
        }
        self.heard.retain(|h| h.2 >= FORGOTTEN);
    }

    /// Up to ten things another has heard, the weightier the likelier, each a little less sure.
    fn hear(&mut self, other: &[(Uuid, u8, i32)], rng: &mut Rng) {
        let weight = |h: &(Uuid, u8, i32)| (h.2 * TALK[usize::from(h.1)].1).unsigned_abs() as u64;
        let all: u64 = other.iter().map(weight).sum();
        for _ in 0..if all > 0 { 10 } else { 0 } {
            let mut at = rng.next() % all;
            let Some(told) = other.iter().find(|h| {
                let here = at < weight(h);
                at = at.saturating_sub(weight(h));
                here
            }) else { continue };
            let left = told.2 - TALK[usize::from(told.1)].4;
            if left < FORGOTTEN {
                continue;
            }
            match self.heard.iter_mut().find(|h| (h.0, h.1) == (told.0, told.1)) {
                Some(h) => h.2 = h.2.max(left),
                None => self.heard.push((told.0, told.1, left)),
            }
        }
    }

    /// Gossip fades a little every day.
    pub(super) fn fade(&mut self, now: i64) {
        if self.faded == 0 {
            self.faded = now;
        } else if now >= self.faded + 24_000 {
            self.faded = now;
            for h in &mut self.heard {
                h.2 -= TALK[usize::from(h.1)].3;
            }
            self.heard.retain(|h| h.2 >= FORGOTTEN);
        }
    }

    /// At its workstation, a villager restocks what has sold: at once on a new day, and once more
    /// two minutes or later after that (`Villager.shouldRestock`).
    pub(super) fn restock(&mut self, trader: &mut crate::trades::Trader, now: i64, day: i64) {
        let fresh = now > self.restocked + 12_000 || self.looked > 0 && day > self.looked;
        self.looked = day;
        if fresh {
            self.restocked = now;
            trader.catch_up(2 - i32::from(self.restocks.min(2)));
            self.restocks = 0;
        }
        let may = self.restocks == 0 || self.restocks < 2 && now > self.restocked + 2400;
        if may && trader.offers.iter().any(|o| o.uses > 0) {
            trader.restock();
            self.restocked = now;
            self.restocks += 1;
        }
    }

    pub(super) fn to_game(&self) -> Vec<(String, crate::nbt::Tag)> {
        use crate::nbt::{Tag, compound};
        let id = |u: Uuid| {
            let v = u.as_u128();
            Tag::IntArray(vec![(v >> 96) as i32, (v >> 64) as i32, (v >> 32) as i32, v as i32])
        };
        let heard = self.heard.iter().map(|h| compound([("Target", id(h.0)), ("Type", Tag::String(TALK[usize::from(h.1)].0.to_owned())), ("Value", Tag::Int(h.2))])).collect();
        vec![("Gossips".to_owned(), Tag::List(heard)), ("LastRestock".to_owned(), Tag::Long(self.restocked)), ("LastGossipDecay".to_owned(), Tag::Long(self.faded)), ("RestocksToday".to_owned(), Tag::Int(i32::from(self.restocks)))]
    }

    pub(super) fn from_game(tag: &crate::nbt::Tag) -> Option<Box<Self>> {
        use crate::nbt::Tag;
        let number = |t: &Tag, key: &str| t.get(key).and_then(crate::script::snbt::number).unwrap_or(0.0);
        let heard = tag.get("Gossips").and_then(Tag::as_list).unwrap_or(&[]).iter().filter_map(|h| {
            let who = match h.get("Target")? {
                Tag::IntArray(v) if v.len() == 4 => Uuid::from_u128(v.iter().fold(0u128, |a, &p| (a << 32) | u128::from(p as u32))),
                _ => return None,
            };
            let kind = TALK.iter().position(|t| Some(t.0) == h.get("Type").and_then(Tag::as_str))?;
            Some((who, kind as u8, number(h, "Value").clamp(0.0, f64::from(TALK[kind].2)) as i32))
        });
        let all = Self { heard: heard.collect(), faded: number(tag, "LastGossipDecay") as i64, restocked: number(tag, "LastRestock") as i64, restocks: number(tag, "RestocksToday").clamp(0.0, 2.0) as u8, ..Self::default() };
        (all != Self::default()).then(|| Box::new(all))
    }
}

/// What a villager has to do with players, kept from its first dealing on.
pub(super) fn of(m: &mut Mob) -> &mut Dealings {
    m.view.dealings.get_or_insert_default()
}

/// Whoever cured a zombie villager is well thought of for good.
pub(super) fn cured_by(dealings: &mut Option<Box<Dealings>>, who: Uuid) {
    let d = dealings.get_or_insert_default();
    d.add(who, MAJOR_POSITIVE, 20);
    d.add(who, MINOR_POSITIVE, 25);
}

/// One villager tells another what it has heard.
pub(super) fn tell(list: &mut [Mob], from: usize, to: usize, rng: &mut Rng) {
    let Some(heard) = list[from].view.dealings.as_ref().map(|d| d.heard.clone()).filter(|h| !h.is_empty()) else { return };
    of(&mut list[to]).hear(&heard, rng);
}

/// The villagers that saw one of them killed.
pub(super) fn saw_murder(shared: &Shared, list: &mut [Mob], at: (f64, f64, f64), who: Uuid) {
    let eye = |p: (f64, f64, f64)| (p.0, p.1 + 1.62, p.2);
    for m in list.iter_mut().filter(|m| m.kind == Kind::Villager && m.dead == 0) {
        if (m.pos.0 - at.0).abs() <= 16.6 && (m.pos.1 - at.1).abs() <= 17.0 && (m.pos.2 - at.2).abs() <= 16.6 && in_sight(shared, eye(at), eye(m.pos)) {
            of(m).add(who, MAJOR_NEGATIVE, 25);
        }
    }
}

/// Where a villager is, and the players it hates.
type Hated = ((f64, f64, f64), Vec<Uuid>);

/// The players each villager would have a golem see to, and where it is.
pub(super) fn hated(list: &[Mob]) -> Vec<Hated> {
    let foes = |d: &Dealings| {
        let mut all: Vec<Uuid> = d.heard.iter().filter(|h| h.1 <= MINOR_NEGATIVE).map(|h| h.0).collect();
        all.sort_unstable();
        all.dedup();
        all.retain(|w| d.reputation(*w) <= HATED);
        all
    };
    list.iter().filter(|m| m.kind == Kind::Villager && m.dead == 0).filter_map(|m| Some((m.pos, foes(m.view.dealings.as_ref()?)))).filter(|h| !h.1.is_empty()).collect()
}

/// An iron golem goes for a player close by whom a villager close by hates
/// (`DefendVillageTargetGoal`), but never one somebody built.
pub(super) fn defend(m: &mut Mob, hated: &[Hated], targets: &[(Uuid, (f64, f64, f64))]) {
    if m.marks.has(PLAYER_MADE) {
        (m.angry, m.prey, m.view.grudge) = (0, None, None);
        return;
    }
    let near = |p: &(f64, f64, f64)| (p.0 - m.pos.0).abs() <= 11.0 && (p.1 - m.pos.1).abs() <= 9.7 && (p.2 - m.pos.2).abs() <= 11.0;
    let foe = hated.iter().filter(|h| near(&h.0)).flat_map(|h| &h.1).find(|w| targets.iter().any(|t| t.0 == **w && near(&t.1)));
    if let Some(&foe) = foe.filter(|w| m.prey != Some(**w)) {
        (m.angry, m.prey, m.view.grudge, m.unseen) = (ANGRY_TICKS, Some(foe), Some(foe), 0);
    }
}

impl Mobs {
    /// What a villager thinks of a player.
    pub fn reputation(&self, villager: i32, who: Uuid) -> i32 {
        self.with(villager, |m| m.view.dealings.as_ref().map_or(0, |d| d.reputation(who))).unwrap_or(0)
    }

    /// A trader says yes or no to what lies in its trading window, once a second at most;
    /// `None` for a trade just made, after which it keeps quiet as long.
    pub fn answer(&self, shared: &Shared, trader: i32, pleased: Option<bool>) {
        let now = shared.world_ticks();
        let said = self.with(trader, |m| {
            let last = &mut of(m).voiced;
            if pleased.is_some() && last.is_some_and(|t| now - t <= 20) {
                return None;
            }
            *last = Some(now);
            let who = if m.kind == Kind::WanderingTrader { "wandering_trader" } else { "villager" };
            Some((format!("entity.{who}.{}", if pleased? { "yes" } else { "no" }), m.pos))
        });
        if let Some((name, at)) = said.flatten() {
            if let Some(sound) = crate::sounds::id(&name) {
                shared.players.broadcast_near(frame(&EntitySound { sound, source: sound_source::NEUTRAL, entity_id: trader, volume: 1.0, pitch: 1.0 }), cell(at.0), cell(at.2));
            }
        }
    }
}

/// A villager shakes its head.
pub(super) fn shake(shared: &Shared, m: &Mob) {
    shared.players.broadcast_near(frame(&SetEntityData { entity_id: m.id, entries: vec![DataEntry::Int(18, 40)] }), cell(m.pos.0), cell(m.pos.2));
}

/// A villager struck by a player remembers it, angry.
pub(super) fn struck(shared: &Shared, m: &mut Mob, who: Uuid) {
    of(m).add(who, MINOR_NEGATIVE, 25);
    if m.health > 0.0 {
        shared.players.broadcast_near(frame(&EntityEvent { entity_id: m.id, event: 13 }), cell(m.pos.0), cell(m.pos.2));
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::flat_with_a_player;
    use super::super::{make, Rng};
    use super::*;

    const AMY: Uuid = Uuid::from_u128(1);

    /// Amy strikes a creature from beside it.
    fn strike(shared: &Shared, id: i32, damage: f32) -> bool {
        let at = shared.mobs.with(id, |m| {
            m.hurt = 0;
            m.pos
        });
        shared.mobs.attack_with(shared, at.unwrap(), (AMY, 99), id, damage, &crate::menu::Stack::EMPTY, 0.0, 0.0)
    }

    #[test]
    fn gossip_adds_up_fades_and_travels() {
        let mut d = Dealings::default();
        cured_by(&mut None, AMY);
        for _ in 0..20 {
            d.add(AMY, TRADING, 2);
        }
        assert_eq!(d.reputation(AMY), 25, "no more than twenty-five for trading");
        d.add(AMY, MAJOR_NEGATIVE, 25);
        assert_eq!(d.reputation(AMY), -100);
        // Told on, ten of the bad is lost and too much of the good to be worth it.
        let mut other = Dealings::default();
        other.hear(&d.heard, &mut Rng(5));
        assert!([-75, -70].contains(&other.reputation(AMY)), "{}", other.reputation(AMY));
        d.fade(1);
        d.fade(24_000);
        assert_eq!(d.reputation(AMY), -100, "not a day yet");
        d.fade(24_001);
        assert_eq!(d.reputation(AMY), 23 - 75);
        let saved = crate::nbt::Tag::Compound(d.to_game());
        assert_eq!(*Dealings::from_game(&saved).unwrap(), d);
    }

    #[test]
    fn a_golem_strikes_back_and_defends_its_village_but_not_if_built() {
        for built in [false, true] {
            let shared = flat_with_a_player();
            shared.players.set_game_mode("Near", 0);
            let mut rng = Rng(9);
            let at = shared.players.targets()[0].1;
            let mut golem = make(&shared, Kind::IronGolem, (at.0 + 1.5, at.1, at.2), Some((0, 0)), &mut rng);
            if built {
                golem.marks.set |= PLAYER_MADE;
            }
            let id = golem.id;
            shared.mobs.state().list.push(golem);
            let who = shared.players.targets()[0].0;
            assert!(strike(&shared, id, 1.0));
            let after = |id: i32| shared.mobs.with(id, |m| m.prey).unwrap();
            shared.mobs.tick(&shared, 1);
            assert_eq!(after(id), (!built).then_some(who));
            // Another, unhurt, beside a villager that saw enough.
            let golem = make(&shared, Kind::IronGolem, (at.0 + 3.0, at.1, at.2), Some((0, 0)), &mut rng);
            let mut villager = make(&shared, Kind::Villager, (at.0, at.1, at.2 + 3.0), Some((0, 0)), &mut rng);
            for _ in 0..4 {
                struck(&shared, &mut villager, who);
            }
            let id = golem.id;
            let mut golem = golem;
            if built {
                golem.marks.set |= PLAYER_MADE;
            }
            shared.mobs.state().list.extend([golem, villager]);
            shared.mobs.tick(&shared, 2);
            assert_eq!(after(id), (!built).then_some(who));
        }
    }

    #[test]
    fn those_who_see_a_villager_killed_think_the_worse_of_it() {
        let shared = flat_with_a_player();
        let mut rng = Rng(9);
        let who = AMY;
        let [victim, near, far] = [6.5, 9.5, 40.5].map(|x| make(&shared, Kind::Villager, (x, -60.0, 6.5), Some((0, 0)), &mut rng));
        let ids = [victim.id, near.id, far.id];
        shared.mobs.state().list.extend([victim, near, far]);
        assert!(strike(&shared, ids[0], 1.0));
        assert_eq!(shared.mobs.reputation(ids[0], who), -25);
        assert!(strike(&shared, ids[0], 100.0));
        assert_eq!((shared.mobs.reputation(ids[1], who), shared.mobs.reputation(ids[2], who)), (-125, 0));
    }

    #[test]
    fn it_restocks_twice_a_day_with_a_rest_between() {
        let farmer = crate::trades::PROFESSIONS.iter().position(|p| *p == "farmer").unwrap() as u8;
        let mut trader = crate::trades::Trader::new(farmer, &mut |n| n - 1, &mut crate::trades::Plains);
        let mut d = Dealings::default();
        let most = trader.offers[0].trade.max_uses;
        let mut sold = |d: &mut Dealings, now: i64| {
            trader.offers[0].uses = most;
            d.restock(&mut trader, now, now / 24_000);
            (trader.offers[0].uses, trader.offers[0].demand)
        };
        assert_eq!(sold(&mut d, 3000), (0, most));
        assert_eq!(sold(&mut d, 5000), (most, most), "too soon");
        assert_eq!(sold(&mut d, 5401), (0, most * 2));
        assert_eq!(sold(&mut d, 9000), (most, most * 2), "twice a day");
        assert_eq!(sold(&mut d, 26_000), (0, most * 3), "a new day");
        assert_eq!(d.restocks, 1);
    }
}
