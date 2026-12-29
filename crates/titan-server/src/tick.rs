//! The server tick loop.
//!
//! The world advances 20 times per second while at least one player is
//! connected. With nobody online the loop parks and costs nothing.

use std::sync::Arc;
use std::time::Instant;

use tokio::time::interval;
use tracing::warn;

use crate::state::Shared;

/// Ticks between clock updates sent to clients: once per second.
const CLOCK_SYNC_TICKS: i64 = 20;

/// Ticks between checks for whether the world generator can let go of its caches.
const IDLE_CHECK_TICKS: i64 = 200;

/// How long the fluids of newly made chunks may take to look over a tick.
const NEW_FLUIDS_BUDGET: std::time::Duration = std::time::Duration::from_millis(4);

/// The tick's own thread, so that no connection's work and no land being made can keep it waiting.
pub struct Ticker {
    halt: tokio::sync::oneshot::Sender<()>,
    halted: tokio::sync::oneshot::Receiver<()>,
}

impl Ticker {
    /// Starts it, from within the runtime.
    pub fn start(shared: Arc<Shared>) -> std::io::Result<Self> {
        let (halt, mut stop) = tokio::sync::oneshot::channel();
        let (over, halted) = tokio::sync::oneshot::channel();
        let runtime = tokio::runtime::Handle::current();
        std::thread::Builder::new().name("tick".to_owned()).spawn(move || {
            crate::stats::tick_thread();
            runtime.block_on(async {
                tokio::select! {
                    biased;
                    _ = &mut stop => {}
                    () = run(shared) => {}
                }
            });
            let _ = over.send(());
        })?;
        Ok(Self { halt, halted })
    }

    /// Stops it, once the tick it is at is done.
    pub async fn stop(self) {
        drop(self.halt);
        let _ = tokio::time::timeout(std::time::Duration::from_secs(5), self.halted).await;
    }
}

/// Runs the world. This waits by putting its thread to sleep, so it needs one of its own.
async fn run(shared: Arc<Shared>) {
    let mut period = shared.timing.tick_interval;
    let mut due = Instant::now();
    // When the last tick began, and when the server last said it was falling behind.
    let (mut last_tick, mut last_warning): (Option<Instant>, Option<Instant>) = (None, None);
    loop {
        if shared.players.is_empty() {
            // Nobody to send chunks to: let go of the cached encodings.
            for dim in shared.dimensions() {
                // Saved chunks too: read again when someone comes near them.
                dim.world.unload_far(&[], 0);
                dim.world.trim_caches();
            }
            if shared.plugins.networked() || shared.config.java_plugins {
                // Plugins with the network still hear from it while nobody is online.
                let mut idle = interval(std::time::Duration::from_millis(50));
                loop {
                    tokio::select! {
                        () = shared.players.wait_for_players() => break,
                        _ = idle.tick() => {
                            shared.plugins.deliver_network(&shared);
                            // (Java plugins' tasks run on, as they would on the game's own server.)
                            crate::java::tick();
                        }
                    }
                }
            } else {
                shared.players.wait_for_players().await;
            }
            // What `/forceload` holds is wanted at once.
            shared.dimensions().iter().for_each(crate::script::keep_forced);
            due = Instant::now() + period;
            last_tick = None;
        }
        // `/tick rate` and `/tick sprint`: another pace, or none.
        let rate = &shared.script.rate;
        if rate.is_sprinting() {
            tokio::task::yield_now().await;
        } else {
            let pace = if rate.rate() == 20.0 { shared.timing.tick_interval } else { std::time::Duration::from_secs_f32(1.0 / rate.rate()) };
            if pace != period {
                period = pace;
                due = Instant::now();
                last_tick = None;
            }
            // (Stopping the server is noticed here.)
            tokio::task::yield_now().await;
            std::thread::sleep(due.saturating_duration_since(Instant::now()));
            due += period;
            // If the server falls behind, ticks are skipped instead of run in a burst to catch up.
            let late = Instant::now().saturating_duration_since(due);
            if !late.is_zero() {
                due += period * (late.as_nanos() / period.as_nanos().max(1) + 1) as u32;
            }
        }
        let now = Instant::now();
        if let Some(previous) = last_tick.replace(now) {
            let behind = now.duration_since(previous).saturating_sub(period);
            let limit = shared.config.slow_tick_warning_ms;
            if limit > 0 && behind.as_millis() >= u128::from(limit) && last_warning.is_none_or(|w| now.duration_since(w).as_secs() >= 15) {
                last_warning = Some(now);
                let ticks = behind.as_millis() / shared.timing.tick_interval.as_millis().max(1);
                tracing::warn!("Can't keep up! Is the server overloaded? Running {}ms or {ticks} ticks behind", behind.as_millis());
            }
        }

        let started = Instant::now();
        let mut lap = Lap::new();
        // Frozen by `/tick freeze`, only the players move.
        let ticks = if shared.script.rate.moves(&shared) {
            let ticks = shared.advance_world();
            crate::script::run_functions(&shared, ticks);
            lap.mark("functions");
            for dim in shared.dimensions() {
                tick_dimension(&dim, ticks, &mut lap);
            }
            if ticks % 20 == 0 {
                shared.plugins.on_second(&shared);
            }
            ticks
        } else {
            shared.world_ticks()
        };
        // Plugins have their tick once, whatever the number of worlds, and while the world stands still too.
        shared.plugins.tick(&shared, ticks);
        lap.mark("plugins");
        shared.statistics.tell(&shared.scoreboard, &shared.players);
        for (who, function) in shared.script.take_rewards() {
            crate::script::run_for(&shared, &function, Some(who));
        }
        shared.plugins.deliver_network(&shared);
        lap.mark("plugin network");
        shared.players.sync_entities();
        for dim in shared.dimensions() {
            crate::attributes::tick(&dim);
            crate::powers::tick(&dim);
            dim.weapons.tick(&dim);
        }
        shared.locator.tick(&shared, ticks);
        lap.mark("entity sync");
        if ticks % CLOCK_SYNC_TICKS == 0 {
            shared.players.broadcast_everywhere(shared.time_frame());
        }
        let took = started.elapsed();
        shared.stats.record(started, took);
        crate::stats::tell_tick(&shared.players, took, shared.timing.tick_interval);
        if crate::profiler::tick(took) {
            crate::commands::end_perf(&shared);
        }
        if took > shared.timing.tick_interval {
            let (slowest, part) = lap.worst;
            shared.stats.over_budget(slowest, part);
            if slowest == "creatures" {
                // Which part of theirs.
                let (within, within_took) = shared.mobs.slowest_part();
                let turn = shared.mobs.slowest_turn();
                // (Short, so the whole of it fits a narrow window.)
                warn!("slow tick {took:.0?}: creatures, {within} {within_took:.0?}; slowest {} at {:?} {:.0?}; chunks made {}, read back {} in {:.0?}; waited {:.0?} (longest {:.0?} for {}); paths {:.0?}; on the processor {:.0?}", turn.whose, turn.at, turn.took, turn.chunks_made, turn.read_back.0, turn.read_back.1, turn.waited, turn.longest_wait.0, if turn.longest_wait.1.is_empty() { "nothing" } else { turn.longest_wait.1 }, turn.searching, turn.on_processor);
            } else {
                warn!(?took, slowest, ?part, "tick took longer than its budget");
            }
        }
    }
}

