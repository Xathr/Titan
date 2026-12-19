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

/// One trade from the list.
#[derive(Debug, Clone, PartialEq)]
pub struct Trade {
    pub name: String,
    pub wants: (i32, i32),
    pub also: Option<(i32, i32)>,
    pub gives: (i32, i32),
    pub max_uses: i32,
    pub xp: i32,
    pub discount: f32,
    /// How the item given is enchanted (`R:…` or `L:…`, as in loot), if it is.
    pub enchant: Option<String>,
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
                ["T", prof, level, name, wants, wc, also, ac, gives, gc, max_uses, xp, discount, enchant] => {
                    let (Some(prof), Ok(level)) = (profession(prof), level.parse::<usize>()) else { continue };
                    let (Some(wants), Some(gives)) = (item(wants), item(gives)) else { continue };
                    let also = if *also == "-" { None } else { item(also).map(|a| (a, ac.parse().unwrap_or(1))) };
                    if (1..=5).contains(&level) {
                        levels[prof][level - 1].1.push(Trade { name: (*name).to_owned(), wants: (wants, wc.parse().unwrap_or(1)), also, gives: (gives, gc.parse().unwrap_or(1)), max_uses: max_uses.parse().unwrap_or(4), xp: xp.parse().unwrap_or(1), discount: discount.parse().unwrap_or(0.0), enchant: (*enchant != "-").then(|| (*enchant).to_owned()) });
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
        if a.is_empty() || a.item != item || a.count < count || a.data != [0, 0] {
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

    /// A new offer of a trade, its item enchanted now if the trade enchants it.
    fn of(trade: &Trade, roll: &mut dyn FnMut(usize) -> usize) -> Self {
        let plain = Stack::new(trade.gives.0, trade.gives.1);
        let (result, extra) = match &trade.enchant {
            Some(spec) => crate::enchant::for_trade(&mut RollDice(roll), &plain, spec),
            None => (plain, 0),
        };
        Self { trade: trade.clone(), uses: 0, result, extra }
    }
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
    pub fn new(profession: u8, roll: &mut dyn FnMut(usize) -> usize) -> Self {
        let mut trader = Self { profession, level: 1, xp: 0, offers: Vec::new(), cured_by: Vec::new() };
        trader.add_offers(roll);
        trader
    }

    /// A wandering trader: two things it buys, five common wares and two rarer ones, for good.
    pub fn wandering(roll: &mut dyn FnMut(usize) -> usize) -> Self {
        let mut trader = Self { profession: WANDERING, level: 1, xp: 0, offers: Vec::new(), cured_by: Vec::new() };
        for part in 1..=3 {
            trader.level = part;
            trader.add_offers(roll);
        }
        trader.level = 1;
        trader
    }

    /// Whether it has anything to trade at all (a nitwit or a villager without a job does not).
    pub fn trades(&self) -> bool {
        !self.offers.is_empty()
    }

    /// `addOffersFromTradeSet`: a few trades of its level it does not offer yet, drawn at random.
    fn add_offers(&mut self, roll: &mut dyn FnMut(usize) -> usize) {
        let Some((amount, pool)) = table().levels.get(usize::from(self.profession)).and_then(|l| l.get(usize::from(self.level) - 1)) else { return };
        let mut left: Vec<&Trade> = pool.iter().filter(|t| !self.offers.iter().any(|o| o.trade.name == t.name)).collect();
        for _ in 0..*amount {
            if left.is_empty() {
                break;
            }
            let trade = left.remove(roll(left.len()));
            self.offers.push(Offer::of(trade, roll));
        }
    }

    /// The villager made a trade: experience for it, and a new level with new offers once it has enough.
    pub fn traded(&mut self, offer: usize, roll: &mut dyn FnMut(usize) -> usize) -> bool {
        let Some(o) = self.offers.get_mut(offer) else { return false };
        o.uses += 1;
        if self.profession == WANDERING {
            return false;
        }
        self.xp += o.trade.xp.max(0) as u32;
        let next = LEVEL_XP.get(usize::from(self.level) - 1).copied();
        if next.is_some_and(|need| self.xp >= need) && self.level < 5 {
            self.level += 1;
            self.add_offers(roll);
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
                format!("{}={}={}={}", o.trade.name, o.uses, o.extra, enchantments.join("/"))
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
            let result = crate::enchant::apply(&Stack::new(trade.gives.0, trade.gives.1), &enchantments);
            Some(Offer { trade, uses, result, extra })
        });
        let offers = offers.collect();
        let cured_by = parts.next().unwrap_or("").split(',').filter_map(|u| u.parse().ok()).collect();
        Some(Self { profession, level, xp, offers, cured_by })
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
                assert!(!trader.traded(0, &mut pick) && trader.level == 1);
                assert_eq!(Trader::from_token(&trader.to_token()).unwrap(), trader);
            } else if matches!(*name, "none" | "nitwit") {
                assert!(first.1.is_empty());
            } else {
                assert!(first.0 >= 2 && !first.1.is_empty(), "{name}");
            }
        }
        let farmer = PROFESSIONS.iter().position(|p| *p == "farmer").unwrap() as u8;
        let mut pick = |n: usize| n - 1;
        let mut trader = Trader::new(farmer, &mut pick);
        assert_eq!(trader.offers.len(), 2);
        assert!(trader.offers.iter().all(|o| o.trade.name.starts_with("farmer/1/")));
        // Enough trades bring the next level and its offers.
        while trader.level == 1 {
            trader.traded(0, &mut pick);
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
            let t = Trader::new(librarian, &mut roll);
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
        let trader = Trader::new(farmer, &mut |n| n - 1);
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
        let offer = Offer { trade: Trade { name: "x".into(), wants: (emerald, 1), also: None, gives: (bread, 6), max_uses: 16, xp: 1, discount: 0.05, enchant: None }, uses: 0, result: Stack::new(bread, 6), extra: 0 };
        assert!(offer.paid_by(&Stack::new(emerald, 3), &Stack::EMPTY));
        assert!(!offer.paid_by(&Stack::new(bread, 3), &Stack::EMPTY));
        assert!(!offer.paid_by(&Stack::new(emerald, 3), &Stack::new(bread, 1)));
        assert_eq!(offer.result(), Stack::new(bread, 6));
    }
}
