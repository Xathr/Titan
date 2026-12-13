//! The server tick loop.
//!
//! The world advances 20 times per second while at least one player is
//! connected. With nobody online the loop parks and costs nothing.

use std::sync::Arc;
use std::time::Instant;

use tokio::time::{MissedTickBehavior, interval};
use tracing::warn;

use crate::state::Shared;

/// Ticks between clock updates sent to clients: once per second.
const CLOCK_SYNC_TICKS: i64 = 20;

/// Ticks between checks for whether the world generator can let go of its caches.
const IDLE_CHECK_TICKS: i64 = 200;

pub async fn run(shared: Arc<Shared>) {
    let mut ticker = interval(shared.timing.tick_interval);
    // If the server falls behind, skip ticks instead of bursting to catch up.
    ticker.set_missed_tick_behavior(MissedTickBehavior::Skip);
    loop {
        if shared.players.is_empty() {
            // Nobody to send chunks to: let go of the cached encodings.
            shared.world.trim_caches();
            shared.players.wait_for_players().await;
            ticker.reset();
        }
        ticker.tick().await;

        let started = Instant::now();
        let ticks = shared.advance_world();
        for pos in shared.world.take_pending_fluids() {
            crate::fluid::touch(&shared, pos);
        }
        shared.run_scheduled(ticks);
        shared.players.sync_entities();
        if ticks % CLOCK_SYNC_TICKS == 0 {
            shared.players.broadcast(shared.time_frame());
        }
        if ticks % IDLE_CHECK_TICKS == 0 {
            shared.world.trim_idle_generation();
        }
        let took = started.elapsed();
        shared.stats.record(started, took);
        if took > shared.timing.tick_interval {
            warn!(?took, "tick took longer than its budget");
        }
    }
}