/// One tick of one dimension: its fluids, fire, falling blocks, creatures and so on.
fn tick_dimension(shared: &Arc<Shared>, ticks: i64, lap: &mut Lap) {
    {
        // Fluids of chunks made just now settle. Only those with air beside or
        // under them can move, and chunks already let go of are skipped, as reading
        // them would mean making them again in the middle of a tick.
        let mut pending = shared.world.take_pending_fluids();
        if !pending.is_empty() {
            let blocks = shared.world.blocks();
            // A few milliseconds a tick: what is left waits for the next.
            let started = Instant::now();
            while let Some(pos) = pending.pop() {
                if started.elapsed() > NEW_FLUIDS_BUDGET {
                    pending.push(pos);
                    shared.world.return_pending_fluids(pending);
                    break;
                }
                if !shared.world.is_resident(pos.0 >> 4, pos.2 >> 4) {
                    continue;
                }
                let open = [(0, -1, 0), (1, 0, 0), (-1, 0, 0), (0, 0, 1), (0, 0, -1)].iter().any(|d| {
                    shared.world.block_at_resident(pos.0 + d.0, pos.1 + d.1, pos.2 + d.2).is_some_and(|s| blocks.is_air(s))
                });
                if open {
                    crate::fluid::touch(shared, pos);
                }
            }
        }
        lap.mark("fluids of new chunks");
        if ticks % 20 == 0 {
            crate::script::blocks::wake(shared);
        }
        crate::dwell::tick(shared, ticks);
        crate::weather::tick(shared);
        lap.mark("weather");
        shared.run_scheduled(ticks);
        lap.mark("scheduled blocks");
        shared.send_light_updates();
        crate::redstone::tick(shared, ticks);
        shared.trials.tick(shared);
        if ticks % 80 == 0 {
            crate::beacon::tick(shared);
        }
        if ticks % 40 == 0 {
            crate::conduit::tick(shared, ticks);
        }
        lap.mark("redstone");
        shared.keep.load(shared);
        shared.vehicles.tick(shared);
        crate::crossing::tick(shared);
        lap.mark("vehicles");
        shared.splashes.tick(shared);
        shared.clouds.tick(shared);
        shared.omens.tick(shared);
        shared.throws.tick(shared);
        shared.orbs.tick(shared, ticks);
        shared.fishing.tick(shared);
        shared.eyes.tick(shared);
        shared.rockets.tick(shared);
        shared.props.tick(shared, ticks as u64);
        shared.vaults.tick(shared);
        crate::brewing::tick(shared);
        lap.mark("projectiles and blocks");
        crate::nature::tick(shared);
        lap.mark("random ticks");
        crate::gravity::tick(shared);
        lap.mark("falling blocks");
        crate::leaves::tick(shared, ticks);
        lap.mark("leaves");
        crate::explosion::tick(shared);
        lap.mark("explosions");
        crate::arrows::tick(shared);
        shared.shots.tick(shared);
        lap.mark("arrows and shots");
        shared.sculk.tick(shared, ticks);
        shared.creeping.tick(shared, ticks);
        shared.geysers.tick(shared, ticks);
        crate::archaeology::tick(shared, ticks);
        lap.mark("sculk");
        shared.raids.tick(shared, ticks);
        lap.mark("raids");
        crate::hopper::tick(shared, ticks);
        lap.mark("hoppers");
        if ticks % 20 == 0 {
            crate::farming::pass_night(shared);
        }
        lap.mark("farming");
        shared.drops.tick(shared);
        lap.mark("dropped items");
        for deed in shared.mobs.take_deeds() {
            crate::advancements::award(shared, deed.who, deed.trigger, &crate::advancements::Event { entity: deed.creature, variant: deed.variety.as_deref(), item: deed.item, baby: Some(deed.baby), passenger: deed.passenger, ..Default::default() });
        }
        for (who, trigger, creature, variety) in shared.mobs.take_earned() {
            crate::advancements::award(shared, who, trigger, &crate::advancements::Event { entity: Some(creature), variant: variety.as_deref(), ..Default::default() });
        }
        if let Some((cx, cz)) = shared.mobs.tick(shared, ticks) {
            // Load that chunk in the background so creatures can appear there next time.
            let world = std::sync::Arc::clone(shared);
            tokio::task::spawn_blocking(move || {
                crate::stats::background_thread();
                world.world.block_at(cx * 16, 64, cz * 16);
            });
        }
        shared.mobs.crowd(shared);
        shared.mobs.push_cubes(shared);
        // Owners hear of their pets' deaths, as players hear of each other's.
        for (owner, called, cause, killer) in shared.mobs.take_obituaries() {
            if !shared.rules.on(crate::gamerules::rule::SHOW_DEATH_MESSAGES) {
                continue;
            }
            if let Some(id) = shared.players.entity_id_of(owner) {
                let (key, args) = crate::play::death_message_of(shared, called, cause, killer);
                shared.players.send_to(id, crate::players::frame(&titan_protocol::packets::play::SystemChatTranslated { key, args }));
            }
        }
        lap.mark("creatures");
        let left = shared.mobs.take_left();
        if !left.is_empty() {
            let src = crate::script::Source::server(shared, "Server");
            for (at, note) in &left {
                crate::script::template::left(&src, *at, note);
            }
        }
        // The light and biomes creatures asked about, likewise.
        crate::mobs::Mobs::work_out_wanted(shared);
        shared.make_wanted();
        // The creatures of new chunks' structures are worked out in the background.
        let wanted = shared.mobs.wanted_creatures();
        if !wanted.is_empty() {
            let world = std::sync::Arc::clone(shared);
            tokio::task::spawn_blocking(move || {
                crate::stats::background_thread();
                for chunk in wanted {
                    let found = world.world.structure_creatures(chunk.0, chunk.1);
                    world.mobs.creatures_found(chunk, found);
                }
            });
        }
        shared.tick_furnaces();
        crate::blockuse::tick_campfires(shared);
        crate::blockuse::tick_jukeboxes(shared);
        lap.mark("furnaces");
        shared.fight.tick(shared, ticks);
        lap.mark("fights");
        if ticks % 20 == 0 {
            for dim in shared.dimensions() {
                let missing = dim.world.keep_near(&dim.players.positions());
                if !missing.is_empty() {
                    dim.world.fetching(true);
                    let there = dim.clone();
                    if std::thread::Builder::new().name("land near".to_owned()).stack_size(512 << 10).spawn(move || there.world.fetch(missing)).is_err() {
                        dim.world.fetching(false);
                    }
                }
            }
        }
        if ticks % IDLE_CHECK_TICKS == 0 {
            shared.world.trim_idle_generation();
            // Saved chunks nobody is near are let go of; they are read again when needed.
            let radius = i32::from(shared.config.view_distance) + 2;
            for dim in shared.dimensions() {
                let mut near = dim.players.positions();
                near.extend(dim.script.forced(dim.dim).iter().map(|c| (f64::from(c.0) * 16.0 + 8.0, 0.0, f64::from(c.1) * 16.0 + 8.0)));
                dim.world.unload_far(&near, radius);
                crate::script::keep_forced(&dim);
            }
        }
        lap.mark("generator caches");
    }
}

/// Times the parts of a tick, keeping the slowest, so a slow tick can say what held it up.
struct Lap {
    last: Instant,
    worst: (&'static str, std::time::Duration),
}

impl Lap {
    fn new() -> Self {
        Lap { last: Instant::now(), worst: ("", std::time::Duration::ZERO) }
    }

    fn mark(&mut self, part: &'static str) {
        let now = Instant::now();
        let took = now - self.last;
        self.last = now;
        if took > self.worst.1 {
            self.worst = (part, took);
        }
        // (For the tick profiler, while one runs.)
        crate::profiler::part(part, took);
    }
}
