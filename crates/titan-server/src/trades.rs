//! Villager trades, from the game's own trade lists (`data/trades.txt`, made
//! by `titan-datagen` from `trade_set` and `villager_trade`).
//!
//! A villager with a job gets a few offers of its level when it takes the
//! job and more each time it levels up, by trading. Offers run out after so
//! many uses and come back twice a day.

use std::sync::OnceLock;

use crate::menu::Stack;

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
#[derive(Debug, Clone, PartialEq)]
pub struct Trade {
    pub name: String,
    pub wants: (i32, i32),
    /// The potion the item wanted must hold (a water bottle), if one.
    pub wants_potion: Option<u32>,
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
}

/// What a villager's offers depend on besides chance: its kind, and the maps it can draw.
pub trait Origin {
    /// Its kind (an index into [`KINDS`]).
    fn kind(&self) -> u8;
    /// A map of the nearest structure it names that is not on a map yet
    /// (`ExplorationMapFunction`), or `None` when there is none near enough.
    fn explorer_map(&mut self, map: &MapSpec<'_>) -> Option<Stack>;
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

struct Table {
    /// By profession and level (0 to 4): how many offers, and the trades to draw them from.
    levels: Vec<[(usize, Vec<Trade>); 5]>,
}

fn table() -> &'static Table {
    static TABLE: OnceLock<Table> = OnceLock::new();
    TABLE.get_or_init(|| {
        let mut levels: Vec<[(usize, Vec<Trade>); 5]> = (0..PROFESSIONS.len()).map(|_| Default::default()).collect();
        let item = |name: &str| crate::drops::item_named(name);
        for line in include_str!("../data/trades.txt").lines() {
            let p: Vec<&str> = line.split_whitespace().collect();
            let profession = |name: &str| PROFESSIONS.iter().position(|x| *x == name);
            match p.as_slice() {
                ["L", prof, level, amount] => {
                    if let (Some(prof), Ok(level), Ok(amount)) = (profession(prof), level.parse::<usize>(), amount.parse()) {
                        if (1..=5).contains(&level) {
                            levels[prof][level - 1].0 = amount;
                        }
                    }
                }
                ["T", prof, level, name, wants, wc, also, ac, gives, gc, max_uses, xp, discount, enchant, when] => {
                    let (Some(prof), Ok(level)) = (profession(prof), level.parse::<usize>()) else { continue };
                    let (wants, wants_potion) = match wants.split_once('@') {
                        Some((wants, potion)) => (wants, crate::effects::potion_id(potion)),
                        None => (*wants, None),
                    };
                    let (Some(wants), Some(gives)) = (item(wants), item(gives)) else { continue };
                    let also = if *also == "-" { None } else { item(also).map(|a| (a, ac.parse().unwrap_or(1))) };
                    let when = when.split(',').filter_map(|k| KINDS.iter().position(|x| x == &k).map(|i| i as u8)).collect();
                    if (1..=5).contains(&level) {
                        levels[prof][level - 1].1.push(Trade { name: (*name).to_owned(), wants: (wants, wc.parse().unwrap_or(1)), wants_potion, also, gives: (gives, gc.parse().unwrap_or(1)), max_uses: max_uses.parse().unwrap_or(4), xp: xp.parse().unwrap_or(1), discount: discount.parse().unwrap_or(0.0), enchant: (*enchant != "-").then(|| (*enchant).to_owned()), when });
                    }
                }
                _ => {}
            }
        }
        Table { levels }
    })
}

fn find(name: &str) -> Option<Trade> {
    table().levels.iter().flatten().flat_map(|(_, trades)| trades).find(|t| t.name == name).cloned()
}

/// An offer a villager makes: the trade and how often it has been taken.
#[derive(Debug, Clone, PartialEq)]
pub struct Offer {
    pub trade: Trade,
    pub uses: i32,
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
        let right_kind = match self.trade.wants_potion {
            Some(potion) => crate::effects::potion_of(&a.to_raw()) == Some((item, potion)),
            None => a.data == [0, 0],
        };
        if !right_kind {
            return false;
        }
        match self.trade.also {
            Some((item, count)) => !b.is_empty() && b.item == item && b.count >= count,
            None => b.is_empty(),
        }
    }

