package titan.proxy;

import com.google.gson.JsonElement;
import com.google.gson.JsonObject;
import com.google.gson.JsonParser;
import com.google.inject.AbstractModule;
import com.google.inject.Guice;
import com.velocitypowered.api.command.CommandManager;
import com.velocitypowered.api.event.EventManager;
import com.velocitypowered.api.plugin.PluginContainer;
import com.velocitypowered.api.plugin.PluginDescription;
import com.velocitypowered.api.plugin.PluginManager;
import com.velocitypowered.api.plugin.annotation.DataDirectory;
import com.velocitypowered.api.plugin.meta.PluginDependency;
import com.velocitypowered.api.proxy.ProxyServer;
import com.velocitypowered.api.proxy.messages.ChannelIdentifier;
import com.velocitypowered.api.proxy.messages.MinecraftChannelIdentifier;
import java.io.File;
import java.io.InputStreamReader;
import java.net.URL;
import java.net.URLClassLoader;
import java.nio.charset.StandardCharsets;
import java.nio.file.Path;
import java.util.ArrayList;
import java.util.Collection;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import java.util.Optional;
import java.util.concurrent.ExecutorService;
import java.util.jar.JarFile;
import java.util.zip.ZipEntry;

/**
 * The Velocity plugins: each a jar with a `velocity-plugin.json` that names it and its main
 * class. One is made by handing its constructor what it asks for (the proxy, a logger, the
 * folder for its files), as Velocity does, and then hears events like any listener.
 */
public final class Plugins {
    /** A plugin: what its file says of it, and the plugin itself once it is made. */
    public static final class Held {
        final String id;
        final JsonObject about;
        final File file;
        final LoaderOf loader;
        Object instance;
        boolean failed;
        final PluginContainer api = Stub.of(PluginContainer.class, this);
        final PluginDescription description = Stub.of(PluginDescription.class, new About());

        Held(JsonObject about, File file, LoaderOf loader) {
            this.id = about.get("id").getAsString();
            this.about = about;
            this.file = file;
            this.loader = loader;
        }

        private Optional<String> word(String key) { JsonElement e = about.get(key); return e == null || e.isJsonNull() || e.getAsString().isEmpty() ? Optional.empty() : Optional.of(e.getAsString()); }
        String shown() { return word("name").orElse(id); }
        public PluginDescription getDescription() { return description; }
        public Optional<?> getInstance() { return Optional.ofNullable(instance); }
        public ExecutorService getExecutorService() { return Host.scheduler.pool; }

        /** What the plugin says of itself. */
        public final class About {
            public String getId() { return id; }
            public Optional<String> getName() { return word("name"); }
            public Optional<String> getVersion() { return word("version"); }
            public Optional<String> getDescription() { return word("description"); }
            public Optional<String> getUrl() { return word("url"); }
            public Optional<Path> getSource() { return Optional.of(file.toPath()); }

            public List<String> getAuthors() {
                List<String> out = new ArrayList<>();
                if (about.has("authors")) {
                    about.getAsJsonArray("authors").forEach(a -> out.add(a.getAsString()));
                }
                return out;
            }

            public Collection<PluginDependency> getDependencies() {
                List<PluginDependency> out = new ArrayList<>();
                needs(true).forEach(n -> out.add(new PluginDependency(n, null, false)));
                needs(false).forEach(n -> out.add(new PluginDependency(n, null, true)));
                return out;
            }

            public Optional<PluginDependency> getDependency(String other) { return getDependencies().stream().filter(d -> d.getId().equals(other)).findFirst(); }

            public Collection<String> getProvidedIds() {
                List<String> out = new ArrayList<>();
                if (about.has("provides")) {
                    about.getAsJsonArray("provides").forEach(p -> out.add(p.getAsString()));
                }
                return out;
            }
        }

        /** The plugins this one must have (or would use if they are here). */
        List<String> needs(boolean must) {
            List<String> out = new ArrayList<>();
            if (about.has("dependencies")) {
                for (JsonElement e : about.getAsJsonArray("dependencies")) {
                    JsonObject d = e.getAsJsonObject();
                    boolean optional = d.has("optional") && d.get("optional").getAsBoolean();
                    if (optional != must) {
                        out.add(d.get("id").getAsString());
                    }
                }
            }
            return out;
        }
    }

    /** A plugin's classes: its own jar's, then the API's, then those of the plugins loaded before it. */
    static final class LoaderOf extends URLClassLoader {
        private static final List<LoaderOf> ALL = new java.util.concurrent.CopyOnWriteArrayList<>();

        LoaderOf(File jar) throws Exception {
            super(new URL[] {jar.toURI().toURL()}, Plugins.class.getClassLoader());
            ALL.add(this);
        }

        void add(Path jar) throws Exception { addURL(jar.toUri().toURL()); }

        @Override
        protected Class<?> loadClass(String name, boolean resolve) throws ClassNotFoundException {
            try {
                return super.loadClass(name, resolve);
            } catch (ClassNotFoundException mine) {
                for (LoaderOf other : ALL) {
                    if (other != this) {
                        try {
                            return other.own(name);
                        } catch (ClassNotFoundException e) {
                            // the next
                        }
                    }
                }
                throw mine;
            }
        }

        private Class<?> own(String name) throws ClassNotFoundException {
            synchronized (getClassLoadingLock(name)) {
                Class<?> found = findLoadedClass(name);
                return found != null ? found : findClass(name);
            }
        }
    }

    final Map<String, Held> byId = new LinkedHashMap<>();
    final java.util.Set<String> channels = java.util.concurrent.ConcurrentHashMap.newKeySet();
    final PluginManager api = Stub.of(PluginManager.class, this);

