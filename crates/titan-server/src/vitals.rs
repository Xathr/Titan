//! A survival player's health: falling, the void, dying and coming back.
//!
//! This lives with the connection, since only that player's client needs it.
//! Moving, healing and taking damage tire the player; food and saturation pay
//! for it, and an empty stomach starves them down to half a heart.

use std::time::{Duration, Instant};

/// Full health, in half hearts.
pub const MAX_HEALTH: f32 = 20.0;
/// Lowest height before the world's edge starts to hurt.
const VOID_Y: f64 = -128.0;
/// Seconds between the points of health that come back.
const REGEN_EVERY: Duration = Duration::from_secs(4);

#[derive(Debug)]
pub struct Vitals {
    health: f32,
    food: i32,
    saturation: f32,
    exhaustion: f32,
    /// Starving has hurt the player this time round.
    starving: bool,
    /// False when the server has hunger turned off.
    pub hungry: bool,
    dead: bool,
    /// Highest point since the feet last left the ground, while falling.
    peak: Option<f64>,
    last_heal: Instant,
    /// Status effects in force.
    pub effects: crate::effects::Active,
    /// Extra hearts that take hits first (a golden apple's).
    absorption: f32,
}

impl Default for Vitals {
    fn default() -> Self {
        Self { health: MAX_HEALTH, food: 20, saturation: 5.0, exhaustion: 0.0, starving: false, effects: crate::effects::Active::default(), absorption: 0.0, hungry: true, dead: false, peak: None, last_heal: Instant::now() }
    }
}

impl Vitals {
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

    /// Tires the player; enough of it empties saturation, then food.
    pub fn exhaust(&mut self, amount: f32) {
        if !self.hungry {
            return;
        }
        self.exhaustion = (self.exhaustion + amount).min(40.0);
        while self.exhaustion >= 4.0 {
            self.exhaustion -= 4.0;
            if self.saturation > 0.0 {
                self.saturation = (self.saturation - 1.0).max(0.0);
            } else {
                self.food = (self.food - 1).max(0);
            }
        }
    }

    /// Eats something: more food, and saturation up to the food level.
    pub fn eat(&mut self, nutrition: i32, saturation: f32) {
        self.food = (self.food + nutrition).min(20);
        self.saturation = (self.saturation + saturation).min(self.food as f32);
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
            self.health = (self.health + amount).min(MAX_HEALTH);
        }
    }

    /// Golden hearts over the red ones, used up first by hits.
    pub fn absorption(&self) -> f32 {
        self.absorption
    }

    pub fn set_absorption(&mut self, amount: f32) {
        self.absorption = amount.max(0.0);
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
        self.exhaust(0.1);
        if self.health == 0.0 {
            self.dead = true;
        }
        self.dead
    }

    /// Whether the player has left the ground and is on the way down.
    pub fn is_falling(&self) -> bool {
        self.peak.is_some()
    }

    /// Forgets a fall in progress: the player was moved by the server, not by gravity.
    pub fn forget_fall(&mut self) {
        self.peak = None;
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
        self.moved_onto(y, on_ground, soft, 3.0, 1.0)
    }

    /// As [`moved`](Self::moved), with the height that can be fallen without
    /// harm (three blocks, more with jump boost) and how much of the fall the
    /// ground lets through (a hay bale a fifth, a bed half, slime none):
    /// `floor((fallen - safe) * multiplier)`, as `LivingEntity.calculateFallDamage`
    /// (so a fall of up to a block past the safe height does no harm).
    pub fn moved_onto(&mut self, y: f64, on_ground: bool, soft: bool, safe: f64, multiplier: f64) -> f32 {
        if self.dead {
            return 0.0;
        }
        if soft || on_ground {
            let fell = self.peak.take().map_or(0.0, |peak| peak - y);
            if on_ground && !soft && fell > safe {
                return ((fell + 1e-6 - safe) * multiplier).floor().max(0.0) as f32;
            }
        } else {
            self.peak = Some(self.peak.map_or(y, |p| p.max(y)));
        }
        if y < VOID_Y {
            return 4.0;
        }
        0.0
    }

    /// Every few seconds: a well-fed player heals (which tires them), a
    /// starving one loses health down to half a heart. True if anything changed.
    /// `regen` is the natural health regeneration rule; on `peaceful` health
    /// and food come back by themselves; starving stops at `floor` health.
    pub fn tick(&mut self, now: Instant, regen: bool, peaceful: bool, floor: f32) -> bool {
        if self.dead || now.duration_since(self.last_heal) < REGEN_EVERY {
            return false;
        }
        self.last_heal = now;
        if peaceful && (self.health < MAX_HEALTH || self.food < 20) {
            self.health = (self.health + 1.0).min(MAX_HEALTH);
            self.food = (self.food + 1).min(20);
            true
        } else if regen && self.food >= 18 && self.health < MAX_HEALTH {
            self.health = (self.health + 1.0).min(MAX_HEALTH);
            self.exhaust(6.0);
            true
        } else if self.food == 0 && self.health > floor {
            // The hurt is dealt by whoever ticks this, so a death shows as one.
            self.starving = true;
            false
        } else {
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn soft_ground_and_jump_boost_take_some_of_a_fall() {
        let fall = |safe: f64, multiplier: f64| {
            let mut v = Vitals::default();
            v.moved(80.0, true, false);
            v.moved(80.0, false, false);
            v.moved_onto(60.0, true, false, safe, multiplier)
        };
        assert_eq!(fall(3.0, 1.0), 17.0, "twenty blocks");
        assert_eq!(fall(3.0, 0.2), 3.0, "onto a hay bale: a fifth of 17, rounded down");
        assert_eq!(fall(3.0, 0.5), 8.0, "onto a bed");
        assert_eq!(fall(3.0, 0.0), 0.0, "onto slime");
        assert_eq!(fall(5.0, 1.0), 15.0, "with jump boost II");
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
        let start = Instant::now();
        assert!(!v.tick(start, true, false, 1.0));
        assert!(v.tick(start + Duration::from_secs(5), true, false, 1.0));
        assert_eq!(v.health(), 16.0);
        assert!(!v.tick(start + Duration::from_secs(6), true, false, 1.0));
        assert!(v.saturation() < 5.0, "healing tired the player");
    }

    #[test]
    fn exhaustion_uses_saturation_then_food_and_eating_refills() {
        let mut v = Vitals::default();
        v.exhaust(4.0 * 5.0);
        assert_eq!((v.food(), v.saturation()), (20, 0.0));
        v.exhaust(8.0);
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
        }
        assert_eq!(v.food(), 0);
        let start = Instant::now();
        for i in 1..=30 {
            v.tick(start + Duration::from_secs(5 * i), true, false, 1.0);
            if v.take_starving() {
                v.hurt(1.0);
            }
        }
        assert_eq!(v.health(), 1.0);
        assert!(!v.is_dead());
    }
}
