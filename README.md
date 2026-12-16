<p align="center"><img src="docs/logo/titan.svg" alt="Titan logo" width="160"></p>

# Titan

**Minecraft, minus the weight:** a lean Java Edition server in Rust that does
almost nothing when nobody is online.

<p align="center">
  <b>A lean Minecraft: Java Edition server in Rust.</b><br>
  Fast, tiny, and almost silent when nobody is online.
</p>

<p align="center">
  <img alt="Minecraft 26.4" src="https://img.shields.io/badge/Minecraft-26.4-62b47a">
  <img alt="Protocol 778" src="https://img.shields.io/badge/protocol-778-blue">
  <img alt="Rust 2024" src="https://img.shields.io/badge/Rust-2024-orange">
  <img alt="License GPL-3.0" src="https://img.shields.io/badge/license-GPL--3.0-lightgrey">
</p>

**Status: early development.** Titan speaks protocol **778 (Minecraft 26.4)**.
You can join, explore terrain, build, chat and see other players. Mobs and survival are not done yet.

## Highlights

- **Light:** about 5 MB of RAM and no CPU when idle; a 1.9 MB binary with no runtime dependencies.
- **Vanilla terrain, ported:** biomes, caves, ores, trees, geodes, dripstone, lakes and more are checked chunk by chunk against the real game for the same seed. What is left is listed in [docs/TERRAIN_TODO.md](docs/TERRAIN_TODO.md).
- **Real play:** chat, tab list, other players with held items and armour, block building with light, signs, and `/help`, `/gamemode`, `/give`, `/tp`, `/time`, `/weather`, `/fill`, `/setblock`, `/msg`, `/kick`, `/ban`, `/whitelist`, `/op` and more, typed in chat or in the server console.
- **Safe saving:** world, signs and player data (position, game mode, inventory) are saved every `autosave_seconds` and on shutdown.
- **Editable text:** `lang.toml` holds the player-facing messages, so you can translate or reword them.
- **Other versions:** clients on Minecraft 1.16 to 26.3 can join too; their protocol is translated inside the server. Switch it off or choose the versions in `titan.toml` (`multiversion`, `allowed_versions`).
- **Online or offline accounts:** `online_mode` checks logins with Mojang.

## What works

| Area | State |
|---|---|
| Server list, login (online and offline), configuration, keep-alive | working |
| Generated overworld (and a flat world option), chunks streaming in | working |
| Building and breaking blocks, sky and block light, fluids | working |
| Signs and hanging signs (text kept across restarts) | working |
| Chat, tab list, commands | working |
| Other players: movement, sneaking, held items, armour | working |
| Saving: world, player data | working |
| Chests (single and double, with contents kept) | working |
| Crafting (inventory grid and crafting table) and furnaces | working |
| Dropped items and pickup (survival) | working |
| Health, hunger and eating, experience, fall and void damage, death and respawn | working |
| Banners, wall hanging signs | not yet |
| Animals (pigs, cows, sheep, chickens): wandering, hitting, drops | working |
| Villagers: jobs from nearby workstations, trading, levels | working |
| Zombies (chase and hit), armour, weapon cooldowns, PvP | working |
| Skeletons, spiders, creepers; structures with their mobs (vindicators, evokers, pillagers, witches, drowned, guardians) and spawners | working |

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
compression_threshold = 256 # compress packets over 256 bytes for players over the internet; -1 = off
compress_local = false     # players on this machine or the LAN are sent plain (saves CPU)
online_mode = true        # check accounts with Mojang; false lets anyone join with any name
multiversion = true       # let Minecraft 1.16 to 26.3 join too (translated)
allowed_versions = ["*"]  # or ["1.21.*", "26.1-26.3"]
```

Titan also writes `lang.toml` (messages) next to it on first run. Delete a line in it to get the English text back.
When a newer Titan adds settings, they are written into your `titan.toml` with your values kept.

## Console and operators

Type commands straight into the server window (no `/` needed), for example
`op YourName`, `list`, `say hello`, `whitelist on`, `save-all` or `stop`.
`help` lists them all.

Operators may use every command; everyone else may use only the commands in
`public_commands` in `titan.toml` (by default `help`, `list`, `me`, `msg`,
`r`, `ping`, `version`, `plugins`, `tps`, `mspt` and `uptime`). Three plain
text files, one name per line, sit next to `titan.toml`:

| File | What it holds | Changed by |
|---|---|---|
| `ops.txt` | operators | `op`, `deop` |
| `banned.txt` | players who may not join | `ban`, `pardon` |
| `whitelist.txt` | who may join while the whitelist is on | `whitelist add`, `whitelist remove` |

Editing a file by hand works too; `reload` reads them again.

## Plugins

Titan loads **WebAssembly plugins**: `.wasm` files in the `plugins` folder.
They can add commands, greet players, filter chat, protect and change blocks,
and run in a sandbox that keeps a broken plugin from harming the server. How
to write one, in Rust or another language, is in [docs/PLUGINS.md](docs/PLUGINS.md);
a complete example is in [`plugin-example/`](plugin-example).

Set the `RUST_LOG` environment variable (for example `RUST_LOG=debug`) to
change log verbosity.

## Project layout

| Path | Purpose |
|---|---|
| `crates/titan-protocol` | Wire format: VarInt, framing, packet definitions. No sockets or logging. |
| `crates/titan-server` | The `titan` binary: config, networking, connection handling. |
| `crates/titan-bot` | Test tool: a fake player that joins and walks in circles ([docs/TESTING.md](docs/TESTING.md)). |
| `crates/titan-multiversion` | Protocol translation for clients on other versions (1.16 to 26.3). |
| `crates/titan-worldgen` | Vanilla terrain generation, ported and verified against the game. |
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

GPL-3.0. See [LICENSE](LICENSE).
