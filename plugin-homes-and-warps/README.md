# Homes and Warps

Homes for every player and warps for everyone, for Titan servers.

## Description

Homes and Warps gives each player their own homes and lets operators set up warps that everyone can use. A short wait before each trip stops players from escaping fights, and `/back` takes a player back to where they were before their last trip, or to where they died.

**For players**

| Command | What it does |
|---|---|
| `/sethome [name]` | Saves where you stand as a home. With no name it is called `home`. Setting a name again moves it. |
| `/home [name]` | Takes you to a home. With no name it uses `home`, or your only home. |
| `/delhome <name>` | Forgets one of your homes. |
| `/homes` | Lists your homes and how many you may keep. |
| `/warp <name>` | Takes you to a warp. `/warp` on its own lists them. |
| `/warps` | Lists the warps. |
| `/back` | Takes you back to where you were before your last trip, or to where you died. |

**For operators**

| Command | What it does |
|---|---|
| `/setwarp <name>` | Makes a warp where you stand (or moves one). |
| `/delwarp <name>` | Removes a warp. |
| `/homelimit <0-100>` | How many homes each player may keep. The default is 3. |
| `/tpdelay <0-60>` | How many seconds a trip waits. The default is 3, and 0 turns the wait off. |

A trip counts down on the action bar and is called off if the player moves more than a block, logs out or dies. Operators travel at once and have no home limit.

Names are up to 16 letters, digits, `-` or `_`, and are not case sensitive. Everything is saved in `plugins/homes-and-warps.data`, so homes and warps last across restarts and reloads.

**Install:** put `homes-and-warps.wasm` in your server's `plugins` folder and restart, or type `reload` in the console. If you download a file with a version in its name, rename it to `homes-and-warps.wasm` so updates keep the same saved data.

Homes and warps keep the spot, not the dimension, so a home set in the Nether takes you to those coordinates in whichever dimension you are in.

## Building

```bash
cargo build --release --target wasm32-unknown-unknown
```

The plugin is `target/wasm32-unknown-unknown/release/homes_and_warps.wasm`.
