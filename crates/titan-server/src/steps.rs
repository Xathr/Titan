//! Footsteps: how far everybody has walked, and the sound each step makes
//! (`Entity.applyMovementEmissionAndPlaySound`).

use std::collections::HashSet;
use std::sync::OnceLock;

use titan_protocol::packets::play::sound_source;

use crate::state::Shared;

type Cell = (i32, i32, i32);
type V3 = (f64, f64, f64);

/// How far somebody has walked since they came, and when their next step falls.
#[derive(Debug, Clone, PartialEq)]
pub struct Stride {
    from: Option<V3>,
    far: f32,
    next: f32,
    /// How loud amethyst rings under them, and when it last did.
    ring: f32,
    rang: i64,
    /// Steps a horse has taken under a rider.
    pub gallop: u32,
}

impl Default for Stride {
    fn default() -> Self {
        Self { from: None, far: 0.0, next: 1.0, ring: 0.0, rang: 0, gallop: 0 }
    }
}

/// What a step fell on.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Trod {
    /// A block.
    On(Cell, u16),
    /// Nothing firm: they are swimming, and this fast.
    Water(f32),
}

/// How somebody goes.
#[derive(Debug, Clone, Copy, Default)]
pub struct Gait {
    pub on_ground: bool,
    pub crouching: bool,
    pub swimming: bool,
    /// Half as wide as they are.
    pub half: f64,
}

/// Whether a block is in one of the tags steps go by (with what packs have put in it).
fn tagged(tag: &'static str, block: &str) -> bool {
    const TAGS: [&str; 5] = ["climbable", "inside_step_sound_blocks", "combination_step_sound_blocks", "crystal_sound_blocks", "camel_sand_step_sound_blocks"];
    static ALL: OnceLock<[HashSet<String>; 5]> = OnceLock::new();
    let all = ALL.get_or_init(|| TAGS.map(|t| crate::extras::get().members("block", t).iter().map(|n| crate::script::bare(n).to_owned()).collect()));
    TAGS.iter().position(|t| *t == tag).is_some_and(|i| all[i].contains(block))
}

/// Whether camels' feet sound as on sand here.
pub fn sandy(block: &str) -> bool {
    tagged("camel_sand_step_sound_blocks", block)
}

/// Whether there is water at somebody's feet.
fn wet(shared: &Shared, at: V3) -> bool {
    let state = shared.world.block_at_resident(at.0.floor() as i32, at.1.floor() as i32, at.2.floor() as i32);
    state.and_then(|s| shared.world.blocks().fluid_of(s)).is_some_and(|f| f.0 == crate::fluid::Fluid::Water)
}

impl Stride {
    /// They are elsewhere now, without having walked there.
    pub fn rest(&mut self, at: V3) {
        self.from = Some(at);
    }

    /// They are at `to` now. What their step fell on, if they have come far enough for one.
    pub fn go(&mut self, shared: &Shared, to: V3, gait: Gait) -> Option<Trod> {
        let from = self.from.replace(to)?;
        let d = (to.0 - from.0, to.1 - from.1, to.2 - from.2);
        let long = (d.0 * d.0 + d.1 * d.1 + d.2 * d.2).sqrt();
        if long == 0.0 || long > 10.0 {
            return None;
        }
        let blocks = shared.world.blocks();
        let at = |p: Cell| shared.world.block_at_resident(p.0, p.1, p.2).unwrap_or(0);
        let flat = |x: f64, z: f64| (x.floor() as i32, (to.1 - 1e-5).floor() as i32, z.floor() as i32);
        // What bears them: the block under their middle, or under a corner of them over an edge.
        let mut bears = flat(to.0, to.2);
        if gait.on_ground && blocks.is_air(at(bears)) {
            let tall = |p: Cell| Some((p.0, p.1 - 1, p.2)).filter(|b| ["_fence", "_wall", "_fence_gate"].iter().any(|n| blocks.name_of(at(*b)).ends_with(n)));
            let h = gait.half;
            let corners = [(0.0, 0.0), (-h, 0.0), (h, 0.0), (0.0, -h), (0.0, h), (-h, -h), (-h, h), (h, -h), (h, h)].map(|(x, z)| flat(to.0 + x, to.2 + z));
            bears = corners.iter().copied().find(|p| !blocks.is_air(at(*p))).or_else(|| corners.iter().copied().find_map(tall)).unwrap_or(bears);
        }
        let under = at(bears);
        self.far += 0.6 * if tagged("climbable", blocks.name_of(under)) { long } else { d.0.hypot(d.2) } as f32;
        if self.far <= self.next || blocks.is_air(under) {
            return None;
        }
        // What it sounds of is a little further down: not a carpet, but what is under it.
        let deep = (bears.0, bears.1.min((to.1 - 0.2).floor() as i32), bears.2);
        let sounds = at(deep);
        let firm = |s: u16| !blocks.is_air(s) && !gait.swimming && (gait.on_ground || tagged("climbable", blocks.name_of(s)) || gait.crouching && d.1 == 0.0);
        if firm(sounds) || firm(under) {
            self.next = self.far.trunc() + 1.0;
            return firm(sounds).then_some(Trod::On(deep, sounds));
        }
        if !wet(shared, to) {
            return None;
        }
        self.next = self.far.trunc() + 1.0;
        Some(Trod::Water((((d.0 * d.0 + d.2 * d.2) * 0.2 + d.1 * d.1).sqrt() as f32 * 0.35).min(1.0)))
    }

