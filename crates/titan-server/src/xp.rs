//! Experience: points, levels and the progress towards the next level, by the
//! game's own formulas.

/// Points needed to go from `level` to the next.
pub fn needed_for_next(level: u32) -> u32 {
    match level {
        0..=15 => 2 * level + 7,
        16..=30 => 5 * level - 38,
        _ => 9 * level - 158,
    }
}

/// Total points at the start of `level`.
fn total_at(level: u32) -> u64 {
    let l = u64::from(level);
    match level {
        0..=16 => l * l + 6 * l,
        17..=31 => (5 * l * l - 81 * l + 720) / 2,
        _ => (9 * l * l + 4440 - 325 * l) / 2,
    }
}

/// The points a player has at the very start of `level`.
#[cfg(test)]
pub fn points_at(level: u32) -> u32 {
    total_at(level).min(u64::from(u32::MAX)) as u32
}

/// The level reached with `points` in all.
pub fn level_of(points: u32) -> u32 {
    let mut level = 0;
    while total_at(level + 1) <= u64::from(points) {
        level += 1;
    }
    level
}

/// How far through the current level, from 0 to 1.
pub fn progress_of(points: u32) -> f32 {
    let level = level_of(points);
    (u64::from(points) - total_at(level)) as f32 / needed_for_next(level) as f32
}

/// What a player has of it. The game keeps the level, how full the bar is and all that was
/// ever earned each for itself: levels spent or given leave the total as it is.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Experience {
    pub level: i32,
    /// How far through the level, from 0 to 1.
    pub bar: f32,
    pub total: i32,
    /// The score the death screen tells: what was earned in this life.
    pub score: i32,
}

impl Experience {
    /// So many points earned from nothing (older files say no more than that).
    pub fn of(points: u32) -> Self {
        Self { level: level_of(points) as i32, bar: progress_of(points), total: points.min(i32::MAX as u32) as i32, score: 0 }
    }

    /// What it takes to get through the level they are in.
    pub fn needed(&self) -> i32 {
        needed_for_next(self.level.clamp(0, 200_000_000) as u32) as i32
    }

    /// The points they have in the level they are in.
    pub fn within(&self) -> i32 {
        (self.bar * self.needed() as f32).floor() as i32
    }

    /// Gives points, or takes them (`Player.giveExperiencePoints`). Returns whether a level was
    /// come to that is told of with a sound: every fifth.
    pub fn give(&mut self, points: i32) -> bool {
        self.score = self.score.wrapping_add(points);
        self.bar += points as f32 / self.needed() as f32;
        self.total = self.total.saturating_add(points).max(0);
        while self.bar < 0.0 {
            let short = self.bar * self.needed() as f32;
            let had = self.level > 0;
            self.give_levels(-1);
            self.bar = if had { 1.0 + short / self.needed() as f32 } else { 0.0 };
        }
        let mut told = false;
        while self.bar >= 1.0 {
            let over = (self.bar - 1.0) * self.needed() as f32;
            told |= self.give_levels(1);
            self.bar = over / self.needed() as f32;
        }
        told
    }

    /// Gives levels, or takes them, the bar as full as it was; more than there are leaves
    /// nothing (`Player.giveExperienceLevels`). Returns as [`give`](Self::give) does.
    pub fn give_levels(&mut self, levels: i32) -> bool {
        self.level = self.level.saturating_add(levels);
        if self.level < 0 {
            (self.level, self.bar, self.total) = (0, 0.0, 0);
        }
        levels > 0 && self.level % 5 == 0
    }

    /// Sets the points within the level, always short of the next (`ServerPlayer.setExperiencePoints`).
    pub fn set_within(&mut self, points: i32) {
        let needed = self.needed() as f32;
        self.bar = (points as f32 / needed).clamp(0.0, (needed - 1.0) / needed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spending_levels_leaves_the_bar_as_it_was() {
        // Half way through level 30: half way through 27 after, and as much earned in all.
        let half = Experience::of(points_at(30) + needed_for_next(30) / 2);
        let mut left = half;
        assert!(!left.give_levels(-3));
        assert_eq!(left, Experience { level: 27, ..half });
        assert_eq!(left.bar, 0.5);
        left.give_levels(-28);
        assert_eq!((left.level, left.bar, left.total), (0, 0.0, 0));
    }

    #[test]
    fn points_given_and_taken_go_up_and_down_the_levels() {
        let mut xp = Experience::default();
        assert!(!xp.give(7 + 9 + 3));
        // (The bar is a fraction, and three elevenths come to a hair less: the game says two too.)
        assert_eq!((xp.level, xp.within(), xp.total, xp.score), (2, 2, 19, 19));
        assert!(xp.give(60), "past level five");
        assert_eq!(xp.level, Experience::of(79).level);
        assert!((xp.bar - Experience::of(79).bar).abs() < 1e-4);
        xp.give(-60);
        assert_eq!((xp.level, xp.total, xp.score), (2, 19, 19));
        xp.give(i32::MIN);
        assert_eq!((xp.level, xp.bar, xp.total), (0, 0.0, 0));
        xp.set_within(50);
        assert_eq!((xp.level, xp.within()), (0, 6), "never the whole of it");
        xp.level = 1_000_000;
        assert!(!xp.give(5) && xp.level == 1_000_000);
    }

    #[test]
    fn levels_follow_the_games_formulas() {
        assert_eq!((level_of(0), level_of(6), level_of(7), level_of(15)), (0, 0, 1, 1));
        assert_eq!((level_of(16), level_of(160), level_of(351), level_of(352)), (2, 10, 15, 16));
        assert_eq!((level_of(393), level_of(394)), (16, 17));
        assert_eq!((level_of(1394), level_of(1395)), (29, 30));
        assert_eq!((level_of(1506), level_of(1507)), (30, 31));
        assert_eq!((level_of(1627), level_of(1628)), (31, 32));
        assert_eq!(level_of(2920), 40);
    }

    #[test]
    fn progress_runs_from_zero_to_nearly_one() {
        assert_eq!(progress_of(0), 0.0);
        assert!((progress_of(3) - 3.0 / 7.0).abs() < 1e-6);
        assert_eq!(progress_of(7), 0.0);
        assert!(progress_of(351) < 1.0);
    }
}
