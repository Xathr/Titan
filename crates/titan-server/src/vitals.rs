//! A survival player's health: falling, the void, dying and coming back.
//!
//! This lives with the connection, since only that player's client needs it.
//! Food is fixed at full for now, so health comes back by itself.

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
    dead: bool,
    /// Highest point since the feet last left the ground, while falling.
    peak: Option<f64>,
    last_heal: Instant,
}

impl Default for Vitals {
    fn default() -> Self {
        Self { health: MAX_HEALTH, dead: false, peak: None, last_heal: Instant::now() }
    }
}

impl Vitals {
    pub fn health(&self) -> f32 {
        self.health
    }

    pub fn is_dead(&self) -> bool {
        self.dead
    }

    /// Whether this game mode can be hurt: survival and adventure.
    pub fn vulnerable(game_mode: i32) -> bool {
        matches!(game_mode, 0 | 2)
    }

    /// Takes away health; true if that was the end of the player.
    pub fn hurt(&mut self, amount: f32) -> bool {
        if self.dead || amount <= 0.0 {
            return false;
        }
        self.health = (self.health - amount).max(0.0);
        if self.health == 0.0 {
            self.dead = true;
        }
        self.dead
    }

    /// Back to full health, alive.
    pub fn revive(&mut self) {
        *self = Self::default();
    }

    /// The player moved to height `y`. Returns the damage from landing after
    /// a long fall, or from the void. `soft` is true in water or when flying.
    pub fn moved(&mut self, y: f64, on_ground: bool, soft: bool) -> f32 {
        if self.dead {
            return 0.0;
        }
        if soft || on_ground {
            let fell = self.peak.take().map_or(0.0, |peak| peak - y);
            if on_ground && !soft && fell > 3.0 {
                return (fell - 3.0).ceil() as f32;
            }
        } else {
            self.peak = Some(self.peak.map_or(y, |p| p.max(y)));
        }
        if y < VOID_Y {
            return 4.0;
        }
        0.0
    }

    /// Natural healing, once every few seconds; true if health changed.
    pub fn regenerate(&mut self, now: Instant) -> bool {
        if self.dead || self.health >= MAX_HEALTH || now.duration_since(self.last_heal) < REGEN_EVERY {
            return false;
        }
        self.last_heal = now;
        self.health = (self.health + 1.0).min(MAX_HEALTH);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn short_falls_are_free_and_long_ones_cost_a_point_per_block_over_three() {
        let mut v = Vitals::default();
        assert_eq!(v.moved(70.0, true, false), 0.0);
        assert_eq!(v.moved(69.0, false, false), 0.0);
        assert_eq!(v.moved(67.5, true, false), 0.0, "2.5 blocks");
        v.moved(80.0, false, false);
        v.moved(70.0, false, false);
        assert_eq!(v.moved(63.6, true, false), 14.0, "16.4 blocks down is ceil(13.4) points");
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
    fn health_comes_back_slowly() {
        let mut v = Vitals::default();
        v.hurt(5.0);
        let start = Instant::now();
        assert!(!v.regenerate(start));
        assert!(v.regenerate(start + Duration::from_secs(5)));
        assert_eq!(v.health(), 16.0);
        assert!(!v.regenerate(start + Duration::from_secs(6)));
    }
}
