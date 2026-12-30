//! Target selectors (`@e[type=cow,distance=..8,limit=1]`), as the game reads them.

use std::sync::Arc;

use uuid::Uuid;

use super::snbt::{self, Reader};
use super::{Res, Source, V3, bare};
use crate::state::Shared;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Who {
    Player,
    Creature,
    /// A dropped item, orb, projectile, lit TNT, falling block, minecart or boat.
    Thing,
    /// A `marker`: a spot with a name and data, which nobody sees.
    Marker,
    /// A frame, painting, armor stand, display or interaction.
    Prop,
}

/// A player, creature, loose thing or marker, as it was when it was found.
#[derive(Clone, Debug)]
pub struct Being {
    pub who: Who,
    pub id: i32,
    pub uuid: Uuid,
    /// Its entity type, without `minecraft:`.
    pub kind: &'static str,
    pub name: String,
    pub pos: V3,
    pub rot: (f32, f32),
    /// How high its eyes are.
    pub eye: f64,
    pub size: (f64, f64),
    pub dim: u8,
    pub tags: Vec<String>,
    pub owner: Option<Uuid>,
    pub riders: Vec<i32>,
    pub mount: Option<i32>,
    pub prey: Option<Uuid>,
    /// Who last struck and who last used an interaction.
    pub touched: (Option<Uuid>, Option<Uuid>),
    /// A player's game mode and points.
    pub mode: i32,
    pub xp: crate::xp::Experience,
    pub goes: Goes,
}

/// How somebody is getting about (known of players; creatures' is in their NBT).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Goes {
    /// Blocks a tick.
    pub speed: V3,
    /// How far they have fallen.
    pub fell: f64,
    pub on_ground: bool,
    pub flying: bool,
    pub gliding: bool,
    pub sprinting: bool,
    pub swimming: bool,
}

impl Being {
    /// What its scores are kept under: a player's name, another's id.
    pub fn holder(&self) -> String {
        if self.who == Who::Player { self.name.clone() } else { self.uuid.to_string() }
    }

    pub fn home(&self, src: &Source) -> Arc<Shared> {
        src.shared.dimension(self.dim)
    }

    /// Somebody, no matter who.
    pub fn nobody() -> Self {
        Self::bare(Who::Player, 0, Uuid::nil(), "player", (0.0, 0.0, 0.0), 0)
    }

    /// Something in flight, for conditions that ask what struck.
    pub fn flying(kind: &'static str, id: i32, pos: V3, dim: u8) -> Self {
        Self::bare(Who::Marker, id, Uuid::nil(), kind, pos, dim)
    }

    pub fn bare(who: Who, id: i32, uuid: Uuid, kind: &'static str, pos: V3, dim: u8) -> Self {
        Self { who, id, uuid, kind, name: title(kind), pos, rot: (0.0, 0.0), eye: 0.0, size: (0.25, 0.25), dim, tags: Vec::new(), owner: None, riders: Vec::new(), mount: None, prey: None, touched: (None, None), mode: 0, xp: Default::default(), goes: Goes::default() }
    }
}

/// `iron_golem` as "Iron Golem". An empty word (a leading, trailing or doubled
/// `_`) has no first byte to capitalise, so it stays empty rather than panic.
pub fn title(kind: &str) -> String {
    kind.split('_').map(|w| w.chars().next().map_or_else(String::new, |first| first.to_ascii_uppercase().to_string() + &w[first.len_utf8()..])).collect::<Vec<_>>().join(" ")
}

/// Every player, wherever they are.
pub fn everyone(shared: &Shared) -> Vec<Being> {
    shared.players.everyone().into_iter().map(|p| player(shared, p)).collect()
}

/// One player, by their id.
pub fn player_of(shared: &Shared, uuid: Uuid) -> Option<Being> {
    shared.players.someone(uuid).map(|p| player(shared, p))
}

