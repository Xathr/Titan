//! A survival player's health: falling, the void, dying and coming back.
//!
//! This lives with the connection, since only that player's client needs it.
//! Moving, healing and taking damage tire the player; food and saturation pay
//! for it, and an empty stomach starves them down to half a heart.


use crate::nbt::Tag;

/// Full health, in half hearts.
pub const MAX_HEALTH: f32 = 20.0;
/// Seconds between the points of health that come back.

#[derive(Debug)]
pub struct Vitals {
    health: f32,
    food: i32,
    saturation: f32,
    exhaustion: f32,
    /// Starving has hurt the player this time round.
    starving: bool,
    /// Who last hurt them (by entity id) and when: a death soon after is put down to them.
    pub foe: Option<(i32, std::time::Instant)>,
    /// The player who last hurt them, and when: what comes of it is that player's doing first.
    pub foe_player: Option<(i32, std::time::Instant)>,
    /// When the fight they are in began, and when they were last hurt in it.
    pub fight: Option<(std::time::Instant, std::time::Instant)>,
    /// Until when nothing hurts them, as their game has not shown them the world yet.
    pub loading: Option<std::time::Instant>,
    /// What they last climbed and have not stood on the ground since: a fall is from that.
    pub climbed: Option<&'static str>,
    /// False when the server has hunger turned off.
    pub hungry: bool,
    dead: bool,
    /// The most that can count as (`fall_from_at_most`).
    cap: Option<f64>,
    /// Highest point since the feet last left the ground, while falling.
    peak: Option<f64>,
    pub drift: Drift,
    /// The height they last moved to, unless the server has moved them since.
    last: Option<f64>,
    /// When they were last hurt, and how hard (before armour).
    last_hit: Option<(std::time::Instant, f32)>,
    /// The game's food tick timer, and ticks lived, both in game ticks.
    timer: u32,
    age: u32,
    /// Status effects in force.
    pub effects: crate::effects::Active,
    /// Extra hearts that take hits first (a golden apple's).
    absorption: f32,
    /// The most health there can be.
    most: f32,
}

impl Default for Vitals {
    fn default() -> Self {
        Self { health: MAX_HEALTH, food: 20, saturation: 5.0, exhaustion: 0.0, starving: false, foe: None, foe_player: None, fight: None, loading: None, climbed: None, effects: crate::effects::Active::default(), absorption: 0.0, most: MAX_HEALTH, hungry: true, dead: false, peak: None, last: None, drift: Drift::default(), last_hit: None, cap: None, timer: 0, age: 0 }
    }
}

/// How fast the game's server believes a player to be going. It leaves their moves to them, so
/// all it knows of is jumps and knocks, wearing off a fiftieth a tick; and a knock is reckoned from it.
#[derive(Clone, Copy, Debug, Default)]
pub struct Drift {
    speed: (f64, f64, f64),
    since: Option<std::time::Instant>,
}

impl Drift {
    /// How fast that is by now (`LivingEntity.aiStep`: what is hardly any is none).
    fn now(&self) -> (f64, f64, f64) {
        let ticks = self.since.map_or(0.0, |t| (t.elapsed().as_secs_f64() * 20.0).floor());
        let left = 0.98f64.powf(ticks);
        let (x, y, z) = (self.speed.0 * left, self.speed.1 * left, self.speed.2 * left);
        let (x, z) = if x * x + z * z < 9.0e-6 { (0.0, 0.0) } else { (x, z) };
        (x, if y.abs() < 0.003 { 0.0 } else { y }, z)
    }

    fn set(&mut self, speed: (f64, f64, f64)) {
        *self = Self { speed, since: Some(std::time::Instant::now()) };
    }

    /// They jumped (`LivingEntity.jumpFromGround`), further ahead if `sprinting` where they look.
    pub fn jump(&mut self, power: f64, sprinting: Option<f32>) {
        let (x, y, z) = self.now();
        let (ax, az) = sprinting.map_or((0.0, 0.0), |yaw| (-f64::from(yaw.to_radians().sin()) * 0.2, f64::from(yaw.to_radians().cos()) * 0.2));
        self.set((x + ax, y.max(power), z + az));
    }

