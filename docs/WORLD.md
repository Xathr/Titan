# The world on disk

## What is saved

Titan's world is endless and generated on demand from a **seed**. Only the
chunks players have **edited** are written to disk; everything else is
generated again when needed, so a world stays tiny however far you explore.
Players' position, game mode and inventory are saved in `players/data/`.

Saved chunks are not read when the server starts. A region file is read the
first time something in it is needed (a player comes near, a command or a
creature looks there), and its chunks are let go of again once nobody has been
near it for a few seconds and its changes are saved. Memory stays about the same
however much has been built.

## Vanilla terrain

New worlds use Minecraft's own world generator, rewritten in Rust and checked
against the game block by block (see [VANILLA_TERRAIN.md](VANILLA_TERRAIN.md)):
the same continents, oceans, mountains, rivers, biomes, surface layers, ore
veins, underground water and lava, and bedrock and deepslate that the real
game makes from the same seed, along with its caves, canyons, trees, plants and
structures. What is left is listed in [TERRAIN_TODO.md](TERRAIN_TODO.md).

It costs more than the simple generators: roughly a tenth of a second per
chunk and core, so a player's first view takes a few seconds, spread over all
your cores. The server uses about 20 MB.

## Titan's simpler terrain

New worlds are `terrain` by default: rolling hills, a few mountains, seas with
beaches, tunnels underground (kept below the sea floor so they never drain it)
and trees, thicker in forests. It is all derived from the seed, so the same
seed gives the same world on any machine.

```toml
world_type = "vanilla"    # or "amplified", "large_biomes", "terrain", "flat" for a bare flat grass plain, or "superflat" for the game's flat world with villages
seed = 0                  # 0 = pick one when the world is created
```

These apply only when a world is **created**. The folder remembers how it was
made in a small `titan.world` file; changing the settings later does not alter
an existing world (that would tear the terrain at the border of anything
already saved). A `world` folder from an older version, which has saved chunks
but no `titan.world`, stays flat. To start fresh, move the folder away. The
`/seed` command shows the seed.

Biomes come from temperature and humidity noise, so they form large regions:

| Biome | Ground |
|---|---|
| Plains, forest | grass over dirt; forests are thick with oak trees |
| Desert | sand over sandstone, with cacti |
| Snowy plains | snow-covered grass, spruce trees, frozen seas |
| Hills | bare stone from height 92, capped with snow above 132 |
| Beach, ocean, deep ocean | sand or gravel, under water |

The client colours grass, leaves and water for each biome itself.

Rock turns to deepslate below the surface of the world's lower half, and holds
veins of coal, iron, copper, gold, redstone, lapis and diamond at roughly the
depths they have in vanilla.

## Water and lava

Water and lava flow by the game's own rules. A source spreads sideways (water
7 blocks, lava 3), towards the nearest way down if there is one close by, falls
over edges and drops, and dries up when its source is removed. Two water
sources with a gap between them fill it with a third, so pools refill. Lava
turns to obsidian, cobblestone or stone where it meets water, and to basalt
over soul soil beside blue ice. Water takes 5 ticks to react to a change, lava
30, as in vanilla.

Slabs, stairs, fences and other blocks that can hold water do, and it flows out
of them. What is in the way of a flow and not solid (torches, plants, redstone)
is washed off and drops. Sponges soak water up, and soul sand and magma make
bubble columns.

Buckets work: right-click with an empty bucket to scoop up a source, or with a
full one to pour it where you are looking. `/setblock x y z water` and
`/fill` start flows too. Large floods are spread over several ticks, so they
don't hold the server up.

Generating a chunk takes about 2 ms. Recently made chunks are kept (up to a
few MB) and dropped when the last player leaves.

## Settings

In `titan.toml`:

```toml
world_dir = "world"       # directory for the saved world; empty = never save
autosave_seconds = 30     # seconds between saves; 0 = only when the server stops
```

The server saves at each autosave interval if anything changed, and once more
when it is asked to stop: Ctrl+C, SIGTERM (what `systemctl stop` and a plain
`kill` send), or closing the console window on Windows. If the process is
killed outright (`kill -9`, power loss), at most one autosave interval of
changes is lost.

