package titan.bridge;

import java.io.File;
import java.util.HashMap;
import java.util.Map;
import java.util.UUID;
import java.util.concurrent.ConcurrentHashMap;
import java.util.logging.Handler;
import java.util.logging.Level;
import java.util.logging.LogRecord;
import java.util.logging.Logger;
import org.bukkit.Bukkit;
import org.bukkit.command.Command;
import org.bukkit.command.CommandSender;
import org.bukkit.command.SimpleCommandMap;
import org.bukkit.event.player.AsyncPlayerChatEvent;
import org.bukkit.event.player.PlayerCommandPreprocessEvent;
import org.bukkit.event.player.PlayerJoinEvent;
import org.bukkit.event.player.PlayerQuitEvent;
import org.bukkit.event.server.ServerLoadEvent;
import org.bukkit.plugin.Plugin;

/**
 * Where Titan and Java plugins meet. Titan calls the static methods here (start, tick, a player
 * joined, a command was typed); plugins reach Titan through {@link Backend}. Everything Titan
 * calls is done one at a time, as plugins expect of the game's main thread.
 */
public final class Host {
    static Backend backend;
    static TitanServer serverImpl;
    static org.bukkit.Server server;
    static Plugins plugins;
    static Scheduler scheduler;
    static TitanConsole console;
    static TitanWorld world;
    static SimpleCommandMap commands;
    static File folder;
    static volatile boolean stopping;
    static volatile int ticks;
    static final Map<UUID, TitanPlayer> players = new ConcurrentHashMap<>();
    private static final Object TURN = new Object();
    private static volatile Thread holder;

    private Host() { }

    /** Whether the calling thread is the one Titan is calling in on now. */
    static boolean onMain() {
        return holder == Thread.currentThread();
    }

    static void failed(Object plugin, String doing, Throwable t) {
        String name = plugin instanceof Plugin p ? p.getName() : String.valueOf(plugin);
        // (What went wrong, not the wrapping that calling it by name puts round it.)
        while ((t instanceof java.lang.reflect.InvocationTargetException || t instanceof ExceptionInInitializerError) && t.getCause() != null) {
            t = t.getCause();
        }
        StringBuilder trace = new StringBuilder();
        for (Throwable at = t; at != null; at = at.getCause()) {
            if (at != t) {
                trace.append("\n  because of ").append(at);
            }
            StackTraceElement[] frames = at.getStackTrace();
            for (int i = 0; i < Math.min(6, frames.length); i++) {
                trace.append("\n    at ").append(frames[i]);
            }
        }
        backend.log(2, "The Java plugin " + name + " failed while " + doing + ": " + t + trace);
    }

    /** What a permission no plugin has said anything about is taken as: not given. */
    static boolean allowedByDefault(String permission) {
        org.bukkit.permissions.Permission known = plugins.getPermission(permission);
        return known != null && known.getDefault().getValue(false);
    }

    static void announce(Command command) {
        backend.registerCommand(command.getName(), command.getDescription());
        for (String alias : command.getAliases()) {
            backend.registerCommand(alias, command.getDescription());
        }
    }

    /** Starts the bridge with native calls into Titan; the server calls this. */
    public static void start(String pluginFolder) {
        start(new Native(), pluginFolder);
    }

    public static void start(Backend to, String pluginFolder) {
        synchronized (TURN) {
            holder = Thread.currentThread();
            backend = to;
            folder = new File(pluginFolder);
            // What plugins log goes to the server's log, under their name.
            Logger root = Logger.getLogger("");
            for (Handler h : root.getHandlers()) {
                root.removeHandler(h);
            }
            root.addHandler(new Handler() {
                @Override
                public void publish(LogRecord record) {
                    int level = record.getLevel().intValue() >= Level.SEVERE.intValue() ? 2 : record.getLevel().intValue() >= Level.WARNING.intValue() ? 1 : 0;
                    String who = record.getLoggerName() == null || record.getLoggerName().isEmpty() || record.getLoggerName().equals("Titan") ? "" : "[" + record.getLoggerName() + "] ";
                    String text = record.getMessage();
                    if (record.getParameters() != null && text != null) {
                        try {
                            text = java.text.MessageFormat.format(text, record.getParameters());
                        } catch (IllegalArgumentException e) {
                            // as it is
                        }
                    }
                    if (record.getThrown() != null) {
                        text = text + ": " + record.getThrown();
                    }
                    backend.log(level, who + text);
                }

                @Override
                public void flush() { }

                @Override
                public void close() { }
            });
            scheduler = new Scheduler();
            plugins = new Plugins();
            console = new TitanConsole();
            world = new TitanWorld();
            serverImpl = new TitanServer();
            server = serverImpl.api;
            commands = new SimpleCommandMap(server, new HashMap<>());
            Bukkit.setServer(server);
            for (String line : backend.online()) {
                String[] parts = line.split(" ");
                UUID id = UUID.fromString(parts[1]);
                players.put(id, new TitanPlayer(parts[0], id));
            }
            plugins.loadAll(folder);
            plugins.enableAll();
            plugins.callEvent(new ServerLoadEvent(ServerLoadEvent.LoadType.STARTUP));
            holder = null;
        }
    }