    /// How a blow sends them off (`LivingEntity.knockback`): pushed `(x, z)`, a length of 1
    /// being the usual 0.4 and more than that a second push on top of the first; `keeps` is what
    /// they do not resist. It wears off from there, unless a player dealt it (`stays` false).
    pub fn knock(&mut self, (x, z): (f64, f64), keeps: f64, on_ground: bool, stays: bool) -> (f64, f64, f64) {
        let (east, up, south) = self.now();
        let force = x.hypot(z) * 0.4;
        let more = (force > 0.4 + 1.0e-6).then_some(force - 0.2);
        let lift = |y: f64, power: f64| if on_ground { (y / 2.0 + power * keeps).min(0.4) } else { y };
        let y = lift(up, force.min(0.4));
        let y = more.map_or(y, |power| lift(y, power));
        // (Halved for each push.)
        let left = if more.is_some() { 0.25 } else { 0.5 };
        let speed = (east * left + x * 0.4 * keeps, y, south * left + z * 0.4 * keeps);
        if stays {
            self.set(speed);
        }
        speed
    }
}

/// What a block does to a fall that ends on it (`Block.fallOn`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Landing {
    /// How much of the way fallen counts, and what is added to it.
    pub counts: f64,
    pub more: f64,
    /// How much of the harm comes through.
    pub harm: f64,
    pub cause: &'static str,
}

impl Landing {
    pub const HARD: Self = Self { counts: 1.0, more: 0.0, harm: 1.0, cause: "fall" };

    pub fn on(blocks: &crate::world::WorldBlocks, state: u16) -> Self {
        match blocks.name_of(state) {
            "slime_block" => Self { harm: 0.0, ..Self::HARD },
            "hay_block" | "honey_block" => Self { harm: 0.2f32 as f64, ..Self::HARD },
            "shelf_mushroom" => Self { counts: 0.5, ..Self::HARD },
            // (Not one of straw.)
            n if n.ends_with("_bed") && n != "straw_bed" => Self { counts: 0.5, ..Self::HARD },
            "pointed_dripstone" | "icicle" if blocks.property(state, "vertical_direction") == Some("up") && blocks.property(state, "thickness") == Some("tip") => Self { more: 2.5, harm: 2.0, cause: "stalagmite", ..Self::HARD },
            _ => Self::HARD,
        }
    }

    /// The harm of a fall of so many blocks, `safe` of which do none
    /// (`LivingEntity.calculateFallDamage`).
    pub fn hurts(&self, fell: f64, safe: f64, multiplier: f64) -> f32 {
        ((fell * self.counts + self.more + 1.0e-6 - safe) * self.harm * multiplier).floor().max(0.0) as f32
    }
}

/// How long the server waits for a game to say it has shown the world (`clientLoadedTimeoutTimer`).
const LOADING: std::time::Duration = std::time::Duration::from_secs(3);
/// How long after the last harm a fight is over (`CombatTracker.RESET_COMBAT_STATUS_TIME`).
/// How long after a hurt the next lands whole: ten ticks. (What hurts every so often is looked at
/// by a clock that is a hair early at times, and must not miss its turn for it.)
const LANDS_AGAIN: std::time::Duration = std::time::Duration::from_millis(475);

const FIGHT: std::time::Duration = std::time::Duration::from_secs(15);

impl Vitals {
    /// They have joined, or come back to life: nothing hurts them until their game is ready.
    pub fn begin_loading(&mut self) {
        self.loading = Some(std::time::Instant::now() + LOADING);
    }

    pub fn is_loading(&mut self) -> bool {
        self.loading = self.loading.filter(|until| *until > std::time::Instant::now());
        self.loading.is_some()
    }

    /// They were hurt, by a creature or player if `by_someone`. Returns whether a fight begins.
    pub fn fights(&mut self, by_someone: bool) -> bool {
        let now = std::time::Instant::now();
        match &mut self.fight {
            Some((_, last)) => *last = now,
            None if by_someone => {
                self.fight = Some((now, now));
                return true;
            }
            None => {}
        }
        false
    }

    /// Who has them on their conscience if they die now (`LivingEntity.getKillCredit`): a player
    /// who hurt them in the last five seconds, or else a creature that did.
    pub fn credit(&self) -> Option<i32> {
        let lately = |foe: Option<(i32, std::time::Instant)>| foe.filter(|(_, when)| when.elapsed() < std::time::Duration::from_secs(5)).map(|(id, _)| id);
        lately(self.foe_player).or_else(|| lately(self.foe))
    }

