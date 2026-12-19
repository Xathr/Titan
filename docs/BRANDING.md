# Name, description and logo

Titan is a Minecraft: Java Edition server written in Rust.

## Description

**Minecraft, minus the weight:** a lean Java Edition server in Rust that does
almost nothing when nobody is online.

Longer version, for a store page or the GitHub "About" box:

> Titan is a Minecraft: Java Edition server for version 26.4, written in
> Rust. It is built to be light: it uses about 5 MB of memory with nobody
> online and about 12 MB with thirty players, spends no CPU while the world
> is empty, and starts in a blink. It generates worlds, saves only what
> players change, supports online (real-account) and offline login,
> compression, commands like `/tps` and `/fill`, and is checked against the
> real game wherever it matters.

## Logo

[`logo/titan.svg`](logo/titan.svg): a block moon with a ring around it. Titan
is Saturn's largest moon, so the logo is a rust-orange block in orbit, with a
serifed, blade-pointed **T** wrapped around its front corner, a glowing core
on top, and a double ice-blue ring carrying a small block of its own. It is an SVG, so it
scales to any size; a 64 by 64 copy is the default icon in the server list.

Ready-made copies: [`logo/titan.png`](logo/titan.png) (512 by 512) and
[`logo/social.png`](logo/social.png) (1280 by 640, for the picture GitHub shows
when the repository is shared: repository Settings, "Social preview").

Titan Proxy has its own, [`logo/titan-proxy.svg`](logo/titan-proxy.svg) (and
[`logo/titan-proxy.png`](logo/titan-proxy.png), 512 by 512). It is the same
block and ring with the colours the other way round, an ice-blue block inside
an orange ring, and three small orange blocks on the ring for the servers
behind the proxy.
