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
    // When the last tick began, and when the server last said it was falling behind.
    let (mut last_tick, mut last_warning): (Option<Instant>, Option<Instant>) = (None, None);
    loop {
        if shared.players.is_empty() {
            // Nobody to send chunks to: let go of the cached encodings.
            for dim in shared.dimensions() {
                dim.world.trim_caches();
            }
            if shared.plugins.networked() {
                // Plugins with the network still hear from it while nobody is online.
                let mut idle = interval(std::time::Duration::from_millis(50));
                loop {
                    tokio::select! {
                        () = shared.players.wait_for_players() => break,
                        _ = idle.tick() => shared.plugins.deliver_network(&shared),
                    }
                }
            } else {
                shared.players.wait_for_players().await;
            }
            ticker.reset();
            last_tick = None;
        }
        ticker.tick().await;
        let now = Instant::now();
        if let Some(previous) = last_tick.replace(now) {
            let behind = now.duration_since(previous).saturating_sub(shared.timing.tick_interval);
            let limit = shared.config.slow_tick_warning_ms;
            if limit > 0 && behind.as_millis() >= u128::from(limit) && last_warning.is_none_or(|w| now.duration_since(w).as_secs() >= 15) {
                last_warning = Some(now);
                let ticks = behind.as_millis() / shared.timing.tick_interval.as_millis().max(1);
                tracing::warn!("Can't keep up! Is the server overloaded? Running {}ms or {ticks} ticks behind", behind.as_millis());
            }
        }

        let started = Instant::now();
        let ticks = shared.advance_world();
        for dim in shared.dimensions() {
            tick_dimension(&dim, ticks);
        }
        shared.plugins.deliver_network(&shared);
        shared.players.sync_entities();
        if ticks % CLOCK_SYNC_TICKS == 0 {
            shared.players.broadcast_everywhere(shared.time_frame());
        }
        let took = started.elapsed();
        shared.stats.record(started, took);
        if took > shared.timing.tick_interval {
            warn!(?took, "tick took longer than its budget");
        }
    }
}

/// One tick of one dimension: its fluids, fire, falling blocks, creatures and so on.
fn tick_dimension(shared: &Arc<Shared>, ticks: i64) {
    {
        // Fluids of chunks made just now settle. Only those with air beside or
        // under them can move, and chunks already let go of are skipped, as reading
        // them would mean making them again in the middle of a tick.
        let pending = shared.world.take_pending_fluids();
        if !pending.is_empty() {
            let blocks = shared.world.blocks();
            for pos in pending {
                if !shared.world.is_resident(pos.0 >> 4, pos.2 >> 4) {
                    continue;
                }
                let open = [(0, -1, 0), (1, 0, 0), (-1, 0, 0), (0, 0, 1), (0, 0, -1)].iter().any(|d| {
                    let (x, y, z) = (pos.0 + d.0, pos.1 + d.1, pos.2 + d.2);
                    shared.world.is_resident(x >> 4, z >> 4) && shared.world.block_at(x, y, z).is_some_and(|s| blocks.is_air(s))
                });
                if open {
                    crate::fluid::touch(shared, pos);
                }
            }
        }
        shared.run_scheduled(ticks);
        crate::redstone::tick(shared, ticks);
        shared.vehicles.tick(shared);
        shared.splashes.tick(shared);
        shared.throws.tick(shared);
        shared.orbs.tick(shared, ticks);
        shared.fishing.tick(shared);
        shared.eyes.tick(shared);
        shared.frames.tick(shared);
        shared.vaults.tick(shared);
        crate::brewing::tick(shared);
        crate::nature::tick(shared);
        crate::gravity::tick(shared, ticks);
        crate::leaves::tick(shared, ticks);
        crate::explosion::tick(shared, ticks);
        crate::fire::tick(shared, ticks);
        crate::arrows::tick(shared);
        shared.shots.tick(shared);
        shared.sculk.tick(shared, ticks);
        shared.raids.tick(shared, ticks);
        shared.plugins.tick(shared, ticks);
        if ticks % 20 == 0 {
            shared.plugins.on_second(shared);
        }
        if ticks % crate::hopper::EVERY == 0 {
            crate::hopper::tick(shared);
        }
        if ticks % 20 == 0 {
            crate::farming::tick(shared);
            crate::farming::pass_night(shared);
        }
        shared.drops.tick(shared);
        for (who, trigger, creature, variety) in shared.mobs.take_earned() {
            crate::advancements::award(shared, who, trigger, &crate::advancements::Event { entity: Some(creature), variant: variety.as_deref(), ..Default::default() });
        }
        if let Some((cx, cz)) = shared.mobs.tick(shared, ticks) {
            // Load that chunk in the background so creatures can appear there next time.
            let world = std::sync::Arc::clone(shared);
            tokio::task::spawn_blocking(move || {
                world.world.block_at(cx * 16, 64, cz * 16);
            });
        }
        // The creatures of new chunks' structures are worked out in the background.
        let wanted = shared.mobs.wanted_creatures();
        if !wanted.is_empty() {
            let world = std::sync::Arc::clone(shared);
            tokio::task::spawn_blocking(move || {
                for chunk in wanted {
                    let found = world.world.structure_creatures(chunk.0, chunk.1);
                    world.mobs.creatures_found(chunk, found);
                }
            });
        }
        shared.tick_furnaces();
        shared.fight.tick(shared, ticks);
        if ticks % IDLE_CHECK_TICKS == 0 {
            shared.world.trim_idle_generation();
        }
    }
}
