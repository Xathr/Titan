# What is left of the terrain

Titan generates the world the way Minecraft 26.4 does, checked block for block
against the game's own code (see `docs/VERIFYING.md`). The checks cover the
terrain shape, caves, canyons, aquifers, the surface and every feature listed
as done below, over about 4,700 chunks of real terrain on 5 seeds, including
every biome.

## Done and checked against the game

Ores, clay and other disks, springs, lava lakes, forest rocks, ice spikes,
icebergs, blue ice, amethyst geodes, monster rooms (chests and spawners are
placed empty), dripstone, icicles and sulfur spikes (single, clusters and the
large columns), cave vines, glow lichen, vines, bamboo, kelp, seagrass, sea
pickles, underwater magma, snow layers, ice crystals, spore blossoms, mushrooms,
sugar cane, cacti, lily pads, melons, flowers and grass, snow and ice on the
top layer, and the trees: oak, birch, spruce, pine, acacia, jungle, dark oak,
mega spruce and pine, cherry (with pink petals), mangrove (roots, moss, vines and propagules), pale oak (the pale garden's
moss patches, moss carpets that climb, hanging moss and creaking hearts),
azalea (rooted, from lush caves), poplar (red, orange and yellow, with leaf
litter, side branches and shelf mushrooms; fallen poplars too), plus fallen trees and huge
mushrooms.

Lush caves are complete: moss on floors and ceilings with what grows on it
(azaleas, moss carpets, grass, cave vines), clay pools with small and big
dripleaves, and rooted azalea trees with their rooted dirt and hanging roots.

## Not done yet (in the order that matters most)

Every feature the overworld's biomes list is now made. What is left is
structures.

**Structures.** The groundwork is done (placement grid, biome check, pieces
laid out and placed across chunks) and swamp huts, desert pyramids and
jungle temples are made. Still to do, roughly easiest first:

1. The last single-piece building written in code: buried treasure.
2. Buildings made of templates: igloo, shipwreck, ocean ruin, ruined portal.
3. Many-piece buildings written in code: mineshaft, stronghold (placed in
   rings), ocean monument, woodland mansion.
4. Buildings assembled from template pools (the jigsaw): villages, pillager
   outposts, ancient cities, trail ruins, trial chambers. This needs, in
   order: the pools and all their templates in the data (about 480
   templates for villages, kept compressed and read only when needed, with
   each template's jigsaw connectors); the assembler that picks and fits
   pieces (`JigsawPlacement`, which can be checked piece by piece against
   the game before any block is placed); placing pieces with their
   processors (mossing, paths that follow the ground, crops) and the
   features some pieces are (hay piles, lamps, trees); and the reshaping of
   the land under a village (the "beard" in the terrain's density).
5. What lives in them: chest loot, spawners, and the creatures that come
   with a structure (the hut's witch and cat).

Smaller known differences:

- The suspicious sand under a desert well is placed, but without its loot
  (block data from templates is not carried over yet).

- Cherry trees follow the game's data file, where the chance of a missing
  corner leaf is 0.25. (The game's code says 0.5, but the game loads the
  file.) The checking program is set to the file's value.
- Two chunks in the 4,707 differ before any feature runs: 18 packed ice
  blocks that the game makes snow blocks (seed -99, chunk 71 -51) and one
  cave block at a chunk edge (seed 4242, chunk -135 257). Listed in
  `ore_features_match_the_game` as known.
- Chests and spawners in monster rooms are empty and have no mob yet (the
  server does not store block entities).
- Water lakes are not made (the game's biomes here have none).

## How to check a feature

1. Port it from the decompiled game code (see the notes in `docs/VERIFYING.md`).
2. Regenerate the expected chunks from the game's own code with the oracle
   programs and `allow.txt`, then run
   `cargo test --release -p titan-worldgen ore_features`.
3. When a chunk differs, run the same feature alone in both and compare the
   block writes in order; the first difference shows where it goes wrong.
