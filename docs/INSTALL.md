# Installing Titan

Titan is built from source with Rust. The result is a single self-contained
binary named `titan` (about 1.6 MB), with no runtime dependencies.

**Requirements:** Rust 1.85 or newer, and a Minecraft: Java Edition **26.4**
client (protocol 777).

## 1. Install Rust

All platforms use [rustup](https://rustup.rs):

**Linux and macOS**

```bash
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh
```

Restart your terminal afterwards, then check it worked:

```bash
rustc --version
```

On Linux you also need a C linker. Debian/Ubuntu:

```bash
sudo apt install build-essential git
```

Fedora:

```bash
sudo dnf install gcc git
```

macOS: run `xcode-select --install` if you have not already.

**Windows**

1. Download and run `rustup-init.exe` from <https://rustup.rs>.
2. When asked, install the *Visual Studio C++ Build Tools* it points you to.
3. Install [Git for Windows](https://git-scm.com/download/win).
4. Open a new PowerShell window and run `rustc --version`.

## 2. Build

```bash
git clone https://github.com/xathr/titan.git
cd titan
cargo build --release
```

The binary is at `target/release/titan` (`target\release\titan.exe` on
Windows). The first build takes a minute or two; later builds are quick.

## 3. Run

Pick a folder for the server's files and run the binary from there. Titan
creates `titan.toml` in the current directory on first start.

```bash
mkdir ~/titan-server && cd ~/titan-server
~/titan/target/release/titan
```

You should see a `listening` log line. Stop the server with `Ctrl+C`.

## 4. Connect

In Minecraft 26.4, choose **Multiplayer → Add Server** and enter:

* `localhost` if the client runs on the same machine,
* the machine's LAN IP for other computers on your network,
* your public IP or domain for the internet (see below).

The server should appear with your MOTD and `0/20` players. Join it and you
will spawn in a creative flat world. You can walk, fly and chat (try `/help`
and `/list`). Other players show up in the tab list; seeing them in the world
and building are not implemented yet.

## Letting other people connect

1. **Firewall:** allow inbound TCP on the server port (25565 by default).
   * Ubuntu: `sudo ufw allow 25565/tcp`
   * Fedora/RHEL: `sudo firewall-cmd --add-port=25565/tcp --permanent && sudo firewall-cmd --reload`
   * Windows: add an inbound rule for TCP 25565 in Windows Defender Firewall.
2. **Router:** forward TCP 25565 to the machine running Titan.
3. **Cloud hosts:** open the port in the provider's security group as well.

Titan runs in *offline mode*: it does not verify accounts with Mojang, so
anyone can claim any name. Do not expose it to people you do not trust.

## Run as a service (Linux, systemd)

```bash
sudo useradd --system --create-home --home-dir /var/lib/titan titan
sudo install -m 755 target/release/titan /usr/local/bin/titan
sudo cp contrib/titan.service /etc/systemd/system/titan.service
sudo systemctl daemon-reload
sudo systemctl enable --now titan
```

View logs and status:

```bash
journalctl -u titan -f
systemctl status titan
```

Edit `/var/lib/titan/titan.toml` and run `sudo systemctl restart titan` to
apply configuration changes.

## Online mode (real accounts)

By default Titan runs in offline mode: anyone can join with any name, which is
fine for friends on a home network. If the server is open to the internet, use
online mode so that only real Minecraft accounts can join, with their own skins:

1. Build as usual: online mode is included in a normal `cargo build --release`.
   (For a build without it, about 2 MB smaller, add `--no-default-features`.)

2. Online mode is the default (`online_mode = true` in `titan.toml`). To let anyone join
   with any name, for example on a LAN or for testing with the bot, set it to `false`.

3. Restart. Players are checked with Mojang when they join, and the connection
   is encrypted. The server needs to be able to reach `sessionserver.mojang.com`.

A normal build (without the feature) refuses to start if `online_mode = true`,
and tells you what to rebuild with.

## Your world and backups

Titan saves the world in a `world` folder next to `titan.toml`: automatically
every 30 seconds while changes are being made, and when the server stops with
Ctrl+C (or `systemctl stop titan`). Only chunks that players have edited are
stored, so the folder stays small.

To back up the world, stop the server and copy the `world` folder. To start
over, stop the server and delete it. See [WORLD.md](WORLD.md) for details.

## Updating

```bash
cd titan
git pull
cargo build --release
```

Restart the server afterwards.

## Troubleshooting

| Symptom | Likely cause |
|---|---|
| `could not bind listen socket: Address already in use` | Another program uses the port. Change `port` in `titan.toml`. |
| `Permission denied` binding the port | Ports below 1024 need elevated rights. Use a port above 1024. |
| Client shows "Incompatible client" or an old version | The client must be exactly Minecraft 26.4. |
| Others cannot connect but you can | Firewall or port forwarding, see above. |
| `error: package ... requires rustc 1.85` | Run `rustup update`. |
