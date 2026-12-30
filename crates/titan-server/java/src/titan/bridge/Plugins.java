package titan.bridge;

import java.io.File;
import java.io.InputStream;
import java.lang.reflect.Constructor;
import java.lang.reflect.Method;
import java.util.ArrayList;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import java.util.Set;
import java.util.concurrent.ConcurrentHashMap;
import java.util.jar.JarFile;
import java.util.zip.ZipEntry;
import org.bukkit.command.Command;
import org.bukkit.command.PluginCommand;
import org.bukkit.event.Event;
import org.bukkit.event.EventHandler;
import org.bukkit.event.HandlerList;
import org.bukkit.event.Listener;
import org.bukkit.permissions.Permission;
import org.bukkit.plugin.EventExecutor;
import org.bukkit.plugin.Plugin;
import org.bukkit.plugin.PluginDescriptionFile;
import org.bukkit.plugin.PluginManager;
import org.bukkit.plugin.RegisteredListener;
import org.bukkit.plugin.java.JavaPlugin;

/** The plugins there are, and the events they listen for. */
public final class Plugins {
    private final Map<String, Plugin> byName = new LinkedHashMap<>();
    private final Map<String, Permission> permissions = new ConcurrentHashMap<>();
    private final Set<String> broken = new java.util.HashSet<>();
    private final Set<Class<? extends org.bukkit.plugin.PluginLoader>> loaders = new java.util.HashSet<>();
    /**
     * What plugins are handed as the plugin manager: Bukkit's own class of that name, which hands
     * every call on to this one (as it does to Paper's on a Paper server). Plugins look inside
     * that class for the command map and the permission tables, so it has to be the real one.
     */
    final PluginManager api;

    Plugins() {
        org.bukkit.plugin.SimplePluginManager real = new org.bukkit.plugin.SimplePluginManager(Host.server, Host.commands);
        real.paperPluginManager = Stub.of(PluginManager.class, this);
        api = real;
    }

    /** Reads every plugin jar of a folder, in an order that puts each after those it depends on. */
    void loadAll(File folder) {
        File[] jars = folder.listFiles((dir, name) -> name.endsWith(".jar"));
        if (jars != null) {
            loadJars(List.of(jars));
        }
    }

