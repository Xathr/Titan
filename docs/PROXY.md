<p align="center"><picture><source media="(prefers-color-scheme: dark)" srcset="logo/titan-proxy-wordmark-dark.svg"><img src="logo/titan-proxy-wordmark.svg" alt="Titan Proxy" width="520"></picture></p>

# Titan Proxy

Titan Proxy lets you run several Minecraft servers behind one address.
Players connect to the proxy, it checks their account once, and it puts them
on one of your servers. From there they can hop to another with
`/server <name>` without being disconnected.

The servers behind it don't have to be Titan. Paper, Folia, Purpur and
Spigot work as well.

It takes Minecraft 1.8 up to 26.4.1. Players on other versions than 26.4.1
can be handled in one of two ways:

- **The proxy translates them** (`multiversion = true`), the way Titan does on
  its own. Players on 1.8 to 26.3 are turned into 26.4.1 players before any
  server sees them, so the servers behind only need 26.4.1, and moving between
  servers works the same for everyone. See [Other versions](#other-versions).
- **They are passed on as they are** (`multiversion = false`, the default), so
  the server they land on has to take their version itself. A Titan server
  takes 1.8 and newer with its own `multiversion` setting. On Paper,
  ViaVersion (with ViaBackwards and ViaRewind for the oldest games) does it.

Players on 1.20.2 and newer are moved between servers through the game's
configuration screen. Older games have no such screen, so they are moved the
way they always were behind a proxy: the new server's world replaces the old
one, and the proxy takes away what the old server left on screen (its boss
bars, its names in the player list and any title).

## Getting it

It's in the same download as the server on the
[download page](https://thetitanproject.dev/titan/download/), as `titan-proxy`.
To build it yourself:

```bash
cargo build --release -p titan-proxy
```

which puts it at `target/release/titan-proxy` (`titan-proxy.exe` on
Windows).

## First start

Give the proxy its own folder and run it from there:

```bash
mkdir ~/titan-proxy
```
```bash
cd ~/titan-proxy
```
```bash
~/titan/target/release/titan-proxy
```

It writes two files and starts listening on port 25565:

| File | What it is |
|---|---|
| `titan-proxy.toml` | The settings, each with a note above it. |
| `forwarding.secret` | A random password the proxy and your servers share. |

Out of the box it expects one server called `lobby` at `127.0.0.1:25566`.
Stop the proxy, edit `titan-proxy.toml` to list your own, and start it
again:

```toml
try = ["lobby"]

[servers]
lobby = "127.0.0.1:25566"
survival = "127.0.0.1:25567"
```

`try` is where new players go. If there's more than one name they're tried
in order until one lets the player in.

Since players now connect to the proxy on 25565, each server behind it
needs a different port.

## Setting up the servers behind it

The proxy checks accounts with Mojang, so the servers mustn't do it again.
Instead the proxy tells each server who the player is (their real UUID, skin
and address) and signs it with the secret in `forwarding.secret`. Velocity
works the same way, so anything that runs behind Velocity runs behind Titan
Proxy.

Open `forwarding.secret` in a text editor and copy what's in it. Every
server needs that same text.

### A Titan server

In its `titan.toml`:

```toml
port = 25566
forwarding_secret = "paste the secret here"
```

That's all. From then on the server only accepts players who come through
the proxy. `online_mode` no longer matters on that server, because the proxy
does the checking.

### Paper, Folia, Purpur and other Paper forks

In `server.properties`:

```
server-port=25566
online-mode=false
```

In `config/paper-global.yml`:

```yaml
proxies:
  velocity:
    enabled: true
    online-mode: true
    secret: "paste the secret here"
```

The `online-mode` line in that file describes the proxy, so leave it `true`
unless you've turned `online_mode` off in `titan-proxy.toml`.

### Spigot and others that only know BungeeCord forwarding

Tell the proxy this server needs the older method:

```toml
[server_forwarding]
oldserver = "legacy"
```

In the server's `spigot.yml` set `bungeecord: true`, and in
`server.properties` set `online-mode=false`.

This method isn't signed. Anyone who can reach that server directly can log
in as anybody. Make sure only the proxy can reach it: bind it to `127.0.0.1`
or block its port in the firewall. If the server runs the BungeeGuard
plugin, use `"bungeeguard"` instead of `"legacy"` and the secret is sent as
its token.

### Anything else

`"none"` passes nothing on. Players get in, but the server sees the proxy's
address for everyone and makes up its own UUIDs.

Whatever you use, don't forward the servers' own ports on your router. Only
the proxy's port should be reachable from outside.

## Moving around

| Command | What it does |
|---|---|
| `/server` | Shows where you are, the other servers, and which are offline. |
| `/server <name>` | Moves you there. |
| `/servers` | The same as `/server`, with or without a name. |
| `/hub` or `/lobby` | Takes you back to the first server in `try`. |

These complete with Tab, server names included.

When a server stops or kicks someone, the proxy moves them to the next
server in `try` and tells them why. Set `fallback_on_kick = false` if you'd
rather a kick disconnected them.

Lobby and server-selector plugins work too. They talk to the proxy over the
BungeeCord plugin channel, and the proxy answers the usual requests:
`Connect`, `ConnectOther`, `GetServer`, `GetServers`, `PlayerCount`,
`PlayerList`, `IP`, `UUID`, `Message`, `KickPlayer`, `Forward`,
`ForwardToPlayer` and a few more.

## Admins

List yourself under `admins`, by name or UUID:

```toml
admins = ["YourName"]
```

Admins get four more commands in game:

| Command | What it does |
|---|---|
| `/glist` | Who is on each server. |
| `/find <player>` | Which server someone is on. |
| `/send <player or all> <server>` | Move players. |
| `/alert <message>` | Say something on every server. |

Only do this with `online_mode` on. With it off, anyone can join using your
name and they'd get the same commands. The proxy warns you about this when
it starts.

`restricted_servers` keeps servers for admins only:

```toml
restricted_servers = ["staff"]
```

Everyone else can't `/server` there and doesn't see it in the list. You can
still send someone there with `/send` or from the console.

## Groups of servers

When one lobby isn't enough, give several servers one name:

```toml
try = ["lobbies"]

[groups]
lobbies = ["lobby1", "lobby2", "lobby3"]
```

A player sent to `lobbies` lands on whichever of the three is up and has the
fewest players. You can use a group's name anywhere you'd use a server's:
in `try`, `[forced_hosts]`, `/server`, `/send` and the console.

## One proxy, several addresses

`[forced_hosts]` sends players who typed a particular address straight to
particular servers:

```toml
[forced_hosts]
"survival.example.com" = ["survival"]
"creative.example.com" = ["creative", "lobby"]
```

## What players see

### Messages

Everything the proxy says to players is in the `[messages]` section at the
bottom of `titan-proxy.toml`, and you can reword any of it. Messages, `motd`
and `maintenance_motd` all take these codes:

| Code | Result |
|---|---|
| `&0` to `&9`, `&a` to `&f` | The game's sixteen colours. `&a` is green, `&c` red, `&e` yellow, `&7` grey. |
| `&#ff8800` | Any colour, by its hex number. |
| `&l` `&o` `&n` `&m` `&k` | Bold, italic, underlined, struck through, scrambled. |
| `&r` | Back to plain. |
| `\n` | A new line. Disconnect screens and the server list can have several. |

and these are filled in for you:

| Word | Becomes |
|---|---|
| `{player}` | The player's name. |
| `{server}` | The server the message is about. |
| `{online}`, `{max}` | How many are on the proxy, and `max_players`. |

For example:

```toml
[messages]
maintenance = "&#ff5555&lWe'll be right back\n&7Updating the servers, {player}. Try again in a few minutes."
connecting = "&7Sending you to &#55ffaa{server}&7..."
```

If you misspell a message's name the proxy tells you which one when it
starts, so a typo can't silently do nothing.

### The server list

```toml
motd = "&#ff8800&lMy Network\n&7{online}/{max} online"
```

- The picture is Titan Proxy's logo. For your own, put a 64 by 64 PNG called
  `server-icon.png` next to `titan-proxy.toml`.
- Hovering over the player count shows up to twelve names. Set
  `show_players_in_list = false` to hide them.
- `[host_motd]` gives each address in `[forced_hosts]` its own text.
- `ping_passthrough = true` shows the first server's own entry instead.

## Maintenance

```
maintenance on
```

in the console closes the network to everyone except admins. The server
list shows `maintenance_motd` and the word "Maintenance" where the player
count would be. Players who are already on stay on. To clear them out too:

```
maintenance on kick
```

`maintenance off` opens up again. Set `maintenance = true` in the settings
if you want the proxy to start closed.

Bans and whitelists aren't handled by the proxy. Each server keeps its own,
and because the proxy passes on real UUIDs and addresses, they work exactly
as they would without it.

## Switching things off

`disabled_commands` turns off any of the proxy's in-game commands: `server`,
`hub`, `lobby`, `glist`, `find`, `send`, `alert`. A command that's off goes
to the server the player is on instead, which is what you want if a plugin
there has its own `/hub`.

`disabled_plugin_requests` does the same for things plugins ask the proxy to
do, by the name plugins use for them (`"Connect"`, `"KickPlayer"`,
`"Message"` and so on), or `"*"` for all of them.

## The console

Type these into the proxy's window:

| Command | What it does |
|---|---|
| `list` | Who is online, by server, and which servers aren't answering. |
| `send <player or all> <server>` | Move players. |
| `kick <player> [reason]` | Disconnect someone. The reason can use colour codes. |
| `alert <message>` | Say something to everyone. |
| `maintenance on [kick]`, `maintenance off` | Close or open the network. |
| `reload` | Read `titan-proxy.toml` again. |
| `plugins [reload]` | The plugins loaded and the commands they add (and load them again). |
| `stats` | CPU and RAM in use, and how much data has passed through. |
| `stop` | Shut down. |

`reload` applies new and changed servers, messages, admins and the rest
while players stay connected. If the file has a mistake nothing changes and
it tells you what's wrong. Only `bind` and `worker_threads` need a restart.

Once a minute the console says how much CPU and RAM the proxy is using and
how many players are on, for example
`Using 3.0% of a CPU core and 6.1 MB of RAM (30 players online)`. The CPU
figure is the average over that minute. `usage_report_seconds` changes how
often, and 0 turns it off.

Everything the console shows is also written to `logs/latest.log` with the
date and time. Older logs are packed away and the newest thirty are kept.

## Looking after itself

### Servers that go down

Every ten seconds the proxy asks each server whether it's up
(`health_check_seconds`). One that doesn't answer is skipped straight away
when players join or move, and shows as offline in `/server` and `list`.
The console says when a server stops answering and when it comes back.

### Too many connections

Each address may have ten connections open at once and may open thirty in
ten seconds, pings included. Past that, new connections from that address
are dropped until it's back under. Raise `max_connections_per_ip` and
`new_connections_per_ip` if a lot of your players share one address, like a
school. Connections from the proxy's own machine are never limited.

### Behind HAProxy or similar

If something in front of the proxy sends the PROXY protocol header, set
`proxy_protocol = true` so players' real addresses are known. Leave it off
otherwise, or nobody will be able to connect.

## How light is it

The proxy doesn't decode what it passes along. It finds where each packet
ends and hands the bytes on. Packets a server already compressed aren't
decompressed and compressed again, and a player who's standing still costs
almost nothing because no buffer is kept for them.

Measured on a small shared Linux machine:

| | |
|---|---|
| Nobody online | about 6 MB of RAM, no CPU |
| 500 players standing around | about 17 MB, 1% of one core |
| 60 players walking, all in sight of each other | about 7 MB, 4% of one core |
| Size of the program | about 3.5 MB |

Two things keep it that way. Leave compression on in the servers behind it
(it's on by default in Paper and Titan), so the proxy can pass their packets
straight through. And remember that with `online_mode` on, everything to
and from players is encrypted, which is the one cost that grows with
traffic.

## Plugins

The proxy runs its own plugins: `.wasm` files in the `plugins` folder beside
`titan-proxy.toml`, written in Rust with the same library as Titan's server
plugins. They can greet players, add commands that work across the network,
send players between servers and keep track of who is where. See
[Plugins for Titan Proxy](PLUGINS.md#plugins-for-titan-proxy).

They can also check players before they join (bans), decide who may use which command, and
talk to the plugins on the servers. Those that keep their data in a database need your leave,
by name:

```toml
plugin_sql = ["punishments"]
```

A plugin that checks logins has `plugin_login_timeout` seconds (5) to answer. After that the
player is turned away and asked to try again, or let in with `plugin_login_timeout_lets_in = true`.

### Velocity plugins

With `java_plugins = true` in `titan-proxy.toml`, `.jar` files made for Velocity in the
same `plugins` folder are run too. This starts Java inside the proxy, so Java 25 or newer
has to be installed (`java_home` says where, if it is not the one a terminal runs), and the
Velocity API, about 8 MB, is fetched into a `libraries` folder the first time. This is new,
and so far a first step. What works:

- A plugin is made as Velocity makes it: its constructor is handed the proxy, a logger and
  the folder for its files.
- Events: the proxy starting and stopping, a player coming in (their profile, which a
  plugin may change, and whom a plugin may turn away) and going, a player landing on a
  server (and which they were on), every command typed, which a plugin may stop, and the
  proxy being asked for its entry in the server list, which a plugin may change.
- Commands of all three kinds Velocity has, with other names for them and the words they
  offer while typing (to players on the newest version of the game).
- The scheduler: work done later, or again and again.
- Players and servers: who is on and where, telling a player something, sending them to
  another server, disconnecting them. What a player is known by (the name, the id and what
  else they carry, their skin among it) is theirs to read.
- Permissions: nobody has any until a plugin that manages them says otherwise.

What does not, yet: changing where a player first goes, plugin messages between servers
and plugins, pinging a server, tab lists
and resource packs. A plugin that asks for one of these is given nothing
back, and the log says what it asked for, once. `plugins` in the console lists the
Velocity plugins and the commands they added. The proxy's own console commands come
first: a plugin's command of the same name (`maintenance`, say) is reached by players, not
from the console.

Plugins tried:

| Plugin | How it does |
| --- | --- |
| LuckPerms | 5.5.95 runs: its `/lpv` commands work, and it decides players' permissions. |
| MiniMOTD | 2.2.5 runs: the server list shows its MOTD and player count. |
| Maintenance | 5.1.1 runs: it changes the server list entry and turns players away while it is on. |
| SkinsRestorer | 15.12.7 runs: it is told what a player is known by, and may change it as they come in (a skin), which is how it sets skins; its commands work. A skin set this way has not been looked at in a client. |

## Other versions

With `multiversion = true` in `titan-proxy.toml`, the proxy translates players
on Minecraft 1.8 up to 26.3 to 26.4.1, with the same translator standalone
Titan uses:

```toml
multiversion = true
allowed_versions = ["*"]    # or e.g. ["1.20.*", "1.21-26.3"]
```

The proxy checks their account in their own version's way, then they join
like any 26.4.1 player: the servers behind see 26.4.1, forced hosts, groups
and `/server` work as usual, and the console shows the version they're really
on ("Minecraft 1.21, translated"). Things their version doesn't have show as
the nearest thing it does.

A version left out of `allowed_versions` is passed on as it is, as if
`multiversion` were off. Translation also works behind a front that sends a
PROXY header (`proxy_protocol = true`): the proxy reads the header first, then
the player's version, and passes on the address the header gave.

## What it doesn't do

- It can't run BungeeCord plugins. Velocity plugins run in part (see [Plugins](#plugins)).
- Minecraft older than 1.8 and Bedrock players can't join through it.

## When something goes wrong

| What you see | What it means |
|---|---|
| Players are told "Could not connect you to lobby" | The server is down, or the address under `[servers]` is wrong. The proxy's console has the reason. |
| Console: "it asked to check the account itself" | That server still has its own online mode on. Turn it off there. |
| Console: "it did not ask who the player is" | That server isn't set up for forwarding. Give it the secret as described above, or set it to `"legacy"` or `"none"` under `[server_forwarding]`. |
| "This server only takes players through its proxy" when joining a Titan server | Its secret doesn't match `forwarding.secret`, or you connected to the server directly. |
| Paper says "Unable to verify player details" | The secret in `paper-global.yml` doesn't match. |
| Everyone shows up with the same address on a server | That server is on `"none"`, or it's ignoring the forwarded details. |
| Nobody can connect at all | Check `proxy_protocol` is `false` unless you really are behind HAProxy, and that port 25565 is open. |
