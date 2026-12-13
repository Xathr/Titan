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
mega spruce and pine, plus fallen trees and huge mushrooms.

## Not done yet (in the order that matters most)

Things you can see on the surface:

1. **Cherry trees** (cherry grove). The code is written and draws the same
   random numbers as the game, but a few leaves differ (one corner leaf of a
   row). Turned off in `feature/tree.rs` (`cherry_trunk_placer`).
2. **Mangrove trees and their roots** (mangrove swamp): upwards-branching
   trunk, random-spread foliage, mangrove roots, attached leaves, propagules.
3. **Pale oak trees and the pale garden** (pale moss, pale moss carpets,
   closed eyeblossoms are done, creaking hearts are not).
4. **Poplar trees and leaf litter piles** (the new dappled forest): poplar
   trunk and foliage placers, leaf litter on the ground, shelf mushrooms.
5. **Warm ocean reefs**: coral trees, claws and mushrooms.
6. **Azalea trees** (lush caves): bending trunk, root system, hanging roots.
7. **Desert wells and fossils**: both need the game's structure templates
   (`.nbt` files), which are not read yet.

Things below the surface:

8. **Lush caves**: moss patches, moss carpets, clay pools, dripleaves, azalea
   rooted trees.
9. **Deep dark**: sculk patches, sculk veins, catalysts, shriekers.
10. **26.4 ice caves**: crevasses (`crevasse`), plus sulfur pools and rooted
    sulfur springs.

Not started: **structures** (villages, strongholds, mineshafts, temples,
ocean monuments, ancient cities, trail ruins, igloos, shipwrecks, ruined
portals and the rest). They need the structure template files, the jigsaw
assembler and structure starts/references across chunks.

Smaller known differences:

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
