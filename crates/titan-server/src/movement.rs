//! The checks the game makes on how a player moves, from
//! `ServerGamePacketListenerImpl.handleMovePlayer` and its `tick`:
//!
//! * **Too far at once.** Each tick the server notes where the player was. A move that
//!   takes them further from there than 10 blocks for each move sent this tick (about
//!   17 while gliding) is refused, and they are put back ("moved too quickly!").
//! * **Into a block.** A move that would put them inside a block they were not already in
//!   is refused the same way (walking through walls).
//! * **Hovering.** A survival or adventure player who stays in the air with nothing but
//!   air round them, not falling, for four seconds is disconnected ("Flying is not enabled
//!   on this server"), unless `allow_flight` is on.
//!
//! The first two follow the `player_movement_check` and `elytra_movement_check` game rules.

use crate::physics::{Aabb, World};
use crate::state::Shared;

/// How long a player may hover, in ticks (`getMaximumFlyingTicks` at normal gravity).
pub const MAX_FLOATING_TICKS: i64 = 80;

/// How far one move may go and still be replayed against the blocks on its way, in blocks.
/// The replay looks at the whole box between the two places, so a move across the world would
/// be more of them than there is memory for. Such a move need not be a cheat's: the server may
/// have put the player far off within this tick, and the move be from before that.
const MAX_REPLAYED: f64 = 100.0;

/// What became of a move.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    Fine,
    /// Further than any move could go: put back.
    TooQuick,
    /// Into a block: put back.
    IntoBlock,
    /// Somewhere the server's own replay of the move does not reach (through a wall): put back.
    Wrongly,
    /// Hovering too long: disconnected.
    Floating,
}

/// The player as the checks need them.
#[derive(Clone, Copy, Debug)]
pub struct Mover {
    /// Where the server has them.
    pub at: (f64, f64, f64),
    pub game_mode: i32,
    pub gliding: bool,
    /// How tall they are in the pose they are in (see `players::pose_height`).
    pub height: f64,
    pub sleeping: bool,
    pub levitating: bool,
}

/// What is remembered of one player between their moves.
#[derive(Debug)]
pub struct MoveCheck {
    /// The tick the counts are for (`None` to start afresh at the next move).
    tick: Option<i64>,
    /// Where they were when the tick began (the game's `firstGood`).
    first_good: (f64, f64, f64),
    /// Moves sent this tick.
    packets: i32,
    /// Whether the player stood on the ground after their last move.
    on_ground: bool,
    /// The tick since which they have hovered.
    floating_since: Option<i64>,
}

impl Default for MoveCheck {
    fn default() -> Self {
        MoveCheck { tick: None, first_good: (0.0, 0.0, 0.0), packets: 0, on_ground: true, floating_since: None }
    }
}

impl MoveCheck {
    /// Forgets what was noted, after the player was put somewhere new.
    pub fn reset(&mut self) {
        *self = MoveCheck::default();
    }

    /// Judges a move to `to` (or one that only turns, with `None`) at tick `now`, after
    /// which the player says they are `on_ground` or not.
    pub fn judge(&mut self, shared: &Shared, mover: &Mover, to: Option<(f64, f64, f64)>, on_ground: bool, now: i64) -> Verdict {
        let verdict = self.judge_move(shared, mover, to, now);
        if verdict == Verdict::Fine && to.is_some() {
            self.on_ground = on_ground;
        }
        verdict
    }

    fn judge_move(&mut self, shared: &Shared, mover: &Mover, to: Option<(f64, f64, f64)>, now: i64) -> Verdict {
        if self.tick != Some(now) {
            self.tick = Some(now);
            self.first_good = mover.at;
            self.packets = 0;
        }
        self.packets += 1;
        let Some(to) = to else { return Verdict::Fine };
        // A sleeper is held in bed.
        if mover.sleeping {
            return Verdict::Fine;
        }
        // More than five moves in one tick count as one.
        let packets = if self.packets > 5 { 1 } else { self.packets };
        let rules = &shared.rules;
        let checked = rules.on(crate::gamerules::rule::PLAYER_MOVEMENT_CHECK) && (!mover.gliding || rules.on(crate::gamerules::rule::ELYTRA_MOVEMENT_CHECK));
        if checked && too_quick(self.first_good, to, mover.gliding, packets) {
            return Verdict::TooQuick;
        }
        let world = World { shared, on_lava: false };
        // Spectators go through everything.
        if mover.game_mode != 3 && into_block(&world, mover, to) {
            return Verdict::IntoBlock;
        }
        // Creative and spectator players are not held to the replay, as in the game.
        if !matches!(mover.game_mode, 1 | 3) {
            if too_long(mover.at, to) {
                if checked {
                    return Verdict::TooQuick;
                }
            } else if moved_wrongly(&world, mover, to, self.on_ground) {
                return Verdict::Wrongly;
            }
        }
        let floating = to.1 - mover.at.1 >= -0.03125
            && !matches!(mover.game_mode, 1 | 3)
            && !shared.live.allow_flight()
            && !mover.levitating
            && !mover.gliding
            && world.only_air_in(&around(to, height(mover))) == Some(true);
        if !floating {
            self.floating_since = None;
            return Verdict::Fine;
        }
        let since = *self.floating_since.get_or_insert(now);
        if now - since <= MAX_FLOATING_TICKS {
            return Verdict::Fine;
        }
        // Standing on a boat, a shulker or a happy ghast is standing on something.
        let feet = (to.0, to.1 - 1.0, to.2);
        if shared.vehicles.boat_near(feet, 2.0) || shared.mobs.nearby(feet, 3.0).iter().any(|(_, kind, _)| matches!(*kind, "shulker" | "happy_ghast")) {
            self.floating_since = None;
            return Verdict::Fine;
        }
        Verdict::Floating
    }
}

