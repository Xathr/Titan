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
azalea (rooted, from lush caves), plus fallen trees and huge
mushrooms.

Lush caves are complete: moss on floors and ceilings with what grows on it
(azaleas, moss carpets, grass, cave vines), clay pools with small and big
dripleaves, and rooted azalea trees with their rooted dirt and hanging roots.

## Not done yet (in the order that matters most)

Things you can see on the surface:

1. **Poplar trees and leaf litter piles** (the new dappled forest): poplar
   trunk and foliage placers, leaf litter on the ground, shelf mushrooms.
2. **Warm ocean reefs**: coral trees, claws and mushrooms.
3. **Desert wells and fossils**: both need the game's structure templates
   (`.nbt` files), which are not read yet.

Things below the surface:

4. **Deep dark**: sculk patches, sculk veins, catalysts, shriekers.
5. **26.4 ice caves**: crevasses (`crevasse`), plus sulfur pools and rooted
    sulfur springs.

Not started: **structures** (villages, strongholds, mineshafts, temples,
ocean monuments, ancient cities, trail ruins, igloos, shipwrecks, ruined
portals and the rest). They need the structure template files, the jigsaw
assembler and structure starts/references across chunks.

Smaller known differences:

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
