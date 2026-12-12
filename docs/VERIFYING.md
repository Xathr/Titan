# Verifying packets against Mojang's own decoder

Unit tests written by us can share our misunderstandings of the protocol.
For packets that are easy to get subtly wrong, Titan can be checked against
the vanilla server's own decoding code instead.

`tools/verify/VerifyChunk.java` feeds a chunk packet captured from a running
Titan server into Mojang's `ClientboundLevelChunkWithLightPacket` codec and
fails if any byte is left over (the same check that produces the client error
"was larger than I expected, found N bytes extra"). It then reads every
section with the vanilla `LevelChunkSection` reader and checks the block layers
(bedrock, dirt, dirt, grass, air), which is the code path that rejects
malformed palettes.

## Steps

You need the vanilla `server.jar` (see [DATAGEN.md](DATAGEN.md)), a Java
runtime new enough for it, and a running Titan server.

1. Unpack the jar and its libraries:

   ```bash
   unzip server.jar 'META-INF/libraries/*' -d libs
   unzip server.jar 'META-INF/versions/*' -d versions
   unzip versions/META-INF/versions/*/server-*.jar -d classes
   ```

2. Capture a chunk from the running server:

   ```bash
   python3 tools/verify/capture_chunk.py 25565 chunk.bin
   ```

3. Compile and run the verifier:

   ```bash
   CP="classes:$(find libs -name '*.jar' | tr '\n' ':')"
   javac -cp "$CP" -d . tools/verify/VerifyChunk.java
   java -cp ".:$CP" VerifyChunk chunk.bin
   ```

   It should list the block layers, report that all 24 sections decoded with no
   bytes left over, and end with `OK`.

## Other packets

`tools/verify/VerifyPackets.java` does the same for the join packet, player
list updates and removals, system chat, the clock, the command tree, and the
entity packets (spawn, removal, movement, rotation and position sync). Unlike the chunk check
it needs real registries (the packets refer to dimensions, clocks and so on),
so it loads the vanilla data from the data generator output described in
[DATAGEN.md](DATAGEN.md):

```bash
python3 tools/verify/capture_packets.py 25565 captured
javac -cp "$CP" -d . tools/verify/VerifyPackets.java
java -cp ".:$CP" VerifyPackets captured generated
```

`generated` is the directory passed to `--output` when running the generator.
Each packet prints as decoded by Mojang's own code, which makes mistakes easy
to spot (for example the clock should read `minecraft:overworld`).

## Packets the client sends

For packets that only the client sends, run the encoder instead:

```bash
javac -cp "$CP" -d . tools/verify/Fixtures.java
java -cp ".:$CP" Fixtures
```

It prints the bytes the vanilla client would send for a chat message and a
command. The unit tests in `titan-protocol` contain such bytes as fixtures.

## Building

`tools/verify/capture_building.py` places and breaks blocks in a running Titan
through the real protocol and saves the edited chunk, one block update and one
acknowledgement. `tools/verify/VerifyEdits.java` decodes them with the vanilla
section reader and checks that every edit is where it should be, that the
heightmaps match the blocks, and that sky light is bright exactly where nothing
is above.

```bash
python3 tools/verify/capture_building.py 25565 captured-edits
javac -cp "$CP" -d . tools/verify/VerifyEdits.java
java -cp ".:$CP" VerifyEdits captured-edits
```

Add `stress` after the output directory to place 320 different blocks in one
section, which is more than a palette can hold and exercises the raw encoding.
