# Setting up a Titan server

This covers a normal Titan server on its own. If you want several servers
behind one address, set each one up as below and then read
[PROXY.md](PROXY.md).

## What you need

- A computer running Windows, Linux or macOS. A Raspberry Pi is enough.
- Minecraft: Java Edition 26.4.1 to play on it. 26.4 works too, and older
  versions back to 1.8 can join if you turn on `multiversion`.
- Either a download from the
  [download page](https://thetitanproject.dev/titan/download/), or Rust if you
  want to build it yourself.

## Getting the server

### Download

Take the file for your system from the Releases page and unpack it. Inside
are `titan` (the server) and `titan-proxy`. On Windows they end in `.exe`.

### Or build it

Install Rust from <https://rustup.rs>. On Windows the installer also asks
for the Visual Studio C++ Build Tools; say yes. On Debian or Ubuntu you need
`sudo apt install build-essential git` first, on Fedora
`sudo dnf install gcc git`, and on macOS `xcode-select --install`.

Then:

```bash
git clone https://github.com/xathr/titan.git
```
```bash
cd titan
```
```bash
cargo build --release
```

The server ends up at `target/release/titan` (`target\release\titan.exe` on
Windows). The first build takes a couple of minutes.

## First start

Make a folder for the server and run it from inside that folder. Everything
it creates goes there.

Linux and macOS:

```bash
mkdir ~/titan-server
```
```bash
cd ~/titan-server
```
```bash
~/titan/target/release/titan
```

Windows (PowerShell), with your own path to the exe:

```bash
mkdir $HOME\titan-server
```
```bash
cd $HOME\titan-server
```
```bash
& C:\path\to\titan.exe
```

It prints its logo, a few lines about the world, and then
`Done (0.8s)! For help, type "help"`. The window it runs in is the console:
you type commands into it. `stop` or Ctrl+C saves and shuts down.

After the first start the folder has:

| File or folder | What it is |
|---|---|
| `titan.toml` | The settings. Every one has a note above it. |
| `lang.toml` | Every message players see, so you can reword or translate them. |
| `ops.txt`, `banned.txt`, `whitelist.txt` | One player name per line. |
| `world/` | The saved world and player data. |
| `logs/` | `latest.log`, and older logs packed away. |
| `plugins/` | Drop `.wasm` plugins here. |

## Joining

In Minecraft go to Multiplayer, Add Server, and use:

- `localhost` if the game is on the same computer,
- the computer's local address (something like `192.168.1.20`) from another
  computer in the house,
- your public address or domain name from outside.

A new world is generated the same way the real game does it, so a seed gives
you the land you'd expect. You start in survival.

To make yourself an operator, type this in the console:

```
op YourName
```

## Settings you'll probably touch

Open `titan.toml` in any text editor, change what you want, and restart the
server (or type `reload` for the ones that don't need a restart). If you
delete a line it goes back to its default. When a newer Titan adds settings
they're added to your file without touching what you've set.

| Setting | Default | What it does |
|---|---|---|
| `port` | `25565` | The port players connect to. |
| `motd` | `TITAN Minecraft server` (in violet and ice blue), over `Light, fast and true to the game` | The text in the server list. |
| `max_players` | `20` | How many can be on at once. |
| `view_distance` | `8` | Chunks sent around each player, 2 to 32. Lower is lighter. |
| `online_mode` | `true` | Check accounts with Mojang. See below. |
| `whitelist` | `false` | Only names in `whitelist.txt` may join. |
| `default_gamemode` | `survival` | What new players start in. |
| `difficulty` | `normal` | `peaceful`, `easy`, `normal` or `hard`. |
| `pvp` | `true` | Whether players can hurt each other. |
| `allow_flight` | `false` | Let survival players hover in the air without being disconnected. |
| `old_combat` | `off` | Fight by 1.8's rules (no attack cooldown, no sweeping): `1.8_players` or `everyone`. |
| `spawn_animals`, `spawn_monsters` | `true` | Turn mobs off entirely. |
| `monsters_per_player`, `animals_per_player` | `70`, `10` | How many are kept round each player. These are the game's own numbers. |
| `multiversion` | `false` | Let other Minecraft versions join. |
| `world_type`, `seed` | `vanilla`, random | Only used when a new world is made. `amplified` and `large_biomes` are the game's other world types, and `superflat` is its flat world with villages. |
| `autosave_seconds` | `30` | How often changes are written to disk. |
| `op_permission_level` | `4` | What `/op` lets an operator do: 2 the game's commands, 3 also kick and ban, 4 also stop the server. A level after a name in `ops.txt` (`Alex 2`) overrides it. |
| `resource_pack`, `resource_pack_sha1`, `resource_pack_required`, `resource_pack_prompt` | none | A resource pack offered to everyone who joins. |
| `rcon_port`, `rcon_password` | off | The remote console hosting panels use. Keep the port closed to the internet. |
| `query_port` | off | Lets server lists ask who is online. |
| `player_idle_timeout` | `0` | Minutes of doing nothing before a player is kicked. |
| `spawn_protection` | `0` | Blocks round the spawn that only operators may build in. |
| `hardcore` | `false` | A player who dies only watches from then on. |
| `simulation_distance` | `10` | Chunks round each player where crops grow and creatures spawn. |
| `tab_header`, `tab_footer` | none | Lines above and below the player list. |
| `plugin_sql` | none | The plugins (`.wasm`) that may use databases, by name, or `["*"]`; see [PLUGINS.md](PLUGINS.md#databases). |
| `plugin_sql_folder` | `""` | Where their SQLite files are kept, if not in `plugins`. |
| `plugin_login_timeout` | `5` | How many seconds a plugin that checks players as they join has to answer. |
| `plugin_login_timeout_lets_in` | `false` | Whether a player is let in when it has not. |
| `java_plugins` | `false` | Run plugins made for Paper, Spigot or Bukkit (`.jar` files in `plugins`). Needs Java 25 or newer; see [PLUGINS.md](PLUGINS.md#java-plugins). |
| `java_home` | `""` | Where that Java is, if not the one a terminal runs. |
| `java_memory_mb` | `512` | The most memory Java may take for the plugins. |
| `java_options` | `""` | More options for Java, as on its command line. Titan sets Java for little memory and a quick start; `"-XX:TieredStopAtLevel=4"` trades memory for speed in plugins that do heavy work. |
| `code_of_conduct` | `false` | Players accept a text before they come in. It is read from the folder `codeofconduct`, one file for each language (`en_us.txt`). |
| `bonus_chest` | `false` | A new world starts with a chest of tools and food by the spawn. |
| `bungeecord` | `false` | Behind BungeeCord or Waterfall (old-style forwarding). Close the port to everything but the proxy. |
| `signed_chat` | `false` | Pass chat on as each player's game signed it, so other games show it as verified. Needs `online_mode` (or a proxy that passes on real accounts). |
| `force_gamemode` | `false` | Puts everyone in `default_gamemode` each time they join, whatever they left in. |
| `pause_when_empty_seconds` | `60` | Seconds with nobody on before the world stands still. `0` keeps it running always, which costs some processor time. |
| `max_tick_seconds` | `60` | If one tick takes this long the server has hung. It says so in the log, saves what it can and stops, so a panel can start it again. `0` never does. |
| `server_list`, `old_server_list` | `true` | Whether the server answers the server list, and the lists of games before 1.7. |
| `hide_online_players` | `false` | The list says how many are on, but not who. |
| `chat_spam_seconds`, `command_spam_seconds` | `10` | How far ahead a player may get before being sent away for spam. Each message counts as one second. Operators are let off. `0` is no limit. |
| `rate_limit` | `0` | The most packets a second one player's game may send. `0` is no limit. |
| `broadcast_console_to_ops`, `broadcast_rcon_to_ops` | `true` | Tells operators who are on what commands from the console, or the remote console, did. |
| `function_permission_level` | `2` | What commands in a data pack's functions may do, by the same levels as `op_permission_level`. |
| `accept_transfers` | `true` | Whether other servers may send players here with `/transfer`. |
| `prevent_proxy_connections` | `false` | Also checks that a player comes from the address they signed in at. Turns away many who use a VPN. |
| `log_ips` | `true` | `false` leaves players' addresses out of the console and the log. |
| `resource_pack_id` | `""` | The id games know your resource pack by. Empty makes one from its link. |
| `sync_writes` | `true` | A save waits until the disk has it. `false` is faster, but a power cut can damage the world. |
| `region_compression` | `"deflate"` | How saved chunks are packed: `deflate` (small), `lz4` (quicker, larger) or `none`. All three can always be read. |
| `max_world_size` | `29999984` | How far from the middle the world border can ever be, in blocks. |

The file has more than this, each with its own explanation.

### Settings for a new world

These only count when a world is made. An existing world keeps what it was made with.

| Setting | Default | What it does |
|---|---|---|
| `generate_structures` | `true` | `false` makes a world with no villages, strongholds, mineshafts or other structures. |
| `generator_settings` | `""` | The layers of a flat world (`world_type` `flat` or `superflat`), written the way the game's own `generator-settings` is. |
| `disabled_packs` | `[]` | Data packs in the world's `datapacks` folder that start turned off. `/datapack enable` turns one on. |

Ten layers of desert with villages but nothing else:

```toml
world_type = "superflat"
generator_settings = '{"layers":[{"block":"bedrock","height":1},{"block":"sand","height":9}],"biome":"desert","structure_overrides":["villages"]}'
```

Layers go from the bottom up. `"features":true` adds what grows in the biome and `"lakes":true` adds lakes. Leave `structure_overrides` out and every structure that suits the biome is built.

### Colours in the server list and in messages

`motd` and everything in `lang.toml` can use colour codes:

| Code | Result |
|---|---|
| `&0` to `&9`, `&a` to `&f` | The game's sixteen colours. `&a` is green, `&c` red, `&e` yellow, `&7` grey. |
| `&#ff8800` | Any colour, by its hex number. |
| `&l` `&o` `&n` `&m` `&k` | Bold, italic, underlined, struck through, scrambled. |
| `&r` | Back to plain. |
| `\n` | A new line. |

For example, a two-line server list entry with the player count:

```toml
motd = "&#ff8800&lMy Server\n&7{online}/{max} playing"
```

And a coloured, two-line kick screen in `lang.toml`:

```toml
kick_spam = "&c&lKicked\n&7You were sending messages too quickly."
```

The words in curly brackets in `lang.toml` (`{name}`, `{max}` and so on) are
filled in by the server; keep them in your text. A reason you type with
`kick` can use the same codes.

To use your own picture in the server list, put a 64 by 64 PNG called
`server-icon.png` in the server's folder.

## Accounts: online mode

With `online_mode = true`, which is the default, every player is checked
with Mojang when they join. Only real accounts get in, they keep their own
skin, and the connection is encrypted. The server needs to be able to reach
`sessionserver.mojang.com`.

With `online_mode = false` anyone can join under any name. That's fine for
a few friends on a home network or for testing. Don't open a server like
that to the internet: anybody could join as you and use your operator
rights.

## Running the server day to day

Type commands into the console without a slash, or in game with one if
you're an operator. `help` lists them all. The ones you'll use most:

| Command | What it does |
|---|---|
| `list` | Who's online. |
| `op <name>`, `deop <name>` | Give or take operator rights. |
| `kick <name> [reason]` | Disconnect someone. |
| `ban <name>`, `pardon <name>`, `banlist` | Keep someone out, or let them back. |
| `whitelist on`, `off`, `add <name>`, `remove <name>` | Control who may join. |
| `gamemode <mode> [name]` | Change a game mode. |
| `tp`, `give`, `time`, `weather`, `difficulty`, `gamerule` | As in the game. |
| `waypoint` | List who is on the locator bar, or change how a player shows on it. |
| `clone`, `execute`, `data`, `function`, `tick`, `place`, ... | As in the game too. `help scripts` lists the scripting ones. |
| `datapack list` | Data packs in use (see [WORLD.md](WORLD.md#data-packs)). |
| `tps`, `mspt`, `lag` | How the server is keeping up: ticks a second and how long they take. |
| `memory` | Memory in use, and how much of it is changed chunks and the light kept for creatures. |
| `save-all` | Save now. |
| `reload` | Read the settings and lists again. |
| `stop` | Save and shut down. |

Players who aren't operators can only use the commands listed in
`public_commands` in `titan.toml`.

## Letting people in from outside your network

1. Allow TCP port 25565 through the computer's firewall.
   - Ubuntu: `sudo ufw allow 25565/tcp`
   - Fedora: `sudo firewall-cmd --add-port=25565/tcp --permanent` then
     `sudo firewall-cmd --reload`
   - Windows: add an inbound rule for TCP 25565 in Windows Defender Firewall.
2. On your router, forward TCP 25565 to that computer.
3. On a rented server, open the port in the provider's control panel too.

Keep `online_mode` on once you do this.

## Players on other Minecraft versions

It's off by default. With `multiversion = true`, players on 1.8 up to 26.3
can join a 26.4.1 server. Titan translates what they send and receive. Blocks and items their
version doesn't have show up as the closest thing it does have.

`allowed_versions` narrows it down. Each entry is `"*"` for everything, one
version (`"26.2"`), a family (`"1.21.*"`) or a range (`"1.21.5-26.3"`).

## Keeping it running (Linux)

To have the server start with the machine and restart if it falls over,
there's a systemd unit in `contrib/`:

```bash
sudo useradd --system --create-home --home-dir /var/lib/titan titan
```
```bash
sudo install -m 755 target/release/titan /usr/local/bin/titan
```
```bash
sudo cp contrib/titan.service /etc/systemd/system/titan.service
```
```bash
sudo systemctl daemon-reload
```
```bash
sudo systemctl enable --now titan
```

The server's files are then in `/var/lib/titan`. `journalctl -u titan -f`
shows the console, and `sudo systemctl restart titan` restarts it after you
change a setting.

## The world and backups

The world is saved in the `world` folder every 30 seconds while something
is changing, and again when the server stops. Only chunks players have
changed are stored in full, so the folder stays small.

To back up, stop the server and copy the `world` folder. To start over,
stop the server and delete it. [WORLD.md](WORLD.md) has the details of
what's in there.

## Updating

If you downloaded it, download the newer release and replace the two
programs. If you built it:

```bash
git pull origin main
```
```bash
cargo build --release
```

Then restart the server. Your world and settings are kept.

### Quicker builds

`cargo full` builds Titan and Titan Proxy together, which is quicker than one after the
other. While trying changes, `cargo quick` rebuilds both in a few seconds after a small
change, where a release build takes over a minute; those land in `target/quick` and run a
little slower, so use `cargo full` for a server people play on.

## When something goes wrong

| What you see | What to do |
|---|---|
| `could not bind listen socket: Address already in use` | Something else is using the port, often another copy of the server. Close it, or change `port`. |
| `Permission denied` when it starts | Ports below 1024 need admin rights. Use a higher port. |
| "Failed to verify username" when joining | `online_mode` is on and the server can't confirm your account. Restart the game and launcher. If you're testing offline, set `online_mode = false`. |
| "This server only takes players through its proxy" | `forwarding_secret` is set. Join through the proxy, or clear it to use the server on its own. |
| You can join but friends can't | The firewall or the router's port forwarding. See above. |
| `error: package ... requires rustc 1.85` | Run `rustup update`. |
| The console says it "can't keep up" | Lower `view_distance` or `monsters_per_player`. |

If the server crashes, the last lines of `logs/latest.log` say why.
