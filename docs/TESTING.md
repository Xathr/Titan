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

Options: `--host`, `--port`, `--name`, `--radius` (blocks) and `--chat`.
Join with a real client and you will see Walker in the tab list, walking
around the spawn.

To check how the server copes with a crowd, build the bot once and start
several copies of the executable (each needs its own unique `--name`):

```bash
cargo build --release -p titan-bot
```

```powershell
1..20 | ForEach-Object { Start-Process .\target\release\titan-bot.exe -ArgumentList "--name","Bot$_" -WindowStyle Hidden }
```

Stop them all with `Stop-Process -Name titan-bot`.

Raise `max_players` in `titan.toml` first, or the extra bots are refused.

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
