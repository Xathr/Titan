<p align="center"><img src="docs/logo/titan.svg" alt="Titan logo" width="160"></p>

# Titan

**Minecraft, minus the weight:** a lean Java Edition server in Rust that does
almost nothing when nobody is online.

**Status: early development.** Titan currently speaks protocol **778
(Minecraft 26.4)** and supports:

| Feature | State |
|---|---|
| Server list ping (MOTD, player count, version) | working |
| Offline-mode login with vanilla-compatible UUIDs | working |
| Configuration state: known packs, all synchronized registries, tags | working |
| Joining a creative flat world, walking around, chunks streaming in | working |
| Keep-alive and timeouts | working |
| Chat, join/leave messages, tab list, `/help`, `/list` and `/light` | working |
| World clock and a 20 TPS tick loop that sleeps when nobody is online | working |
| Seeing other players in the world, with smooth movement and head turning | working |
| Other players' sneaking, sprinting, arm swings and skin layers (cape, jacket, sleeves, hat) | working |
| Breaking and placing blocks (creative mode), seen by everyone, with sky and block light | working |
| Saving the world to disk (autosave and on shutdown) | working |
| Terrain: hills, mountains, seas, beaches, caves and trees, from a seed | working |
| Players come back where they left, with their game mode and inventory | working |
| Held items and armour shown on other players | working |
| Mobs, survival | not yet (see the [roadmap](docs/ROADMAP.md)) |

You join a generated world (or a flat one, if you choose) in creative mode. You can
walk, fly and chat, and you see other players in the world. You can build and
break blocks, and your changes are saved in the `world` folder.

## Quick start

```bash
git clone https://github.com/xathr/titan.git
cd titan
cargo run --release
```

Add `localhost` as a server in a Minecraft 26.4 client and you will see
Titan's MOTD and player count. Full instructions for Linux, macOS, Windows
and systemd are in [docs/INSTALL.md](docs/INSTALL.md).

## Configuration

Titan writes a default `titan.toml` in its working directory on first run:

```toml
address = "0.0.0.0"       # interface to listen on
port = 25565              # TCP port
motd = "A Titan Minecraft Server"
max_players = 20          # also the limit: further logins are refused
worker_threads = 0        # 0 = automatic (CPU count, at most 2)
view_distance = 8         # chunks sent around each player (2-32)
world_dir = "world"       # where the world is saved (empty = never save)
autosave_seconds = 30     # how often changes are written (0 = only on shutdown)
compression_threshold = -1  # -1 = off; 256 compresses packets over 256 bytes (saves bandwidth online)
online_mode = false       # true = check accounts with Mojang (included in the normal build)
```

Set the `RUST_LOG` environment variable (for example `RUST_LOG=debug`) to
change log verbosity.

## Project layout

| Path | Purpose |
|---|---|
| `crates/titan-protocol` | Wire format: VarInt, framing, packet definitions. No sockets or logging. |
| `crates/titan-server` | The `titan` binary: config, networking, connection handling. |
| `crates/titan-bot` | Test tool: a fake player that joins and walks in circles ([docs/TESTING.md](docs/TESTING.md)). |
| `crates/titan-datagen` | Developer tool that builds the embedded registry and tag data ([docs/DATAGEN.md](docs/DATAGEN.md)). |

## Development

```bash
cargo test --workspace
cargo clippy --workspace --all-targets
```

Releases are tagged `v0.x.0`; each tag corresponds to one milestone, listed in
the [changelog](docs/CHANGELOG.md). Branching is described in
[docs/BRANCHING.md](docs/BRANCHING.md).

## Performance goals

Titan is built to be light: shared data is never copied per player, edited
blocks are stored as small palettes, and nothing runs when nobody is online.
Measured on a release build (see [docs/PERFORMANCE.md](docs/PERFORMANCE.md)):

| | |
|---|---|
| Idle, nobody online | about 5 MB of RAM and no CPU |
| 100 players in the world | about 7 MB of RAM; all joined in 160 ms |
| 40 players all walking, all seeing each other | about 5.5 MB and about 5% of one CPU core |
| Binary | about 1.9 MB, no runtime dependencies |
| 100 built-up chunks | about 210 KB of RAM, a few KB per chunk on disk |

## License

MIT. See [LICENSE](LICENSE).
