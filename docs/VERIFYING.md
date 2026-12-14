# Verifying the protocol

The wire format is easy to get subtly wrong, and tests written by Titan's own
authors can share their misunderstandings. So packets are checked against
Mojang's code, not just against our reading of the protocol.

## What is in the repository

* **Vanilla fixtures in the Rust tests.** The packets a client sends (chat,
  commands, digging, placing blocks, item stacks) are tested against bytes
  produced by the vanilla encoders. See `crates/titan-protocol/src/packets/play.rs`.
* **Layout tests for what the server sends.** Each clientbound packet has a
  test pinning its exact bytes and packet ID, written after the layout was
  confirmed against the vanilla decoder.
* **End-to-end tests** in `titan-server` that connect real sockets and walk
  through login, configuration, joining, chat, movement and building.
* **`titan-bot`**, a Rust fake player, for exercising a live server (see
  [TESTING.md](TESTING.md)).

## What was done during development

Each new packet was also decoded with Mojang's own decoder classes, taken from
the server jar (see [DATAGEN.md](DATAGEN.md) for getting it). Bytes captured
from a running Titan were fed to the vanilla `STREAM_CODEC` of the packet, with
the vanilla registries loaded; the decode had to consume every byte and print
the expected values. Chunks were additionally read with the vanilla
`LevelChunkSection` reader and checked block by block, against the heightmaps
and against the light data.

That harness was a few small Java and Python programs. They are no longer part
of the repository, which is Rust only, but they are preserved in its history,
as of commit `84cb302`:

```bash
git ls-tree -r --name-only 84cb302 tools/
git show 84cb302:tools/verify/VerifyPackets.java
```

When adding a packet, the same approach applies: capture the bytes the server
sends, decode them with the vanilla codec, and then pin the layout in a Rust
test so it stays right.

The last resort is always a real client: join, and compare what you see with
what you expect. A malformed packet produces a crash report that names the
failing codec, which usually points straight at the mistake.

## Checking packets with the game's own decoder

`cargo test --release -p titan-server -- --ignored write_packet_samples` writes one
sample of every packet added since 0.47 (items on the ground, containers,
health and death, animals, equipment, signs) to `/tmp/mca/packets.txt`, as hex.
A small program using the game's own `GameProtocols.CLIENTBOUND_TEMPLATE`
codec reads each line and reports the packet type and how many bytes were left
over. All of them decode with nothing left over. Not covered: `Respawn` (its
registry lookup needs a loaded data pack; it is the same layout as the world
information in the login packet) and the contents of item stacks (the samples
use empty stacks, for the same reason). Region and level files are checked the
same way with the game's `RegionFile` and level readers.