    /** Plugin channels registered by the plugins, by their id. */
    public void register(ChannelIdentifier... channels) {
        for (ChannelIdentifier one : channels) {
            this.channels.add(one.getId());
        }
    }

    public void unregister(ChannelIdentifier... channels) {
        for (ChannelIdentifier one : channels) {
            this.channels.remove(one.getId());
        }
    }

    public boolean isRegistered(ChannelIdentifier channel) { return channels.contains(channel.getId()); }

    public static MinecraftChannelIdentifier forDefaultNamespace(String name) { return MinecraftChannelIdentifier.forDefaultNamespace(name); }
    public static MinecraftChannelIdentifier create(String namespace, String name) { return MinecraftChannelIdentifier.create(namespace, name); }
    public static MinecraftChannelIdentifier from(String id) { return MinecraftChannelIdentifier.from(id); }

    public Optional<PluginContainer> getPlugin(String id) { Held one = byId.get(id); return one == null ? Optional.empty() : Optional.of(one.api); }
    public Collection<PluginContainer> getPlugins() { List<PluginContainer> out = new ArrayList<>(); byId.values().forEach(h -> out.add(h.api)); return out; }
    public boolean isLoaded(String id) { return byId.containsKey(id); }
    public boolean hasPlugin(String id) { return isLoaded(id); }

    private Held held(Object instance) {
        for (Held one : byId.values()) {
            if (one.instance == instance || one.api == instance) {
                return one;
            }
        }
        return null;
    }

    public Optional<PluginContainer> fromInstance(Object instance) { Held one = held(instance); return one == null ? Optional.empty() : Optional.of(one.api); }
    public PluginContainer ensurePluginContainer(Object instance) { return fromInstance(instance).orElseThrow(() -> new IllegalArgumentException("That is not a plugin")); }
    String nameOf(Object instance) { Held one = held(instance); return one == null ? "" : one.shown(); }

    public void addToClasspath(Object plugin, Path jar) {
        Held one = held(plugin);
        if (one != null) {
            try {
                one.loader.add(jar);
            } catch (Exception e) {
                throw new IllegalArgumentException(e);
            }
        }
    }

    /** Reads every jar of the folder, makes each plugin after those it needs, and has it listen. */
    void loadAll(File folder) {
        File[] jars = folder.listFiles((dir, name) -> name.endsWith(".jar"));
        if (jars == null) {
            return;
        }
        Map<String, Held> waiting = new LinkedHashMap<>();
        for (File jar : jars) {
            try (JarFile zip = new JarFile(jar)) {
                ZipEntry entry = zip.getEntry("velocity-plugin.json");
                if (entry == null) {
                    Host.backend.log(1, jar.getName() + " is not a Velocity plugin (it has no velocity-plugin.json)");
                    continue;
                }
                JsonObject about;
                try (InputStreamReader in = new InputStreamReader(zip.getInputStream(entry), StandardCharsets.UTF_8)) {
                    about = JsonParser.parseReader(in).getAsJsonObject();
                }
                Held held = new Held(about, jar, new LoaderOf(jar));
                waiting.put(held.id, held);
            } catch (Throwable t) {
                Host.backend.log(2, "Could not read " + jar.getName() + ": " + t);
            }
        }
        while (!waiting.isEmpty()) {
            Held next = null;
            for (Held one : waiting.values()) {
                boolean ready = true;
                for (String need : one.needs(true)) {
                    ready &= !waiting.containsKey(need);
                }
                for (String wish : one.needs(false)) {
                    ready &= !waiting.containsKey(wish);
                }
                if (ready) {
                    next = one;
                    break;
                }
            }
            if (next == null) {
                next = waiting.values().iterator().next(); // a ring of plugins waiting on each other: one has to go first
            }
            waiting.remove(next.id);
            List<String> missing = new ArrayList<>(next.needs(true));
            missing.removeIf(n -> byId.containsKey(n) && !byId.get(n).failed);
            if (!missing.isEmpty()) {
                Host.backend.log(2, next.shown() + " needs " + String.join(", ", missing) + ", which is not here; it is left out");
                continue;
            }
            byId.put(next.id, next);
            make(next, folder);
        }
    }

    private void make(Held held, File folder) {
        try {
            Class<?> main = Class.forName(held.about.get("main").getAsString(), true, held.loader);
            Path data = new File(folder, held.id).toPath();
            held.instance = Guice.createInjector(new AbstractModule() {
                @Override
                protected void configure() {
                    bind(ProxyServer.class).toInstance(Host.proxy.api);
                    bind(PluginManager.class).toInstance(api);
                    bind(EventManager.class).toInstance(Host.proxy.events);
                    bind(CommandManager.class).toInstance(Host.proxy.commandManager);
                    bind(PluginContainer.class).toInstance(held.api);
                    bind(PluginDescription.class).toInstance(held.description);
                    bind(org.slf4j.Logger.class).toInstance(org.slf4j.LoggerFactory.getLogger(held.shown()));
                    bind(net.kyori.adventure.text.logger.slf4j.ComponentLogger.class).toInstance(net.kyori.adventure.text.logger.slf4j.ComponentLogger.logger(held.shown()));
                    bind(Path.class).annotatedWith(DataDirectory.class).toInstance(data);
                    bind(ExecutorService.class).toInstance(Host.scheduler.pool);
                }
            }).getInstance(main);
            Host.events.register(held.instance, held.instance);
            Host.backend.log(0, "Loaded " + held.shown() + held.description.getVersion().map(v -> " " + v).orElse(""));
        } catch (Throwable t) {
            held.failed = true;
            Host.failed(held.shown(), "being loaded", t);
        }
    }
}