    /// Amethyst rings under whoever walks on it, louder the longer they do.
    pub fn ring(&mut self, shared: &Shared, block: &str, source: i32, at: V3, but: Option<i32>) {
        let now = shared.world_ticks();
        if !tagged("crystal_sound_blocks", block) || now < self.rang + 20 {
            return;
        }
        self.ring = (self.ring * 0.997f32.powi((now - self.rang).min(100_000) as i32) + 0.07).min(1.0);
        self.rang = now;
        if let Some(chime) = crate::sounds::id("block.amethyst_block.chime") {
            crate::sounds::near(shared, chime, source, at, (0.1 + self.ring * 1.2, 0.5 + self.ring * shared.drops.roll() as f32 * 1.2), but);
        }
    }
}

/// The sound of a step on a block, as loud as `much` of its set's own.
pub fn on(shared: &Shared, block: &str, source: i32, at: V3, (much, high): (f32, f32), but: Option<i32>) {
    if let Some((set, step)) = crate::sounds::of(block).and_then(|s| Some((s, s.step?))) {
        crate::sounds::near(shared, step, source, at, (set.volume * much, set.pitch * high), but);
    }
}

/// How high a swimming sound is.
pub fn splash(shared: &Shared) -> f32 {
    1.0 + (shared.drops.roll() - shared.drops.roll()) as f32 * 0.4
}

/// A player went on to `to`: the others hear their step (their own game makes it for them).
pub fn walked(shared: &Shared, stride: &mut Stride, who: i32, to: V3, gait: Gait) {
    let trod = stride.go(shared, to, gait);
    let but = Some(who);
    let blocks = shared.world.blocks();
    let swims = |speed: f32| {
        if let Some(sound) = crate::sounds::id("entity.player.swim") {
            crate::sounds::near(shared, sound, sound_source::PLAYERS, to, (speed, splash(shared)), but);
        }
    };
    match trod {
        None => {}
        Some(Trod::Water(speed)) => swims(speed),
        Some(Trod::On(cell, state)) => {
            let block = blocks.name_of(state);
            let over = shared.world.block_at_resident(cell.0, cell.1 + 1, cell.2).map_or("", |s| blocks.name_of(s));
            if wet(shared, to) {
                swims(0.05);
                on(shared, block, sound_source::PLAYERS, to, (0.05, 0.8), but);
            } else if tagged("combination_step_sound_blocks", over) {
                on(shared, over, sound_source::PLAYERS, to, (0.15, 1.0), but);
                on(shared, block, sound_source::PLAYERS, to, (0.05, 0.8), but);
            } else if tagged("inside_step_sound_blocks", over) {
                on(shared, over, sound_source::PLAYERS, to, (0.15, 1.0), but);
            } else {
                on(shared, block, sound_source::PLAYERS, to, (0.15, 1.0), but);
            }
            stride.ring(shared, block, sound_source::PLAYERS, to, but);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_step_falls_every_so_often_and_sounds_of_what_is_under_a_carpet() {
        let shared = crate::mobs::tests::flat_with_a_player();
        for x in 0..12 {
            shared.edit_block((x, -60, 4), shared.world.blocks().state_of("white_carpet").unwrap()).unwrap();
        }
        let ground = Gait { on_ground: true, half: 0.3, ..Default::default() };
        let mut stride = Stride::default();
        let mut trod = Vec::new();
        for i in 0..=100 {
            trod.extend(stride.go(&shared, (0.5 + f64::from(i) * 0.1, -59.9375, 4.5), ground));
        }
        // Ten blocks, six tenths of each counted: a step at every whole one but the first.
        assert_eq!(trod.len(), 5, "{trod:?}");
        assert!(trod.iter().all(|t| matches!(t, Trod::On((_, -61, 4), s) if shared.world.blocks().name_of(*s) == "grass_block")), "{trod:?}");
        // In the air there is nothing to hear, nor does being put elsewhere count.
        assert_eq!(stride.go(&shared, (10.5, -50.0, 4.5), Gait::default()), None);
        assert_eq!(stride.go(&shared, (90.5, -59.9375, 4.5), ground), None);
        assert!(tagged("inside_step_sound_blocks", "lily_pad") && tagged("combination_step_sound_blocks", "white_carpet") && tagged("crystal_sound_blocks", "amethyst_block"));
        assert!(tagged("climbable", "ladder") && sandy("red_sand") && !sandy("dirt"));
    }
}
