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
  redstone, fluids, light (the game's light engine, cell for cell), weather, sleeping, hunger, status effects, portals
  and the ender dragon.
* **Creatures.** Animals, monsters, villagers with every trade of the game,
  raids, golems, breeding, taming and riding.
* **Moves.** Checked the way the game checks them: too far at once, into a
  block, through one (the server replays each move against its own
  collisions), or hovering.
* **Saving.** In the game's own Anvil format, so a world moves between Titan
  and vanilla or Paper. Saved chunks are read only when someone comes near.
* **Other versions.** With `multiversion = true`, every version from 1.8 to
  26.4.1 can join, on Titan or through Titan Proxy, which links servers
  together. `old_combat` gives 1.8 players the combat their game expects.
* **Plugins.** WebAssembly files dropped into the `plugins` folder, run
  sandboxed so a broken one can't take the server down. With
  `java_plugins = true` and Java 25, Paper, Spigot and Bukkit plugins (`.jar`)
  run too, through a bridge to the Paper API: WorldEdit, LuckPerms,
  EssentialsX, Vault and others are tried and listed in
  [PLUGINS.md](PLUGINS.md), with what does not work yet.

## Next

* **Java plugins.** More of the Paper API: chests and furnaces as inventories,
  creatures' health and gear, the rarer events. Plugins that reach into the
  game's own code (NMS) do not run, and whether to offer a way for some of
  them is undecided.
* **Velocity plugins on the proxy.** A first step runs (see
  [PROXY.md](PROXY.md#velocity-plugins)); the events before a player is in,
  the server list ping and plugin messages are still to come.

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
  are in memory; only changed chunks are saved, and only they are written.
* Work is done off the tick thread where it can be; there are no per-player
  threads.