    public static int count() {
        return plugins == null ? 0 : plugins.getPlugins().length;
    }

    /** The names of the plugins there are, each with its version and whether it is on. */
    public static String[] list() {
        Plugin[] all = plugins.getPlugins();
        String[] out = new String[all.length];
        for (int i = 0; i < all.length; i++) {
            out[i] = all[i].getName() + " " + all[i].getDescription().getVersion() + " " + all[i].isEnabled();
        }
        return out;
    }

    public static void tick() {
        synchronized (TURN) {
            holder = Thread.currentThread();
            ticks++;
            scheduler.tick();
            holder = null;
        }
    }

    public static void stop() {
        synchronized (TURN) {
            holder = Thread.currentThread();
            stopping = true;
            plugins.disableAll();
            scheduler.stop();
            holder = null;
        }
    }

    public static void joined(String name, String uuid) {
        synchronized (TURN) {
            holder = Thread.currentThread();
            UUID id = UUID.fromString(uuid);
            TitanPlayer player = new TitanPlayer(name, id);
            players.put(id, player);
            plugins.callEvent(new PlayerJoinEvent(player.api, net.kyori.adventure.text.Component.empty()));
            holder = null;
        }
    }

    public static void left(String uuid) {
        synchronized (TURN) {
            holder = Thread.currentThread();
            TitanPlayer player = players.get(UUID.fromString(uuid));
            if (player != null) {
                plugins.callEvent(new PlayerQuitEvent(player.api, net.kyori.adventure.text.Component.empty(), PlayerQuitEvent.QuitReason.DISCONNECTED));
                players.remove(player.uuid);
            }
            holder = null;
        }
    }

    /** What a player said: null if a plugin stopped it, else the text to be said (changed, perhaps). */
    public static String chat(String uuid, String text) {
        synchronized (TURN) {
            holder = Thread.currentThread();
            try {
                TitanPlayer player = players.get(UUID.fromString(uuid));
                if (player == null) {
                    return text;
                }
                AsyncPlayerChatEvent event = new AsyncPlayerChatEvent(false, player.api, text, new java.util.HashSet<>(server.getOnlinePlayers()));
                plugins.callEvent(event);
                return event.isCancelled() ? null : event.getMessage();
            } finally {
                holder = null;
            }
        }
    }

    /**
     * A command somebody typed (without its slash). True if a plugin took it, or stopped it; false
     * for the server to carry on with it as its own. An empty uuid is the console.
     */
    public static boolean command(String uuid, String line) {
        synchronized (TURN) {
            holder = Thread.currentThread();
            try {
                CommandSender sender = console.api;
                if (!uuid.isEmpty()) {
                    TitanPlayer player = players.get(UUID.fromString(uuid));
                    if (player == null) {
                        return false;
                    }
                    PlayerCommandPreprocessEvent event = new PlayerCommandPreprocessEvent(player.api, "/" + line);
                    plugins.callEvent(event);
                    if (event.isCancelled()) {
                        return true;
                    }
                    line = event.getMessage().startsWith("/") ? event.getMessage().substring(1) : event.getMessage();
                    sender = player.api;
                }
                String word = line.split(" ", 2)[0];
                Command known = commands.getCommand(word);
                if (known == null || !Plugins.ours(known)) {
                    return false;
                }
                try {
                    commands.dispatch(sender, line);
                } catch (Throwable t) {
                    failed(known instanceof org.bukkit.command.PluginCommand pc ? pc.getPlugin() : word, "running /" + word, t.getCause() != null ? t.getCause() : t);
                    sender.sendMessage("\u00a7cThat command failed; the server's log says why.");
                }
                return true;
            } finally {
                holder = null;
            }
        }
    }

    /** The words that would finish what somebody has typed of a plugin's command. */
    public static String[] complete(String uuid, String line) {
        synchronized (TURN) {
            holder = Thread.currentThread();
            try {
                CommandSender sender = console.api;
                if (!uuid.isEmpty()) {
                    TitanPlayer player = players.get(UUID.fromString(uuid));
                    if (player == null) {
                        return new String[0];
                    }
                    sender = player.api;
                }
                java.util.List<String> found = commands.tabComplete(sender, line);
                return found == null ? new String[0] : found.toArray(new String[0]);
            } catch (Throwable t) {
                return new String[0];
            } finally {
                holder = null;
            }
        }
    }
}
