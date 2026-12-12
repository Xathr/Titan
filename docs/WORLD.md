# The world on disk

## What is saved

Titan's world is an endless flat world, generated on demand. Only the chunks
players have **edited** are written to disk; everything else is generated
again when needed. Player data (position, inventory) is not saved yet.

## Settings

In `titan.toml`:

```toml
world_dir = "world"       # directory for the saved world; empty = never save
autosave_seconds = 30     # seconds between saves; 0 = only when the server stops
```

The server saves at each autosave interval if anything changed, and once more
when it is asked to stop: Ctrl+C, SIGTERM (what `systemctl stop` and a plain
`kill` send), or closing the console window on Windows. If the process is
killed outright (`kill -9`, power loss), at most one autosave interval of
changes is lost.

## The folder

```text
world/
  r.0.0.titan          region covering chunks 0..31 in x and z
  r.-1.0.titan         chunks -32..-1 in x, 0..31 in z
  r.0.0.titan.corrupt  a file Titan could not read, kept for inspection
```

A region file covers 32 by 32 chunks. Each save rewrites only the regions that
changed, and a region that has been edited back to the generated world is
deleted.

## Safety

* **Atomic writes.** A region is written to a temporary file, flushed to disk
  and then renamed into place, so a crash leaves either the old file or the new
  one, never half of each. Leftover temporary files are removed at startup.
* **Checksums.** Every file ends with a checksum. A file that fails it, is
  truncated, or contains anything unexpected is renamed to `*.corrupt` and
  ignored: the server still starts, that area reverts to the generated world,
  and the bad file is never overwritten.
* **Failed saves are retried.** If the disk is full or unavailable the error is
  logged and the same changes are written at the next attempt.

## Backups

Stop the server and copy the folder. Restoring is the reverse. Copying while
the server runs is usually fine too, because files are replaced atomically, but
you may capture a state a few seconds old.

## File format

Documented at the top of `crates/titan-server/src/storage.rs`. Version 1 is
identified by the magic bytes `TITANRG1`.