    /** Reads the given plugin jars, in an order that puts each after those it depends on. */
    private void loadJars(List<File> jars) {
        Map<String, PluginLoader> waiting = new LinkedHashMap<>();
        for (File jar : jars) {
            try (JarFile zip = new JarFile(jar)) {
                // A plugin made for Paper says so in a file of its own; where it has both, the other
                // one often only leads to a notice that Paper is needed.
                ZipEntry entry = zip.getEntry("paper-plugin.yml");
                if (entry == null) {
                    entry = zip.getEntry("plugin.yml");
                }
                if (entry == null) {
                    Host.backend.log(1, jar.getName() + " is not a Bukkit or Paper plugin (it has no plugin.yml)");
                    continue;
                }
                PluginDescriptionFile description;
                try (InputStream in = zip.getInputStream(entry)) {
                    description = new PluginDescriptionFile(in);
                }
                PluginLoader made = new PluginLoader(jar, description, new File(jar.getParentFile(), description.getName()));
                // A Paper plugin may name a class that lists its libraries and one that runs before it is made.
                if (entry.getName().equals("paper-plugin.yml")) {
                    try (InputStream in = zip.getInputStream(entry)) {
                        if (new org.yaml.snakeyaml.Yaml().load(in) instanceof Map<?, ?> all) {
                            made.librariesBy = all.get("loader") instanceof String s ? s : null;
                            made.bootstrapBy = all.get("bootstrapper") instanceof String s ? s : null;
                            // (A Paper plugin names the plugins it goes with here, each with whether it must be there.)
                            if (all.get("dependencies") instanceof Map<?, ?> kinds && kinds.get("server") instanceof Map<?, ?> others) {
                                for (Map.Entry<?, ?> other : others.entrySet()) {
                                    boolean must = other.getValue() instanceof Map<?, ?> how && Boolean.TRUE.equals(how.get("required"));
                                    (must ? made.needs : made.wishes).add(String.valueOf(other.getKey()));
                                }
                            }
                        }
                    }
                }
                made.needs.addAll(description.getDepend());
                made.wishes.addAll(description.getSoftDepend());
                waiting.put(description.getName(), made);
            } catch (Throwable t) {
                Host.backend.log(2, "Could not read " + jar.getName() + ": " + t);
            }
        }
        List<PluginLoader> order = new ArrayList<>();
        Set<String> placed = new java.util.HashSet<>();
        while (!waiting.isEmpty()) {
            PluginLoader next = null;
            for (PluginLoader l : waiting.values()) {
                boolean ready = true;
                for (String need : l.needs) {
                    ready &= placed.contains(need) || !waiting.containsKey(need);
                }
                for (String wish : l.wishes) {
                    ready &= !waiting.containsKey(wish);
                }
                if (ready) {
                    next = l;
                    break;
                }
            }
            if (next == null) {
                next = waiting.values().iterator().next(); // a ring of plugins waiting on each other: one has to go first
            }
            waiting.remove(next.description.getName());
            placed.add(next.description.getName());
            order.add(next);
        }
        // Every one is made before any is loaded, as Paper does it: some have a word with another as they are made.
        List<JavaPlugin> made = new ArrayList<>();
        for (PluginLoader loader : order) {
            String name = loader.description.getName();
            List<String> missing = new ArrayList<>(loader.needs);
            missing.removeIf(byName::containsKey);
            if (!missing.isEmpty()) {
                Host.backend.log(2, name + " needs " + String.join(", ", missing) + ", which is not here; it is left out");
                continue;
            }
            try {
                loader.libraries();
                JavaPlugin plugin = loader.make();
                byName.put(name, plugin);
                // The permissions it names, with who has each to begin with.
                for (Permission permission : loader.description.getPermissions()) {
                    permissions.putIfAbsent(permission.getName().toLowerCase(java.util.Locale.ROOT), permission);
                }
                addCommands(plugin);
                made.add(plugin);
            } catch (Throwable t) {
                // (One that would not load is not started either.)
                broken.add(name);
                Host.failed(name, "loading", t);
            }
        }
        for (JavaPlugin plugin : made) {
            try {
                plugin.onLoad();
            } catch (Throwable t) {
                broken.add(plugin.getName());
                Host.failed(plugin, "loading", t);
            }
        }
    }

    private void addCommands(JavaPlugin plugin) throws Exception {
        Map<String, Map<String, Object>> commands = plugin.getDescription().getCommands();
        if (commands == null) {
            return;
        }
        Constructor<PluginCommand> make = PluginCommand.class.getDeclaredConstructor(String.class, Plugin.class);
        make.setAccessible(true);
        for (Map.Entry<String, Map<String, Object>> e : commands.entrySet()) {
            PluginCommand command = make.newInstance(e.getKey(), plugin);
            Map<String, Object> said = e.getValue() == null ? Map.of() : e.getValue();
            if (said.get("description") != null) {
                command.setDescription(said.get("description").toString());
            }
            if (said.get("usage") != null) {
                command.setUsage(said.get("usage").toString());
            }
            if (said.get("permission") != null) {
                command.setPermission(said.get("permission").toString());
            }
            Object aliases = said.get("aliases");
            if (aliases instanceof List<?> list) {
                List<String> names = new ArrayList<>();
                list.forEach(a -> names.add(a.toString()));
                command.setAliases(names);
            } else if (aliases != null) {
                command.setAliases(List.of(aliases.toString()));
            }
            Host.commands.register(plugin.getName(), command);
        }
    }

