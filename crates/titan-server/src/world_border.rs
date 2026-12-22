//! The world border (`WorldBorder`): a square round a centre that players
//! cannot pass and are hurt beyond. `/worldborder` moves and resizes it, at
//! once or over a while. It is kept in `worldborder.txt` in the world folder.

use std::path::PathBuf;
use std::sync::Mutex;

use titan_protocol::packets::play::{InitializeBorder, SetBorderCenter, SetBorderLerpSize};

/// As big as the game allows: no border at all, in practice.
pub const LARGEST: f64 = 59_999_968.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shape {
    pub center: (f64, f64),
    /// The size it is changing from, the size it ends at, and the ticks (by the
    /// world's count) the change began and ends.
    pub from: f64,
    pub target: f64,
    pub began: i64,
    pub ends: i64,
    /// Harm a second for each block past the safe distance beyond the border.
    pub damage: f64,
    pub safe: f64,
    pub warning_blocks: i32,
    pub warning_time: i32,
}

impl Default for Shape {
    fn default() -> Self {
        Self { center: (0.0, 0.0), from: LARGEST, target: LARGEST, began: 0, ends: 0, damage: 0.2, safe: 5.0, warning_blocks: 5, warning_time: 15 }
    }
}

impl Shape {
    /// How wide it is at tick `now`.
    pub fn size(&self, now: i64) -> f64 {
        if now >= self.ends || self.ends <= self.began {
            return self.target;
        }
        let done = (now - self.began) as f64 / (self.ends - self.began) as f64;
        self.from + (self.target - self.from) * done.clamp(0.0, 1.0)
    }

    /// How far outside it a spot is (0 inside).
    pub fn outside_by(&self, (x, z): (f64, f64), now: i64) -> f64 {
        let half = self.size(now) / 2.0;
        let dx = (x - self.center.0).abs() - half;
        let dz = (z - self.center.1).abs() - half;
        dx.max(dz).max(0.0)
    }

    /// How far inside its nearest edge a spot is (less than 0 outside).
    fn inside_by(&self, (x, z): (f64, f64), now: i64) -> f64 {
        let half = self.size(now) / 2.0;
        half - (x - self.center.0).abs().max((z - self.center.1).abs())
    }
}

#[derive(Default)]
pub struct Border {
    shape: Mutex<Shape>,
    file: Mutex<Option<PathBuf>>,
}

impl Border {
    /// The border kept in a world folder, or the usual (no border) if there is none.
    pub fn load(dir: Option<PathBuf>) -> Self {
        let file = dir.map(|d| d.join("worldborder.txt"));
        let mut shape = Shape::default();
        if let Some(text) = file.as_ref().and_then(|f| std::fs::read_to_string(f).ok()) {
            let n: Vec<f64> = text.split_whitespace().filter_map(|v| v.parse().ok()).collect();
            if let [cx, cz, size, damage, safe, warning_blocks, warning_time] = n[..] {
                shape = Shape { center: (cx, cz), from: size, target: size, damage, safe, warning_blocks: warning_blocks as i32, warning_time: warning_time as i32, ..Shape::default() };
            }
        }
        Self { shape: Mutex::new(shape), file: Mutex::new(file) }
    }

    pub fn inside_by(&self, at: (f64, f64), now: i64) -> f64 {
        self.shape().inside_by(at, now)
    }

    pub fn shape(&self) -> Shape {
        *self.shape.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn save(&self, s: &Shape, now: i64) {
        if let Some(file) = self.file.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
            // The size it ends at is kept: a change under way is finished on the next start.
            let _ = now;
            let text = format!("{} {} {} {} {} {} {}\n", s.center.0, s.center.1, s.target, s.damage, s.safe, s.warning_blocks, s.warning_time);
            let _ = std::fs::write(file, text);
        }
    }

    /// Changes the size, to `size` at once or over `ticks`. Returns the packet that tells players.
    pub fn resize(&self, size: f64, ticks: i64, now: i64) -> SetBorderLerpSize {
        let mut s = self.shape.lock().unwrap_or_else(|e| e.into_inner());
        let size = size.clamp(1.0, LARGEST);
        let from = s.size(now);
        *s = Shape { from, target: size, began: now, ends: now + ticks.max(0), ..*s };
        self.save(&s, now);
        SetBorderLerpSize { from, target: size, ticks: ticks.max(0) }
    }

    pub fn recenter(&self, center: (f64, f64), now: i64) -> SetBorderCenter {
        let mut s = self.shape.lock().unwrap_or_else(|e| e.into_inner());
        s.center = center;
        self.save(&s, now);
        SetBorderCenter { center }
    }

    /// The harm beyond it and the safe distance, or the warning distance and time.
    pub fn set_damage(&self, damage: Option<f64>, safe: Option<f64>, now: i64) {
        let mut s = self.shape.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(d) = damage {
            s.damage = d.max(0.0);
        }
        if let Some(b) = safe {
            s.safe = b.max(0.0);
        }
        self.save(&s, now);
    }

    pub fn set_warning(&self, blocks: Option<i32>, seconds: Option<i32>, now: i64) -> InitializeBorder {
        let mut s = self.shape.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(b) = blocks {
            s.warning_blocks = b.max(0);
        }
        if let Some(t) = seconds {
            s.warning_time = t.max(0);
        }
        self.save(&s, now);
        drop(s);
        self.join_packet(now)
    }

    /// The whole border, for a player arriving.
    pub fn join_packet(&self, now: i64) -> InitializeBorder {
        let s = self.shape();
        InitializeBorder { center: s.center, size: s.size(now), target: s.target, ticks: (s.ends - now).max(0), warning_blocks: s.warning_blocks, warning_time: s.warning_time }
    }

    /// The harm a second for a player at a spot: past the safe distance beyond the border, so much a block.
    pub fn harm_at(&self, at: (f64, f64), now: i64) -> f32 {
        let s = self.shape();
        let beyond = s.outside_by(at, now) - s.safe;
        if beyond > 0.0 { (beyond * s.damage).max(1.0) as f32 } else { 0.0 }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_border_shrinks_over_time_and_hurts_beyond_its_safe_distance() {
        let b = Border::default();
        assert_eq!(b.harm_at((1e6, 0.0), 0), 0.0, "no border at first");
        b.resize(100.0, 0, 0);
        assert_eq!(b.shape().size(5), 100.0);
        assert_eq!(b.harm_at((40.0, 0.0), 5), 0.0, "inside");
        assert_eq!(b.harm_at((53.0, 0.0), 5), 0.0, "outside, but within the five safe blocks");
        assert_eq!(b.harm_at((105.0, 0.0), 5), 10.0, "fifty past the safe distance: 0.2 a block");
        b.resize(50.0, 200, 100);
        assert_eq!(b.shape().size(200), 75.0, "half way through shrinking");
        assert_eq!(b.shape().size(400), 50.0);
        b.recenter((1000.0, -1000.0), 400);
        assert_eq!(b.shape().outside_by((1000.0, -1000.0), 400), 0.0);
    }
}