## The folder

```text
world/
  dimensions/minecraft/overworld/   the overworld's land, where the game keeps it
    region/
      r.0.0.mca          region covering chunks 0..31 in x and z
      r.-1.0.mca         chunks -32..-1 in x, 0..31 in z
      r.0.0.mca.corrupt  a file Titan could not read, kept for inspection
    entities/, poi/      creatures and the like; places villagers know
    data/minecraft/world_border.dat, raids.dat, chunk_tickets.dat   the border, a raid under way, forced chunks
  dimensions/minecraft/the_nether/  the nether, the same way
  dimensions/minecraft/the_end/     the end, and data/minecraft/ender_dragon_fight.dat
  players/data/        one <uuid>.dat per player (game NBT format)
  players/stats/, players/advancements/   one <uuid>.json per player
  blockentities.json   sign text
  props.dat            item frames, paintings, armor stands and displays
  crystals.dat         end crystals, and the dragon in the end's own folder
  datapacks/           data packs, as folders or zips
  dimensions/<namespace>/<name>/   the worlds data packs add, a folder each
  titan.dimensions     the number each of those worlds has (keep it with the world)
  commands.dat         tags, storage and the like that the game has no file for
  biomes.dat           chunks whose biomes `/fillbiome` changed
  data/<namespace>/command_storage.dat   what `/data ... storage` keeps (the game's format)
  data/minecraft/scheduled_events.dat    what `/schedule` has waiting (the game's format)
  data/minecraft/stopwatches.dat         `/stopwatch` (the game's format)
  data/minecraft/random_sequences.dat    `/random`'s sequences (the game's format)
  data/minecraft/wandering_trader.dat    when a wandering trader may come (the game's format)
  data/minecraft/scoreboard.dat          objectives, scores and teams (the game's format)
  data/minecraft/game_rules.dat          the game rules, as the game keeps them (Titan reads gamerules.txt)
  data/minecraft/custom_boss_events.dat  `/bossbar` bars, as the game keeps them (Titan reads bossbars.txt)
  data/minecraft/world_clocks.dat        the time of day (the game's format)
  data/minecraft/weather.dat             the weather (the game's format)
  data/minecraft/maps/<number>.dat       one file a map, and last_id.dat (the game's format)
```

Worlds from before Minecraft 26.1 (and from older versions of Titan) kept the
overworld's land in `region/` at the top, the nether and the end in `DIM-1` and
`DIM1`, and players' files in `playerdata/`, `stats/` and `advancements/`. Titan
moves those folders to where they are now when it first opens such a world.
Nothing is written anew or deleted. If a world has land in both places, the one
at the top (the one Titan was using) stays in use and the other is kept beside
it as `region-other-1`. An older version of Titan does not look in the new
places, so keep a copy of the world if you may want to go back.

## Data packs

Put a pack's folder or zip in `datapacks` in the world folder and run `/reload`
(or restart). Titan reads its functions, tags, predicates, loot tables, recipes
(crafting and smelting) and advancements. `/datapack list`, `enable` and `disable` work as in the
game. Something in a pack Titan can't read is passed over and named in the log.

Some things are read only when the server starts, as in the game, so they need a
restart rather than `/reload`: enchantments, damage types, paintings and the
like, timelines and world clocks, what dispensers and tools do with a block,
sulfur cube types, block and animal sounds, and everything about the land.

* **The land.** Biomes, features, structures (with their templates and pools),
  noise, density functions and noise settings, and packs that write over the
  game's own overworld, nether or end. Put such a pack in before the world is
  first made. Chunks nobody has changed aren't saved by Titan but made again,
  so adding or removing the pack later changes the land everywhere except where
  something was built.
* **More worlds.** Each `dimension/<name>.json` with a `noise` or `flat`
  generator becomes a world of its own, saved in
  `dimensions/<namespace>/<name>`. Go there with
  `/execute in <namespace>:<name> run tp @s 0 100 0`.