fn player(shared: &Shared, (uuid, id, name, v, pos, xp): crate::players::Someone) -> Being {
    Being {
        name,
        rot: (super::wrap(v.yaw), v.pitch),
        eye: 1.62,
        size: (0.6, 1.8),
        tags: shared.script.tags_of(uuid),
        mode: v.game_mode,
        xp,
        goes: v.goes,
        ..Being::bare(Who::Player, id, uuid, "player", pos, v.dim)
    }
}

pub fn creature(m: crate::mobs::script::Seen, dim: u8) -> Being {
    Being {
        name: m.name.unwrap_or_else(|| title(m.kind)),
        rot: (super::wrap(m.yaw), 0.0),
        eye: m.eye,
        size: m.size,
        tags: m.tags,
        owner: m.owner,
        riders: m.riders,
        mount: m.mount,
        prey: m.prey,
        ..Being::bare(Who::Creature, m.id, m.uuid, m.kind, m.pos, dim)
    }
}

fn prop(p: crate::props::Seen, dim: u8) -> Being {
    Being { name: p.name.unwrap_or_else(|| title(p.kind)), rot: (super::wrap(p.rot.0), p.rot.1), eye: p.eye, size: p.size, tags: p.tags, riders: p.riders, mount: p.mount, touched: p.touched, ..Being::bare(Who::Prop, p.id, p.uuid, p.kind, p.pos, dim) }
}

fn thing(t: crate::things::Seen, dim: u8) -> Being {
    Being { name: t.name.unwrap_or_else(|| title(t.kind)), rot: (super::wrap(t.rot.0), t.rot.1), eye: t.size.1 * 0.85, size: t.size, tags: t.tags, owner: t.owner, riders: t.riders, ..Being::bare(Who::Thing, t.id, t.uuid, t.kind, t.pos, dim) }
}

/// Everything but the players in a dimension, or all of one entity type.
pub fn others(shared: &Shared, only: Option<&str>) -> Vec<Being> {
    let dim = shared.dim;
    let mut out: Vec<Being> = shared.props.seen(only).into_iter().map(|p| prop(p, dim)).collect();
    if only.is_some_and(|k| crate::props::Kind::named(k).is_some()) {
        return out;
    }
    out.extend(shared.mobs.seen().into_iter().map(|m| creature(m, dim)));
    out.extend(crate::things::seen(shared).into_iter().map(|t| thing(t, dim)));
    out.extend(shared.script.markers(dim).into_iter().map(|m| Being { tags: m.tags(), rot: m.rot, size: (0.0, 0.0), name: m.name(), ..Being::bare(Who::Marker, m.id, m.uuid, "marker", m.pos, dim) }));
    out
}

/// Everything but players that touches a box of whole blocks.
pub fn within(shared: &Shared, lo: super::Cell, hi: super::Cell) -> Vec<Being> {
    let touches = |at: f64, long: f64, lo: i32, hi: i32| at < f64::from(hi) + 1.0 && at + long > f64::from(lo) || (at >= f64::from(lo) && at < f64::from(hi) + 1.0);
    let mut all = others(shared, None);
    all.retain(|b| {
        let (wide, tall) = b.size;
        touches(b.pos.0 - wide / 2.0, wide, lo.0, hi.0) && touches(b.pos.1, tall, lo.1, hi.1) && touches(b.pos.2 - wide / 2.0, wide, lo.2, hi.2)
    });
    all
}

/// Whoever has an entity id in a dimension, if anybody.
pub fn one_with(shared: &Shared, id: i32) -> Option<Being> {
    let dim = shared.dim;
    let player = || everyone(shared).into_iter().find(|p| p.id == id && p.dim == dim);
    let mob = || shared.mobs.seen_one(id).map(|m| creature(m, dim));
    let held = || shared.props.seen_one(id).map(|p| prop(p, dim));
    player().or_else(mob).or_else(held).or_else(|| crate::things::seen_one(shared, id).map(|t| thing(t, dim)))
}