    /// How many ticks the fight that is now over went on, if one is.
    pub fn fight_over(&mut self, dead: bool) -> Option<i32> {
        let (began, _) = self.fight.filter(|(_, last)| dead || last.elapsed() > FIGHT)?;
        self.fight = None;
        Some((began.elapsed().as_millis() / 50) as i32)
    }

    pub fn health(&self) -> f32 {
        self.health
    }

    pub fn food(&self) -> i32 {
        self.food
    }

    pub fn saturation(&self) -> f32 {
        self.saturation
    }

    /// Whether eating would do anything (or the food can always be eaten).
    pub fn can_eat(&self, always: bool) -> bool {
        !self.dead && (always || self.food < 20)
    }

    /// Tires the player; enough of it empties saturation, then food, a point a tick at most.
    pub fn exhaust(&mut self, amount: f32) {
        if !self.hungry {
            return;
        }
        self.exhaustion = (self.exhaustion + amount).min(40.0);
    }

    /// Eats something: more food, and saturation up to the food level.
    pub fn eat(&mut self, nutrition: i32, saturation: f32) {
        self.food = (self.food + nutrition).min(20);
        self.saturation = (self.saturation + saturation).min(self.food as f32);
    }

    /// One of these set outright, as a Java plugin does.
    pub fn set(&mut self, which: crate::players::Vital, to: f32) {
        use crate::players::Vital;
        if self.dead {
            return;
        }
        match which {
            // (Never to nothing: that is a death, which comes of being hurt.)
            Vital::Health if to > 0.0 => self.health = to.min(self.most),
            Vital::Food => self.food = (to as i32).clamp(0, 20),
            Vital::Saturation => self.saturation = to.max(0.0),
            Vital::Exhaustion => self.exhaustion = to.clamp(0.0, 40.0),
            Vital::Absorption => self.set_absorption(to),
            Vital::Health | Vital::Air => {}
        }
    }

    /// Whether starving should hurt the player now (once per time it does).
    pub fn take_starving(&mut self) -> bool {
        std::mem::take(&mut self.starving)
    }

    pub fn is_dead(&self) -> bool {
        self.dead
    }

    /// Whether this game mode can be hurt: survival and adventure.
    pub fn vulnerable(game_mode: i32) -> bool {
        matches!(game_mode, 0 | 2)
    }

    /// Health back (regeneration, a potion of healing), up to full.
    pub fn heal(&mut self, amount: f32) {
        if !self.dead {
            self.health = (self.health + amount).min(self.most);
        }
    }

    /// Golden hearts over the red ones, used up first by hits.
    pub fn absorption(&self) -> f32 {
        self.absorption
    }

    pub fn set_absorption(&mut self, amount: f32) {
        self.absorption = amount.max(0.0);
    }

    /// What of a hurt gets through: for half a second after one only a harder one lands, and
    /// only what it has over the last (`LivingEntity.damageCooldownTime`), and whether they are
    /// struck afresh. `/kill` `bypasses` that.
    pub fn lands(&mut self, amount: f32, bypasses: bool) -> Option<(f32, bool)> {
        let recent = self.last_hit.filter(|(t, _)| !bypasses && t.elapsed() < LANDS_AGAIN);
        match recent {
            Some((_, before)) if amount <= before => None,
            // (The half second runs from the first blow; a harder one only raises the bar.)
            Some((since, before)) => {
                self.last_hit = Some((since, amount));
                Some((amount - before, false))
            }
            None => {
                self.last_hit = Some((std::time::Instant::now(), amount));
                Some((amount, true))
            }
        }
    }

    /// Takes away health; true if that was the end of the player.
    pub fn hurt(&mut self, amount: f32) -> bool {
        if self.dead || amount <= 0.0 {
            return false;
        }
        let soaked = amount.min(self.absorption);
        self.absorption -= soaked;
        let amount = amount - soaked;
        self.health = (self.health - amount).max(0.0);
        if self.health == 0.0 {
            self.dead = true;
        }
        self.dead
    }

    /// Whether the player has left the ground and is on the way down.
    pub fn is_falling(&self) -> bool {
        self.peak.is_some()
    }

    /// Something broke the fall: it starts over from where they are.
    pub fn break_fall(&mut self) {
        self.peak = None;
    }

    /// Forgets a fall in progress: the player was moved by the server, not by gravity.
    pub fn forget_fall(&mut self) {
        self.peak = None;
        self.last = None;
    }

