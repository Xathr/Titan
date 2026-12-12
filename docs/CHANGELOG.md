# Changelog

## v0.5.0
- Documentation: README, install guide, roadmap; Dockerfile and systemd unit.

## v0.4.0
- Offline-mode login with vanilla-compatible UUIDs and name validation.
- Protocol version check with a clear disconnect message.
- Configuration state; players are kicked with an explanation until play exists.

## v0.3.0
- Handshake and server list ping (MOTD, version, player count).
- Configurable worker threads; buffered reads, idle timeouts.

## v0.2.1
- Release profile tuned for speed and size.

## v0.2.0
- `titan-protocol` crate: VarInt, reader/writer, packet framing.

## v0.1.0
- Workspace skeleton: config file, logging, TCP listener, clean shutdown.
