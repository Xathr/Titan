# Titan Proxy

Titan Proxy puts one address in front of several Minecraft servers. Players
connect to the proxy; it checks their account once, puts them on a server,
and can move them to another without disconnecting them. It is a separate
program (`titan-proxy`) and the servers behind it do not have to be Titan:
Paper, Folia, Purpur, Spigot and others work too.

It takes Minecraft 1.20.2 up to 26.4.1. Packets are passed through as they
are, so a player's version must be one the server they are sent to accepts
(a Titan server takes all of them; on Paper, ViaVersion does that job).

## Starting it

```bash
cargo build --release -p titan-proxy
```

The program is `target/release/titan-proxy` (`titan-proxy.exe` on Windows).
Run it in a folder of its own. The first start writes two files there:

- `titan-proxy.toml`: the settings, each with a note saying what it does.
- `forwarding.secret`: a random secret the proxy and its servers share.

Open `titan-proxy.toml`, list your servers under `[servers]`, put the one
players should land on in `try`, and start the proxy again:

```toml
try = ["lobby"]

[servers]
lobby = "127.0.0.1:25566"
survival = "127.0.0.1:25567"
```

Players connect to the proxy's own address (`bind`, port 25565 unless
changed). The servers behind it need other ports.

## Setting up the servers behind it

The proxy checks accounts, so the servers must not: a server that also
checks would refuse every player. Instead each server is told who a player
is (their real UUID, skin and address) by the proxy, signed with the shared
secret. This is the "modern forwarding" Velocity introduced, so anything
that works behind Velocity works behind Titan Proxy.

Every server must use the same secret as the proxy's `forwarding.secret`.

### Titan

In the server's `titan.toml`:

```toml
forwarding_secret = "the contents of forwarding.secret"
```

That is all. Once it is set, the server only takes players who come through
the proxy, whatever `online_mode` says.

### Paper, Folia, Purpur and other Paper forks

In `server.properties`:

```
online-mode=false
```

In `config/paper-global.yml`:

```yaml
proxies:
  velocity:
    enabled: true
    online-mode: true
    secret: "the contents of forwarding.secret"
```

(`online-mode` there says whether the *proxy* checks accounts: `true` unless
you turned `online_mode` off in `titan-proxy.toml`.)

### Spigot and other servers that only know BungeeCord forwarding

In the proxy's settings, say that this server needs the older way:

```toml
[server_forwarding]
oldserver = "legacy"
```

and in the server's `spigot.yml` set `bungeecord: true`, with
`online-mode=false` in `server.properties`. Nothing is signed this way, so
such a server **must not be reachable from the internet**, only from the
proxy (bind it to `127.0.0.1` or firewall its port). If the server runs
BungeeGuard, use `"bungeeguard"` instead of `"legacy"` and the secret is
sent as its token.

### Anything else

With `"none"` nothing is passed on. Players get in, but the server sees the
proxy's address and makes up its own (offline) UUIDs.

Whichever kind, keep the servers' ports closed to the outside: players
should only be able to reach the proxy.

## Moving between servers

- `/server` shows where you are and the servers there are.
- `/server <name>` moves you.
- `/hub` or `/lobby` takes you back to the first server.

These complete with Tab like a server's own commands, server names included:
the proxy adds them to the list of commands each server sends the game.

If a server stops, or kicks a player, the player is moved to the next server
in `try` and told why, instead of being disconnected. (`fallback_on_kick`
turns that off for kicks.)

Plugins on a server can move players too: the proxy answers the usual
BungeeCord plugin channel (`Connect`, `ConnectOther`, `GetServer`,
`GetServers`, `PlayerCount`, `PlayerList`, `IP`, `UUID`, `Message`,
`KickPlayer`, `Forward`, `ForwardToPlayer` and a few more), which is what
lobby and server-selector plugins use.

### Admins

Players listed under `admins` in the settings (by name or UUID) get four more
commands in game:

- `/glist` shows who is on each server.
- `/find <player>` says which server someone is on.
- `/send <player|all> <server>` moves players.
- `/alert <message>` says something to everyone on every server.

Only list admins with `online_mode` on. Without it anyone can join under an
admin's name, and the proxy warns about that when it starts.

`restricted_servers` names servers that only admins may move to with
`/server` (a staff server, for instance). Other players are not shown them
at all. The console, an admin's `/send` and plugins on a server can still
put anyone there.

### Groups of servers

Several servers that do the same job can share a name:

```toml
try = ["lobbies"]

[groups]
lobbies = ["lobby1", "lobby2", "lobby3"]
```

A player sent to a group is put on whichever of its servers is up and has
the fewest players. A group's name works wherever a server's does: in `try`,
`[forced_hosts]`, `/server`, `/send` and the console.

### Switching things off

`disabled_commands` turns off any of the proxy's commands in game: `server`,
`hub`, `lobby`, `glist`, `find`, `send`, `alert`. A command that is off is no
longer the proxy's, so it goes to the server the player is on; that is how a
plugin there can have its own `/hub`. It also disappears from Tab's
suggestions. The console is not affected.