    /// Until they land they fall from no higher than this: a gust threw them up from there.
    pub fn fall_from_at_most(&mut self, height: f64) {
        self.cap = Some(height);
        self.peak = self.peak.map(|p| p.min(height));
    }

    /// Saved from what would have been the end, by a totem.
    pub fn spare(&mut self) {
        self.dead = false;
        self.health = 1.0;
    }

    /// Back to full health, alive.
    pub fn revive(&mut self) {
        *self = Self::default();
    }

    /// How far the player has fallen so far, if they are falling.
    pub fn fallen(&self, y: f64) -> f64 {
        self.peak.map_or(0.0, |peak| peak - y)
    }

    /// The player moved to height `y`. Returns the damage from landing after
    /// a long fall, or from the void. `soft` is true in water or when flying.
    #[cfg(test)]
    pub fn moved(&mut self, y: f64, on_ground: bool, soft: bool) -> f32 {
        self.moved_onto(y, on_ground, soft, (Landing::HARD, 3.0, 1.0), -128.0)
    }

    /// As [`moved`](Self::moved), with the height that can be fallen without
    /// harm (three blocks, more with jump boost), how much harder or softer falls are for
    /// them, and what they come down on (`ground`, `safe`, `multiplier`).
    pub fn moved_onto(&mut self, y: f64, on_ground: bool, soft: bool, (ground, safe, multiplier): (Landing, f64, f64), void: f64) -> f32 {
        if self.dead {
            return 0.0;
        }
        if soft || on_ground {
            self.cap = None;
            let fell = self.peak.take().map_or(0.0, |peak| peak - y);
            if on_ground && !soft && fell > 0.0 {
                let hurts = ground.hurts(fell, safe, multiplier);
                if hurts > 0.0 {
                    self.last = Some(y);
                    return hurts;
                }
            }
        } else {
            // (Any way up starts the fall over: `ServerGamePacketListenerImpl.movedUpwards`.)
            // It starts from where they last stood.
            let before = self.last.unwrap_or(y);
            let peak = if y > before { y } else { self.peak.unwrap_or(before) };
            self.peak = Some(self.cap.map_or(peak, |c| peak.min(c)));
        }
        self.last = Some(y);
        if y < void {
            return 4.0;
        }
        0.0
    }

    /// `ticks` game ticks of the game's `FoodData.tick`: full of food with saturation to spare,
    /// a player heals quickly (a sixth of a heart for each point of saturation, twice a second,
    /// tiring them as much); with 18 or more food, a heart every four seconds, at a cost of six
    /// exhaustion; with none, starving hurts every four seconds down to `floor` health. `regen`
    /// is the natural health regeneration rule; on `peaceful` health comes back every second and
    /// food every half (`Player.aiStep`). True if health or food changed.
    pub fn tick(&mut self, ticks: u32, regen: bool, peaceful: bool, floor: f32) -> bool {
        if self.dead {
            return false;
        }
        let mut changed = false;
        let (fed, sated) = (self.food, self.saturation > 0.0);
        for _ in 0..ticks {
            if self.exhaustion <= 4.0 {
                break;
            }
            self.exhaustion -= 4.0;
            if self.saturation > 0.0 {
                self.saturation = (self.saturation - 1.0).max(0.0);
            } else if !peaceful {
                self.food = (self.food - 1).max(0);
            }
        }
        changed |= self.food != fed || (self.saturation > 0.0) != sated;
        let before = self.age;
        self.age = self.age.wrapping_add(ticks);
        if peaceful && regen {
            let passed = |every: u32| self.age / every != before / every;
            if self.health < self.most && passed(20) {
                self.health = (self.health + 1.0).min(self.most);
                changed = true;
            }
            if self.saturation < 20.0 && passed(20) {
                self.saturation += 1.0;
                changed = true;
            }
            if self.food < 20 && passed(10) {
                self.food += 1;
                changed = true;
            }
        }
        let can_heal = self.health > 0.0 && self.health < self.most;
        if regen && self.saturation > 0.0 && can_heal && self.food >= 20 {
            self.timer += ticks;
            if self.timer >= 10 {
                let spent = self.saturation.min(6.0);
                self.health = (self.health + spent / 6.0).min(self.most);
                self.exhaust(spent);
                self.timer = 0;
                changed = true;
            }
        } else if regen && self.food >= 18 && can_heal {
            self.timer += ticks;
            if self.timer >= 80 {
                self.health = (self.health + 1.0).min(self.most);
                self.exhaust(6.0);
                self.timer = 0;
                changed = true;
            }
        } else if self.food == 0 {
            self.timer += ticks;
            if self.timer >= 80 {
                // The hurt is dealt by whoever ticks this, so a death shows as one.
                self.starving = self.health > floor;
                self.timer = 0;
            }
        } else {
            self.timer = 0;
        }
        changed
    }

