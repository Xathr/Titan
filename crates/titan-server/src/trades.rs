//! Villager trades, from the game's own trade lists (`data/trades.txt`, made
//! by `titan-datagen` from `trade_set` and `villager_trade`).
//!
//! A villager with a job gets a few offers of its level when it takes the
//! job and more each time it levels up, by trading. Offers run out after so
//! many uses and come back twice a day.

use std::sync::OnceLock;

use serde_json::Value;

use crate::components::Patch;
use crate::menu::Stack;
use crate::script::loot::{self, Case};

/// The professions, as the `minecraft:villager_profession` registry numbers them.
pub const PROFESSIONS: [&str; 16] = ["none", "armorer", "butcher", "cartographer", "cleric", "farmer", "fisherman", "fletcher", "leatherworker", "librarian", "mason", "nitwit", "shepherd", "toolsmith", "weaponsmith", "wandering_trader"];

/// The wandering trader, kept with the jobs though it is not one: its three
/// "levels" are what it buys, its common wares and its rarer ones.
pub const WANDERING: u8 = 15;

/// The experience a villager needs for each level after the first (`VillagerData`).
const LEVEL_XP: [u32; 4] = [10, 70, 150, 250];

/// The block a villager works at, and the job it gives.
pub fn profession_of_workstation(block: &str) -> Option<u8> {
    let name = match block {
        "blast_furnace" => "armorer",
        "smoker" => "butcher",
        "cartography_table" => "cartographer",
        "brewing_stand" => "cleric",
        "composter" => "farmer",
        "barrel" => "fisherman",
        "fletching_table" => "fletcher",
        "cauldron" | "water_cauldron" | "lava_cauldron" | "powder_snow_cauldron" => "leatherworker",
        "lectern" => "librarian",
        "stonecutter" => "mason",
        "loom" => "shepherd",
        "smithing_table" => "toolsmith",
        "grindstone" => "weaponsmith",
        _ => return None,
    };
    PROFESSIONS.iter().position(|p| *p == name).map(|i| i as u8)
}

/// The kinds of villager (`villager_type`), by the biome they come from, as the game numbers them.
pub const KINDS: [&str; 7] = ["desert", "jungle", "plains", "savanna", "snow", "swamp", "taiga"];

/// One trade from the list.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Trade {
    pub name: String,
    pub wants: (i32, i32),
    /// The data the items wanted must have (that of a water bottle, say), as a stack keeps it;
    /// empty for any.
    pub needs: [Vec<u8>; 2],
    pub also: Option<(i32, i32)>,
    pub gives: (i32, i32),
    pub max_uses: i32,
    pub xp: i32,
    pub discount: f32,
    /// What is done to the item given, if anything: enchanted (`R:…` or `L:…`, as in
    /// loot), `dye`d, a `stew:` effect, a `potion:` or one of some `potions:`, or made a `map:`.
    pub enchant: Option<String>,
    /// The kinds of villager that offer it (all, if none are named).
    pub when: Vec<u8>,
    /// How a data pack writes it, if it is a pack's: its offers are made by that.
    pub own: Option<&'static Value>,
}

impl Trade {
    /// Whether a stack has the data its first (0) or second (1) price asks for.
    pub fn takes(&self, which: usize, stack: &Stack) -> bool {
        let needs = &self.needs[which];
        needs.is_empty() || Patch::of(needs).zip(Patch::of(&stack.data)).is_some_and(|(want, have)| want.added.iter().all(|w| have.added.contains(w)))
    }

    /// The data a price asks for, as the game sends an exact match: how many, then each.
    fn asked(&self, which: usize) -> Vec<u8> {
        let Some(want) = Patch::of(&self.needs[which]).filter(|p| !p.added.is_empty()) else { return Vec::new() };
        let mut out = Vec::new();
        titan_protocol::WriteExt::write_varint(&mut out, want.added.len() as i32);
        for (kind, value) in want.added {
            titan_protocol::WriteExt::write_varint(&mut out, kind as i32);
            out.extend(value);
        }
        out
    }
}

/// The trades of a level of a job.
#[derive(Default)]
struct Level {
    /// How many offers it brings, and how a pack says so, if one does.
    amount: usize,
    by: Option<&'static Value>,
    /// Whether the same trade may come more than once.
    twice: bool,
    pool: Vec<Trade>,
}

/// The game's name for the trades of a level of a job (`trade_set`, and the tag they are in).
fn set_name(profession: usize, level: usize) -> String {
    let name = PROFESSIONS[profession];
    if profession == usize::from(WANDERING) { format!("{name}/{}", ["buying", "common", "uncommon"].get(level).unwrap_or(&"none")) } else { format!("{name}/level_{}", level + 1) }
}

/// What is in one of the game's tags of trades.
pub fn game_tag(name: &str) -> Option<Vec<String>> {
    if let Some(level) = name.strip_prefix("common_smith/level_") {
        let with = format!("smith/{level}/");
        let mut all: Vec<String> = games().iter().flatten().flat_map(|l| &l.pool).filter(|t| t.name.starts_with(&with)).map(|t| t.name.clone()).collect();
        all.sort_unstable();
        all.dedup();
        return (!all.is_empty()).then_some(all);
    }
    games().iter().enumerate().find_map(|(p, levels)| levels.iter().enumerate().find(|(l, _)| set_name(p, *l) == name)).map(|(_, l)| l.pool.iter().map(|t| t.name.clone()).collect())
}

/// A pack's trade, as far as it is known before an offer is made of it.
fn read(name: &str, v: &'static Value) -> Option<Trade> {
    let item = |v: &Value| crate::drops::item_named(crate::script::bare(v.as_str().or_else(|| v["id"].as_str())?));
    let count = |v: &Value| if v["count"].is_null() { 1 } else { v["count"].as_i64().unwrap_or(0) as i32 };
    let needs = |v: &Value| v.get("components").map(|c| crate::components::from_nbt(Some(&crate::script::from_json(c)))).unwrap_or_default();
    let (wants, also, gives) = (&v["wants"], &v["additional_wants"], &v["gives"]);
    let read = item(wants).zip(item(gives)).filter(|_| also.is_null() || item(also).is_some());
    let Some((first, given)) = read else {
        tracing::warn!("A data pack's trade {name} is left out: it wants or gives something there is not");
        return None;
    };
    Some(Trade { name: name.to_owned(), wants: (first, count(wants)), needs: [needs(wants), needs(also)], also: item(also).map(|i| (i, count(also))), gives: (given, count(gives)), max_uses: 4, xp: 1, own: Some(v), ..Trade::default() })
}

