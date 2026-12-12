# Roadmap

Each milestone is one tagged release.

| Tag | Milestone | State |
|---|---|---|
| v0.1.0 | Workspace, config, logging, TCP listener | done |
| v0.2.0 | Protocol codec: VarInt, strings, framing | done |
| v0.3.0 | Handshake and server list ping | done |
| v0.4.0 | Offline login and configuration state | done |
| v0.5.0 | Install guides, Docker, systemd | done |
| v0.6.0 | Registry data (see below) and configuration completion | next |
| v0.7.0 | Play state: join, flat world, keep-alive | planned |
| v0.8.0 | Tick loop, chat, players seeing each other | planned |
| v0.9.0 | Block break/place and world saving | planned |
| later | Online-mode auth and encryption, compression, world generation, entities, plugins | planned |

## Why registry data comes first

A client only enters the play state after the server has sent every
*synchronized registry* (dimension types, biomes, damage types, painting and
mob variants, ...). Minecraft 26.3 has dozens of them, and the full list of
entry names changes between versions.

Rather than hard-coding that list, Titan will generate it from the vanilla
data pack and negotiate `minecraft:core` through the Known Packs exchange, so
only entry names (not their data) cross the wire. This keeps the binary small
and makes upgrading to a new Minecraft version a data refresh rather than a
code change.

## Resource goals

* Idle server: a few MB of RAM, near-zero CPU.
* Chunks stored compactly (paletted sections) and saved in region files so
  disk usage and write amplification stay low.
* Work done off the tick thread where possible; no per-player threads.