    /// Takes on the most health there can be. Returns whether there was more than that.
    pub fn set_most(&mut self, most: f32) -> bool {
        self.most = most.max(1.0);
        let over = self.health > self.most;
        self.health = self.health.min(self.most);
        over
    }

    /// Fills up to the most there can be, as on coming back to life.
    pub fn fill(&mut self) {
        self.health = self.most;
    }

    /// All of it that is saved.
    pub fn body(&self) -> Body {
        Body { health: self.health, food: self.food, saturation: self.saturation, exhaustion: self.exhaustion, absorption: self.absorption, timer: self.timer, effects: self.effects.all(), ..Body::default() }
    }

    /// As it was saved.
    pub fn of(body: Body) -> Self {
        let effects = crate::effects::Active::of(body.effects);
        Self { health: body.health.clamp(0.0, 1024.0), food: body.food.clamp(0, 20), saturation: body.saturation.max(0.0), exhaustion: body.exhaustion.clamp(0.0, 40.0), absorption: body.absorption.max(0.0), dead: body.health <= 0.0, most: 1024.0, timer: body.timer, effects, ..Self::default() }
    }
}

/// Health, hunger and effects, as they are saved.
#[derive(Clone, Debug, PartialEq)]
pub struct Body {
    pub health: f32,
    pub food: i32,
    pub saturation: f32,
    pub exhaustion: f32,
    pub absorption: f32,
    /// The food tick timer, in game ticks.
    pub timer: u32,
    /// Ticks of breath left, of being on fire, and of having been in the cold. (These their
    /// connection keeps count of.)
    pub air: i32,
    pub fire: i32,
    pub frozen: i32,
    pub effects: Vec<crate::effects::Effect>,
}

impl Default for Body {
    fn default() -> Self {
        Self { health: MAX_HEALTH, food: 20, saturation: 5.0, exhaustion: 0.0, absorption: 0.0, timer: 0, air: 300, fire: 0, frozen: 0, effects: Vec::new() }
    }
}

impl Body {
    /// The fields the game keeps them in.
    pub fn to_nbt(&self) -> Vec<(String, Tag)> {
        let effects = crate::effects::Effect::list_to_nbt(&self.effects);
        [
            ("Health", Tag::Float(self.health)),
            ("foodLevel", Tag::Int(self.food)),
            ("foodSaturationLevel", Tag::Float(self.saturation)),
            ("foodExhaustionLevel", Tag::Float(self.exhaustion)),
            ("foodTickTimer", Tag::Int(self.timer as i32)),
            ("AbsorptionAmount", Tag::Float(self.absorption)),
            ("Air", Tag::Short(self.air.clamp(-20, 300) as i16)),
            ("Fire", Tag::Short(self.fire.clamp(0, 32_767) as i16)),
            ("TicksFrozen", Tag::Int(self.frozen)),
            ("active_effects", Tag::List(effects)),
        ]
        .map(|(k, v)| (k.to_owned(), v))
        .into()
    }

