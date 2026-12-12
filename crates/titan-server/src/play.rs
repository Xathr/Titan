//! The play state: joining the flat world and staying connected.

use std::time::Instant;

use titan_protocol::packets::play::{
    ChunkBatchFinished, ChunkBatchStart, GameEvent, KeepAlive, KeepAliveResponse, LoginPlay,
    PlayDisconnect, PlayerAbilities, SetCenterChunk, SetDefaultSpawnPosition, SyncPlayerPosition,
    read_move_xz, serverbound,
};
use titan_protocol::{FrameReader, ProtocolError, encode_typed, write_typed};
use tokio::io::{AsyncRead, AsyncWrite, AsyncWriteExt};
use tokio::time::{MissedTickBehavior, interval_at};
use tracing::{debug, trace};

use crate::connection::ConnectionError;
use crate::state::Shared;
use crate::world::{FlatWorld, SURFACE_Y};

/// Largest coordinate vanilla accepts from a client.
const MAX_COORDINATE: f64 = 3.0e7;
/// Chunk packets are written in groups of this many to bound buffer size.
const WRITE_GROUP: usize = 16;

/// Chunk coordinates within `radius` of `center`, nearest first.
fn square(center: (i32, i32), radius: i32) -> Vec<(i32, i32)> {
    let mut chunks: Vec<(i32, i32)> = (-radius..=radius)
        .flat_map(|dx| (-radius..=radius).map(move |dz| (center.0 + dx, center.1 + dz)))
        .collect();
    chunks.sort_by_key(|&(x, z)| {
        let (dx, dz) = (i64::from(x - center.0), i64::from(z - center.1));
        dx * dx + dz * dz
    });
    chunks
}

fn in_square(center: (i32, i32), radius: i32, chunk: (i32, i32)) -> bool {
    (chunk.0 - center.0).abs() <= radius && (chunk.1 - center.1).abs() <= radius
}

/// Sends `chunks` as one chunk batch.
async fn send_batch<W: AsyncWrite + Unpin>(
    w: &mut W,
    world: &FlatWorld,
    chunks: &[(i32, i32)],
) -> Result<(), ConnectionError> {
    let mut out = Vec::new();
    encode_typed(&mut out, &ChunkBatchStart)?;
    for group in chunks.chunks(WRITE_GROUP) {
        for &(x, z) in group {
            world.encode_chunk(&mut out, x, z);
        }
        w.write_all(&out).await.map_err(ProtocolError::from)?;
        out.clear();
    }
    encode_typed(&mut out, &ChunkBatchFinished { batch_size: chunks.len() as i32 })?;
    w.write_all(&out).await.map_err(ProtocolError::from)?;
    Ok(())
}