/// Makes an offer of a pack's trade (`VillagerTrade.getOffer`).
fn own_offer(trade: &Trade, v: &Value, case: &Case<'_>) -> Option<Offer> {
    if v.get("merchant_predicate").is_some_and(|p| !loot::holds(p, case)) {
        return None;
    }
    let whole = |v: &Value, usual: i32| if v.is_null() { usual } else { loot::number(v, case, true) as i32 };
    let mut result = Stack { item: trade.gives.0, count: trade.gives.1, data: v["gives"].get("components").map_or_else(|| vec![0, 0], |c| crate::components::from_nbt(Some(&crate::script::from_json(c)))) }.to_raw();
    if let Some(f) = v.get("given_item_modifier") {
        result = loot::change(&result, f, case);
    }
    let result = Stack::from_raw(&result);
    if result.is_empty() {
        return None;
    }
    let (dearer, result) = crate::components::without(&result, "additional_trade_cost");
    let mut extra = case.price.get() + dearer.and_then(|t| t.as_int()).unwrap_or(0);
    let twice = &v["double_trade_price_enchantments"];
    if !twice.is_null() && extra != 0 {
        let names = crate::extras::get().names_in("enchantment", twice);
        if crate::enchant::of(&result).iter().any(|(id, _)| crate::enchant::get(*id).is_some_and(|e| names.iter().any(|n| crate::script::bare(n) == e.name))) {
            extra *= 2;
        }
    }
    let cost = |v: &Value, item: i32, extra: i32| Some((item, whole(&v["count"], 1).saturating_add(extra).clamp(0, crate::iteminfo::max_stack(item) as i32))).filter(|c| c.1 > 0);
    let wants = cost(&v["wants"], trade.wants.0, extra)?;
    let also = match trade.also {
        Some((item, _)) => Some(cost(&v["additional_wants"], item, 0)?),
        None => None,
    };
    let discount = if v["reputation_discount"].is_null() { 0.0 } else { loot::number(&v["reputation_discount"], case, false).max(0.0) as f32 };
    let trade = Trade { wants, also, max_uses: whole(&v["max_uses"], 4).max(1), xp: whole(&v["xp"], 1).max(0), discount, ..trade.clone() };
    Some(Offer { trade, uses: 0, demand: 0, special: 0, result, extra: 0 })
}

/// What a villager's offers depend on besides chance: its kind, and the maps it can draw.
pub trait Origin {
    /// Its kind (an index into [`KINDS`]).
    fn kind(&self) -> u8;
    /// A map of the nearest structure it names that is not on a map yet
    /// (`ExplorationMapFunction`), or `None` when there is none near enough.
    fn explorer_map(&mut self, map: &MapSpec<'_>) -> Option<Stack>;
    /// What data packs' trades go by: who trades, and where.
    fn case(&self, _profession: u8, _level: u8) -> Option<Case<'_>> {
        None
    }
}

/// An explorer map to draw: the item it is, the marker it shows, the structures it may lead
/// to, how far it is zoomed out, how many rings of their grid are looked through, whether
/// it leads past structures other maps lead to, and the name it is given (a translation key).
#[derive(Debug)]
pub struct MapSpec<'a> {
    pub item: i32,
    pub decoration: &'a str,
    pub structures: &'a [&'a str],
    pub zoom: u8,
    pub rings: i32,
    pub skip: bool,
    pub name: Option<&'a str>,
}

/// Reads a `map:` spec (`map:<decoration>:<structures>:<zoom>:<rings>:<skip>[:<name>]`, as
/// `titan-datagen` writes them) for a stack of `item`, and has `draw` draw it.
pub fn draw_map(spec: &str, item: i32, draw: &mut dyn FnMut(&MapSpec<'_>) -> Option<Stack>) -> Option<Stack> {
    let mut parts = spec.strip_prefix("map:")?.split(':');
    let (decoration, structures) = (parts.next()?, parts.next()?);
    let zoom = parts.next().and_then(|z| z.parse().ok()).unwrap_or(2);
    let rings = parts.next().and_then(|r| r.parse().ok()).unwrap_or(50);
    let skip = parts.next().is_none_or(|s| s != "0");
    let name = parts.next();
    let structures: Vec<&str> = structures.split('+').collect();
    draw(&MapSpec { item, decoration, structures: &structures, zoom, rings, skip, name })
}

/// A villager of the plains that draws no maps (for the wandering trader, and tests).
pub struct Plains;

impl Origin for Plains {
    fn kind(&self) -> u8 {
        2
    }
    fn explorer_map(&mut self, _: &MapSpec<'_>) -> Option<Stack> {
        None
    }
}

/// The trades, by job and level (0 to 4).
type Table = Vec<[Level; 5]>;

/// The trades there are: the game's, with what data packs make of them.
fn table() -> &'static Table {
    static TABLE: OnceLock<Table> = OnceLock::new();
    let packs = crate::extras::get();
    if !["villager_trade", "trade_set"].iter().any(|k| packs.has_rules(k)) && !packs.has_tags("villager_trade") {
        return games();
    }
    TABLE.get_or_init(|| with_packs(packs))
}

fn with_packs(packs: &'static crate::extras::Extras) -> Table {
    let known: std::collections::HashMap<&str, &Trade> = games().iter().flatten().flat_map(|l| &l.pool).map(|t| (t.name.as_str(), t)).collect();
    games()
        .iter()
        .enumerate()
        .map(|(profession, levels)| {
            std::array::from_fn(|i| {
                let name = set_name(profession, i);
                let set = packs.rule("trade_set", &crate::script::full(&name));
                let from = set.map_or_else(|| Value::from(format!("#{name}")), |s| s["trades"].clone());
                let pool = packs.names_in("villager_trade", &from).into_iter().filter_map(|n| {
                    let short = crate::script::bare(&n);
                    match packs.rule("villager_trade", &n) {
                        Some(v) => read(short, v),
                        None => known.get(short).map(|t| (*t).clone()),
                    }
                });
                Level { amount: levels[i].amount, by: set.map(|s| &s["amount"]), twice: set.is_some_and(|s| s["allow_duplicates"] == true), pool: pool.collect() }
            })
        })
        .collect()
}

/// The game's own trades.
fn games() -> &'static Table {
    static GAMES: OnceLock<Table> = OnceLock::new();
    GAMES.get_or_init(|| {
        let mut levels: Table = (0..PROFESSIONS.len()).map(|_| Default::default()).collect();
        let item = |name: &str| crate::drops::item_named(name);
        for line in include_str!("../data/trades.txt").lines() {
            let p: Vec<&str> = line.split_whitespace().collect();
            let profession = |name: &str| PROFESSIONS.iter().position(|x| *x == name);
            match p.as_slice() {
                ["L", prof, level, amount] => {
                    if let (Some(prof), Ok(level), Ok(amount)) = (profession(prof), level.parse::<usize>(), amount.parse()) {
                        if (1..=5).contains(&level) {
                            levels[prof][level - 1].amount = amount;
                        }
                    }
                }
                ["T", prof, level, name, wants, wc, also, ac, gives, gc, max_uses, xp, discount, enchant, when] => {
                    let (Some(prof), Ok(level)) = (profession(prof), level.parse::<usize>()) else { continue };
                    let (wants, needs) = match wants.split_once('@') {
                        Some((wants, potion)) => (wants, crate::effects::potion_id(potion).map(|p| [&[1, 0], &crate::effects::potion_component(p)[..]].concat()).unwrap_or_default()),
                        None => (*wants, Vec::new()),
                    };
                    let (Some(wants), Some(gives)) = (item(wants), item(gives)) else { continue };
                    let also = if *also == "-" { None } else { item(also).map(|a| (a, ac.parse().unwrap_or(1))) };
                    let when = when.split(',').filter_map(|k| KINDS.iter().position(|x| x == &k).map(|i| i as u8)).collect();
                    if (1..=5).contains(&level) {
                        levels[prof][level - 1].pool.push(Trade { name: (*name).to_owned(), wants: (wants, wc.parse().unwrap_or(1)), needs: [needs, Vec::new()], also, gives: (gives, gc.parse().unwrap_or(1)), max_uses: max_uses.parse().unwrap_or(4), xp: xp.parse().unwrap_or(1), discount: discount.parse().unwrap_or(0.0), enchant: (*enchant != "-").then(|| (*enchant).to_owned()), when, own: None });
                    }
                }
                _ => {}
            }
        }
        levels
    })
}

fn find(name: &str) -> Option<Trade> {
    table().iter().flatten().flat_map(|l| &l.pool).find(|t| t.name == name).cloned()
}

