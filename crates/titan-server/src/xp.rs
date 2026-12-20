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

#[cfg(test)]
mod tests {
    use super::*;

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
