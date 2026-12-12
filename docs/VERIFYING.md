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
