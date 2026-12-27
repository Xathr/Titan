# The Java bridge

This folder holds the one part of Titan that is not Rust: the bridge that lets plugins made
for Paper, Spigot and Bukkit run (`java_plugins = true` in `titan.toml`). Plugins are Java,
and what they are written against (the Bukkit and Paper API) is Java, so the code that
stands in for the game's server has to be too. Everything else is in `src/java.rs`.

- `src/titan/bridge/` is the source.
- `services/` names the classes the Paper API looks up for itself when it starts.
- `titan-bridge.jar` is the two built together. It is kept here, built, so that building
  Titan needs no Java; Titan carries it inside itself and writes it to `libraries` when
  Java plugins are turned on.

## Building it again

Only needed after changing the source. It takes a JDK of version 25 or newer, and the
libraries listed in `../data/java_libraries.txt` in a folder (Titan fetches them into
`libraries` the first time Java plugins are turned on, so a server folder has them).

```bash
javac --release 25 -d build -cp "path/to/libraries/*" $(find src -name "*.java")
```
```bash
cp -r services/META-INF build/
```
```bash
jar cf titan-bridge.jar -C build .
```

## How it works

Titan loads the Java runtime into its own process and calls `titan.bridge.Host` when
something happens: the server starts or stops, a tick passes, a player joins or leaves,
says something, or types a command. Plugins reach Titan through `titan.bridge.Backend`,
whose methods are native calls into `src/java.rs`.

The game's interfaces are very large (`Player` alone has hundreds of methods). `Stub`
stands in for them: a call goes to the method of the same name on Titan's own class if it
has one, and otherwise gives back nothing and says so once in the log. So a plugin that
uses only what Titan has runs, and the log shows what a plugin wanted that is not there yet.