/// An offer a villager makes: the trade and how often it has been taken.
#[derive(Debug, Clone, PartialEq)]
pub struct Offer {
    pub trade: Trade,
    pub uses: i32,
    /// How sought after it has been: what sells out goes up in price, what is left goes down again.
    pub demand: i32,
    /// What this buyer pays more or less than others (less, for a hero or whoever cured it).
    pub special: i32,
    /// What it gives (enchanted, for some), and the emeralds its enchantment adds to the price.
    pub result: Stack,
    pub extra: i32,
}

impl Offer {
    pub fn out_of_stock(&self) -> bool {
        self.uses >= self.trade.max_uses
    }

    /// `MerchantOffer.satisfiedBy`: whether these two stacks pay for it.
    pub fn paid_by(&self, a: &Stack, b: &Stack) -> bool {
        let (item, count) = self.price();
        if a.is_empty() || a.item != item || a.count < count {
            return false;
        }
        if !self.trade.takes(0, a) {
            return false;
        }
        match self.trade.also {
            Some((item, count)) => !b.is_empty() && b.item == item && b.count >= count && self.trade.takes(1, b),
            None => b.is_empty(),
        }
    }

    pub fn result(&self) -> Stack {
        self.result.clone()
    }

    /// The first price as it starts out: the trade's, raised by what the enchantment costs.
    pub fn base_price(&self) -> (i32, i32) {
        (self.trade.wants.0, (self.trade.wants.1 + self.extra).clamp(1, 64))
    }

    /// The first price now (`MerchantOffer.getModifiedCostCount`): more for what is in
    /// demand, and more or less for this buyer.
    pub fn price(&self) -> (i32, i32) {
        let (item, base) = self.base_price();
        let sought = ((base * self.demand) as f32 * self.trade.discount).floor().max(0.0) as i32;
        (item, (base + sought + self.special).clamp(1, crate::iteminfo::max_stack(item) as i32))
    }

    /// A new offer of a trade (`VillagerTrade.getOffer`), its item made now: enchanted, dyed,
    /// filled or drawn. `None` if this villager does not offer it (it is of another kind, or
    /// there is nothing to draw a map of).
    fn of(trade: &Trade, (profession, level): (u8, u8), roll: &mut dyn FnMut(usize) -> usize, origin: &mut dyn Origin) -> Option<Self> {
        if !trade.when.is_empty() && !trade.when.contains(&origin.kind()) {
            return None;
        }
        if let Some(v) = trade.own {
            return own_offer(trade, v, &origin.case(profession, level)?);
        }
        let plain = Stack::new(trade.gives.0, trade.gives.1);
        let spec = trade.enchant.as_deref().unwrap_or("");
        let (result, extra) = if spec.is_empty() {
            (plain, 0)
        } else if spec == "dye" {
            // One dye and one more for each of two three-in-four chances, of any colour.
            let count = 1 + (0..2).filter(|_| (roll(1 << 24) as f32 / (1 << 24) as f32) < 0.75).count();
            let dyes: Vec<usize> = (0..count).map(|_| roll(DYE_COLOURS.len())).collect();
            (dyed(&plain, &dyes), 0)
        } else if let Some(effects) = spec.strip_prefix("stew:") {
            let effects: Vec<(&str, i32)> = effects.split(',').filter_map(|e| e.split_once('/')).map(|(e, t)| (e, t.parse().unwrap_or(0))).collect();
            let (effect, ticks) = *effects.get(roll(effects.len().max(1)))?;
            (stew(&plain, crate::effects::effect_id(effect)?, ticks), 0)
        } else if let Some(potion) = spec.strip_prefix("potion:") {
            (potion_of(&plain, potion)?, 0)
        } else if let Some(potions) = spec.strip_prefix("potions:") {
            let potions: Vec<&str> = potions.split('+').collect();
            (potion_of(&plain, potions[roll(potions.len())])?, 0)
        } else if spec.starts_with("map:") {
            (draw_map(spec, trade.gives.0, &mut |map| origin.explorer_map(map))?, 0)
        } else {
            crate::enchant::for_trade(&mut RollDice(roll), &plain, spec)
        };
        Some(Self { trade: trade.clone(), uses: 0, demand: 0, special: 0, result, extra })
    }

    /// Whether what it gives was made with data of its own (dyed, a potion, a map), kept whole when saved.
    fn made(&self) -> bool {
        self.trade.enchant.as_deref().is_some_and(|s| s == "dye" || s.starts_with("stew:") || s.starts_with("potion") || s.starts_with("map:"))
    }
}

/// The colour of each dye, as the game tints with them (`CommonColors.TEXTURE_TINT_COLORS`).
const DYE_COLOURS: [u32; 16] = [0xF9FFFE, 0xF9801D, 0xC74EBD, 0x3AB3DA, 0xFED83D, 0x80C71F, 0xF38BAA, 0x474F52, 0x9D9D97, 0x169C9C, 0x8932B8, 0x3C44AA, 0x835432, 0x5E7C16, 0xB02E26, 0x1D1D21];

/// The item components a trade's item may carry.
const DYED_COLOR: i32 = 48;
const SUSPICIOUS_STEW_EFFECTS: i32 = 56;

/// The colour of leather dyed with these dyes (`DyedItemColor.applyDyes`): their average, as bright as they are on average.
pub fn dye_colour(dyes: &[usize]) -> u32 {
    let (mut r, mut g, mut b, mut intensity) = (0u32, 0u32, 0u32, 0u32);
    for &dye in dyes {
        let c = DYE_COLOURS[dye];
        let (cr, cg, cb) = ((c >> 16) & 255, (c >> 8) & 255, c & 255);
        intensity += cr.max(cg).max(cb);
        (r, g, b) = (r + cr, g + cg, b + cb);
    }
    let n = dyes.len().max(1) as u32;
    let (r, g, b) = (r / n, g / n, b / n);
    let average = intensity as f32 / n as f32;
    let top = r.max(g).max(b).max(1) as f32;
    let scale = |v: u32| (v as f32 * average / top) as u32;
    (scale(r) << 16) | (scale(g) << 8) | scale(b)
}

fn dyed(plain: &Stack, dyes: &[usize]) -> Stack {
    let mut data = vec![1, 0];
    titan_protocol::WriteExt::write_varint(&mut data, DYED_COLOR);
    data.extend_from_slice(&(dye_colour(dyes) as i32).to_be_bytes());
    Stack { item: plain.item, count: 1, data }
}

fn stew(plain: &Stack, effect: u8, ticks: i32) -> Stack {
    let mut data = vec![1, 0];
    for v in [SUSPICIOUS_STEW_EFFECTS, 1, i32::from(effect), ticks] {
        titan_protocol::WriteExt::write_varint(&mut data, v);
    }
    Stack { item: plain.item, count: plain.count, data }
}

/// The effect a suspicious stew gives, if it has one: its number and how many ticks.
#[cfg(test)]
pub fn stew_effect(stack: &Stack) -> Option<(u8, i32)> {
    let mut r = titan_protocol::Reader::new(&stack.data);
    let (added, _removed) = (r.read_varint().ok()?, r.read_varint().ok()?);
    if added < 1 || r.read_varint().ok()? != SUSPICIOUS_STEW_EFFECTS || r.read_varint().ok()? < 1 {
        return None;
    }
    Some((u8::try_from(r.read_varint().ok()?).ok()?, r.read_varint().ok()?))
}

fn potion_of(plain: &Stack, potion: &str) -> Option<Stack> {
    let raw = crate::effects::potion_stack(crate::drops::item_name(plain.item)?, potion, plain.count.max(1) as u32)?;
    Some(Stack::from_raw(&raw))
}

/// The villager's random numbers, as the enchanting code asks for them.
struct RollDice<'a>(&'a mut dyn FnMut(usize) -> usize);

