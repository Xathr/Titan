package titan.proxy;

import com.velocitypowered.api.command.CommandSource;
import com.velocitypowered.api.event.command.CommandExecuteEvent;
import com.velocitypowered.api.event.connection.DisconnectEvent;
import com.velocitypowered.api.event.connection.PostLoginEvent;
import com.velocitypowered.api.event.permission.PermissionsSetupEvent;
import com.velocitypowered.api.event.player.ServerConnectedEvent;
import com.velocitypowered.api.event.player.ServerPostConnectEvent;
import com.velocitypowered.api.event.proxy.ProxyInitializeEvent;
import com.velocitypowered.api.event.proxy.ProxyShutdownEvent;
import com.velocitypowered.api.permission.PermissionFunction;
import java.io.File;
import java.util.ArrayList;
import java.util.List;
import java.util.Map;
import java.util.UUID;
import java.util.concurrent.ConcurrentHashMap;

/**
 * Where the proxy and its Velocity plugins meet: the proxy calls in here (a player came, went,
 * moved to another server, typed a command), and the plugins reach the proxy through
 * {@link Backend}.
 */
public final class Host {
    static Backend backend;
    static Events events;
    static Commands commands;
    static Tasks scheduler;
    static Plugins plugins;
    static Proxy proxy;
    static volatile boolean stopping;
    static final Map<UUID, People.One> players = new ConcurrentHashMap<>();

    private Host() { }

    static String trace(Throwable t) {
        StringBuilder out = new StringBuilder();
        Throwable at = t;
        for (int depth = 0; at != null && depth < 4; depth++, at = at.getCause()) {
            if (depth > 0) {
                out.append("\n  because of ").append(at);
            }
            StackTraceElement[] frames = at.getStackTrace();
            for (int i = 0; i < Math.min(6, frames.length); i++) {
                out.append("\n    at ").append(frames[i]);
            }
        }
        return out.toString();
    }

    static void failed(Object plugin, String doing, Throwable t) {
        String name = plugin instanceof String s ? s : plugin == null ? "a plugin" : plugins.nameOf(plugin).isEmpty() ? "a plugin" : plugins.nameOf(plugin);
        backend.log(2, "The Velocity plugin " + name + " failed while " + doing + ": " + t + trace(t));
    }

    public static void start(String folder) {
        start(new Native(), folder);
    }

    public static void start(Backend to, String folder) {
        backend = to;
        events = new Events();
        commands = new Commands();
        scheduler = new Tasks();
        plugins = new Plugins();
        proxy = new Proxy();
        for (String line : backend.online()) {
            String[] w = line.split(" ");
            UUID id = UUID.fromString(w[1]);
            players.put(id, new People.One(w[0], id));
        }
        plugins.loadAll(new File(folder));
        events.tell(new ProxyInitializeEvent());
    }

    public static int count() {
        int running = 0;
        for (Plugins.Held one : plugins.byId.values()) {
            running += one.failed ? 0 : 1;
        }
        return running;
    }

    /** Each plugin as "name version running", and after tabs what it says of itself, who made it and where it is from. */
    public static String[] list() {
        List<String> out = new ArrayList<>();
        for (Plugins.Held one : plugins.byId.values()) {
            out.add(one.shown().replace(' ', '_') + " " + one.description.getVersion().orElse("?") + " " + !one.failed
                + "\t" + one.description.getDescription().orElse("") + "\t" + String.join(", ", one.description.getAuthors()) + "\t" + one.description.getUrl().orElse(""));
        }
        return out.toArray(new String[0]);
    }

    public static void stop() {
        stopping = true;
        events.tell(new ProxyShutdownEvent());
        scheduler.stop();
    }

    public static void joined(String name, String uuid) {
        UUID id = UUID.fromString(uuid);
        People.One player = new People.One(name, id);
        players.put(id, player);
        // A plugin that manages permissions says how this player's are decided.
        PermissionsSetupEvent setup = events.tell(new PermissionsSetupEvent(player.api, subject -> PermissionFunction.ALWAYS_UNDEFINED));
        try {
            PermissionFunction decided = setup.createFunction(player.api);
            if (decided != null) {
                player.permissions = decided;
            }
        } catch (Throwable t) {
            failed(null, "setting up " + name + "'s permissions", t);
        }
        events.tell(new PostLoginEvent(player.api));
    }

    public static void left(String uuid) {
        People.One player = players.get(UUID.fromString(uuid));
        if (player != null) {
            events.tell(new DisconnectEvent(player.api, DisconnectEvent.LoginStatus.SUCCESSFUL_LOGIN));
            players.remove(player.uuid);
        }
    }

    /** A player is now on a server, having been on another ("" when they had just come in). */
    public static void switched(String uuid, String from, String to) {
        People.One player = players.get(UUID.fromString(uuid));
        People.Place now = proxy.place(to);
        if (player == null || now == null) {
            return;
        }
        People.Place before = from.isEmpty() ? null : proxy.place(from);
        events.tell(new ServerConnectedEvent(player.api, now.api, before == null ? null : before.api));
        events.tell(new ServerPostConnectEvent(player.api, before == null ? null : before.api));
    }

    /** Runs a line for somebody as Velocity does: plugins hear of it first and may stop it or run another in its place. */
    static boolean runLine(CommandSource source, String line) {
        CommandExecuteEvent event = events.tell(new CommandExecuteEvent(source, line));
        CommandExecuteEvent.CommandResult result = event.getResult();
        if (!result.isAllowed()) {
            return true;
        }
        if (result.isForwardToServer()) {
            return false;
        }
        return commands.run(source, result.getCommand().orElse(line));
    }

    /** A command typed by a player (or, with no id, at the console): true if a plugin took it. */
    public static boolean command(String uuid, String line) {
        CommandSource source = proxy.console.api;
        if (!uuid.isEmpty()) {
            People.One player = players.get(UUID.fromString(uuid));
            if (player == null) {
                return false;
            }
            source = player.api;
        }
        try {
            return runLine(source, line);
        } catch (Throwable t) {
            failed(null, "running /" + line, t);
            return true;
        }
    }

    /** What a plugin offers for the word being typed. */
    public static String[] complete(String uuid, String line) {
        People.One player = uuid.isEmpty() ? null : players.get(UUID.fromString(uuid));
        return commands.complete(player == null ? proxy.console.api : player.api, line).toArray(new String[0]);
    }
}