pub async fn serve_play<R, W>(
    r: &mut FrameReader<R>,
    w: &mut W,
    shared: &Shared,
    name: &str,
) -> Result<(), ConnectionError>
where
    R: AsyncRead + Unpin,
    W: AsyncWrite + Unpin,
{
    let _online = shared.join();
    let radius = i32::from(shared.config.view_distance);
    let spawn_x = 0.5;
    let spawn_z = 0.5;
    let mut center = (0, 0);

    // The join burst: world info first, then the loading screen and chunks.
    let mut out = Vec::with_capacity(512);
    encode_typed(
        &mut out,
        &LoginPlay {
            entity_id: shared.next_entity_id(),
            hardcore: false,
            dimension_names: vec!["minecraft:overworld".to_owned()],
            max_players: shared.config.max_players as i32,
            view_distance: radius,
            simulation_distance: radius,
            reduced_debug_info: false,
            show_death_screen: true,
            limited_crafting: false,
            dimension_type: shared.overworld_type,
            dimension: "minecraft:overworld".to_owned(),
            hashed_seed: 0,
            game_mode: 1, // creative
            is_flat: true,
            sea_level: 63,
        },
    )?;
    encode_typed(
        &mut out,
        &PlayerAbilities {
            invulnerable: true,
            flying: false,
            may_fly: true,
            instant_build: true,
            flying_speed: 0.05,
            walking_speed: 0.1,
        },
    )?;
    encode_typed(
        &mut out,
        &SetDefaultSpawnPosition {
            dimension: "minecraft:overworld".to_owned(),
            x: 0,
            y: SURFACE_Y,
            z: 0,
            yaw: 0.0,
            pitch: 0.0,
        },
    )?;
    encode_typed(
        &mut out,
        &SyncPlayerPosition {
            teleport_id: 1,
            x: spawn_x,
            y: f64::from(SURFACE_Y),
            z: spawn_z,
            yaw: 0.0,
            pitch: 0.0,
        },
    )?;
    encode_typed(
        &mut out,
        &GameEvent { event: GameEvent::LEVEL_CHUNKS_LOAD_START, value: 0.0 },
    )?;
    encode_typed(&mut out, &SetCenterChunk { x: center.0, z: center.1 })?;
    w.write_all(&out).await.map_err(ProtocolError::from)?;
    send_batch(w, &shared.world, &square(center, radius)).await?;
    debug!(%name, "joined the world");

    // Keep-alive bookkeeping. `next_packet` is cancel-safe, so it can share a
    // `select!` with the timer.
    let timing = shared.timing;
    let mut ticker = interval_at(
        tokio::time::Instant::now() + timing.keep_alive_interval,
        timing.keep_alive_interval,
    );
    ticker.set_missed_tick_behavior(MissedTickBehavior::Delay);
    let started = Instant::now();
    let mut pending: Option<(i64, Instant)> = None;

    loop {
        tokio::select! {
            packet = r.next_packet() => {
                let packet = packet?;
                match packet.id {
                    serverbound::KEEP_ALIVE => {
                        let response: KeepAliveResponse = packet.decode()?;
                        if pending.is_some_and(|(id, _)| id == response.id) {
                            pending = None;
                        }
                    }
                    serverbound::MOVE_PLAYER_POS | serverbound::MOVE_PLAYER_POS_ROT => {
                        let (x, z) = read_move_xz(&packet.body)?;
                        if !x.is_finite() || !z.is_finite()
                            || x.abs() > MAX_COORDINATE || z.abs() > MAX_COORDINATE
                        {
                            return kick(w, "Invalid move player packet received").await;
                        }
                        let moved = ((x / 16.0).floor() as i32, (z / 16.0).floor() as i32);
                        if moved != center {
                            let old = center;
                            center = moved;
                            let fresh: Vec<_> = square(center, radius)
                                .into_iter()
                                .filter(|&c| !in_square(old, radius, c))
                                .collect();
                            let mut out = Vec::new();
                            encode_typed(&mut out, &SetCenterChunk { x: center.0, z: center.1 })?;
                            w.write_all(&out).await.map_err(ProtocolError::from)?;
                            if !fresh.is_empty() {
                                send_batch(w, &shared.world, &fresh).await?;
                            }
                        }
                    }
                    // Every other packet (teleport confirmation, ticks, chat, ...)
                    // is accepted and ignored for now.
                    other => trace!(id = other, "ignoring play packet"),
                }
            }
            _ = ticker.tick() => {
                if let Some((_, sent)) = pending {
                    if sent.elapsed() >= timing.keep_alive_timeout {
                        return kick(w, "Timed out").await;
                    }
                } else {
                    let id = started.elapsed().as_millis() as i64;
                    write_typed(w, &KeepAlive { id }).await?;
                    pending = Some((id, Instant::now()));
                }
            }
        }
    }
}

async fn kick<W: AsyncWrite + Unpin>(w: &mut W, reason: &str) -> Result<(), ConnectionError> {
    write_typed(w, &PlayDisconnect { reason: reason.to_owned() }).await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn square_is_sorted_nearest_first_and_complete() {
        let chunks = square((10, -4), 3);
        assert_eq!(chunks.len(), 49);
        assert_eq!(chunks[0], (10, -4));
        let dist = |c: &(i32, i32)| (c.0 - 10).pow(2) + (c.1 + 4).pow(2);
        assert!(chunks.windows(2).all(|p| dist(&p[0]) <= dist(&p[1])));
    }

    #[test]
    fn moving_one_chunk_loads_one_new_row() {
        let (old, new) = ((0, 0), (1, 0));
        let fresh: Vec<_> =
            square(new, 2).into_iter().filter(|&c| !in_square(old, 2, c)).collect();
        assert_eq!(fresh.len(), 5);
        assert!(fresh.iter().all(|&(x, _)| x == 3));
    }
}