/// A being as it is now, if it is still there.
fn afresh(src: &Source, b: &Being) -> Option<Being> {
    match b.who {
        Who::Player => everyone(&src.shared).into_iter().find(|p| p.uuid == b.uuid),
        Who::Creature => b.home(src).mobs.seen_one(b.id).map(|m| creature(m, b.dim)).or_else(|| again(src, b.uuid)),
        Who::Prop => b.home(src).props.seen_one(b.id).map(|p| prop(p, b.dim)).or_else(|| again(src, b.uuid)),
        Who::Thing => crate::things::seen_one(&b.home(src), b.id).map(|t| thing(t, b.dim)).or_else(|| again(src, b.uuid)),
        Who::Marker => again(src, b.uuid),
    }
}

/// Whatever has this entity id or uuid now, for those that need it afresh.
pub fn again(src: &Source, uuid: Uuid) -> Option<Being> {
    everyone(&src.shared).into_iter().chain(src.shared.dimensions().iter().flat_map(|d| others(d, None))).find(|b| b.uuid == uuid)
}

pub fn by_id(src: &Source, dim: u8, id: i32) -> Option<Being> {
    everyone(&src.shared).into_iter().chain(others(&src.shared.dimension(dim), None)).find(|b| b.id == id)
}

/// A range such as `5`, `..8` or `1..`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Range(pub Option<f64>, pub Option<f64>);

impl Range {
    pub fn parse(text: &str) -> Res<Self> {
        let num = |t: &str| -> Res<Option<f64>> { if t.is_empty() { Ok(None) } else { t.parse().map(Some).map_err(|_| format!("! Not a range: {text}")) } };
        let range = match text.split_once("..") {
            Some((a, b)) => Self(num(a)?, num(b)?),
            None => Self(num(text)?, num(text)?),
        };
        match range {
            Self(None, None) => Err(format!("! Not a range: {text}")),
            Self(Some(a), Some(b)) if a > b => Err(format!("! The range {text} is the wrong way round")),
            _ => Ok(range),
        }
    }

    pub fn holds(self, n: f64) -> bool {
        self.0.is_none_or(|a| n >= a) && self.1.is_none_or(|b| n <= b)
    }

    /// The same for angles, which go round. An open end reaches the clamp at ±180,
    /// not 0: `y_rotation=..0` covers the whole lower half, not just 0 degrees.
    fn holds_angle(self, n: f64) -> bool {
        let wrap = |a: f64| (a + 180.0).rem_euclid(360.0) - 180.0;
        let clamp = |a: f64| a.clamp(-180.0, 180.0);
        let n = wrap(n);
        match (self.0, self.1) {
            (None, None) => true,
            (None, Some(b)) => n <= clamp(b),
            (Some(a), None) => n >= clamp(a),
            (Some(a), Some(b)) => {
                let (a, b) = (wrap(a), wrap(b));
                if a > b { n >= a || n <= b } else { n >= a && n <= b }
            }
        }
    }
}

/// Whether a `type=` option lets a selector search non-player entities.
/// `@a`, `@p` and `@r` are player-only in Java Edition: `includesEntities`
/// stays false even when `type=cow` narrows the type filter.
fn includes_non_players(kind: char, name: &str, no: bool) -> bool {
    !matches!(kind, 'a' | 'p' | 'r') && name != "player" && !no
}

type Test = Box<dyn Fn(&Being) -> bool>;

fn draw(n: usize) -> usize {
    crate::enchant::chance(n.max(1) as u32) as usize
}

