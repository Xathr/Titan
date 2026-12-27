# The proxy's Java bridge

This folder holds the one part of Titan Proxy that is not Rust: the bridge that lets
plugins made for Velocity run (`java_plugins = true` in `titan-proxy.toml`). Plugins are
Java, and what they are written against (the Velocity API) is Java, so the code that stands
in for Velocity has to be too. Everything else is in `src/java.rs`.

- `src/titan/proxy/` is the source.
- `services/` names the class through which plugins' logging reaches the proxy's log.
- `titan-proxy-bridge.jar` is the two built together. It is kept here, built, so that
  building the proxy needs no Java; the proxy carries it inside itself and writes it to
  `libraries` when Velocity plugins are turned on.

## Building it again

Only needed after changing the source. It takes a JDK of version 25 or newer, and the
libraries listed in `../data/java_libraries.txt` in a folder (the proxy fetches them into
`libraries` the first time Velocity plugins are turned on).

```bash
javac --release 25 -d build -cp "path/to/libraries/*" $(find src -name "*.java")
```
```bash
cp -r services/META-INF build/
```
```bash
jar cf titan-proxy-bridge.jar -C build .
```

## How it works

The proxy starts Java inside itself and calls `Host.start` with the plugins folder. Each
jar with a `velocity-plugin.json` is a plugin: it is made by handing its constructor what
it asks for (the proxy, a logger, the folder for its files), as Velocity does, and its
`@Subscribe` methods then hear events. The proxy calls into `Host` when a player comes,
goes, lands on a server or types a command; plugins reach the proxy through `Backend`,
whose calls `src/java.rs` registers. What the bridge has no answer for returns nothing,
and the log says once what was asked for.
