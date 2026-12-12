# Roadmap

Each milestone is one tagged release.

| Tag | Milestone | State |
|---|---|---|
| v0.1.0 | Workspace, config, logging, TCP listener | done |
| v0.2.0 | Protocol codec: VarInt, strings, framing | done |
| v0.3.0 | Handshake and server list ping | done |
| v0.4.0 | Offline login and configuration state | done |
| v0.5.0 | Install guides, Docker, systemd | done |
| v0.6.0 | Registry and tag data, known packs, configuration completion | done |
| v0.7.0 | Play state: join, flat world, chunk streaming, keep-alive | done |
| v0.8.0 | Tick loop, world clock, chat, join/leave messages, tab list | done |
| v0.9.0 | Players visible in the world: entities, movement and rotation sync | done |
| v0.10.0 | Block break/place and world saving | next |
| v0.11.0 | Player poses and animations: sneaking, sprinting, arm swing, skin layers | planned |
| later | Online-mode auth and encryption, compression, world generation, entities, plugins | planned |

## How registry data works

A client only enters the play state after the server has sent every
*synchronized registry* (dimension types, biomes, damage types, painting and
mob variants, ...) and all tags. Rather than hard-coding them, Titan generates
the data from the vanilla server jar (see [DATAGEN.md](DATAGEN.md)) and
negotiates the `minecraft:core` pack through Known Packs, so only entry names
(not their data) cross the wire. Upgrading to a new Minecraft version is a data
refresh rather than a code change.

## Known gaps in the play state

* Network compression is not enabled. Chunks are small (about 7 KB) but a full
  view-distance-8 join sends about 2 MB per player; compression would cut that
  by more than 90% for a flat world.
* The world clock, weather and command tree are not sent yet.
* Movement is not validated beyond rejecting non-finite or out-of-range
  coordinates.

## Resource goals

* Idle server: a few MB of RAM, near-zero CPU.
* Chunks stored compactly (paletted sections) and saved in region files so
  disk usage and write amplification stay low.
* Work done off the tick thread where possible; no per-player threads.
