# titan-multiversion

Lets clients on other Minecraft: Java Edition versions (1.14 to 26.3) join a
26.4 server by translating their protocol.

This is the translation core of the [Multiversion](https://github.com/Xathr/Multiversion)
plugin (GPL-3.0), by the same author, built into Titan: the per-version
translators (`src/translate`), the wire helpers (`src/proto`), and the
connection state machine that logs a client in in its own version
(`src/conn.rs`). The plugin's Pumpkin and WebAssembly parts are not here;
`crates/titan-server/src/multiversion.rs` drives the state machine instead.

The translators are checked by the crate's own unit tests (`cargo test -p
titan-multiversion`), on hand-built packets.