impl crate::enchant::Dice for RollDice<'_> {
    fn below(&mut self, bound: u32) -> u32 {
        (self.0)(bound.max(1) as usize) as u32
    }
    fn unit(&mut self) -> f32 {
        (self.0)(1 << 24) as f32 / (1 << 24) as f32
    }
}

/// A villager's job, level and offers.
#[derive(Debug, Clone, PartialEq)]
pub struct Trader {
    pub profession: u8,
    pub level: u8,
    pub xp: u32,
    pub offers: Vec<Offer>,
}

impl Trader {
    /// A villager that has just taken a job: the offers of the first level.
    pub fn new(profession: u8, roll: &mut dyn FnMut(usize) -> usize, origin: &mut dyn Origin) -> Self {
        let mut trader = Self { profession, level: 1, xp: 0, offers: Vec::new() };
        trader.add_offers(roll, origin);
        trader
    }

    /// A villager already at `level`, with the offers of each level up to it (one the game
    /// or Paper saved, whose own offers are not read).
    pub fn at_level(profession: u8, level: u8, roll: &mut dyn FnMut(usize) -> usize, origin: &mut dyn Origin) -> Self {
        let mut trader = Self::new(profession, roll, origin);
        while trader.level < level.clamp(1, 5) {
            trader.level += 1;
            trader.add_offers(roll, origin);
        }
        trader.xp = usize::from(trader.level).checked_sub(2).and_then(|i| LEVEL_XP.get(i)).copied().unwrap_or(0);
        trader
    }

    /// A wandering trader: two things it buys, five common wares and two rarer ones, for good.
    pub fn wandering(roll: &mut dyn FnMut(usize) -> usize, origin: &mut dyn Origin) -> Self {
        let mut trader = Self { profession: WANDERING, level: 1, xp: 0, offers: Vec::new() };
        for part in 1..=3 {
            trader.level = part;
            trader.add_offers(roll, origin);
        }
        trader.level = 1;
        trader
    }

    /// Whether it has anything to trade at all (a nitwit or a villager without a job does not).
    pub fn trades(&self) -> bool {
        !self.offers.is_empty()
    }

    /// `addOffersFromTradeSet`: a few trades of its level it does not offer yet, drawn at
    /// random; one this villager cannot offer is passed over for another.
    fn add_offers(&mut self, roll: &mut dyn FnMut(usize) -> usize, origin: &mut dyn Origin) {
        let Some(set) = table().get(usize::from(self.profession)).and_then(|l| l.get(usize::from(self.level) - 1)) else { return };
        let who = (self.profession, self.level);
        let amount = match set.by {
            Some(v) => origin.case(who.0, who.1).map_or(0, |case| loot::number(v, &case, true).clamp(0.0, 256.0) as usize),
            None => set.amount,
        };
        let mut left: Vec<&Trade> = set.pool.iter().filter(|t| set.twice || !self.offers.iter().any(|o| o.trade.name == t.name)).collect();
        let mut found = 0;
        while found < amount && !left.is_empty() {
            let i = roll(left.len());
            match Offer::of(left[i], who, roll, origin) {
                Some(offer) => {
                    self.offers.push(offer);
                    found += 1;
                    if !set.twice {
                        left.remove(i);
                    }
                }
                None => {
                    left.remove(i);
                }
            }
        }
    }

    /// The villager made a trade: experience for it, and a new level with new offers once it has enough.
    pub fn traded(&mut self, offer: usize, roll: &mut dyn FnMut(usize) -> usize, origin: &mut dyn Origin) -> bool {
        let Some(o) = self.offers.get_mut(offer) else { return false };
        o.uses += 1;
        if self.profession == WANDERING {
            return false;
        }
        self.xp += o.trade.xp.max(0) as u32;
        let next = LEVEL_XP.get(usize::from(self.level) - 1).copied();
        if next.is_some_and(|need| self.xp >= need) && self.level < 5 {
            self.level += 1;
            self.add_offers(roll, origin);
            return true;
        }
        false
    }

    /// Restocks every offer, as a villager does at its workstation.
    pub fn restock(&mut self) {
        if self.profession == WANDERING {
            return;
        }
        for o in &mut self.offers {
            // (What sold out is wanted more; what was left on the shelf, less.)
            o.demand = o.demand + o.uses - (o.trade.max_uses - o.uses);
            o.uses = 0;
        }
    }

    /// The restocking it missed by the end of a day: everything is there again, and what
    /// nobody wanted goes down in price (`Villager.catchUpDemand`).
    pub fn catch_up(&mut self, missed: i32) {
        if missed > 0 {
            self.offers.iter_mut().for_each(|o| o.uses = 0);
        }
        for _ in 0..missed {
            self.offers.iter_mut().for_each(|o| o.demand -= o.trade.max_uses);
        }
    }

    /// For `creatures.txt`: `profession:level:xp:name=uses=extra=enchantment.level/...,...`.
    pub fn to_token(&self) -> String {
        // How often it was taken, and how sought after it is where it is at all.
        let taken = |o: &Offer| if o.demand == 0 { o.uses.to_string() } else { format!("{}~{}", o.uses, o.demand) };
        let offers: Vec<String> = self
            .offers
            .iter()
            .map(|o| {
                let enchantments: Vec<String> = crate::enchant::of(&o.result).iter().map(|(id, level)| format!("{id}.{level}")).collect();
                // A pack's is kept with all it came to, for its numbers may be drawn too.
                if o.trade.own.is_some() {
                    let whole: String = o.result.to_raw().iter().map(|b| format!("{b:02x}")).collect();
                    let t = &o.trade;
                    return format!("{}={}={}=={whole}={}/{}/{}/{}/{}", t.name.replace(':', "!"), taken(o), o.extra, t.wants.1, t.also.map_or(0, |a| a.1), t.max_uses, t.xp, t.discount);
                }
                // What was made with data of its own (dyed, a potion, a map) is kept whole.
                let made: String = if o.made() { o.result.data.iter().map(|b| format!("{b:02x}")).collect() } else { String::new() };
                format!("{}={}={}={}={made}", o.trade.name, taken(o), o.extra, enchantments.join("/"))
            })
            .collect();
        format!("{}:{}:{}:{}:", PROFESSIONS[usize::from(self.profession)], self.level, self.xp, offers.join(","))
    }

    /// What it offers one player: their reputation with it times each trade's discount goes
    /// off the price, or, if they are ill thought of, on top of it.
    /// A hero of the village (`hero`: the effect's level) pays about a third less, and
    /// never less than one off.
    pub fn for_player(&self, reputation: i32, hero: Option<u8>) -> Self {
        let mut view = self.clone();
        for o in &mut view.offers {
            o.special = -((reputation as f32 * o.trade.discount).floor() as i32);
            if let Some(level) = hero {
                let part = f64::from(0.3f32 + 0.0625 * f32::from(level));
                o.special -= ((part * f64::from(o.base_price().1)).floor() as i32).max(1);
            }
        }
        view
    }

