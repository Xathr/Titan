# Regenerating registry and tag data

A Minecraft client only enters the world after the server has described every
*synchronized registry* (dimension types, biomes, damage types, ...) and sent
all tags. Titan does not hard-code that data. It is generated from the
official server jar with Mojang's built-in data generator and stored in two
small files under `crates/titan-server/data/`:

* `registry_data.txt`: the entry names of each synchronized registry. An
  entry's position in its list is its numeric ID on the wire.
* `tags.txt`: every tag resolved to numeric entry IDs.
* `world_blocks.txt`: the number of block states, which states are air, and
  which block state each placeable item creates.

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

3. Convert its output:

   ```bash
   cargo run -p titan-datagen -- generated crates/titan-server/data
   ```

4. Refresh the block state IDs used by the flat world in
   `crates/titan-server/src/world.rs` from `generated/reports/blocks.json`
   (the default state of `air`, `bedrock`, `dirt` and `grass_block`).
5. Check `PLAYER_ENTITY_TYPE` in `crates/titan-protocol/src/packets/play.rs`
   against `minecraft:entity_type` / `minecraft:player` in
   `generated/reports/registries.json`.
6. Update `PROTOCOL_VERSION` and `GAME_VERSION` in
   `crates/titan-protocol/src/lib.rs`, check packet IDs against
   `generated/reports/packets.json`, and run `cargo test --workspace`.

The generated data is derived from Mojang's files and contains only names and
numeric IDs.