    void enableAll() {
        for (Plugin plugin : new ArrayList<>(byName.values())) {
            enablePlugin(plugin);
        }
    }

    void disableAll() {
        List<Plugin> all = new ArrayList<>(byName.values());
        java.util.Collections.reverse(all);
        for (Plugin plugin : all) {
            disablePlugin(plugin);
        }
    }

    // ---- What plugins ask of the plugin manager ----

    public Plugin getPlugin(String name) {
        return byName.get(name);
    }

    public Plugin[] getPlugins() {
        return byName.values().toArray(new Plugin[0]);
    }

    public boolean isPluginEnabled(String name) {
        Plugin p = byName.get(name);
        return p != null && p.isEnabled();
    }

    public boolean isPluginEnabled(Plugin plugin) {
        return plugin != null && plugin.isEnabled();
    }

    public void enablePlugin(Plugin plugin) {
        if (plugin.isEnabled() || !(plugin instanceof JavaPlugin java) || broken.contains(plugin.getName())) {
            return;
        }
        try {
            Host.backend.log(0, "Enabling " + plugin.getName() + " " + plugin.getDescription().getVersion());
            Method set = JavaPlugin.class.getDeclaredMethod("setEnabled", boolean.class);
            set.setAccessible(true);
            set.invoke(java, true);
        } catch (Throwable t) {
            Host.failed(plugin, "being enabled", t);
        }
        // Other plugins are told (some set themselves up for the ones they work with as each comes on).
        if (plugin.isEnabled()) {
            // (And the commands it asked to add the newer way are gathered.)
            Lifecycle.tell();
            callEvent(new org.bukkit.event.server.PluginEnableEvent(plugin));
        }
    }

    public void disablePlugin(Plugin plugin) {
        if (!plugin.isEnabled() || !(plugin instanceof JavaPlugin java)) {
            return;
        }
        callEvent(new org.bukkit.event.server.PluginDisableEvent(plugin));
        try {
            Method set = JavaPlugin.class.getDeclaredMethod("setEnabled", boolean.class);
            set.setAccessible(true);
            set.invoke(java, false);
        } catch (Throwable t) {
            Host.failed(plugin, "being disabled", t);
        }
        Host.scheduler.cancelTasks(plugin);
        HandlerList.unregisterAll(plugin);
        Host.listening();
    }

    public void disablePlugins() {
        disableAll();
    }

    /** A kind of jar Titan knows how to load; {@link LoaderService} is the one it uses. */
    public void registerInterface(Class<? extends org.bukkit.plugin.PluginLoader> loader) {
        if (loader == null) {
            throw new IllegalArgumentException("Plugin loader cannot be null");
        }
        loaders.add(loader);
    }

    public Plugin[] loadPlugins(File directory) {
        if (directory == null) {
            throw new IllegalArgumentException("Plugin directory cannot be null");
        }
        loadAll(directory);
        return getPlugins();
    }

    public Plugin[] loadPlugins(File[] directories) {
        if (directories == null) {
            throw new IllegalArgumentException("Plugin directories cannot be null");
        }
        for (File one : directories) {
            if (one != null) {
                loadPlugins(one);
            }
        }
        return getPlugins();
    }

    /** Loads and enables one jar from the plugins folder, as a plugin manager does on request. */
    public Plugin loadPlugin(File file) throws org.bukkit.plugin.InvalidPluginException {
        if (file == null || !file.isFile() || !file.getName().endsWith(".jar")) {
            throw new org.bukkit.plugin.InvalidPluginException("Not a plugin jar");
        }
        String name;
        try (JarFile zip = new JarFile(file)) {
            ZipEntry entry = zip.getEntry("paper-plugin.yml");
            if (entry == null) {
                entry = zip.getEntry("plugin.yml");
            }
            if (entry == null) {
                throw new org.bukkit.plugin.InvalidPluginException(file.getName() + " has no plugin.yml");
            }
            try (InputStream in = zip.getInputStream(entry)) {
                name = new PluginDescriptionFile(in).getName();
            }
        } catch (java.io.IOException | org.bukkit.plugin.InvalidDescriptionException e) {
            throw new org.bukkit.plugin.InvalidPluginException(file.getName() + ": " + e.getMessage(), e);
        }
        Plugin already = byName.get(name);
        if (already != null) {
            return already;
        }
        loadJars(List.of(file));
        Plugin loaded = byName.get(name);
        if (loaded == null) {
            throw new org.bukkit.plugin.InvalidPluginException(file.getName() + " could not be loaded");
        }
        enablePlugin(loaded);
        return loaded;
    }