    pub fn from_token(token: &str) -> Option<Self> {
        let mut parts = token.splitn(5, ':');
        let name = parts.next()?;
        let profession = PROFESSIONS.iter().position(|p| *p == name)? as u8;
        let level = parts.next()?.parse::<u8>().ok()?.clamp(1, 5);
        let xp = parts.next()?.parse().ok()?;
        let offers = parts.next().unwrap_or("").split(',').filter(|s| !s.is_empty()).filter_map(|o| {
            let mut fields = o.split('=');
            let mut trade = find(&fields.next()?.replace('!', ":"))?;
            let (uses, demand) = fields.next().map_or((0, 0), |u| {
                let (uses, demand) = u.split_once('~').unwrap_or((u, "0"));
                (uses.parse().unwrap_or(0), demand.parse().unwrap_or(0))
            });
            let extra = fields.next().and_then(|u| u.parse().ok()).unwrap_or(0);
            let enchantments: Vec<(i32, i32)> = fields.next().unwrap_or("").split('/').filter_map(|e| {
                let (id, level) = e.split_once('.')?;
                Some((id.parse().ok()?, level.parse().ok()?))
            }).collect();
            let made: Vec<u8> = fields.next().unwrap_or("").as_bytes().chunks(2).filter_map(|h| u8::from_str_radix(std::str::from_utf8(h).ok()?, 16).ok()).collect();
            let result = if trade.own.is_some() {
                let n: Vec<&str> = fields.next()?.split('/').collect();
                let int = |i: usize| n.get(i).and_then(|n| n.parse::<i32>().ok());
                trade.wants.1 = int(0)?;
                trade.also = trade.also.zip(int(1)).map(|(a, n)| (a.0, n));
                (trade.max_uses, trade.xp, trade.discount) = (int(2)?, int(3)?, n.get(4)?.parse().ok()?);
                Stack::from_raw(&made)
            } else if made.len() >= 2 {
                Stack { item: trade.gives.0, count: if trade.enchant.as_deref() == Some("dye") { 1 } else { trade.gives.1 }, data: made }
            } else {
                crate::enchant::apply(&Stack::new(trade.gives.0, trade.gives.1), &enchantments)
            };
            Some(Offer { trade, uses, demand, special: 0, result, extra })
        });
        let offers = offers.collect();
        Some(Self { profession, level, xp, offers })
    }

    /// The offers as the game saves a villager's (`Offers`): what each costs and gives, how
    /// often it was taken and may be. What is given keeps Titan's own stack whole too.
    pub fn offers_to_game(&self) -> crate::nbt::Tag {
        use crate::nbt::{Tag, compound};
        let cost = |(item, count): (i32, i32), needs: &[u8]| {
            let mut fields = vec![("id".to_owned(), Tag::String(format!("minecraft:{}", crate::drops::item_name(item).unwrap_or("air")))), ("count".to_owned(), Tag::Int(count))];
            if !needs.is_empty() {
                fields.push(("components".to_owned(), Tag::Compound(crate::components::to_nbt(needs))));
            }
            Tag::Compound(fields)
        };
        let recipes = self
            .offers
            .iter()
            .map(|o| {
                let mut fields = vec![("buy".to_owned(), cost(o.base_price(), &o.trade.needs[0]))];
                if let Some(b) = o.trade.also {
                    fields.push(("buyB".to_owned(), cost(b, &o.trade.needs[1])));
                }
                if let Some(Tag::Compound(mut sell)) = crate::playerdata::item_tag(0, &o.result.to_raw()) {
                    sell.retain(|(k, _)| k != "Slot");
                    fields.push(("sell".to_owned(), Tag::Compound(sell)));
                }
                fields.extend([
                    ("uses".to_owned(), Tag::Int(o.uses)),
                    ("maxUses".to_owned(), Tag::Int(o.trade.max_uses)),
                    ("rewardExp".to_owned(), Tag::Byte(1)),
                    ("xp".to_owned(), Tag::Int(o.trade.xp)),
                    ("priceMultiplier".to_owned(), Tag::Float(o.trade.discount)),
                    ("specialPrice".to_owned(), Tag::Int(0)),
                    ("demand".to_owned(), Tag::Int(o.demand)),
                ]);
                Tag::Compound(fields)
            })
            .collect();
        compound([("Recipes", Tag::List(recipes))])
    }

    /// A villager's offers as the game saved them, each matched to the trade of its job that
    /// costs and gives the same, or taken as told; `None` if any names what there is not (then they are made afresh).
    pub fn from_game_offers(profession: u8, level: u8, xp: u32, offers: &crate::nbt::Tag) -> Option<Self> {
        use crate::nbt::Tag;
        let item = |t: &Tag| -> Option<(i32, i32)> {
            let id = crate::drops::item_named(t.get("id")?.as_str()?.trim_start_matches("minecraft:"))?;
            Some((id, t.get("count").and_then(Tag::as_int).unwrap_or(1)))
        };
        let pool: Vec<&Trade> = table().get(usize::from(profession))?.iter().flat_map(|l| &l.pool).collect();
        let mut made = Vec::new();
        for recipe in offers.get("Recipes")?.as_list()? {
            let buy = item(recipe.get("buy")?)?;
            let also = recipe.get("buyB").and_then(item);
            let sell = recipe.get("sell")?;
            let gives = item(sell)?;
            let trade = pool.iter().find(|t| t.wants.0 == buy.0 && t.gives.0 == gives.0 && t.also.map(|a| a.0) == also.map(|a| a.0) && !made.iter().any(|o: &Offer| o.trade.name == t.name));
            let result = crate::playerdata::item_from_tag(sell).map_or_else(|| Stack::new(gives.0, gives.1), |raw| Stack::from_raw(&raw));
            // One that is none of its job's, as commands and plugins make them, is taken as it is told.
            let told = trade.is_none();
            let mut trade = trade.map_or_else(|| Trade { name: "told".to_owned(), gives, needs: [recipe.get("buy"), recipe.get("buyB")].map(|b| b.and_then(|b| b.get("components")).map(|c| crate::components::from_nbt(Some(c))).unwrap_or_default()), ..Trade::default() }, |t| (*t).clone());
            let int = |k: &str, usual: i32| recipe.get(k).and_then(Tag::as_int).unwrap_or(usual);
            if !told && trade.own.is_none() {
                (trade.also, trade.max_uses, trade.xp) = (also, int("maxUses", trade.max_uses), int("xp", trade.xp));
            }
            if told || trade.own.is_some() {
                (trade.wants, trade.also, trade.max_uses, trade.xp) = (buy, also, int("maxUses", 4), int("xp", 1));
                trade.discount = recipe.get("priceMultiplier").and_then(crate::script::snbt::number).unwrap_or(0.0) as f32;
            }
            let extra = buy.1 - trade.wants.1;
            made.push(Offer { trade, uses: recipe.get("uses").and_then(Tag::as_int).unwrap_or(0), demand: recipe.get("demand").and_then(Tag::as_int).unwrap_or(0), special: 0, result, extra });
        }
        Some(Self { profession, level: level.clamp(1, 5), xp, offers: made })
    }

    /// The level bar: progress toward the next level is shown until the last.
    pub fn shows_progress(&self) -> bool {
        self.level < 5 && self.profession != WANDERING
    }
}

/// Who cured the villager of an old `creatures.txt` token (see [`Trader::to_token`]).
pub fn cured_in(token: &str) -> Vec<uuid::Uuid> {
    token.splitn(5, ':').nth(4).unwrap_or("").split(',').filter_map(|u| u.parse().ok()).collect()
}