    pub fn result(&self) -> Stack {
        self.result.clone()
    }

    /// The first price: the trade's, raised by what the enchantment costs.
    pub fn price(&self) -> (i32, i32) {
        (self.trade.wants.0, (self.trade.wants.1 + self.extra).clamp(1, 64))
    }

    /// A new offer of a trade (`VillagerTrade.getOffer`), its item made now: enchanted, dyed,
    /// filled or drawn. `None` if this villager does not offer it (it is of another kind, or
    /// there is nothing to draw a map of).
    fn of(trade: &Trade, roll: &mut dyn FnMut(usize) -> usize, origin: &mut dyn Origin) -> Option<Self> {
        if !trade.when.is_empty() && !trade.when.contains(&origin.kind()) {
            return None;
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
        Some(Self { trade: trade.clone(), uses: 0, result, extra })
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
    /// The players who cured it of being a zombie: they get its curing discount.
    pub cured_by: Vec<uuid::Uuid>,
}

impl Trader {
    /// A villager that has just taken a job: the offers of the first level.
    pub fn new(profession: u8, roll: &mut dyn FnMut(usize) -> usize, origin: &mut dyn Origin) -> Self {
        let mut trader = Self { profession, level: 1, xp: 0, offers: Vec::new(), cured_by: Vec::new() };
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
        trader.xp = LEVEL_XP.get(usize::from(trader.level) - 2).copied().unwrap_or(0);
        trader
    }

    /// A wandering trader: two things it buys, five common wares and two rarer ones, for good.
    pub fn wandering(roll: &mut dyn FnMut(usize) -> usize) -> Self {
        let mut trader = Self { profession: WANDERING, level: 1, xp: 0, offers: Vec::new(), cured_by: Vec::new() };
        for part in 1..=3 {
            trader.level = part;
            trader.add_offers(roll, &mut Plains);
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
        let Some((amount, pool)) = table().levels.get(usize::from(self.profession)).and_then(|l| l.get(usize::from(self.level) - 1)) else { return };
        let mut left: Vec<&Trade> = pool.iter().filter(|t| !self.offers.iter().any(|o| o.trade.name == t.name)).collect();
        let mut found = 0;
        while found < *amount && !left.is_empty() {
            let trade = left.remove(roll(left.len()));
            if let Some(offer) = Offer::of(trade, roll, origin) {
                self.offers.push(offer);
                found += 1;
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
            o.uses = 0;
        }
    }

    /// For `creatures.txt`: `profession:level:xp:name=uses=extra=enchantment.level/...,...`.
    pub fn to_token(&self) -> String {
        let offers: Vec<String> = self
            .offers
            .iter()
            .map(|o| {
                let enchantments: Vec<String> = crate::enchant::of(&o.result).iter().map(|(id, level)| format!("{id}.{level}")).collect();
                // What was made with data of its own (dyed, a potion, a map) is kept whole.
                let made: String = if o.made() { o.result.data.iter().map(|b| format!("{b:02x}")).collect() } else { String::new() };
                format!("{}={}={}={}={made}", o.trade.name, o.uses, o.extra, enchantments.join("/"))
            })
            .collect();
        let cured: Vec<String> = self.cured_by.iter().map(uuid::Uuid::to_string).collect();
        format!("{}:{}:{}:{}:{}", PROFESSIONS[usize::from(self.profession)], self.level, self.xp, offers.join(","), cured.join(","))
    }

    /// What it offers one player: those who cured it pay the game's curing price
    /// (its reputation with them, 125, times each trade's discount, off the price).
    pub fn for_player(&self, player: uuid::Uuid) -> Self {
        let mut view = self.clone();
        if self.cured_by.contains(&player) {
            for o in &mut view.offers {
                o.extra -= (125.0 * o.trade.discount).floor() as i32;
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
            let trade = find(fields.next()?)?;
            let uses = fields.next().and_then(|u| u.parse().ok()).unwrap_or(0);
            let extra = fields.next().and_then(|u| u.parse().ok()).unwrap_or(0);
            let enchantments: Vec<(i32, i32)> = fields.next().unwrap_or("").split('/').filter_map(|e| {
                let (id, level) = e.split_once('.')?;
                Some((id.parse().ok()?, level.parse().ok()?))
            }).collect();
            let made: Vec<u8> = fields.next().unwrap_or("").as_bytes().chunks(2).filter_map(|h| u8::from_str_radix(std::str::from_utf8(h).ok()?, 16).ok()).collect();
            let result = if made.len() >= 2 {
                Stack { item: trade.gives.0, count: if trade.enchant.as_deref() == Some("dye") { 1 } else { trade.gives.1 }, data: made }
            } else {
                crate::enchant::apply(&Stack::new(trade.gives.0, trade.gives.1), &enchantments)
            };
            Some(Offer { trade, uses, result, extra })
        });
        let offers = offers.collect();
        let cured_by = parts.next().unwrap_or("").split(',').filter_map(|u| u.parse().ok()).collect();
        Some(Self { profession, level, xp, offers, cured_by })
    }

    /// The offers as the game saves a villager's (`Offers`): what each costs and gives, how
    /// often it was taken and may be. What is given keeps Titan's own stack whole too.
    pub fn offers_to_game(&self) -> crate::nbt::Tag {
        use crate::nbt::{Tag, compound};
        let cost = |(item, count): (i32, i32)| compound([("id", Tag::String(format!("minecraft:{}", crate::drops::item_name(item).unwrap_or("air")))), ("count", Tag::Int(count))]);
        let recipes = self
            .offers
            .iter()
            .map(|o| {
                let mut fields = vec![("buy".to_owned(), cost(o.price()))];
                if let Some(b) = o.trade.also {
                    fields.push(("buyB".to_owned(), cost(b)));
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
                    ("demand".to_owned(), Tag::Int(0)),
                ]);
                Tag::Compound(fields)
            })
            .collect();
        compound([("Recipes", Tag::List(recipes))])
    }

    /// A villager's offers as the game saved them, each matched to the trade of its job that
    /// costs and gives the same; `None` if any cannot be (then they are made afresh).
    pub fn from_game_offers(profession: u8, level: u8, xp: u32, offers: &crate::nbt::Tag) -> Option<Self> {
        use crate::nbt::Tag;
        let item = |t: &Tag| -> Option<(i32, i32)> {
            let id = crate::drops::item_named(t.get("id")?.as_str()?.trim_start_matches("minecraft:"))?;
            Some((id, t.get("count").and_then(Tag::as_int).unwrap_or(1)))
        };
        let pool: Vec<&Trade> = table().levels.get(usize::from(profession))?.iter().flat_map(|(_, trades)| trades).collect();
        let mut made = Vec::new();
        for recipe in offers.get("Recipes")?.as_list()? {
            let buy = item(recipe.get("buy")?)?;
            let also = recipe.get("buyB").and_then(item);
            let sell = recipe.get("sell")?;
            let gives = item(sell)?;
            let trade = pool.iter().find(|t| t.wants.0 == buy.0 && t.gives.0 == gives.0 && t.also.map(|a| a.0) == also.map(|a| a.0) && !made.iter().any(|o: &Offer| o.trade.name == t.name))?;
            let result = crate::playerdata::item_from_tag(sell).map_or_else(|| Stack::new(gives.0, gives.1), |raw| Stack::from_raw(&raw));
            made.push(Offer { trade: (*trade).clone(), uses: recipe.get("uses").and_then(Tag::as_int).unwrap_or(0), result, extra: buy.1 - trade.wants.1 });
        }
        Some(Self { profession, level: level.clamp(1, 5), xp, offers: made, cured_by: Vec::new() })
    }

    /// The level bar: progress toward the next level is shown until the last.
    pub fn shows_progress(&self) -> bool {
        self.level < 5 && self.profession != WANDERING
    }
}

/// The body of a Merchant Offers packet for window `window`.
pub fn offers_packet(window: i32, trader: &Trader) -> titan_protocol::packets::play::MerchantOffers {
    use titan_protocol::packets::play::{MerchantOffer, MerchantOffers};
    let offers = trader
        .offers
        .iter()
        .map(|o| MerchantOffer {
            cost_a: o.price(),
            // A water bottle wanted is asked for as one: the potion it holds.
            cost_a_components: o.trade.wants_potion.map(|potion| {
                let mut out = vec![1];
                out.extend_from_slice(&crate::effects::potion_component(potion));
                out
            }).unwrap_or_default(),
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
    fn every_job_has_trades_from_the_game() {
        for (i, name) in PROFESSIONS.iter().enumerate() {
            let first = &table().levels[i][0];
            if i == usize::from(WANDERING) {
                assert_eq!((first.0, table().levels[i][1].0, table().levels[i][2].0), (2, 5, 2));
                let mut pick = |n: usize| n - 1;
                let mut trader = Trader::wandering(&mut pick);
                assert!(trader.offers.len() >= 8 && !trader.shows_progress(), "{}", trader.offers.len());
                assert!(!trader.traded(0, &mut pick, &mut Plains) && trader.level == 1);
                assert_eq!(Trader::from_token(&trader.to_token()).unwrap(), trader);
            } else if matches!(*name, "none" | "nitwit") {
                assert!(first.1.is_empty());
            } else {
                assert!(first.0 >= 2 && !first.1.is_empty(), "{name}");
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
    fn an_offer_is_paid_for_with_enough_of_the_right_items() {
        let emerald = crate::drops::item_named("emerald").unwrap();
        let bread = crate::drops::item_named("bread").unwrap();
        let offer = Offer { trade: Trade { name: "x".into(), wants: (emerald, 1), wants_potion: None, also: None, gives: (bread, 6), max_uses: 16, xp: 1, discount: 0.05, enchant: None, when: Vec::new() }, uses: 0, result: Stack::new(bread, 6), extra: 0 };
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
        let pool = &table().levels[usize::from(profession)][usize::from(level) - 1].1;
        pool.iter().filter_map(|t| Offer::of(t, &mut |n| n / 2, origin)).collect()
    }

    #[test]
    fn every_trade_of_the_game_is_made() {
        // All 399 trade lines are read: none is passed over for an item or a kind unknown.
        let lines = include_str!("../data/trades.txt").lines().filter(|l| l.starts_with("T ")).count();
        let read: usize = table().levels.iter().flatten().map(|(_, t)| t.len()).sum();
        assert_eq!(read, lines);
        // And each can be offered by a villager of some kind, with what it gives made.
        for (profession, levels) in table().levels.iter().enumerate() {
            for (level, (_, pool)) in levels.iter().enumerate() {
                for trade in pool {
                    let made = (0..KINDS.len() as u8).find_map(|kind| Offer::of(trade, &mut |n| n / 2, &mut Drawer(kind, Vec::new())));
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
        let mut trader = Trader { profession: job("cartographer"), level: 3, xp: 0, offers: Vec::new(), cured_by: Vec::new() };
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
        let trader = Trader { profession: job("leatherworker"), level: 1, xp: 0, offers: vec![armour.clone(), arrows.clone()], cured_by: Vec::new() };
        assert_eq!(Trader::from_token(&trader.to_token()).unwrap(), trader);
    }

    #[test]
    fn the_wandering_trader_buys_water_bottles_only() {
        let buying = &table().levels[usize::from(WANDERING)][0].1;
        let trade = buying.iter().find(|t| t.name.contains("water_bottle")).unwrap();
        let offer = Offer::of(trade, &mut |_| 0, &mut Plains).unwrap();
        let water = Stack::from_raw(&crate::effects::potion_stack("potion", "water", 1).unwrap());
        let poison = Stack::from_raw(&crate::effects::potion_stack("potion", "poison", 1).unwrap());
        assert!(offer.paid_by(&water, &Stack::EMPTY));
        assert!(!offer.paid_by(&poison, &Stack::EMPTY));
        // And asks for one by its potion, so the game shows a water bottle.
        let packet = offers_packet(1, &Trader { profession: WANDERING, level: 1, xp: 0, offers: vec![offer], cured_by: Vec::new() });
        assert_eq!(packet.offers[0].cost_a_components[0], 1);
    }

    #[test]
    fn cartographers_draw_explorer_maps() {
        let mut drawer = Drawer(2, Vec::new());
        let offers = every_offer(job("cartographer"), 5, &mut drawer);
        assert!(offers.iter().any(|o| o.trade.name.contains("mansion")));
        assert_eq!(drawer.1, ["mansion"]);
    }
}