`disabled_plugin_requests` turns off things plugins may ask of the proxy, by
the name plugins use (`"Connect"`, `"KickPlayer"`, `"Message"`, `"Forward"`
and so on, or `"*"` for all). A request that is off is ignored.

`[forced_hosts]` sends players who typed a particular address straight to
particular servers, for one proxy behind several domain names.

## The console

| Command | What it does |
|---|---|
| `list` | Who is online, by server |
| `send <player\|all> <server>` | Move players |
| `kick <player> [reason]` | Disconnect a player |
| `alert <message>` | Say something to everyone |
| `ban <player> [reason]` | Keep a player, UUID or address off every server |
| `unban <player>`, `banlist` | Lift a ban; show them all |
| `whitelist on\|off\|list` | Let in only the players on the whitelist |
| `whitelist add\|remove <player>` | Change who is on it |
| `maintenance on [kick]\|off` | Close the network to everyone but admins |
| `reload` | Read `titan-proxy.toml` again without disconnecting anyone |
| `stats` | How much has passed through |
| `stop` | Stop the proxy |

`reload` takes in new and changed servers, the `try` list, admins, limits and
the rest while players stay on. If the file has a mistake, nothing changes and
the mistake is named. Only `bind` and `worker_threads` need a restart.

## Bans, the whitelist and maintenance

These are checked once, at the proxy, so they cover every server behind it
and nobody who is turned away reaches one.

- **`banned.txt`** lists who may not join: a name, a UUID or an address on
  each line, with the reason after it if you like. `ban` and `unban` in the
  console change the file; a banned player who is online is disconnected at
  once.
- **`whitelist.txt`** lists who may join while the whitelist is on
  (`whitelist = true`, or `whitelist on` in the console). Admins always may.
- **Maintenance** (`maintenance on`) lets only admins join and shows
  `maintenance_motd` in the server list, with "Maintenance" in place of the
  player count. Players already on stay on, unless you type
  `maintenance on kick`.

Both files sit beside `titan-proxy.toml`, are made on first start, and are
read again by `reload`.

## Which servers are up

Every `health_check_seconds` (10 unless changed) the proxy asks each server
whether it is up. One that does not answer is passed over at once when
players join or are moved, instead of being waited for, and shows as offline
in `/server` and `list`. The console says when a server stops answering and
when it is back.

## The server list

- **Picture:** put a 64x64 PNG called `server-icon.png` beside the settings.
- **Who is online:** holding the mouse over the player count shows up to a
  dozen names (`show_players_in_list = false` hides them).
- **A message for each address:** `[host_motd]` gives players who typed a
  particular address their own message.

## The log

What the console shows is also kept in `logs/latest.log`, with the date and
time on each line. When the proxy starts, the last run's log is packed into
`logs/<date>-<n>.log.gz`; the newest 30 are kept. `log_to_file = false`
turns it off.

## Floods of connections

Each address is limited in how many connections it may hold at once
(`max_connections_per_ip`, 10 unless changed) and how many it may open in ten
seconds, pings included (`new_connections_per_ip`, 30). Past either, further
connections from that address are dropped without an answer until it is back
under. Connections from the machine itself are not limited. Set either to 0 to
turn it off, or raise them if many of your players share one address (a school
or a café, say).

## How light is it?

The proxy never decodes the packets it passes on. It finds where each one
ends and hands the bytes over as they came; only a handful of packets it
needs for its own work are read. Packets a server has already compressed
are not decompressed and compressed again. Buffers are only held while data
is in them, so a player standing still costs almost nothing.

Measured with a release build on Linux (a shared 4-core machine):

| | |
|---|---|
| Nobody online | ~5 MB RAM, no CPU |
| 500 players standing about | ~17 MB RAM, ~1% of one core |
| 60 players walking around, all seeing each other | ~7 MB RAM, ~4% of one core |
| Program size | ~3.5 MB, no runtime dependencies |

Most of what CPU it does use is the operating system sending and receiving,
which no proxy can avoid.

To keep it that way:

- **Leave compression on in the servers behind the proxy** (it is by default
  in Paper and Titan). The proxy then passes their compressed packets
  straight on. If a server sends everything uncompressed, the proxy has to
  compress for players itself.
- In online mode every byte to and from a player is encrypted, as the game
  requires; that is the one cost that grows with traffic and cannot be
  skipped.

## What it does not do

- Plugins written for Velocity or BungeeCord (Java) cannot run on it.
- It does not translate between versions: that is the servers' job.
- Minecraft before 1.20.2 and Bedrock players are not taken.

## Behind another front

If the proxy itself sits behind HAProxy or a similar front that sends the
PROXY protocol header (v1 or v2), set `proxy_protocol = true` so players'
real addresses are known. Leave it off otherwise.
