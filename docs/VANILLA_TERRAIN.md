# Making terrain exactly like Minecraft's

The goal is that a Titan world made from a seed has the same land, seas,
mountains, rivers, caves and (eventually) trees and ores as Minecraft makes
from the same seed. Titan's own simpler generator (`world_type = "terrain"`) is
kept until this one is at least as good.

## How it is kept honest

Every piece is checked against the game, not against Titan's own reading of it:

1. The game's world generation data (noise settings, density functions, biome
   tables, surface rules) comes from its data generator, as the other data
   does. See [DATAGEN.md](DATAGEN.md).
2. The algorithms are read from the game's own code (decompiled for reading
   only; none of that code is part of Titan) and rewritten in Rust.
3. A small program run against the real game prints what it generates for a
   given seed: random numbers, noise values, density values, biomes, and in
   the end whole chunks. Those numbers become test fixtures in
   `crates/titan-worldgen`, and Titan has to match them exactly, down to the
   last bit of a 32-bit float where the game uses one.

Minecraft 26.4 reworked world generation (new noise classes, 32-bit floats,
"material rules"), so nothing is ported from memory of older versions.

## Where it stands

| Stage | What | State |
|---|---|---|
| 0 | Random numbers (Xoroshiro, seeding by name and position), Perlin noise, layered "normal" noise | **done, matches the game exactly** |
| 1a | The six climate functions (continents, erosion, ridges, temperature, vegetation, depth) from the game's data, and picking the biome from them | **done, matches the game exactly** (all 144 values and 24 biome choices, over three seeds, including far-away places) |
| 1b | The terrain shape: the final density of a whole chunk (all the density functions, the old blended terrain noise, and cell interpolation) | **done, matches the game exactly** (every one of the 98,304 values of 8 chunks over 2 seeds) |
| 1c | Turning density into blocks: stone, air, sea level water, and the game's underground water and lava pockets (aquifers) | **done, matches the game exactly** (every block of 12 chunks over 2 seeds) |
| 2a | The biome of a single block, smoothed between 4-block cells (what surface rules ask) | **done, matches the game exactly** |
| 2b | Surface layers per biome (the game's material rules: grass, sand, gravel, snow, terracotta, bedrock, deepslate), ore veins, badlands pillars and frozen-sea icebergs | **done, matches the game exactly** (every block of 84 chunks over 5 seeds) |
| 2c | Using it in the server (`world_type = "vanilla"`, now the default for new worlds), with the game's biome data in the chunks | **done** (every chunk packet around a new player was read back with the game's own reader) |
| 3 | Caves and canyons (carvers): ordinary caves, deep caves, canyons, the water and lava that fill them, grass and dirt reopened by them | **done, matches the game exactly** (every block of 72 chunks over 3 seeds, with the game's own carving code run on the same chunks) |
| 4a | Features: the game's order of features, where each goes, and ore veins | **done, matches the game exactly** (every block of 33 areas of 9 chunks over 3 seeds) |
| 4b | Features: grass, flowers, bushes and other plants that are one block (or two tall) | **done, matches the game exactly** (same areas, chosen to cover plains, forests, flower fields, meadows, deserts, badlands, jungle, savanna, taiga, swamp) |
| 4c | Features: trees (oak, big oak, birch, spruce, pine, acacia, jungle, dark oak and fallen logs so far, plus huge mushrooms and leaf litter), water lilies, lakes, springs, snow and ice | **partly done**: birch and taiga trees match the game exactly; the other tree kinds are next |
| 5 | Structures (villages, strongholds and so on) | not planned |

A note on ties: where two biomes are equally near a measured climate, the
game picks the one it found last time, or else the first its search tree
meets. Titan uses the same tree and the same habit, which is what makes these
chunks match; but it means the result for a tied place depends on what was
looked up just before, in the game as in Titan.

The crate is `crates/titan-worldgen`. It does not depend on the rest of the
server, so it can be tested on its own.

## Trees: what the game does and what is left

Trees are the biggest piece of stage 4c. Counting what the overworld biomes
use (the game's own data), the work is:

- **The tree feature itself**: pick the height, check there is room, place the
  trunk and the leaves, give every leaf its distance to the nearest log, then
  run the decorators. 25 different tree definitions are in use.
- **Trunk placers**: straight (oak, birch, spruce, pine), fancy (big oak),
  forking (acacia), dark oak, giant and mega jungle, bending, upwards
  branching and cherry.
- **Foliage placers**: blob, spruce, pine, fancy, acacia, dark oak, mega
  pine, random spread, bush, jungle and cherry.
- **Decorators**: beehives (they take random numbers even when no hive
  appears, so they must be ported for later trees to come out right),
  vines, ground replacement and leaf litter.
- **Wrappers**: the weighted choice between tree kinds in each biome's tree
  feature (`random_selector`), the weighted counts (`weighted_list`), the water
  depth filter, saplings as a "would survive" test, and fallen trees (logs
  lying down, with their own mushroom and vine decorators).

The first slice to build is the straight trunk with blob, spruce and pine
foliage, the beehive decorator, the selectors and fallen trees, which gives
the plains, birch, taiga, forest and flower forest trees. Each piece is
checked against the game the same way grass and ores were: the game's own
code places the trees in a test world and every block must match.
