# Regenerating registry and tag data

A Minecraft client only enters the world after the server has described every
*synchronized registry* (dimension types, biomes, damage types, ...) and sent
all tags. Titan does not hard-code that data. It is generated from the
official server jar with Mojang's built-in data generator and stored in two
small files under `crates/titan-server/data/`:

* `registry_data.txt`: the entry names of each synchronized registry. An
  entry's position in its list is its numeric ID on the wire.
* `tags.txt`: every tag resolved to numeric entry IDs.
* `nested_tags.txt`: which tags have other tags in them, so that a data pack adding
  to one changes the others too.
* `world_blocks.txt`: the number of block states, which states are air, which
  block state each placeable item creates, and how each block state affects
  light (how much it dims light passing through, and how much it gives off).

Only entry *names* are sent to clients, which already ship the data for the
`minecraft:core` pack (see "Known packs" in the protocol docs). Supporting a
new Minecraft version is therefore a data refresh.

## Steps

You need the Java version the server jar requires (Java 25 for Minecraft
26.x) and a Rust toolchain.

1. Download `server.jar` for the target version from Mojang's launcher
   manifest or minecraft.net.
2. Run the generator:

   ```bash
   java -DbundlerMainClass=net.minecraft.data.Main -jar server.jar \
        --reports --server --output generated
   ```

3. Add `light.txt` to the generator's output directory. The reports do not
   describe light, so it comes from the server's block states themselves: two
   lines, `dampen HEX` and `emit HEX`, each with one hex digit per block state
   (digit N is state N), taken from `getLightDampening()` and
   `getLightEmission()` of every state in `Block.BLOCK_STATE_REGISTRY`.
   `titan-datagen` checks the file's shape. The small program that writes it
   is not part of this Rust-only repository.

4. Add `biome_params.txt` to the generator's output directory: the table the
   game uses to pick a biome from the climate. It is built in code, not in the
   data files, so it is dumped from the server's overworld biome parameter
   list: one line per entry, `biome` followed by the minimum and maximum of
   temperature, humidity, continentalness, erosion, depth and weirdness, and
   the offset, all as the game's own integers (the values times 10,000). As
   with `light.txt`, the small program that writes it is not part of this
   repository.

   For the world generation data, also copy the folders `spring`,
   `desert_well`, `fossil`, `village`, `pillager_outpost`,
   `abandoned_camp`, `igloo`, `shipwreck`, `underwater_ruin` and `ruined_portal` from `data/minecraft/structure` inside the
   server jar into a `structure` folder in the generator's output directory.
   They are the structure templates a few features are built from.

5. Convert its output:

   ```bash
   cargo run -p titan-datagen -- generated crates/titan-server/data crates/titan-worldgen/data
   ```

   The third argument is optional; it also writes the world generation data
   (`worldgen.json`, `templates.bin` and a copy of `biome_params.txt`).

6. Refresh the block state IDs used by the flat world in
   `crates/titan-server/src/world.rs` from `generated/reports/blocks.json`
   (the default state of `air`, `bedrock`, `dirt` and `grass_block`).
7. Check `PLAYER_ENTITY_TYPE` in `crates/titan-protocol/src/packets/play.rs`
   against `minecraft:entity_type` / `minecraft:player` in
   `generated/reports/registries.json`.
8. Update `PROTOCOL_VERSION` and `GAME_VERSION` in
   `crates/titan-protocol/src/lib.rs`, check packet IDs against
   `generated/reports/packets.json`, and run `cargo test --workspace`.

The generated data is derived from Mojang's files and contains only names and
numeric IDs.


## hardness.txt

`mining.txt` needs each block's hardness and whether it needs the right tool. The game's data generator does not write these, so a small Java program reads them from the game (`BlockStateBase.destroySpeed` by reflection and `requiresCorrectToolForDrops()` for every block's default state) and writes `hardness.txt` (`name hardness 0|1` per line) into the generator output folder, next to `light.txt`, before `titan-datagen` runs.