/// How tall the player is, by how they hold themselves.
fn height(mover: &Mover) -> f64 {
    mover.height
}

/// Whether a move from `first_good` to `to` is further than `packets` moves can go.
pub fn too_quick(first_good: (f64, f64, f64), to: (f64, f64, f64), gliding: bool, packets: i32) -> bool {
    let (dx, dy, dz) = (to.0 - first_good.0, to.1 - first_good.1, to.2 - first_good.2);
    let allowed = if gliding { 300.0 } else { 100.0 };
    dx * dx + dy * dy + dz * dz > allowed * f64::from(packets)
}

/// Whether a move is too long to be replayed.
fn too_long(from: (f64, f64, f64), to: (f64, f64, f64)) -> bool {
    let (dx, dy, dz) = (to.0 - from.0, to.1 - from.1, to.2 - from.2);
    let far = dx * dx + dy * dy + dz * dz;
    far.is_nan() || far > MAX_REPLAYED * MAX_REPLAYED
}

/// Whether a move would put the player inside a block they were not in already. A player
/// may have just dropped to crawling (the server finds out from this very move), so a move
/// that fits a crawling player is let through.
fn into_block(world: &World<'_>, mover: &Mover, to: (f64, f64, f64)) -> bool {
    let meets = |h: f64| world.meets_something_new(&Aabb::of(mover.at, 0.6, h), &Aabb::of(to, 0.6, h)) == Some(true);
    meets(height(mover)) && meets(0.6)
}

/// Whether a move lands somewhere the server's own replay of it does not (the game's "moved
/// wrongly"): the move is slid against the blocks from where the server has the player, and
/// it is wrong if that ends more than a quarter of a block across from where the player says.
/// Up and down are not compared, as the game does not. A player who is inside a block
/// already is let go (they are being pushed out), and so is one among blocks whose shape
/// depends on who is where (scaffolding, powder snow).
fn moved_wrongly(world: &World<'_>, mover: &Mover, to: (f64, f64, f64), on_ground: bool) -> bool {
    let body = Aabb::of(mover.at, 0.6, height(mover));
    let movement = [to.0 - mover.at.0, to.1 - mover.at.1, to.2 - mover.at.2];
    let done = world.player_move(&body, movement, on_ground);
    let (dx, dz) = (movement[0] - done[0], movement[2] - done[2]);
    if dx * dx + dz * dz <= 0.0625 {
        return false;
    }
    let shrunk = Aabb { min: body.min.map(|v| v + 1e-7), max: body.max.map(|v| v - 1e-7) };
    !world.collides(&shrunk) && !world.holds_any(&body.swept(movement), &["scaffolding", "powder_snow"])
}

/// The room round a player looked through for anything but air.
fn around(at: (f64, f64, f64), height: f64) -> Aabb {
    let body = Aabb::of(at, 0.6, height);
    let grow = 0.0625;
    Aabb { min: [body.min[0] - grow, body.min[1] - grow - 0.55, body.min[2] - grow], max: [body.max[0] + grow, body.max[1] + grow, body.max[2] + grow] }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ten_blocks_a_move_is_the_limit() {
        let from = (0.0, 64.0, 0.0);
        assert!(!too_quick(from, (9.9, 64.0, 0.0), false, 1));
        assert!(too_quick(from, (10.1, 64.0, 0.0), false, 1));
        // Two moves in the tick may go twice as far squared.
        assert!(!too_quick(from, (14.0, 64.0, 0.0), false, 2));
        // Gliding allows 300 squared a move.
        assert!(!too_quick(from, (17.0, 64.0, 0.0), true, 1));
        assert!(too_quick(from, (17.5, 64.0, 0.0), true, 1));
    }

    #[test]
    fn a_move_across_the_world_is_judged_without_looking_at_the_blocks_between() {
        let config = crate::config::Config { world_dir: std::path::PathBuf::new(), world_type: "flat".into(), ..Default::default() };
        let shared = Shared::new(config, Default::default()).unwrap();
        let mut mover = Mover { at: (0.5, 100.0, 0.5), game_mode: 0, gliding: false, height: 1.8, sleeping: false, levitating: false };
        let mut check = MoveCheck::default();
        assert_eq!(check.judge(&shared, &mover, Some((0.6, 100.0, 0.5)), false, 1), Verdict::Fine);
        // The server puts them far off in the same tick, and a move from before that comes in. The
        // box between the two is far more blocks than there is memory for.
        mover.at = (2.0e7, 300.0, 2.0e7);
        assert_eq!(check.judge(&shared, &mover, Some((0.7, 100.0, 0.5)), false, 1), Verdict::TooQuick);
        // With the check off they may go as far as they like, and that is not looked through either.
        shared.rules.set("player_movement_check", "false").unwrap();
        assert_eq!(MoveCheck::default().judge(&shared, &mover, Some((0.7, 100.0, 0.5)), false, 2), Verdict::Fine);
        assert!(!too_long((0.5, 100.0, 0.5), (99.0, 100.0, 0.5)) && too_long((0.5, 100.0, 0.5), (f64::NAN, 0.0, 0.0)));
    }

    #[test]
    fn the_room_looked_through_reaches_below_the_feet() {
        let room = around((0.5, 64.0, 0.5), 1.8);
        assert!((room.min[1] - (64.0 - 0.0625 - 0.55)).abs() < 1e-9);
        assert!((room.max[1] - (65.8 + 0.0625)).abs() < 1e-9);
        assert!((room.min[0] - (0.2 - 0.0625)).abs() < 1e-9);
    }
}