/// The body of a Merchant Offers packet for window `window`.
pub fn offers_packet(window: i32, trader: &Trader) -> titan_protocol::packets::play::MerchantOffers {
    use titan_protocol::packets::play::{MerchantOffer, MerchantOffers};
    let offers = trader
        .offers
        .iter()
        .map(|o| MerchantOffer {
            cost_a: o.base_price(),
            special_price: o.special,
            demand: o.demand,
            // A water bottle wanted is asked for as one: the potion it holds.
            cost_a_components: o.trade.asked(0),
            cost_b_components: o.trade.asked(1),
            result: o.result().to_raw(),
            cost_b: o.trade.also,
            out_of_stock: o.out_of_stock(),
            uses: o.uses,
            max_uses: o.trade.max_uses,
            xp: o.trade.xp,
            price_multiplier: o.trade.discount,
        })
        .collect();
    let total = trader.xp as i32;
    MerchantOffers { window, offers, level: i32::from(trader.level), xp: total, show_progress: trader.shows_progress(), can_restock: trader.profession != WANDERING }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_trade_a_plugin_makes_up_is_taken_as_told() {
        let offers = crate::script::snbt::parse("{Recipes:[{buy:{id:'minecraft:dirt',count:3},sell:{id:'minecraft:diamond',count:2},maxUses:7,uses:1,xp:0}]}").unwrap();
        let trader = Trader::from_game_offers(0, 1, 0, &offers).unwrap();
        let o = &trader.offers[0];
        assert_eq!((o.trade.wants, o.trade.max_uses, o.trade.xp, o.uses), ((crate::drops::item_named("dirt").unwrap(), 3), 7, 0, 1));
        assert_eq!((o.result.item, o.result.count), (crate::drops::item_named("diamond").unwrap(), 2));
    }

    #[test]
    fn every_job_has_trades_from_the_game() {
        for (i, name) in PROFESSIONS.iter().enumerate() {
            let first = &table()[i][0];
            if i == usize::from(WANDERING) {
                assert_eq!((first.amount, table()[i][1].amount, table()[i][2].amount), (2, 5, 2));
                let mut pick = |n: usize| n - 1;
                let mut trader = Trader::wandering(&mut pick, &mut Plains);
                assert!(trader.offers.len() >= 8 && !trader.shows_progress(), "{}", trader.offers.len());
                assert!(!trader.traded(0, &mut pick, &mut Plains) && trader.level == 1);
                assert_eq!(Trader::from_token(&trader.to_token()).unwrap(), trader);
            } else if matches!(*name, "none" | "nitwit") {
                assert!(first.pool.is_empty());
            } else {
                assert!(first.amount >= 2 && !first.pool.is_empty(), "{name}");
            }
        }
        let farmer = PROFESSIONS.iter().position(|p| *p == "farmer").unwrap() as u8;
        let mut pick = |n: usize| n - 1;
        let mut trader = Trader::new(farmer, &mut pick, &mut Plains);
        assert_eq!(trader.offers.len(), 2);
        assert!(trader.offers.iter().all(|o| o.trade.name.starts_with("farmer/1/")));
        // Enough trades bring the next level and its offers.
        while trader.level == 1 {
            trader.traded(0, &mut pick, &mut Plains);
        }
        assert_eq!(trader.offers.len(), 4);
        let back = Trader::from_token(&trader.to_token()).unwrap();
        assert_eq!(back, trader);
        // A librarian's enchanted books cost more the better they are, and keep their enchantment.
        let librarian = PROFESSIONS.iter().position(|p| *p == "librarian").unwrap() as u8;
        let mut n = 0usize;
        let mut roll = |bound: usize| {
            n = n.wrapping_mul(31).wrapping_add(7);
            n % bound
        };
        let mut found = None;
        for _ in 0..40 {
            let t = Trader::new(librarian, &mut roll, &mut Plains);
            if let Some(o) = t.offers.iter().find(|o| o.trade.enchant.is_some()) {
                found = Some((o.clone(), t.clone()));
                break;
            }
        }
        let (offer, t) = found.expect("a librarian with a book to sell");
        assert_eq!(crate::enchant::of(&offer.result).len(), 1);
        assert!(offer.price().1 >= 5);
        assert_eq!(Trader::from_token(&t.to_token()).unwrap(), t);
    }

    /// Prints the bytes of a Merchant Offers packet and a villager's data, to check them with the game's own code.
    #[test]
    #[ignore = "debugging aid"]
    fn print_packets() {
        let farmer = PROFESSIONS.iter().position(|p| *p == "fletcher").unwrap() as u8;
        let trader = Trader::new(farmer, &mut |n| n - 1, &mut Plains);
        let mut out = Vec::new();
        titan_protocol::Encode::encode(&offers_packet(3, &trader), &mut out);
        println!("OFFERS {}", out.iter().map(|b| format!("{b:02x}")).collect::<String>());
        let mut out = Vec::new();
        titan_protocol::Encode::encode(&titan_protocol::packets::play::SetEntityData { entity_id: 7, entries: vec![titan_protocol::packets::play::DataEntry::Villager { kind: 0, profession: 7, level: 2 }] }, &mut out);
        println!("DATA {}", out.iter().map(|b| format!("{b:02x}")).collect::<String>());
    }

    #[test]
    fn what_sells_out_costs_more_and_heroes_pay_less() {
        let emerald = crate::drops::item_named("emerald").unwrap();
        let book = crate::drops::item_named("book").unwrap();
        let offer = |price: i32, discount: f32| Offer { trade: Trade { name: "x".into(), wants: (emerald, price), gives: (book, 1), max_uses: 12, xp: 1, discount, ..Trade::default() }, uses: 0, demand: 0, special: 0, result: Stack::new(book, 1), extra: 0 };
        let mut trader = Trader { profession: 1, level: 1, xp: 0, offers: vec![offer(10, 0.05), offer(1, 0.05)] };
        // Sold out, then restocked: twelve in demand, and 10 * 12 * 0.05 = 6 more to pay.
        trader.offers[0].uses = 12;
        trader.restock();
        assert_eq!((trader.offers[0].demand, trader.offers[0].uses, trader.offers[0].price().1), (12, 0, 16));
        // Nobody buys for a day: the demand falls away again, and the price never goes under what it started at.
        trader.restock();
        assert_eq!((trader.offers[0].demand, trader.offers[0].price().1), (0, 10));
        trader.restock();
        assert_eq!((trader.offers[0].demand, trader.offers[0].price().1), (-12, 10));
        // A hero of the village pays three tenths less (rounded down), and at least one less; never under one.
        let hero = trader.for_player(0, Some(0));
        assert_eq!((hero.offers[0].special, hero.offers[0].price().1), (-3, 7));
        assert_eq!((hero.offers[1].special, hero.offers[1].price().1), (-1, 1));
        assert_eq!(trader.for_player(0, Some(4)).offers[0].price().1, 5, "a greater hero, a greater discount");
        assert_eq!(trader.for_player(0, None).offers[0].price().1, 10);
        // What the game is sent: the first price, with the demand and the discount beside it.
        let sent = offers_packet(1, &hero);
        assert_eq!((sent.offers[0].cost_a.1, sent.offers[0].special_price, sent.offers[0].demand), (10, -3, -12));
    }

    #[test]
    fn an_offer_is_paid_for_with_enough_of_the_right_items() {
        let emerald = crate::drops::item_named("emerald").unwrap();
        let bread = crate::drops::item_named("bread").unwrap();
        let offer = Offer { trade: Trade { name: "x".into(), wants: (emerald, 1), gives: (bread, 6), max_uses: 16, xp: 1, discount: 0.05, ..Trade::default() }, uses: 0, demand: 0, special: 0, result: Stack::new(bread, 6), extra: 0 };
        assert!(offer.paid_by(&Stack::new(emerald, 3), &Stack::EMPTY));
        assert!(!offer.paid_by(&Stack::new(bread, 3), &Stack::EMPTY));
        assert!(!offer.paid_by(&Stack::new(emerald, 3), &Stack::new(bread, 1)));
        assert_eq!(offer.result(), Stack::new(bread, 6));
    }

    /// A villager of some kind that draws a map of anything asked, marking what it was asked for.
    struct Drawer(u8, Vec<String>);

    impl Origin for Drawer {
        fn kind(&self) -> u8 {
            self.0
        }
        fn explorer_map(&mut self, map: &MapSpec<'_>) -> Option<Stack> {
            self.1.push(map.decoration.to_owned());
            Some(Stack::new(map.item, 1))
        }
    }

    fn job(name: &str) -> u8 {
        PROFESSIONS.iter().position(|p| *p == name).unwrap() as u8
    }

    /// Every offer a villager of a job and kind can make at a level, by trying every way of choosing.
    fn every_offer(profession: u8, level: u8, origin: &mut dyn Origin) -> Vec<Offer> {
        let pool = &table()[usize::from(profession)][usize::from(level) - 1].pool;
        pool.iter().filter_map(|t| Offer::of(t, (profession, level), &mut |n| n / 2, origin)).collect()
    }

    #[test]
    fn every_trade_of_the_game_is_made() {
        // All 399 trade lines are read: none is passed over for an item or a kind unknown.
        let lines = include_str!("../data/trades.txt").lines().filter(|l| l.starts_with("T ")).count();
        let read: usize = table().iter().flatten().map(|l| l.pool.len()).sum();
        assert_eq!(read, lines);
        // And each can be offered by a villager of some kind, with what it gives made.
        for (profession, levels) in table().iter().enumerate() {
            for (level, Level { pool, .. }) in levels.iter().enumerate() {
                for trade in pool {
                    let made = (0..KINDS.len() as u8).find_map(|kind| Offer::of(trade, (profession as u8, level as u8 + 1), &mut |n| n / 2, &mut Drawer(kind, Vec::new())));
                    assert!(made.is_some(), "{} {} {}", PROFESSIONS[profession], level + 1, trade.name);
                }
            }
        }
    }

    #[test]
    fn some_trades_are_only_for_villagers_of_some_kinds() {
        let fisherman = job("fisherman");
        let boats = |kind: u8| -> Vec<String> { every_offer(fisherman, 5, &mut Drawer(kind, Vec::new())).into_iter().map(|o| o.trade.name).filter(|n| n.contains("boat")).collect() };
        assert_eq!(boats(3), ["fisherman/5/acacia_boat_emerald"], "a savanna fisherman buys acacia boats");
        assert_eq!(boats(5), ["fisherman/5/dark_oak_boat_emerald"]);
        assert_eq!(boats(2), ["fisherman/5/oak_boat_emerald"]);
        // A cartographer of the plains sells maps to the villages of other lands, not its own.
        let mut drawer = Drawer(2, Vec::new());
        let maps: Vec<String> = every_offer(job("cartographer"), 2, &mut drawer).into_iter().map(|o| o.trade.name).filter(|n| n.contains("map")).collect();
        assert!(!maps.iter().any(|m| m.contains("plains_map")) && maps.iter().any(|m| m.contains("savanna_map")), "{maps:?}");
        // With nothing to draw a map of, a map trade is passed over for another.
        let mut trader = Trader { profession: job("cartographer"), level: 3, xp: 0, offers: Vec::new() };
        trader.add_offers(&mut |_| 0, &mut Plains);
        assert!(trader.offers.iter().all(|o| !o.trade.name.contains("map")) && !trader.offers.is_empty(), "{:?}", trader.offers.iter().map(|o| &o.trade.name).collect::<Vec<_>>());
    }

    #[test]
    fn leather_is_dyed_and_stew_potions_and_arrows_are_filled() {
        // One dye gives its own colour; red and yellow mix, as bright as the two on average.
        assert_eq!(dye_colour(&[14]), 0xB02E26);
        assert_eq!(dye_colour(&[14, 4]), dye_colour(&[4, 14]));
        let mixed = dye_colour(&[14, 4]);
        // Their average (215, 131, 49), whose brightest part is already the average brightness.
        assert_eq!(mixed, 0xD78331);
        let armour = every_offer(job("leatherworker"), 1, &mut Plains).into_iter().find(|o| o.trade.name.contains("dyed")).unwrap();
        assert_eq!(armour.result.data[..3], [1, 0, DYED_COLOR as u8]);
        let stew = every_offer(job("farmer"), 4, &mut Plains).into_iter().find(|o| o.trade.name.contains("stew")).unwrap();
        let (effect, ticks) = stew_effect(&stew.result).unwrap();
        assert!([(crate::effects::effect_id("night_vision").unwrap(), 100), (crate::effects::effect_id("saturation").unwrap(), 7)].contains(&(effect, ticks)) || ticks % 20 == 0, "{effect} {ticks}");
        let arrows = every_offer(job("fletcher"), 5, &mut Plains).into_iter().find(|o| o.trade.name.contains("tipped")).unwrap();
        assert_eq!(arrows.result.count, 5);
        assert!(crate::effects::potion_of(&arrows.result.to_raw()).is_some());
        // What was made is kept as it was.
        let mut trader = Trader { profession: job("leatherworker"), level: 1, xp: 0, offers: vec![armour.clone(), arrows.clone()] };
        trader.offers.iter_mut().for_each(|o| o.demand = -7);
        assert_eq!(Trader::from_token(&trader.to_token()).unwrap(), trader);
    }

    #[test]
    fn the_wandering_trader_buys_water_bottles_only() {
        let buying = &table()[usize::from(WANDERING)][0].pool;
        let trade = buying.iter().find(|t| t.name.contains("water_bottle")).unwrap();
        let offer = Offer::of(trade, (WANDERING, 1), &mut |_| 0, &mut Plains).unwrap();
        let water = Stack::from_raw(&crate::effects::potion_stack("potion", "water", 1).unwrap());
        let poison = Stack::from_raw(&crate::effects::potion_stack("potion", "poison", 1).unwrap());
        assert!(offer.paid_by(&water, &Stack::EMPTY));
        assert!(!offer.paid_by(&poison, &Stack::EMPTY));
        // And asks for one by its potion, so the game shows a water bottle.
        let packet = offers_packet(1, &Trader { profession: WANDERING, level: 1, xp: 0, offers: vec![offer] });
        assert_eq!(packet.offers[0].cost_a_components[0], 1);
    }

    #[test]
    fn cartographers_draw_explorer_maps() {
        let mut drawer = Drawer(2, Vec::new());
        let offers = every_offer(job("cartographer"), 5, &mut drawer);
        assert!(offers.iter().any(|o| o.trade.name.contains("mansion")));
        assert_eq!(drawer.1, ["mansion"]);
    }

    /// Every trade of the game's, read from the files the game has it in, comes to what Titan's
    /// own list says of it; and packs may add to a level, change a trade and how many there are.
    #[test]
    fn packs_change_what_villagers_trade() {
        let dir = std::env::temp_dir().join(format!("titan-trades-{}", std::process::id()));
        let at = dir.join("datapacks/p/data");
        let write = |path: &str, text: &str| {
            std::fs::create_dir_all(at.join(path).parent().unwrap()).unwrap();
            std::fs::write(at.join(path), text).unwrap();
        };
        std::fs::create_dir_all(&at).unwrap();
        std::fs::write(dir.join("datapacks/p/pack.mcmeta"), r#"{"pack":{"description":"x","min_format":1,"max_format":999}}"#).unwrap();
        write("mine/villager_trade/hat.json", r#"{"wants":{"id":"minecraft:emerald","count":{"type":"minecraft:uniform","min":3,"max":5}},"additional_wants":{"id":"minecraft:stick","components":{"minecraft:custom_name":"Bob"}},"gives":{"id":"minecraft:iron_helmet","components":{"minecraft:custom_name":"Hat"}},"max_uses":7,"xp":3,"reputation_discount":0.5}"#);
        write("mine/villager_trade/never.json", r#"{"wants":{"id":"minecraft:emerald"},"gives":{"id":"minecraft:dirt"},"merchant_predicate":{"type":"minecraft:entity_properties","entity":"this","predicate":{"minecraft:predicates":{"minecraft:villager/variant":["minecraft:desert"]}}}}"#);
        write("minecraft/villager_trade/librarian/1/emerald_and_book_enchanted_book.json", r##"{"wants":{"id":"minecraft:emerald","count":0},"additional_wants":{"id":"minecraft:book"},"gives":{"id":"minecraft:enchanted_book"},"given_item_modifier":[{"type":"minecraft:enchant_randomly","include_additional_cost_component":true,"only_compatible":false,"options":"#minecraft:tradeable"},{"type":"minecraft:filtered","item_filter":{"items":"minecraft:enchanted_book","predicates":{"minecraft:stored_enchantments":[{}]}},"on_fail":{"type":"minecraft:discard"}}],"double_trade_price_enchantments":"#minecraft:double_trade_price","max_uses":12}"##);
        write("minecraft/tags/villager_trade/armorer/level_1.json", r#"{"replace":true,"values":["mine:hat","mine:never"]}"#);
        write("minecraft/trade_set/armorer/level_1.json", r##"{"trades":"#minecraft:armorer/level_1","amount":2}"##);
        write("minecraft/trade_set/librarian/level_1.json", r##"{"trades":["minecraft:librarian/1/emerald_and_book_enchanted_book"],"amount":3,"allow_duplicates":true}"##);
        let packs: &'static crate::extras::Extras = Box::leak(Box::new(crate::extras::Extras::read(&dir)));
        let _ = std::fs::remove_dir_all(&dir);
        let table = with_packs(packs);
        assert_eq!(table[usize::from(job("armorer"))][1].pool, games()[usize::from(job("armorer"))][1].pool, "the rest stay as they were");
        let set = &table[usize::from(job("armorer"))][0];
        assert_eq!(set.pool.iter().map(|t| t.name.as_str()).collect::<Vec<_>>(), ["mine:hat", "mine:never"]);
        let shared = crate::script::tests::flat(None);
        struct Here<'a>(&'a crate::state::Shared);
        impl Origin for Here<'_> {
            fn kind(&self) -> u8 {
                2
            }
            fn explorer_map(&mut self, _: &MapSpec<'_>) -> Option<Stack> {
                None
            }
            fn case(&self, _: u8, _: u8) -> Option<Case<'_>> {
                use crate::nbt::{Tag, compound};
                let me = crate::script::select::Being::bare(crate::script::select::Who::Creature, 0, uuid::Uuid::nil(), "villager", (0.0, 0.0, 0.0), 0);
                Some(Case { me: Some(me), was: Some(compound([("VillagerData", compound([("type", Tag::String("minecraft:plains".into()))]))])), ..Case::at(self.0, (0.0, 0.0, 0.0)) })
            }
        }
        let mut here = Here(&shared);
        let hat = Offer::of(&set.pool[0], (1, 1), &mut |_| 0, &mut here).unwrap();
        assert!((3..=5).contains(&hat.price().1) && hat.trade.max_uses == 7 && hat.trade.xp == 3 && hat.trade.discount == 0.5);
        assert!(hat.result.data.len() > 2, "it has its name");
        let (emerald, stick) = (Stack::new(hat.trade.wants.0, 9), Stack::new(hat.trade.also.unwrap().0, 1));
        assert!(!hat.paid_by(&emerald, &stick), "the stick has no name");
        assert!(hat.paid_by(&emerald, &Stack { data: hat.trade.needs[1].clone(), ..stick }));
        assert_eq!(offers_packet(1, &Trader { profession: 1, level: 1, xp: 0, offers: vec![hat] }).offers[0].cost_b_components[0], 1);
        assert!(Offer::of(&set.pool[1], (1, 1), &mut |_| 0, &mut here).is_none(), "not a villager of the desert");
        let books = &table[usize::from(job("librarian"))][0];
        assert!(books.twice && books.by.is_some());
        for _ in 0..50 {
            let book = Offer::of(&books.pool[0], (9, 1), &mut |_| 0, &mut here).unwrap();
            let level = crate::enchant::of(&book.result)[0].1;
            assert!((2 + 3 * level..=64).contains(&book.price().1), "{level} {:?}", book.price());
        }
    }

    /// The villager trade experiment, read from the game's own pack for it.
    #[test]
    fn the_trade_experiment_has_books_by_where_a_villager_is_from() {
        let nowhere = std::env::temp_dir().join("titan-no-such-world");
        let read = |new| crate::script::packs::Packs::read_with(&nowhere, new).0;
        assert!(!crate::extras::Extras::of_packs(read(false)).has_tags("villager_trade"));
        let packs: &'static crate::extras::Extras = Box::leak(Box::new(crate::extras::Extras::of_packs(read(true))));
        let table = with_packs(packs);
        let shared = crate::script::tests::flat(None);
        let loot = read(true);
        for chest in ["abandoned_mineshaft", "ancient_city", "desert_pyramid", "jungle_temple", "pillager_outpost"] {
            assert!(loot.loot(&format!("chests/{chest}")).is_some(), "{chest}");
        }
        shared.script.set_packs(loot);
        struct Here<'a>(&'a crate::state::Shared, usize);
        impl Origin for Here<'_> {
            fn kind(&self) -> u8 {
                self.1 as u8
            }
            fn explorer_map(&mut self, _: &MapSpec<'_>) -> Option<Stack> {
                None
            }
            fn case(&self, _: u8, _: u8) -> Option<Case<'_>> {
                use crate::nbt::{Tag, compound};
                let me = crate::script::select::Being::bare(crate::script::select::Who::Creature, 0, uuid::Uuid::nil(), "villager", (0.0, 0.0, 0.0), 0);
                Some(Case { me: Some(me), was: Some(compound([("VillagerData", compound([("type", Tag::String(format!("minecraft:{}", KINDS[self.1])))]))])), ..Case::at(self.0, (0.0, 0.0, 0.0)) })
            }
        }
        let first = [["fire_protection", "thorns", "infinity"], ["feather_falling", "projectile_protection", "power"], ["punch", "smite", "bane_of_arthropods"], ["knockback", "binding_curse", "sweeping_edge"], ["aqua_affinity", "looting", "frost_walker"], ["depth_strider", "respiration", "vanishing_curse"], ["blast_protection", "fire_aspect", "flame"]];
        let librarian = &table[usize::from(job("librarian"))];
        let armorer = &table[usize::from(job("armorer"))];
        for (kind, name) in KINDS.iter().enumerate() {
            let offers = |level: usize, jobs: &[Level; 5], job: u8| -> Vec<Offer> { jobs[level].pool.iter().filter_map(|t| Offer::of(t, (job, level as u8 + 1), &mut |_| 0, &mut Here(&shared, kind))).collect() };
            let mut seen = std::collections::BTreeSet::new();
            for _ in 0..60 {
                let books: Vec<Offer> = offers(0, librarian, 9).into_iter().filter(|o| !crate::enchant::of(&o.result).is_empty()).collect();
                assert_eq!(books.len(), 1, "{name}");
                let (id, _) = crate::enchant::of(&books[0].result)[0];
                seen.insert(crate::enchant::get(id).unwrap().name.to_owned());
            }
            assert_eq!(seen, first[kind].iter().map(|e| (*e).to_owned()).collect(), "{name}");
            // The best books come one to each land.
            let best = offers(4, librarian, 9);
            assert_eq!(best.iter().filter(|o| !crate::enchant::of(&o.result).is_empty()).count(), 1, "{name}");
            for level in 0..5 {
                assert!(!offers(level, armorer, 1).is_empty(), "{name} {level}");
            }
        }
        assert_eq!(table[usize::from(job("farmer"))][0].pool, games()[usize::from(job("farmer"))][0].pool, "the rest stay as they were");
    }
}
