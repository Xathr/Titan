# Roadmap

Titan is a Minecraft Java Edition 26.4.1 server written in Rust. The goal is a
server that plays exactly like the game's own while using as little memory, CPU
and disk as possible. What changed in each release is in
[CHANGELOG.md](CHANGELOG.md); this page is about where things stand and what
comes next.

## Where it stands

Most of the game is there and checked against the game's own code:

* **World generation.** The overworld, the nether and the end match the game
  block for block, caves, features and structures included, as do the amplified
  and large biome world types. Each part was checked chunk by chunk against the
  game's generator.
* **Play.** Mining, building, crafting, smelting, brewing, enchanting, farming,
  redstone, fluids, light, weather, sleeping, hunger, status effects, portals
  and the ender dragon.
* **Creatures.** Animals, monsters, villagers with every trade of the game,
  raids, golems, breeding, taming and riding.
* **Moves.** Checked the way the game checks them: too far at once, into a
  block, or hovering.
* **Saving.** In the game's own Anvil format, so a world moves between Titan
  and vanilla or Paper. Saved chunks are read only when someone comes near.
* **Other versions.** With `multiversion = true`, every version from 1.8 to
  26.4.1 can join, on Titan or through Titan Proxy, which links servers
  together. `old_combat` gives 1.8 players the combat their game expects.
* **Plugins.** WebAssembly files dropped into the `plugins` folder, run
  sandboxed so a broken one can't take the server down (see
  [PLUGINS.md](PLUGINS.md)).

## Next

Roughly in this order:

1. **The game's "moved wrongly" check.** Moves are checked for distance, for
   going into blocks and for hovering, but not replayed against the server's
   own physics, so a client that slides along walls or walks on water isn't
   caught yet.
2. **Treasure maps in chests.** Cartographers draw explorer maps, but the
   buried treasure maps in shipwreck, ruin and camp chests are still blank.
3. **Swimming shown to others.** Sneaking, sprinting, gliding, sleeping and
   riding are shown; swimming players still look upright to everyone else.
4. **Light across chunk borders.** Light spreads as the game spreads it inside
   a chunk, but only daylight crosses into the next one, so a torch beside a
   border doesn't light the far side. Slabs and stairs don't shade light by
   their shape yet.
5. **More of the world shared with Paper.** Blocks and players move between
   Titan and Paper; creatures, the end, the nether's folder layout and block
   entities other than signs don't yet. Biomes are saved as plains in the
   region files, and the game works the light out again when it loads them.
6. **Smaller saves.** A save rewrites each changed region file (up to 32 by 32
   chunks) in full, not just the chunks that changed.

## How registry data works

A client only enters the play state after the server has sent every
*synchronized registry* (dimension types, biomes, damage types, painting and
mob variants, ...) and all tags. Rather than hard-coding them, Titan generates
the data from the vanilla server jar (see [DATAGEN.md](DATAGEN.md)) and
negotiates the `minecraft:core` pack through Known Packs, so only entry names
(not their data) cross the wire. Upgrading to a new Minecraft version is mostly
a data refresh rather than a code change.

## Resource goals

* An idle server uses a few MB of RAM and next to no CPU.
* Chunks are kept compactly (paletted sections) and only the ones near players
  are in memory; only changed chunks are saved, and only their regions are
  rewritten.
* Work is done off the tick thread where it can be; there are no per-player
  threads.
