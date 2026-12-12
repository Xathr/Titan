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

## Checking packets against Mojang's code

See [VERIFYING.md](VERIFYING.md).
