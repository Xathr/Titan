# What is left of the terrain

Titan generates the world the way Minecraft 26.4 does, checked block for block
against the game's own code (see `docs/VERIFYING.md`). The checks cover the
terrain shape, caves, canyons, aquifers, the surface and every feature listed
as done below, over about 4,700 chunks of real terrain on 5 seeds, including
every biome.

## Done and checked against the game

Ores, clay and other disks, springs, lava lakes, forest rocks, ice spikes,
icebergs, blue ice, amethyst geodes, monster rooms (with their chests' loot and what the
spawner makes), dripstone, icicles and sulfur spikes (single, clusters and the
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

## Structures

Every structure the game has is made: in the overworld swamp huts, desert
pyramids, jungle temples, igloos, shipwrecks, ocean ruins, ruined portals,
buried treasure, mineshafts (with their chest minecarts), strongholds, ocean
monuments, woodland mansions, and everything built from template pools
(villages, pillager outposts, trail ruins, trial chambers, ancient cities); in
the nether fortresses, bastions, nether fossils and ruined portals; in the end,
end cities. What lives in them is there too: chest loot, spawners, village
creatures, the monsters of structures, and villager trades.

Every feature listed by the biomes of all three dimensions is made; a test for
each dimension (`*_features_are_all_known`) fails if one is not.

## Known differences

- The sculk that creeps over an ancient city can differ from the game's where
  it crosses a chunk border.
- Two chunks in the 4,707 differ before any feature runs: 18 packed ice
  blocks that the game makes snow blocks (seed -99, chunk 71 -51) and one
  cave block at a chunk edge (seed 4242, chunk -135 257). Listed in
  `ore_features_match_the_game` as known.
- Cherry trees follow the game's data file, where the chance of a missing
  corner leaf is 0.25. (The game's code says 0.5, but the game loads the
  file.) The checking program is set to the file's value.
- Water lakes are not made (the game's biomes have none any more).

## World types

The usual world, amplified and large biomes are all made, each checked against
the game (`ore_features_match_the_game`, `amplified_worlds_match_the_game`,
`large_biome_worlds_match_the_game`).

## How to check a feature

1. Port it from the decompiled game code (see the notes in `docs/VERIFYING.md`).
2. Regenerate the expected chunks from the game's own code with the oracle
   programs and `allow.txt`, then run
   `cargo test --release -p titan-worldgen ore_features`.
3. When a chunk differs, run the same feature alone in both and compare the
   block writes in order; the first difference shows where it goes wrong.
