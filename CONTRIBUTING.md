# Contributing to Titan

Thanks for wanting to help. Bug reports are as welcome as code.

## Reporting a bug

Open an [issue](https://github.com/Xathr/Titan/issues/new/choose) and fill in the form. The three
things that matter most: the Titan version (`/version`), the Minecraft version you joined with, and
the exact steps. Titan aims to behave like the game's own server, so "the game does X, Titan does Y"
is ideal.

## Building

You need [Rust](https://rustup.rs) (stable). Then:

```bash
cargo quick
```

builds the server and the proxy into `target/quick` in a few seconds after small changes.
`cargo full` makes the optimized builds in `target/release`. Run the server from an empty folder;
it writes `titan.toml` and its world there.

## Before you send a change

```bash
cargo test --workspace
cargo clippy --workspace --all-targets
```

Both must come back clean. [docs/TESTING.md](docs/TESTING.md) has more, including `titan-bot`, a
fake player for trying things without a second account.

## What a change should look like

- **Rust only.** Data files are fine; scripts and other languages are not.
- **Behave like the game.** When in doubt, the game's own server is right. Don't guess at numbers:
  look them up.
- **Write it fresh.** Don't copy code from the game or from other server projects.
- **Keep it light.** Titan's point is low memory and CPU use. Think twice before keeping something
  in memory for every player or every chunk, or doing work every tick.
- **Test it.** A fix comes with a test that fails without it.
- **Say what changed** in [docs/CHANGELOG.md](docs/CHANGELOG.md): one line at the top of the newest
  section, written for someone who runs a server.
- **Don't run `cargo fmt`** over files you didn't otherwise change; it makes changes hard to read.

## Branches

Send pull requests to `dev`. `main` only changes when `dev` is merged into it for a release
([docs/BRANCHING.md](docs/BRANCHING.md)).

## Licence

Titan is GPL-3.0-only. By contributing you agree your work is released under the same licence.
