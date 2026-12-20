# Performance

Titan aims for low memory, CPU and disk use. These are measurements from a
release build, taken with `titan-bot` against a local server on a small Linux
machine, with the default view distance of 8 (289 chunks, about 2 MB, sent to
each player on joining). Numbers on your machine will differ a little; the
shape should not.

| Scenario | Memory | CPU |
|---|---|---|
| Idle, nobody online | 4.9 MB | none (the tick loop sleeps) |
| 50 players join and stand still | 5.6 MB | about 1 ms of CPU per join |
| 100 players join and stand still | 7.1 MB | all joined in 160 ms |
| 40 players walking in circles, seeing each other | 5.5 MB | about 5% of one core |
| Binary size | 1.9 MB | |

## What was done about it

Measured against the first version of each:

| | Before | After |
|---|---|---|
| Memory with 50 players online | 11.7 MB | 5.6 MB |
| Memory per joined player | about 134 KB | about 14 KB |
| Blocks of 100 built-up chunks in memory | 819 KB | 212 KB |

* **Nothing shared is copied per player.** Chunks that nobody edited are the
  same bytes for everyone, and so are the registry and tag data every client
  receives. They are written to each socket straight from where they are
  stored, as a header plus the shared body in one gather-write. Previously each
  join built a 112 KB buffer for chunks and another 100 KB for registry data;
  with many players joining at once the allocator kept all of it.
* **Edited blocks are stored as palettes.** A section (16x16x16 blocks) with a
  handful of different block types takes 512 bytes to 2 KB instead of 8 KB:
  a palette of the states in use plus a few bits per block. A section of one
  block type takes two bytes. The in-memory form is the same bit layout as the
  save file, so saving and loading do not convert anything.
* **Cached encodings are dropped when nobody is online.** An edited chunk's
  network encoding (about 7 KB) is kept while players need it and freed when
  the last one leaves.
* **A smaller thread pool by default.** Two worker threads (`worker_threads`
  overrides it) are plenty for a small server and use less memory and fewer
  wake-ups than four.
* **Nothing runs when nobody is online.** The tick loop, and with it the clock,
  sleeps; there are no timers, polling or background scans.
* **Updates are batched.** A player's queued updates (movement, chat, block
  changes) go out in one write rather than one per packet, which is what makes
  many walking players cheap.

## Disk

Only chunks that players have changed are saved. Each is stored as packed
palettes (the same form as in memory), typically 1 to 2 KB per edited chunk for
ordinary building, and a chunk edited back to its original state is not stored.
Writes are limited to the regions that changed.

## Known costs

* A joining player is sent about 2 MB of chunk data (view distance 8). It is
  cheap for the server, but it is bandwidth; lowering `view_distance` reduces
  it quickly (distance 4 is about a quarter).
* Saved chunks are read a region at a time when someone comes near and let go
  of when nobody is, so only what is built near players takes memory (about
  2 KB per edited chunk of ordinary building). 6,400 saved chunks took 80 MB
  when all were read at startup; the server now starts in 15 MB either way.

## Measuring it yourself

```bash
cargo build --release -p titan-server -p titan-bot
target/release/titan                       # in one terminal
target/release/titan-bot --count 50 --idle --seconds 20   # in another
```

Raise `max_players` in `titan.toml` for more than 20 bots. See
[TESTING.md](TESTING.md). `cargo test --release -p titan-server memory --
--ignored --nocapture` prints the memory used by a built-up world.


## Generated terrain (0.79)

One player joining a new world made with the game's generator (289 chunks, view distance 8, 4 cores):

| | |
|---|---|
| Nobody online | about 17 MB |
| Peak while the chunks are made | about 66 MB (107 MB before 0.79) |
| Afterwards, player still online | about 27 MB |
| CPU to make the 289 chunks | about 23 s of processor time across 3 threads |
| One idle player | about 0.3% of one core |

Of what is held while generating, about 7 MB is the generator's own caches, about 11 MB the chunks ready to send, and the rest is working memory of the generator threads.

## December 2026 pass

Measured the same way (vanilla world, seed 42, view distance 8, one player
joining a world nobody has visited), before and after:

| | Before | After |
|---|---|---|
| CPU to make the 289 chunks around a new player | about 25 s | about 18 s |
| Memory with that player online, settled | about 30 MB | about 25 MB |
| Memory after everyone has left | about 33 MB | about 25 MB |
| Nobody online | about 18 MB | about 17 MB |

What changed:

* **Biomes per column.** Five of a biome's six climate values do not change
  with height, and the sixth is a slope added to one that does not. A chunk's
  16 columns are now worked out once each instead of 1,536 cells one by one
  (10.7 ms a chunk down to 0.7 ms), with identical results.
* **Biomes per block.** A block takes the biome of one of the eight cells
  around it. Where all eight are the same, which is most of the world, there is
  nothing to choose, so the choice is no longer computed.
