# Testing a running server

## Automated tests

```bash
cargo test --workspace
cargo clippy --workspace --all-targets
```

The server tests start real servers on random ports and connect over TCP.

## A second player with only one client: `titan-bot`

`titan-bot` is a fake player. It joins a server, walks in a circle and can say
one line of chat. Start the server, then in another terminal:

```bash
cargo run --release -p titan-bot -- --name Walker --chat "hello"
```

Options: `--host`, `--port`, `--name`, `--radius` (blocks), `--chat`,
`--count N` (many bots from one process, named `Name1` to `NameN`), `--idle`
(stand still instead of walking) and `--seconds N` (leave after a while).
Join with a real client and you will see Walker in the tab list, walking
around the spawn.

To see how the server copes with a crowd, use `--count`. The server needs
`max_players` raised in `titan.toml` first, or the extra bots are refused:

```bash
cargo build --release -p titan-bot
target/release/titan-bot --count 50 --idle --seconds 20
```

```powershell
.\target\release\titan-bot.exe --count 50 --idle --seconds 20
```

It prints how long it took for everyone to join. Watch the server process
(Task Manager on Windows, `top` or `ps` on Linux) for its memory and CPU use.
To see poses and animations, which you cannot see on yourself, start a bot
that does them:

```bash
target/release/titan-bot --name Actor --sneak --swing --skin 7F
```

`--sneak` and `--sprint` hold those keys, `--swing` swings an arm once a
second, `--skin` sets the skin layers shown (hex, `7F` is all of them, `00`
none) and `--left` makes the bot left-handed.

Without `--idle` the bots walk in circles and see each other, which is the
heavier case. [PERFORMANCE.md](PERFORMANCE.md) lists what to expect.

## Checking the lighting

Minecraft has no cast shadows. Light only gets dimmer where sunlight is
blocked, so a thin tower looks evenly lit and the effect shows under big roofs
and in enclosed rooms.

To check it, build a roof about 12 by 12 blocks and stand under its middle,
then compare two readings:

* `/light` in chat: the sky and block light the **server** computed at your
  feet.
* The **Client Light** line on the F3 screen: what your client is using.

They should agree. Under such a roof expect the sky light to be about 9 in the
middle and 14 near an open edge. Under a glass roof it stays at 15, and next
to a torch or glowstone the block light rises toward 14 or 15.

## Checking packets against Mojang's code

See [VERIFYING.md](VERIFYING.md).

Note: the bot joins without an account, so set `online_mode = false` in `titan.toml` before testing with it.
