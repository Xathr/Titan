<p align="center"><img src="docs/logo/titan-wordmark.svg" alt="Titan" width="420"></p>

# Titan

A Minecraft Java Edition server written from scratch in Rust. It runs
Minecraft 26.4.1 (protocol 779) and tries to use as little memory and CPU as
possible. When nobody's online it sits at under 30 MB of RAM and does
basically nothing.

<p align="center">
  <img alt="Minecraft 26.4.1" src="https://img.shields.io/badge/Minecraft-26.4.1-62b47a">
  <img alt="Protocol 779" src="https://img.shields.io/badge/protocol-779-blue">
  <img alt="Rust 2024" src="https://img.shields.io/badge/Rust-2024-orange">
  <img alt="License GPL-3.0" src="https://img.shields.io/badge/license-GPL--3.0-lightgrey">
</p>

Website, downloads and docs: **[thetitanproject.dev](https://thetitanproject.dev)**

It's still early, so expect rough edges and missing bits, but it's playable.
You can join, explore, build, fight mobs, trade with villagers, go to the
Nether and the End, and kill the dragon.

## What's in it

The world generation is a port of the game's own, and I check it chunk by
chunk against the real game on the same seed. That covers the overworld
(biomes, caves, ores, trees, villages, strongholds and the rest of the
structures), the Nether (fortresses, bastions) and the End (end cities). Whatever
isn't matching yet is tracked in [docs/TERRAIN_TODO.md](docs/TERRAIN_TODO.md).

Other stuff that works:

- Survival basics: health, hunger, XP, fall damage, drowning, death and
  respawning, with the game's own death messages
- Fighting as in the game: sword sweeps, critical hits, sprint knockback,
  weak swings when you click too fast, and shields
- Chests, crafting, furnaces, dropped items
- Animals, villagers with trading, and the usual hostile mobs, plus the ones
  that live in structures
- Nether portals, End portals, the dragon fight and end gateways
- Item frames, paintings, armor stands, and the text, item and block displays
  data packs use
- Signs, banners, light, water and lava
- Chat, the tab list, and the usual commands (`/gamemode`, `/give`, `/tp`,
  `/time`, `/weather`, `/fill`, `/setblock`, `/ban`, `/op`, ...). `/help`
  lists them all. You can type them in game or in the server console.
- Command blocks, `/execute` and the game's selectors, and data packs with
  functions, recipes, loot tables, advancements, enchantments, biomes,
  structures and worlds of their own
- Saving the world and player data on a timer and on shutdown
- Online mode (Mojang account checks) or offline mode
- Older clients, anything from 1.8 up to 26.3, can join too. The server
  translates for them. You can turn that off or limit it to certain versions.

## Running it

You need Rust installed.

```bash
git clone https://github.com/xathr/titan.git
cd titan
cargo run --release
```

If you'd rather not build it, published versions are on the
[download page](https://thetitanproject.dev/titan/download/): one download for
Windows and one for Linux, each with the server and the proxy ready to run.

Then add `localhost` as a server in Minecraft 26.4.1 (26.4 works too). [docs/INSTALL.md](docs/INSTALL.md) goes through the whole setup: the
settings, operators, letting friends in from outside, and running it as a
service.

## Config

The first time it runs, Titan creates a `titan.toml` in the folder you run
it from. Here are the main settings:

```toml
address = "0.0.0.0"
port = 25565
motd = "&#9b6bff&lT&#9086fb&lI&#85a0f8&lT&#7abbf4&lA&#6fd6f0&lN &#98a4b5Minecraft server\n&#c9a3ffLight, fast and true to the game"
max_players = 20
worker_threads = 0          # 0 picks for you
view_distance = 8           # 2 to 32
world_dir = "world"         # leave empty to never save
autosave_seconds = 30       # 0 only saves on shutdown
compression_threshold = 256 # -1 turns compression off
compress_local = false      # don't bother compressing for LAN players
online_mode = true
multiversion = false        # true lets older clients in
allowed_versions = ["*"]    # or e.g. ["1.21.*", "26.1-26.3"]
```

It also writes a `lang.toml` with every message players see, so you can
reword or translate them, with colours if you like (`&c` for red,
`&#ff8800` for any hex colour, `\n` for a new line). If you delete a line,
that message goes back to English. New settings from later versions get added to your `titan.toml`
without touching the values you've already set.

Set `RUST_LOG=debug` if you want more logging.

## Ops, bans and the whitelist

Type commands straight into the server window, without the `/`. For example
`op YourName`, `list`, `whitelist on` or `stop`.

Ops can use every command. Everyone else only gets the ones in
`public_commands` in `titan.toml`, which by default are the harmless ones
like `help`, `list`, `msg` and `tps`.

Ops, bans and the whitelist are plain text files next to `titan.toml`, one
name per line: `ops.txt`, `banned.txt` and `whitelist.txt`. You can edit
them by hand and run `reload`.

## Plugins

Plugins are WebAssembly files you drop into the `plugins` folder. They can
add commands, react to players joining or chatting, protect or change
blocks, and so on. They run sandboxed, so a broken plugin can't take the
server down. [docs/PLUGINS.md](docs/PLUGINS.md) explains how to write one,
and there's a working example in [`plugin-example/`](plugin-example).

## A proxy for several servers

`titan-proxy` is a second program in this repo. It sits in front of
several servers so players join one address and move between them with
`/server`. The servers behind it can be Titan, Paper, Folia, Purpur or
Spigot. It checks accounts once, tells each server who the player really
is, and moves a player on to another server if the one they're on goes
down. It's small too: about 6 MB with nobody on.

It has server groups with balancing, admin commands, maintenance mode,
messages you can reword and colour, and a console. Setup for the proxy and
for each kind of server behind it is in [docs/PROXY.md](docs/PROXY.md).

```bash
cargo build --release -p titan-proxy
```

## How light is it?

These are numbers from release builds on a flat world. There's more detail,
and the game's own generator, in [docs/PERFORMANCE.md](docs/PERFORMANCE.md).

| | |
|---|---|
| Idle, nobody online | ~14 MB RAM, no CPU |
| 100 players joined | ~32 MB RAM |
| 40 players walking around, all seeing each other, with creatures about | ~27 MB, ~10% of one core |
| Binary size | ~22 MB (the game's data is built in), the proxy ~5 MB, no runtime dependencies |
| 100 built-up chunks | ~210 KB RAM, a few KB each on disk |

## Code layout

| Crate | What it does |
|---|---|
| `titan-protocol` | Packets and the wire format |
| `titan-server` | The server itself (the `titan` binary) |
| `titan-worldgen` | World generation |
| `titan-multiversion` | Translation for older clients |
| `titan-proxy` | The proxy for running several servers behind one address ([docs/PROXY.md](docs/PROXY.md)) |
| `titan-bot` | A fake player for load testing ([docs/TESTING.md](docs/TESTING.md)) |
| `titan-datagen` | Builds the game data that gets embedded ([docs/DATAGEN.md](docs/DATAGEN.md)) |

To run the tests and lints:

```bash
cargo test --workspace
cargo clippy --workspace --all-targets
```

What changed in each release is in the [changelog](docs/CHANGELOG.md), and
how the branches work is in [docs/BRANCHING.md](docs/BRANCHING.md).

## Bugs and contributing

Found something that doesn't work like the game? [Open an issue](https://github.com/Xathr/Titan/issues/new/choose).
Want to change something yourself? [CONTRIBUTING.md](CONTRIBUTING.md) has what you need.

## License

GPL-3.0. See [LICENSE](LICENSE).