    public void clearPlugins() {
        disableAll();
        byName.clear();
        permissions.clear();
        broken.clear();
        subscribed.clear();
    }

    public void addPermissions(List<Permission> toAdd) {
        if (toAdd == null) {
            return;
        }
        for (Permission one : toAdd) {
            if (one != null) {
                addPermission(one);
            }
        }
    }

    public void clearPermissions() {
        permissions.clear();
    }

    /** Whether the second plugin is one the first relies on, directly or through another. */
    public boolean isTransitiveDependency(io.papermc.paper.plugin.configuration.PluginMeta plugin, io.papermc.paper.plugin.configuration.PluginMeta possibleDependency) {
        if (plugin == null || possibleDependency == null) {
            return false;
        }
        return dependsOn(plugin, possibleDependency.getName(), new java.util.HashSet<>());
    }

    private boolean dependsOn(io.papermc.paper.plugin.configuration.PluginMeta plugin, String target, Set<String> seen) {
        if (!seen.add(plugin.getName())) {
            return false;
        }
        List<String> names = new ArrayList<>(plugin.getPluginDependencies());
        names.addAll(plugin.getPluginSoftDependencies());
        for (String name : names) {
            if (name.equalsIgnoreCase(target)) {
                return true;
            }
            Plugin other = byName.get(name);
            if (other != null && dependsOn(other.getDescription(), target, seen)) {
                return true;
            }
        }
        return false;
    }

    public void registerEvents(Listener listener, Plugin plugin) {
        for (Class<?> c = listener.getClass(); c != null && c != Object.class; c = c.getSuperclass()) {
            for (Method method : c.getDeclaredMethods()) {
                EventHandler how = method.getAnnotation(EventHandler.class);
                if (how == null || method.isBridge() || method.isSynthetic() || method.getParameterCount() != 1 || !Event.class.isAssignableFrom(method.getParameterTypes()[0])) {
                    continue;
                }
                Class<? extends Event> kind = method.getParameterTypes()[0].asSubclass(Event.class);
                method.setAccessible(true);
                EventExecutor run = (l, event) -> {
                    if (kind.isInstance(event)) {
                        try {
                            method.invoke(l, event);
                        } catch (java.lang.reflect.InvocationTargetException e) {
                            throw new org.bukkit.event.EventException(e.getCause());
                        } catch (Throwable t) {
                            throw new org.bukkit.event.EventException(t);
                        }
                    }
                };
                registerEvent(kind, listener, how.priority(), run, plugin, how.ignoreCancelled());
            }
        }
    }

    public void registerEvent(Class<? extends Event> kind, Listener listener, org.bukkit.event.EventPriority priority, EventExecutor run, Plugin plugin) {
        registerEvent(kind, listener, priority, run, plugin, false);
    }

    public void registerEvent(Class<? extends Event> kind, Listener listener, org.bukkit.event.EventPriority priority, EventExecutor run, Plugin plugin, boolean ignoreCancelled) {
        HandlerList handlers = handlersOf(kind);
        if (handlers == null) {
            Host.backend.log(1, plugin.getName() + " listens for " + kind.getSimpleName() + ", which cannot be listened for");
            return;
        }
        handlers.register(new RegisteredListener(listener, run, priority, plugin, ignoreCancelled));
        More.HEARD.add(kind.getName());
        Host.listening();
    }

