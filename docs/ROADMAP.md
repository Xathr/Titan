# Roadmap

Each milestone is one tagged release.

| Tag | Milestone | State |
|---|---|---|
| v0.1.0 | Workspace, config, logging, TCP listener | done |
| v0.2.0 | Protocol codec: VarInt, strings, framing | done |
| v0.3.0 | Handshake and server list ping | done |
| v0.4.0 | Offline login and configuration state | done |
| v0.5.0 | Install guides and a systemd unit | done |
| v0.6.0 | Registry and tag data, known packs, configuration completion | done |
| v0.7.0 | Play state: join, flat world, chunk streaming, keep-alive | done |
| v0.8.0 | Tick loop, world clock, chat, join/leave messages, tab list | done |
| v0.9.0 | Players visible in the world: entities, movement and rotation sync | done |
| v0.10.0 | Breaking and placing blocks | done |
| v0.11.0 | World saving: edited chunks persisted to disk, autosave | done |
| v0.12.0 | Player poses and animations: sneaking, sprinting, arm swing, skin layers | done |
| v0.13.0 | Block placement that follows the way you face: logs, stairs, slabs, trapdoors, furnaces, torches and more | done |
| v0.13.1 | Doors, beds and tall plants place fully; doors, trapdoors, gates and levers can be used | done |
| v0.14.0 | Fences, glass panes, iron bars and walls join their neighbours | done |
| v0.15.0 | Stairs that curve into corners; buttons that pop back out | done |
| v0.16.0 | Packet compression (off by default; `compression_threshold`) | done |
| v0.17.0 | Quick building (`/setblock`, `/fill`), a nicer `/help`, more console detail | done |
| v0.18.0 | Online-mode login: account checks with Mojang, encrypted connections, player skins | done |
| v0.19.0 | Terrain generation: hills, seas, caves, trees, seeds | done |
| v0.20.0 | Biomes (desert, snow, hills, seas), ores, deepslate | done |
| v0.21.0 | Flowing water and lava, buckets | done |
| v0.22.0 | Vanilla world generation, stage 0: random numbers and noise that match the game exactly | done |
| v0.23.0 | Vanilla world generation, stage 1a: climate and biomes match the game exactly | done |
| v0.24.0 | Vanilla world generation, stage 1b: terrain shape (final density) matches the game exactly | done |
| v0.25.0 | Vanilla world generation, stage 1c: blocks from density, sea level and aquifers match the game exactly | done |
| v0.26.0 | Vanilla world generation, stage 2a: the biome of a single block matches the game exactly | done |
| v0.27.0 | Vanilla world generation, stage 2b: surface layers, bedrock, deepslate, ore veins, icebergs match the game exactly | done |
| v0.28.0 | Vanilla world generation in the server (`world_type = "vanilla"`, the new default) | done |
| v0.29.0 | Vanilla caves and canyons, then trees and other features | next |
| later | Chests, signs and other block data; pressure plates | planned |
| later | Entities and mobs, held items and armour on other players, plugins | planned |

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

## Known gaps in building

* Blocks are placed in their default state: stairs, logs, doors, slabs and
  other orientation-dependent blocks do not face the way the player does.
* Only items that share a name with their block can be placed. Redstone, signs,
  buckets, seeds and similar are not placeable yet.
* Blocks with extra data (chests, signs, banners) have no block entities.
* Light spreads like vanilla within a chunk: sky light falls through clear
  blocks and spreads sideways, leaves and water dim it, and torches, glowstone
  and other glowing blocks light their surroundings. Across chunk borders only
  daylight is carried over (from the neighbour's column heights), so a torch
  next to a border does not light the chunk on the other side, and partial
  blocks such as slabs and stairs do not shade light by their shape.
* Fluids do not flow and nothing falls (no gravity blocks, no physics).
* Every player receives every block change, however far away. Fine for a small
  server; it will be limited to players who can see the chunk.

## Known gaps in poses

* Items held in the hands and armour worn are not shown on other players:
  the server does not track equipment yet.
* Only sneaking and sprinting are shown. Swimming, gliding, sleeping and
  riding are not, so other players stay upright in water.
* Only the main-hand swing is relayed; the off hand is not.
* Status effects such as being on fire or invisible are not modelled.

## Known gaps in saving

* Everything saved is loaded into memory when the server starts, so memory
  grows with the number of edited chunks. Chunks nobody has touched cost nothing.
* A save rewrites each changed region file (up to 32 by 32 chunks) in full.
* The blocks are saved in region files; each player's position, game mode and
  inventory are saved in `playerdata/` when they leave (not while they play, so a
  crash loses the current visit).
* The world has no seed or settings file yet; it is always the flat world.

## Resource goals

* Idle server: a few MB of RAM, near-zero CPU.
* Chunks stored compactly (paletted sections) and saved in region files so
  disk usage and write amplification stay low.
* Work done off the tick thread where possible; no per-player threads.
