# Titan

A Minecraft: Java Edition server written in Rust, built to be fast and light
on CPU, RAM and disk.

**Status: early development.** Titan currently speaks protocol **777
(Minecraft 26.3)** and supports:

| Feature | State |
|---|---|
| Server list ping (MOTD, player count, version) | working |
| Offline-mode login with vanilla-compatible UUIDs | working |
| Configuration state: known packs, all synchronized registries, tags | working |
| Joining and playing in a world | not yet (see the [roadmap](docs/ROADMAP.md)) |

A player who logs in goes through the whole configuration phase and is then
disconnected in the play state with a message saying joining is not
implemented yet. That is expected.

## Quick start

```bash
git clone https://github.com/xathr/titan.git
cd titan
cargo run --release
```

Add `localhost` as a server in a Minecraft 26.3 client and you will see
Titan's MOTD and player count. Full instructions for Linux, macOS, Windows,
Docker and systemd are in [docs/INSTALL.md](docs/INSTALL.md).

## Configuration

Titan writes a default `titan.toml` in its working directory on first run:

```toml
address = "0.0.0.0"       # interface to listen on
port = 25565              # TCP port
motd = "A Titan Minecraft Server"
max_players = 20          # shown in the server list
worker_threads = 0        # 0 = automatic (CPU count, at most 4)
```

Set the `RUST_LOG` environment variable (for example `RUST_LOG=debug`) to
change log verbosity.

## Project layout

| Path | Purpose |
|---|---|
| `crates/titan-protocol` | Wire format: VarInt, framing, packet definitions. No sockets or logging. |
| `crates/titan-server` | The `titan` binary: config, networking, connection handling. |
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

Titan avoids per-connection and per-packet overhead by design: buffered socket
reads, a small fixed worker pool, bounded buffers, and no background work when
idle. An idle release build uses roughly 4 MB of RAM, with all registry and tag data embedded in a 1.5 MB binary.

## License

MIT. See [LICENSE](LICENSE).