    private static HandlerList handlersOf(Class<?> kind) {
        for (Class<?> c = kind; c != null && Event.class.isAssignableFrom(c); c = c.getSuperclass()) {
            try {
                Method get = c.getDeclaredMethod("getHandlerList");
                get.setAccessible(true);
                return (HandlerList) get.invoke(null);
            } catch (NoSuchMethodException e) {
                // its parent's
            } catch (Throwable t) {
                return null;
            }
        }
        return null;
    }

    public void callEvent(Event event) {
        for (RegisteredListener listener : event.getHandlers().getRegisteredListeners()) {
            if (!listener.getPlugin().isEnabled()) {
                continue;
            }
            try {
                listener.callEvent(event);
            } catch (Throwable t) {
                Host.failed(listener.getPlugin(), "handling " + event.getEventName(), t.getCause() != null ? t.getCause() : t);
            }
        }
    }

    public Permission getPermission(String name) {
        return permissions.get(name.toLowerCase(java.util.Locale.ROOT));
    }

    public void addPermission(Permission permission) {
        permissions.put(permission.getName().toLowerCase(java.util.Locale.ROOT), permission);
    }

    public void removePermission(Permission permission) {
        permissions.remove(permission.getName().toLowerCase(java.util.Locale.ROOT));
    }

    public void removePermission(String name) {
        permissions.remove(name.toLowerCase(java.util.Locale.ROOT));
    }

    public Set<Permission> getPermissions() {
        return new java.util.HashSet<>(permissions.values());
    }

    /** The permissions somebody has without being given them: an operator's, or anybody else's. */
    public Set<Permission> getDefaultPermissions(boolean op) {
        Set<Permission> out = new java.util.HashSet<>();
        for (Permission one : permissions.values()) {
            if (one.getDefault().getValue(op)) {
                out.add(one);
            }
        }
        return out;
    }

    // Who is to be told when a permission changes: kept, as plugins that manage permissions ask for it back.
    private final Map<String, Map<org.bukkit.permissions.Permissible, Boolean>> subscribed = new ConcurrentHashMap<>();

    private Map<org.bukkit.permissions.Permissible, Boolean> subscribers(String key) {
        return subscribed.computeIfAbsent(key, k -> java.util.Collections.synchronizedMap(new java.util.WeakHashMap<>()));
    }

    public void recalculatePermissionDefaults(Permission permission) { }
    public void subscribeToPermission(String name, org.bukkit.permissions.Permissible who) { subscribers(name.toLowerCase(java.util.Locale.ROOT)).put(who, true); }
    public void unsubscribeFromPermission(String name, org.bukkit.permissions.Permissible who) { subscribers(name.toLowerCase(java.util.Locale.ROOT)).remove(who); }
    public Set<org.bukkit.permissions.Permissible> getPermissionSubscriptions(String name) { return Set.copyOf(subscribers(name.toLowerCase(java.util.Locale.ROOT)).keySet()); }
    public void subscribeToDefaultPerms(boolean op, org.bukkit.permissions.Permissible who) { subscribers(op ? " op" : " all").put(who, true); }
    public void unsubscribeFromDefaultPerms(boolean op, org.bukkit.permissions.Permissible who) { subscribers(op ? " op" : " all").remove(who); }
    public Set<org.bukkit.permissions.Permissible> getDefaultPermSubscriptions(boolean op) { return Set.copyOf(subscribers(op ? " op" : " all").keySet()); }

    public boolean useTimings() {
        return false;
    }

    /** Whether a command of a plugin, and so worth telling the server of. */
    static boolean ours(Command command) {
        // (Not the few the API itself puts in every command map, which Titan has its own of.)
        return command instanceof PluginCommand || command instanceof org.bukkit.command.PluginIdentifiableCommand || command.getClass().getClassLoader() instanceof PluginLoader;
    }
}