/// Everything a selector, a name or a uuid means now (nothing, where it means nobody).
pub fn read(src: &Source, r: &mut Reader<'_>) -> Res<Vec<Being>> {
    r.space();
    if !r.eat('@') {
        let name = match r.quoted()? {
            Some(n) => n,
            None => super::word(r, "Who it is for")?.to_owned(),
        };
        if let Ok(uuid) = Uuid::parse_str(&name) {
            return Ok(again(src, uuid).into_iter().collect());
        }
        let found: Vec<Being> = everyone(&src.shared).into_iter().filter(|b| b.name.eq_ignore_ascii_case(&name)).collect();
        return if found.is_empty() { Err(crate::lang::tr_with("no_player", &[("name", &name)])) } else { Ok(found) };
    }
    let kind = r.next().ok_or("! A selector is @a, @e, @n, @p, @r or @s")?;
    if !matches!(kind, 'a' | 'e' | 'n' | 'p' | 'r' | 's') {
        return Err(format!("! There is no selector @{kind}"));
    }
    let mut only_players = matches!(kind, 'a' | 'p' | 'r');
    let mut limit = if matches!(kind, 'n' | 'p' | 'r' | 's') { 1 } else { usize::MAX };
    let mut sort = match kind {
        'n' | 'p' => "nearest",
        'r' => "random",
        _ => "arbitrary",
    }.to_owned();
    let mut only: Option<String> = None;
    let (mut at, mut far, mut size) = ((None, None, None), None, (None, None, None));
    // (Reading all of a creature's NBT is slow: only those that pass the rest are asked.)
    let (mut tests, mut slow): (Vec<Test>, Vec<Test>) = Default::default();
    if r.eat('[') {
        loop {
            r.space();
            if r.eat(']') {
                break;
            }
            let key = r.string()?;
            r.space();
            r.expect('=').map_err(|_| format!("! Expected a value for {key}"))?;
            r.space();
            let not = |r: &mut Reader<'_>| {
                let no = r.eat('!');
                r.space();
                no
            };
            let num = |r: &mut Reader<'_>| -> Res<f64> { r.plain().parse().map_err(|_| format!("! {key} needs a number")) };
            match key.as_str() {
                "x" => at.0 = Some(num(r)?),
                "y" => at.1 = Some(num(r)?),
                "z" => at.2 = Some(num(r)?),
                "dx" => size.0 = Some(num(r)?),
                "dy" => size.1 = Some(num(r)?),
                "dz" => size.2 = Some(num(r)?),
                "distance" => far = Some(Range::parse(r.plain())?),
                "limit" => limit = Some(num(r)? as usize).filter(|n| *n > 0).ok_or("! limit must be at least 1")?,
                "sort" => {
                    sort = r.plain().to_owned();
                    if !matches!(sort.as_str(), "nearest" | "furthest" | "random" | "arbitrary") {
                        return Err(format!("! There is no sort {sort} (nearest, furthest, random, arbitrary)"));
                    }
                }
                "level" => {
                    let range = Range::parse(r.plain())?;
                    only_players = true;
                    tests.push(Box::new(move |b| range.holds(f64::from(b.xp.level))));
                }
                "x_rotation" => {
                    let range = Range::parse(r.plain())?;
                    tests.push(Box::new(move |b| range.holds_angle(f64::from(b.rot.1))));
                }
                "y_rotation" => {
                    let range = Range::parse(r.plain())?;
                    tests.push(Box::new(move |b| range.holds_angle(f64::from(b.rot.0))));
                }
                "gamemode" => {
                    let no = not(r);
                    let mode = r.plain();
                    let mode = ["survival", "creative", "adventure", "spectator"].iter().position(|m| *m == mode).ok_or_else(|| format!("! There is no game mode {mode}"))? as i32;
                    only_players = true;
                    tests.push(Box::new(move |b| (b.mode == mode) != no));
                }
                "type" => {
                    let no = not(r);
                    let name = r.id();
                    if let Some(tag) = name.strip_prefix('#') {
                        let kinds = src.shared.script.packs().tag("entity_type", tag).ok_or_else(|| format!("! There is no entity type tag #{tag}"))?;
                        tests.push(Box::new(move |b| kinds.iter().any(|k| k == b.kind) != no));
                    } else {
                        let name = bare(name).to_owned();
                        if name.is_empty() {
                            return Err("! type needs an entity type".to_owned());
                        }
                        if includes_non_players(kind, &name, no) {
                            only = Some(name.clone());
                        }
                        tests.push(Box::new(move |b| (b.kind == name) != no));
                    }
                }
                "name" => {
                    let no = not(r);
                    let name = r.string()?;
                    tests.push(Box::new(move |b| (b.name == name) != no));
                }
                "tag" => {
                    let no = not(r);
                    let tag = r.plain().to_owned();
                    tests.push(Box::new(move |b| if tag.is_empty() { b.tags.is_empty() != no } else { b.tags.contains(&tag) != no }));
                }
                "team" => {
                    let no = not(r);
                    let (team, shared) = (r.plain().to_owned(), src.shared.clone());
                    tests.push(Box::new(move |b| (shared.scoreboard.team_of(&b.holder()).map(|t| t.0).unwrap_or_default() == team) != no));
                }
                "nbt" => {
                    let no = not(r);
                    let (want, src) = (r.tag()?, src.clone());
                    slow.push(Box::new(move |b| super::data::being_nbt(&src, b).is_some_and(|have| snbt::covers(&want, &have)) != no));
                }
                "scores" => {
                    for (objective, range) in pairs(r, |r| Range::parse(r.plain()))? {
                        let shared = src.shared.clone();
                        tests.push(Box::new(move |b| shared.scoreboard.get(&b.holder(), &objective).is_some_and(|s| range.holds(f64::from(s)))));
                    }
                }
                "advancements" => {
                    only_players = true;
                    let truth = |w: &str| match w {
                        "true" => Ok(true),
                        "false" => Ok(false),
                        w => Err(format!("! {w}? Use true or false")),
                    };
                    let wanted = pairs(r, |r| if r.peek() == Some('{') { pairs(r, |r| truth(r.plain())).map(Err) } else { truth(r.plain()).map(Ok) })?;
                    for (id, want) in wanted {
                        let shared = src.shared.clone();
                        tests.push(Box::new(move |b| match &want {
                            Ok(want) => shared.advancements.has(&shared, b.uuid, bare(&id)) == Some(*want),
                            Err(each) => each.iter().all(|(c, want)| shared.advancements.has_part(&shared, b.uuid, bare(&id), c) == *want),
                        }));
                    }
                }
                "predicate" => {
                    let no = not(r);
                    let id = super::full(r.id());
                    let test = super::packs::predicate(&src.shared, &id).ok_or_else(|| format!("! There is no predicate {id}"))?;
                    let src = src.clone();
                    tests.push(Box::new(move |b| super::packs::holds(&test, &src.at(b)) != no));
                }
                other => return Err(format!("! There is no selector option {other}")),
            }
            r.space();
            if !r.eat(',') {
                r.expect(']').map_err(|_| "! The selector's bracket is never closed".to_owned())?;
                break;
            }
        }
    }
    if r.peek().is_some_and(|c| !c.is_whitespace()) {
        return Err(format!("! Not expected after the selector: {}", r.rest()));
    }
    let centre = (at.0.unwrap_or(src.pos.0), at.1.unwrap_or(src.pos.1), at.2.unwrap_or(src.pos.2));
    let boxed = size.0.is_some() || size.1.is_some() || size.2.is_some();
    // Naming a place keeps it to the source's own dimension.
    let near = at.0.is_some() || at.1.is_some() || at.2.is_some() || far.is_some() || boxed || matches!(kind, 'p' | 'n');
    let d2 = |b: &Being| (b.pos.0 - centre.0).powi(2) + (b.pos.1 - centre.1).powi(2) + (b.pos.2 - centre.2).powi(2);
    let mut found: Vec<Being> = if kind == 's' {
        src.being.as_ref().and_then(|b| afresh(src, b)).into_iter().collect()
    } else {
        let mut all = everyone(&src.shared);
        if !only_players {
            for dim in src.shared.dimensions().iter().filter(|d| !near || d.dim == src.shared.dim) {
                all.extend(others(dim, only.as_deref()));
            }
        }
        all
    };
    let span = |from: f64, by: Option<f64>| { let by = by.unwrap_or(0.0); (from + by.min(0.0), from + by.max(0.0) + 1.0) };
    let (bx, by, bz) = (span(centre.0, size.0), span(centre.1, size.1), span(centre.2, size.2));
    found.retain(|b| {
        (!near || b.dim == src.shared.dim)
            && far.is_none_or(|f: Range| f.holds(d2(b).sqrt()))
            && (!boxed || (b.pos.0 + b.size.0 / 2.0 > bx.0 && b.pos.0 - b.size.0 / 2.0 < bx.1 && b.pos.1 + b.size.1 > by.0 && b.pos.1 < by.1 && b.pos.2 + b.size.0 / 2.0 > bz.0 && b.pos.2 - b.size.0 / 2.0 < bz.1))
            && tests.iter().chain(&slow).all(|t| t(b))
    });
    match sort.as_str() {
        "nearest" => found.sort_by(|a, b| d2(a).total_cmp(&d2(b))),
        "furthest" => found.sort_by(|a, b| d2(b).total_cmp(&d2(a))),
        "random" => for i in (1..found.len()).rev() {
            found.swap(i, draw(i + 1));
        },
        _ => found.sort_by_key(|b| b.id),
    }
    found.truncate(limit);
    Ok(found)
}

