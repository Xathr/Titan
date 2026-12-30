//! The world border (`WorldBorder`): a square round a centre that players
//! cannot pass and are hurt beyond. `/worldborder` moves and resizes it, at
//! once or over a while. It is kept in the world folder as the game keeps it
//! (`data/minecraft/world_border.dat` in the overworld's folder), a change under way included; a border kept in
//! Titan's older `worldborder.txt` is read once and written the new way.

use std::path::PathBuf;
use std::sync::Mutex;

use titan_protocol::packets::play::{InitializeBorder, SetBorderCenter, SetBorderLerpSize, SetBorderSize, SetBorderWarningDelay, SetBorderWarningDistance};

use crate::players::{Frame, frame};

/// As big as the game allows: no border at all, in practice.
pub const LARGEST: f64 = 59_999_968.0;
const FILE: &str = "data/minecraft/world_border.dat";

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
    /// The farthest from the middle of the world any side of it can be (`max_world_size`).
    pub most: f64,
}

impl Default for Shape {
    fn default() -> Self {
        Self { center: (0.0, 0.0), from: LARGEST, target: LARGEST, began: 0, ends: 0, damage: 0.2, safe: 5.0, warning_blocks: 5, warning_time: 15, most: 29_999_984.0 }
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
        (-self.inside_by((x, z), now)).max(0.0)
    }

    /// How far inside its nearest edge a spot is (less than 0 outside).
    fn inside_by(&self, (x, z): (f64, f64), now: i64) -> f64 {
        let half = self.size(now) / 2.0;
        let along = |at: f64, middle: f64| (at - (middle - half).clamp(-self.most, self.most)).min((middle + half).clamp(-self.most, self.most) - at);
        along(x, self.center.0).min(along(z, self.center.1))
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
        let old = dir.as_ref().map(|d| d.join("worldborder.txt"));
        let file = dir.map(|d| crate::layout::land(&d).join(FILE));
        let mut shape = Shape::default();
        if let Some(data) = file.as_ref().and_then(|f| crate::nbt::read_data(f)) {
            // As the game keeps it: where it is now, and what it is on its way to and how long that takes.
            let number = |key: &str, otherwise: f64| data.get(key).and_then(crate::nbt::Tag::as_number).unwrap_or(otherwise);
            let size = number("size", LARGEST);
            let left = number("lerp_time", 0.0) as i64;
            shape = Shape {
                center: (number("center_x", 0.0), number("center_z", 0.0)),
                from: size,
                target: if left > 0 { number("lerp_target", size) } else { size },
                began: 0,
                ends: left.max(0),
                damage: number("damage_per_block", 0.2),
                safe: number("safe_zone", 5.0),
                warning_blocks: number("warning_blocks", 5.0) as i32,
                warning_time: number("warning_time", 15.0) as i32,
                ..Shape::default()
            };
        } else if let Some(text) = old.as_ref().and_then(|f| std::fs::read_to_string(f).ok()) {
            let n: Vec<f64> = text.split_whitespace().filter_map(|v| v.parse().ok()).collect();
            if let [cx, cz, size, damage, safe, warning_blocks, warning_time] = n[..] {
                shape = Shape { center: (cx, cz), from: size, target: size, damage, safe, warning_blocks: warning_blocks as i32, warning_time: warning_time as i32, ..Shape::default() };
            }
        }
        let border = Self { shape: Mutex::new(shape), file: Mutex::new(file) };
        // One kept the old way is written the new way, and the old file taken away.
        if let Some(old) = old.filter(|f| f.exists()) {
            border.save(&shape, 0);
            if border.file.lock().unwrap_or_else(|e| e.into_inner()).as_ref().is_some_and(|f| f.exists()) {
                let _ = std::fs::remove_file(old);
            }
        }
        border
    }

    /// Writes it as it stands at tick `now` (a change under way goes on from there after a restart).
    pub fn save_now(&self, now: i64) {
        self.save(&self.shape(), now);
    }

    /// Keeps every side of it within `most` blocks of the middle of the world.
    pub fn set_most(&self, most: u32) {
        self.shape.lock().unwrap_or_else(|e| e.into_inner()).most = f64::from(most);
    }

    pub fn inside_by(&self, at: (f64, f64), now: i64) -> f64 {
        self.shape().inside_by(at, now)
    }

    pub fn shape(&self) -> Shape {
        *self.shape.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn save(&self, s: &Shape, now: i64) {
        if let Some(file) = self.file.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
            use crate::nbt::{Tag, compound};
            let data = compound([
                ("center_x", Tag::Double(s.center.0)),
                ("center_z", Tag::Double(s.center.1)),
                ("damage_per_block", Tag::Double(s.damage)),
                ("safe_zone", Tag::Double(s.safe)),
                ("warning_blocks", Tag::Int(s.warning_blocks)),
                ("warning_time", Tag::Int(s.warning_time)),
                ("size", Tag::Double(s.size(now))),
                ("lerp_time", Tag::Long((s.ends - now).max(0))),
                ("lerp_target", Tag::Double(s.target)),
            ]);
            if let Err(err) = crate::nbt::save_data(file, data) {
                tracing::warn!(%err, "could not save the world border");
            }
        }
    }