* **Only to those who can see it.** Block changes and creatures' movements and
  sounds go only to players near enough to have that chunk, not to everyone.
* Memory is handed back to the system after the caches are emptied, not before.

Most of what is left of the chunk cost is the terrain noise itself.

## December 2026, second pass

Measured with `perf` and `titan-bot` on a 4-core Linux machine: vanilla world,
seed 42, view distance 8. "Rejoin" is 20 players joining and walking where the
land was already made, after the server had been empty.

| | Before | After |
|---|---|---|
| Nobody online | 44 MB | 19 MB |
| After everyone has left | 61 MB | 25 MB |
| One player making a new area (289 chunks) | 24.5 s CPU, peak 108 MB | 22 s CPU, peak 93 MB |
| Rejoin, 20 players | 40.6 s CPU, 122 MB | 6.7 s CPU, 55 MB |
| Highest memory over the whole run | 143 MB | 93 MB |
| 21 players walking, steady | about 2% of one core | the same |

What changed:

* **Generated chunks are kept on disk** (`generated.bin` in each dimension's
  folder, about 6.5 KB a chunk, up to `generated_cache_mb`). Before, a chunk
  nobody had edited was made again with the full generator whenever it had
  dropped out of memory: every time someone joined an empty server, or came
  back to a place. Reading one back costs a fraction of a millisecond. Biomes
  are kept with the blocks, so sending a chunk again never needs the generator.
  The file names the generator it came from (a fingerprint of its code and
  data), so a newer Titan never mixes in chunks from an older one.
* **The generators are built when first needed, and let go of when the server
  is empty.** The nether's and the end's were built at startup even if nobody
  went there, and each takes several megabytes.
* **Spawners are only looked for in chunks that have one.** Showing the
  creature in a spawner meant working out the chunk's structures and features
  again for every chunk sent.
* **The generator's data is moved, not copied**, when it is read.
* **The allocator keeps two arenas and keeps large buffers**, so the
  generator's threads do not each hold their own freed memory, and a chunk's
  working buffers are not handed back to the system and faulted in again
  every time. Memory goes back to the system after startup and when the
  server goes quiet.

## December 2026, third pass: 20 real players

The test bot used packet numbers from an older version of the game, so it
never took part in the world (it was thrown out after 30 seconds and never
walked); the earlier "20 walking players" figures were really idle
connections. With the bot fixed (it now takes the numbers from the protocol
crate), on the vanilla generator, seed 42, view distance 8:

| | |
|---|---|
| Idle, existing world | 12 MB, ready in 0.006 s |
| Idle after startup, new world | 20 MB, ready in 0.6 s |
| 20 players arriving on new land | most of the CPU is the terrain generator, as expected |
| 20 players walking, steady (100 creatures about) | about 4% of one core, 76 MB |
| After everyone leaves | 28 MB |

What changed:

* **An existing world does not build the generator at startup.** Its spawn
  point is read back from `level.dat`; the generator is built when a chunk
  first has to be made.
* **Creatures look at blocks through a table worked out once per block
  state**, and chunks are found with a quicker hash (finding a path was most
  of the CPU before; now it is not in the profile).
* **A new chunk's structures are worked out away from the tick.** Peopling
  new chunks with their structures' creatures and spawners worked out each
  chunk's features in the middle of a tick, stalling the world for half a
  second at a time while players explored; now that is done in the background
  and the creatures put there when it is ready. The longest tick seen with 20
  players arriving on new land fell from 600 ms to 73 ms.
* **The chunks round each player stay in memory** (400 rather than 96), so
  creatures move and spawn in all of them.

## Late December 2026: creatures and light

Vanilla world, seed 42, view distance 8, one bot joining a new world, before
and after, on the same machine:

| | Before | After |
|---|---|---|
| One idle player, steady | 51 ms of CPU a second | 30 ms a second |
| One player sprinting about for 20 s | 43 s of CPU | 34 to 39 s |
| Titan Proxy, a player walking through it for 40 s | 240 ms of CPU | 170 ms |
| Titan Proxy memory | 6.4 MB | 6.4 MB |

On a flat world, after: about 14 MB with nobody online, 32 MB with 100
players joined, and 27 MB and about 10% of one core with 40 players walking
about among the creatures. The binary is about 22 MB, most of it the game's
data built in, and the proxy about 5 MB.

What changed:

* **Light is kept across block changes that cannot alter it.** Every change
  threw away the light kept for creatures in that chunk and its four
  neighbours, so settling water and growing plants had it worked out about
  800 times in a minute and a half round one idle player. Now only changes
  to how blocks let light through or give it off do.
* **Creatures read the blocks round them in one go**, and only the cells that
  could be in their way, instead of one block at a time a block further out
  on every side. Their movement takes about 40% less time.
* **The proxy no longer wakes twenty times a second** for plugin timers when
  no plugin uses them.