    pub fn from_nbt(tag: &Tag) -> Option<Self> {
        let number = |key: &str| tag.get(key).and_then(crate::script::snbt::number).filter(|n| n.is_finite());
        let effects = tag.get("active_effects").and_then(Tag::as_list).unwrap_or(&[]).iter().flat_map(crate::effects::Effect::chain_from_nbt);
        Some(Self { health: number("Health")? as f32, food: number("foodLevel").unwrap_or(20.0) as i32, saturation: number("foodSaturationLevel").unwrap_or(5.0) as f32, exhaustion: number("foodExhaustionLevel").unwrap_or(0.0) as f32, absorption: number("AbsorptionAmount").unwrap_or(0.0) as f32, timer: number("foodTickTimer").unwrap_or(0.0).clamp(0.0, 80.0) as u32, air: number("Air").unwrap_or(300.0) as i32, fire: number("Fire").unwrap_or(0.0).max(0.0) as i32, frozen: number("TicksFrozen").unwrap_or(0.0).clamp(0.0, 180.0) as i32, effects: effects.collect() })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn soft_ground_and_jump_boost_take_some_of_a_fall() {
        let fall = |safe: f64, ground: Landing| {
            let mut v = Vitals::default();
            v.moved(80.0, true, false);
            v.moved(80.0, false, false);
            v.moved_onto(60.0, true, false, (ground, safe, 1.0), -128.0)
        };
        assert_eq!(fall(3.0, Landing::HARD), 17.0, "twenty blocks");
        assert_eq!(fall(3.0, Landing { harm: 0.2, ..Landing::HARD }), 3.0, "onto a hay bale: a fifth of 17, rounded down");
        assert_eq!(fall(3.0, Landing { counts: 0.5, ..Landing::HARD }), 7.0, "onto a bed: ten blocks of it count");
        assert_eq!(fall(3.0, Landing { harm: 0.0, ..Landing::HARD }), 0.0, "onto slime");
        assert_eq!(fall(5.0, Landing::HARD), 15.0, "with jump boost II");
    }

    #[test]
    fn short_falls_are_free_and_long_ones_cost_a_point_per_block_over_three() {
        let mut v = Vitals::default();
        assert_eq!(v.moved(70.0, true, false), 0.0);
        assert_eq!(v.moved(69.0, false, false), 0.0);
        assert_eq!(v.moved(67.5, true, false), 0.0, "2.5 blocks");
        v.moved(80.0, false, false);
        v.moved(70.0, false, false);
        assert_eq!(v.moved(63.6, true, false), 13.0, "16.4 blocks down is 13.4 past the safe three, rounded down");
        // Up to a block past the safe height does no harm, as in the game.
        for (from, harm) in [(73.5, 0.0), (73.99, 0.0), (74.0, 1.0), (74.2, 1.0), (75.0, 2.0)] {
            v.moved(from, false, false);
            assert_eq!(v.moved(70.0, true, false), harm, "a fall of {}", from - 70.0);
        }
    }

    #[test]
    fn each_kind_of_ground_takes_a_fall_its_own_way() {
        let shared = crate::mobs::tests::flat_with_a_player();
        let blocks = shared.world.blocks();
        let onto = |name: &str| Landing::on(blocks, blocks.parse_state(name).unwrap()).hurts(23.0, 3.0, 1.0);
        assert_eq!(onto("stone"), 20.0);
        assert_eq!(onto("hay_block"), 4.0);
        assert_eq!(onto("slime_block"), 0.0);
        assert_eq!(onto("red_bed"), 8.0, "half the way counts");
        assert_eq!(onto("straw_bed"), 20.0);
        assert_eq!(onto("pointed_dripstone[thickness=tip,vertical_direction=up]"), 45.0);
        assert_eq!(onto("pointed_dripstone[thickness=tip,vertical_direction=down]"), 20.0);
    }

    #[test]
    fn a_knock_lifts_by_what_the_game_has_it() {
        let close = |a: (f64, f64, f64), b: (f64, f64, f64)| assert!((a.0 - b.0).abs() < 1e-9 && (a.1 - b.1).abs() < 1e-9 && (a.2 - b.2).abs() < 1e-9, "{a:?} {b:?}");
        let mut d = Drift::default();
        close(d.knock((1.0, 0.0), 1.0, true, false), (0.4, 0.4, 0.0));
        close(d.knock((1.0, 0.0), 1.0, false, false), (0.4, 0.0, 0.0));
        // In netherite, a plain blow and one at a sprint (0.4, then 0.5 on top).
        close(d.knock((1.0, 0.0), 0.6, true, false), (0.24, 0.24, 0.0));
        close(d.knock((1.75, 0.0), 0.6, true, false), (0.42, 0.4, 0.0));
        // A creature's blow after another: half of the first is still in it.
        close(d.knock((1.0, 0.0), 1.0, true, true), (0.4, 0.4, 0.0));
        close(d.knock((0.0, 1.0), 1.0, true, false), (0.2, 0.4, 0.4));
        // Someone who jumped is still going up.
        let mut d = Drift::default();
        d.jump(0.42, None);
        close(d.knock((1.0, 0.0), 1.0, false, false), (0.4, 0.42, 0.0));
    }

    #[test]
    fn being_lifted_starts_a_fall_over() {
        let mut v = Vitals::default();
        for y in [100.0, 85.0, 86.0, 80.0] {
            v.moved(y, false, false);
        }
        assert_eq!(v.fallen(80.0), 6.0);
        assert_eq!(v.moved(78.0, true, false), 5.0, "eight blocks, not twenty-two");
        // Off a ledge it is the ledge that counts, unless the server moved them.
        v.moved(75.5, false, false);
        assert_eq!(v.fallen(75.5), 2.5);
        v.forget_fall();
        v.moved(20.0, false, false);
        assert_eq!(v.fallen(20.0), 0.0);
    }

    #[test]
    fn only_a_harder_hurt_lands_soon_after_one() {
        let mut v = Vitals::default();
        assert_eq!(v.lands(4.0, false), Some((4.0, true)));
        assert_eq!(v.lands(1.0, false), None);
        assert_eq!(v.lands(6.0, false), Some((2.0, false)));
        assert_eq!(v.lands(6.0, false), None);
        assert_eq!(v.lands(1.0, true), Some((1.0, true)));
    }

    #[test]
    fn water_and_flying_cancel_a_fall() {
        let mut v = Vitals::default();
        v.moved(100.0, false, false);
        assert_eq!(v.moved(60.0, false, true), 0.0, "into water");
        assert_eq!(v.moved(60.0, true, false), 0.0, "and the fall is forgotten");
    }

    #[test]
    fn the_void_hurts_and_death_is_final_until_revived() {
        let mut v = Vitals::default();
        assert_eq!(v.moved(-130.0, false, false), 4.0);
        assert!(!v.hurt(19.0));
        assert!(v.hurt(5.0) && v.is_dead());
        assert_eq!(v.moved(10.0, true, false), 0.0, "the dead take no more damage");
        assert!(!v.hurt(1.0));
        v.revive();
        assert!(!v.is_dead() && v.health() == MAX_HEALTH);
    }

    #[test]
    fn health_comes_back_slowly_and_costs_food() {
        let mut v = Vitals::default();
        v.hurt(5.0);
        // Full, with saturation: a sixth of a heart per point of it, every half second.
        assert!(!v.tick(5, true, false, 1.0));
        assert!(v.tick(5, true, false, 1.0));
        assert_eq!(v.health(), 15.0 + 5.0 / 6.0);
        assert_eq!(v.saturation(), 5.0);
        // Not full: a heart every four seconds.
        v.exhaust(20.0);
        assert!(v.tick(5, true, false, 1.0), "the five points spent tired them too");
        assert_eq!((v.food(), v.saturation()), (20, 0.0));
        assert!(v.tick(5, true, false, 1.0));
        assert_eq!((v.food(), v.saturation()), (19, 0.0));
        for _ in 0..13 {
            assert!(!v.tick(5, true, false, 1.0));
        }
        assert!(v.tick(5, true, false, 1.0));
        assert!((v.health() - (16.0 + 5.0 / 6.0)).abs() < 1e-4);
    }

    #[test]
    fn exhaustion_uses_saturation_then_food_and_eating_refills() {
        let mut v = Vitals::default();
        v.exhaust(4.0 * 5.0 + 1.0);
        assert_eq!((v.food(), v.saturation()), (20, 5.0), "not before its tick");
        v.tick(5, false, false, 1.0);
        assert_eq!((v.food(), v.saturation()), (20, 0.0));
        v.exhaust(3.0);
        v.tick(5, false, false, 1.0);
        assert_eq!(v.food(), 20, "more than four, not four, is a point of it");
        v.exhaust(8.0);
        v.tick(1, false, false, 1.0);
        assert_eq!(v.food(), 19, "one a tick");
        v.tick(1, false, true, 1.0);
        assert_eq!(v.food(), 19, "peaceful takes none");
        v.exhaust(4.0);
        v.tick(5, false, false, 1.0);
        assert_eq!(v.food(), 18);
        assert!(v.can_eat(false));
        v.eat(8, 12.8);
        assert_eq!((v.food(), v.saturation()), (20, 12.8));
        assert!(!v.can_eat(false) && v.can_eat(true));
    }

    #[test]
    fn starving_stops_at_half_a_heart() {
        let mut v = Vitals::default();
        for _ in 0..4 {
            v.exhaust(40.0);
            v.tick(10, false, false, 1.0);
        }
        assert_eq!(v.food(), 0);
        for _ in 1..=30 * 16 {
            v.tick(5, true, false, 1.0);
            if v.take_starving() {
                v.hurt(1.0);
            }
        }
        assert_eq!(v.health(), 1.0);
        assert!(!v.is_dead());
    }
}