    /// Changes the size, to `size` at once or over `ticks`. Returns the packet that tells players.
    pub fn resize(&self, size: f64, ticks: i64, now: i64) -> Frame {
        let mut s = self.shape.lock().unwrap_or_else(|e| e.into_inner());
        let size = size.clamp(1.0, LARGEST);
        let from = s.size(now);
        *s = Shape { from, target: size, began: now, ends: now + ticks.max(0), ..*s };
        self.save(&s, now);
        if ticks > 0 { frame(&SetBorderLerpSize { from, target: size, ticks }) } else { frame(&SetBorderSize(size)) }
    }

    pub fn recenter(&self, center: (f64, f64), now: i64) -> SetBorderCenter {
        let mut s = self.shape.lock().unwrap_or_else(|e| e.into_inner());
        s.center = center;
        self.save(&s, now);
        SetBorderCenter { center }
    }

    /// The harm beyond it and the safe distance.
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

    /// How many blocks from the border, or seconds before it comes, players are warned. Returns
    /// the packet that tells them.
    pub fn set_warning(&self, n: i32, seconds: bool, now: i64) -> Frame {
        let mut s = self.shape.lock().unwrap_or_else(|e| e.into_inner());
        let n = n.max(0);
        *(if seconds { &mut s.warning_time } else { &mut s.warning_blocks }) = n;
        self.save(&s, now);
        if seconds { frame(&SetBorderWarningDelay(n)) } else { frame(&SetBorderWarningDistance(n)) }
    }

    /// The whole border, for a player arriving.
    pub fn join_packet(&self, now: i64) -> InitializeBorder {
        let s = self.shape();
        InitializeBorder { center: s.center, size: s.size(now), target: s.target, ticks: (s.ends - now).max(0), most: s.most as i32, warning_blocks: s.warning_blocks, warning_time: s.warning_time }
    }

    /// The harm each half second for a player at a spot: past the safe distance beyond the border, so much a block.
    pub fn harm_at(&self, at: (f64, f64), now: i64) -> f32 {
        let s = self.shape();
        let beyond = s.outside_by(at, now) - s.safe;
        if beyond > 0.0 { (beyond * s.damage).floor().max(1.0) as f32 } else { 0.0 }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_border_is_kept_as_the_game_keeps_it() {
        let dir = std::env::temp_dir().join(format!("titan-border-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        // One kept Titan's older way is read, written the game's way, and the old file taken away.
        std::fs::write(dir.join("worldborder.txt"), "10 -20 300 0.5 3 7 9\n").unwrap();
        let b = Border::load(Some(dir.clone()));
        assert_eq!((b.shape().center, b.shape().size(0), b.shape().damage, b.shape().warning_blocks), ((10.0, -20.0), 300.0, 0.5, 7));
        assert!(crate::layout::land(&dir).join(FILE).exists() && !dir.join("worldborder.txt").exists());
        // Shrinking over two hundred ticks, saved half way: after a restart it goes on from there.
        b.resize(100.0, 200, 1000);
        b.save_now(1100);
        let data = crate::nbt::read_data(&crate::layout::land(&dir).join(FILE)).unwrap();
        let number = |key: &str| data.get(key).and_then(crate::nbt::Tag::as_number).unwrap();
        assert_eq!((number("size"), number("lerp_time"), number("lerp_target"), number("center_z"), number("safe_zone")), (200.0, 100.0, 100.0, -20.0, 3.0));
        let again = Border::load(Some(dir.clone()));
        assert_eq!((again.shape().size(0), again.shape().size(50), again.shape().size(100), again.shape().size(500)), (200.0, 150.0, 100.0, 100.0));
        assert_eq!((again.shape().center, again.shape().safe, again.shape().warning_time), ((10.0, -20.0), 3.0, 9));
        // (With `TITAN_KEEP_SAVED` set to a folder, the file is copied there for the game's own code to read back.)
        if let Some(to) = std::env::var_os("TITAN_KEEP_SAVED") {
            let _ = std::fs::copy(crate::layout::land(&dir).join(FILE), std::path::Path::new(&to).join("world_border.dat"));
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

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

    #[test]
    fn no_side_of_the_border_goes_past_the_largest_world() {
        let b = Border::default();
        b.set_most(100);
        assert_eq!((b.shape().outside_by((100.0, 0.0), 0), b.shape().outside_by((130.0, -20.0), 0)), (0.0, 30.0));
        // One well within it is as it was, and one half past it ends where the world does.
        b.resize(60.0, 0, 0);
        assert_eq!(b.shape().outside_by((0.0, 45.0), 0), 15.0);
        b.recenter((90.0, 0.0), 0);
        assert_eq!((b.shape().outside_by((110.0, 0.0), 0), b.shape().outside_by((50.0, 0.0), 0)), (10.0, 10.0));
        assert_eq!(b.join_packet(0).most, 100);
    }
}