* **Heights.** A world goes as deep and as high as its dimension type says, up to
  2016 blocks in all. Every world of the server then keeps room for the tallest
  one, so each chunk takes a little more memory.
* **Flat worlds** have the structures, features and lakes their settings ask for.

If something in a pack can't be used, the log names it when the server starts,
and the rest of the pack still works.

These packs were run and loaded cleanly, or with one or two small things left out
that the log names: Terralith, Tectonic, Incendium, Nullscape, Amplified Nether,
Geophilic, Trek, Structory, Towns and Towers, Tidal Towns, Dungeons and Taverns,
Decubed Dungeons and the Hopo structure packs.

Chunks are saved in the game's own Anvil format (`.mca`, NBT, data version
5136 for Minecraft 26.4), the same as vanilla and Paper. Block states are saved
by name and properties. The format is checked against the game's own region
reader. Worlds from older Titan versions (`r.X.Z.titan` in the world folder)
are read and converted when their region is next saved.

A world folder from the game or Paper loads as it is: point `world_dir` at it
(finished chunks only; blocks Titan does not know become air). Titan saves its
changed chunks back in the same format, with their blocks, their biomes and their
block entities: signs, chests, barrels, hoppers, dispensers, droppers, shulker
boxes, furnaces, spawners, banners, heads, decorated pots, campfires, jukeboxes and command blocks. Block entities saved by
the game or Paper are read back too. The game recalculates light and height
maps when it loads the chunks.

The creatures Titan keeps (those of villages and other structures, tamed
animals, every animal the game keeps however far players go: pigs, cows,
sheep, horses and the rest, but not untamed cats and ocelots, fish or squid,
and any creature given a name with a name tag) are written to the game's `entities` files as well as Titan's own
`creatures.txt`, with what kind they are, where, their health, how far a baby
has to grow, their owner, name and collar colour, and a villager's kind, job, level
and offers. A world with no
`creatures.txt` (one from the game or Paper) has its creatures read from the
`entities` files instead.

Item frames, paintings, armor stands, displays and interactions are kept in
`props.dat`, and written to the `entities` files as well. A world with no
`props.dat` has them read from the `entities` files.

The dragon and end crystals are kept the same way, in `crystals.dat` of the
dimension they are in, and written to the `entities` files too.

The nether and the end are kept in `dimensions/minecraft/` inside the world folder,
as the game keeps them. A world from an older Paper, which keeps them beside it
(`world_nether/DIM-1`, `world_the_end/DIM1`), has them read and saved there.
Titan also writes `level.dat` and `data/minecraft/world_gen_settings.dat` when they are missing, and reads the seed from a Paper world's file. Player files are in the game's format too. Items carry their data (enchantments, damage, names, lore, potions, dyes, banner patterns, trims, books, what is in a shulker box or bundle, and more) in the game's own `components`, so it survives Paper or the game saving the player (or a chest). The little Titan does not know is kept in a field of its own, which they drop.

A region file covers 32 by 32 chunks. Each save writes only the chunks that
changed, onto the end of their region's file, and then points the file's table at
them, so a crash leaves each chunk either as it was or as it is now. A file that has
grown to twice what its chunks need is written whole again, and a region that has
been edited back to the generated world is deleted.

## Safety

* **Safe writes.** Changed chunks are written after the end of their region file
  and flushed to disk before the file's table points at them, so a crash leaves
  each chunk either as it was or as it is now, never half of each. A new region
  file, or one written whole to tidy it, goes to a temporary file, is flushed and
  then renamed into place. Leftover temporary files are removed at startup.
* **Unreadable files.** A file that is truncated or is not a region file is renamed to `*.corrupt` and
  ignored: the server still starts, that area reverts to the generated world,
  and the bad file is never overwritten.
* **Failed saves are retried.** If the disk is full or unavailable the error is
  logged and the same changes are written at the next attempt.

## Backups

Stop the server and copy the folder. Restoring is the reverse. Copying while
the server runs is usually fine too, because files are replaced atomically, but
you may capture a state a few seconds old.

## File format

Documented at the top of `crates/titan-server/src/storage.rs`. Version 1 is
identified by the magic bytes `TITANRG1`.
