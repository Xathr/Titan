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
* Everything saved is loaded into memory at startup, so memory grows with the
  amount built (about 2 KB per edited chunk of ordinary building).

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
