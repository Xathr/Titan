# Where this code comes from

The translation between Minecraft versions is shared with the Multiversion
plugin for Pumpkin: https://github.com/Xathr/Multiversion

**Last brought in line with:** commit `f590c7a` of 15 December 2026
("Market screenshots for 26.4 and Pumpkin 0.3.0").

## Bringing in a newer version of the plugin

Copied over as they are (these must stay identical to the plugin's):

- `src/translate/` except `mod.rs` and `v26_4/`
- `src/proto/` except `version.rs`
- `src/color.rs`, `src/key_exchange.rs`, `src/platform.rs`, `src/status.rs`
- `lang/`

Kept as Titan's own, with the plugin's changes merged in by hand:

| File | What is different here |
|---|---|
| `src/lib.rs` | No plugin entry point; logging goes through the server |
| `src/conn.rs` | Login behind a proxy (`proxy_secret`); wording of a few messages |
| `src/config.rs` | The `proxy_secret` setting |
| `src/auth.rs`, `src/crypto.rs` | The account check is made by the server, not over WASI |
| `src/i18n.rs` | A lock so its tests do not race |
| `src/proto/version.rs` | Knows 26.4.1 (protocol 779) as the server's version |
| `src/translate/mod.rs` | The 26.4.1 step; translators are `Send` |
| `src/translate/v26_4/` | Titan only: 26.4.1 to 26.4 |

Not used here (they belong to the plugin's own proxy, updater and setup):
`banner.rs`, `bedrock_log.rs`, `http.rs`, `net/`, `port_finder.rs`,
`proxy.rs`, `ratelimit.rs`, `report.rs`, `setup_check.rs`, `update.rs`,
`updater.rs`.

Afterwards: `cargo test --release -p titan-multiversion -p titan-server`,
and change the commit named at the top of this file.