/// `{a=..5,b=true}`.
fn pairs<T>(r: &mut Reader<'_>, value: impl Fn(&mut Reader<'_>) -> Res<T>) -> Res<Vec<(String, T)>> {
    r.expect('{')?;
    let mut out = Vec::new();
    loop {
        r.space();
        if r.eat('}') {
            return Ok(out);
        }
        let key = r.id().to_owned();
        r.space();
        r.expect('=')?;
        r.space();
        out.push((key, value(r)?));
        r.space();
        if !r.eat(',') {
            r.expect('}')?;
            return Ok(out);
        }
    }
}

impl Source {
    /// This source where a being is, run by it.
    pub fn at(&self, b: &Being) -> Self {
        Self { shared: b.home(self), pos: b.pos, rot: b.rot, ..self.with(b.clone()) }
    }
}

#[cfg(test)]
mod tests {
    use super::{Range, includes_non_players, title};

    #[test]
    fn titles_survive_empty_words() {
        assert_eq!(title("iron_golem"), "Iron Golem");
        assert_eq!(title("player"), "Player");
        assert_eq!(title("_oak"), " Oak");
        assert_eq!(title("oak_"), "Oak ");
        assert_eq!(title("a__b"), "A  B");
        assert_eq!(title(""), "");
    }

    #[test]
    fn rotation_ranges_reach_the_open_end() {
        let lower = Range::parse("..0").unwrap();
        assert!(lower.holds_angle(-180.0));
        assert!(lower.holds_angle(-45.0));
        assert!(lower.holds_angle(0.0));
        assert!(!lower.holds_angle(45.0));

        let negative = Range::parse("..-45").unwrap();
        assert!(negative.holds_angle(-90.0));
        assert!(!negative.holds_angle(-10.0));
        assert!(!negative.holds_angle(45.0));

        let upper = Range::parse("90..").unwrap();
        assert!(upper.holds_angle(120.0));
        assert!(!upper.holds_angle(45.0));

        // 270° wraps to -90°, so 90..270 is the wrapped range through 180°.
        let wrapped = Range::parse("90..270").unwrap();
        assert!(wrapped.holds_angle(120.0));
        assert!(wrapped.holds_angle(-120.0));
        assert!(!wrapped.holds_angle(0.0));
    }

    #[test]
    fn player_selectors_stay_player_only_with_type() {
        for kind in ['a', 'p', 'r'] {
            assert!(!includes_non_players(kind, "cow", false));
            assert!(!includes_non_players(kind, "player", false));
            assert!(!includes_non_players(kind, "cow", true));
        }
        for kind in ['e', 'n', 's'] {
            assert!(includes_non_players(kind, "cow", false));
            assert!(!includes_non_players(kind, "player", false));
            assert!(!includes_non_players(kind, "cow", true));
        }
    }
}
