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
import java.util.Set;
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
    /** Plugin message channels registered by Velocity plugins. */
    static final Set<String> channels = ConcurrentHashMap.newKeySet();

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

    /** A player came in. Null if they may stay; else why a plugin would not have them (with section-sign colours). */
    public static String joined(String name, String uuid) {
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
        // A plugin may turn them away (a network in maintenance, a ban of its own).
        com.velocitypowered.api.event.connection.LoginEvent login = events.tell(new com.velocitypowered.api.event.connection.LoginEvent(player.api));
        if (!login.getResult().isAllowed()) {
            players.remove(id);
            return People.plain(login.getResult().getReasonComponent().orElse(net.kyori.adventure.text.Component.text("You may not join.")));
        }
        events.tell(new PostLoginEvent(player.api));
        return null;
    }

    /**
     * What plugins make of a player's profile as they come in, as Velocity asks before anyone
     * logs in to a server: their name, id and properties, or null when no plugin listens. A
     * skin plugin sets the textures this way.
     */
    public static String[] profile(String name, String uuid, String properties, String from, boolean online) {
        if (!events.heard(com.velocitypowered.api.event.player.GameProfileRequestEvent.class)) {
            return null;
        }
        try {
            com.velocitypowered.api.util.GameProfile was = new com.velocitypowered.api.util.GameProfile(UUID.fromString(uuid), name, People.properties(properties.split("\n", -1)));
            com.velocitypowered.api.proxy.InboundConnection connection = Stub.of(com.velocitypowered.api.proxy.InboundConnection.class, new People.Asking(from));
            com.velocitypowered.api.event.player.GameProfileRequestEvent event =
                events.tell(new com.velocitypowered.api.event.player.GameProfileRequestEvent(connection, was, online));
            com.velocitypowered.api.util.GameProfile now = event.getGameProfile();
            List<String> out = new ArrayList<>();
            out.add(now.getName());
            out.add(now.getId().toString());
            for (com.velocitypowered.api.util.GameProfile.Property one : now.getProperties()) {
                out.add(People.line(one));
            }
            return out.toArray(new String[0]);
        } catch (Throwable t) {
            failed(null, "asking plugins about " + name + "'s profile", t);
            return null;
        }
    }

    /**
     * The proxy's entry in the game's list of servers, as plugins would have it: the proxy's own
     * (as the JSON the game reads) goes in, and what the plugins made of it comes out. Null
     * when no plugin listens, or one would have no answer given at all.
     */
    public static String ping(String status, String address) {
        if (!events.heard(com.velocitypowered.api.event.proxy.ProxyPingEvent.class)) {
            return null;
        }
        try {
            com.google.gson.JsonObject was = com.google.gson.JsonParser.parseString(status).getAsJsonObject();
            com.google.gson.JsonObject version = was.getAsJsonObject("version");
            com.google.gson.JsonObject people = was.getAsJsonObject("players");
            com.velocitypowered.api.proxy.server.ServerPing.Builder made = com.velocitypowered.api.proxy.server.ServerPing.builder()
                .version(new com.velocitypowered.api.proxy.server.ServerPing.Version(version.get("protocol").getAsInt(), version.get("name").getAsString()))
                .onlinePlayers(people.get("online").getAsInt())
                .maximumPlayers(people.get("max").getAsInt())
                .description(net.kyori.adventure.text.serializer.gson.GsonComponentSerializer.gson().deserializeFromTree(was.get("description")));
            if (people.has("sample")) {
                for (com.google.gson.JsonElement one : people.getAsJsonArray("sample")) {
                    com.google.gson.JsonObject who = one.getAsJsonObject();
                    made.samplePlayers(new com.velocitypowered.api.proxy.server.ServerPing.SamplePlayer(who.get("name").getAsString(), UUID.fromString(who.get("id").getAsString())));
                }
            }
            if (was.has("favicon")) {
                made.favicon(new com.velocitypowered.api.util.Favicon(was.get("favicon").getAsString()));
            }
            com.velocitypowered.api.proxy.InboundConnection from = Stub.of(com.velocitypowered.api.proxy.InboundConnection.class, new People.Asking(address));
            com.velocitypowered.api.event.proxy.ProxyPingEvent event = events.tell(new com.velocitypowered.api.event.proxy.ProxyPingEvent(from, made.build()));
            if (!event.getResult().isAllowed()) {
                return null;
            }
            com.velocitypowered.api.proxy.server.ServerPing now = event.getPing();
            com.google.gson.JsonObject out = new com.google.gson.JsonObject();
            com.google.gson.JsonObject v = new com.google.gson.JsonObject();
            v.addProperty("name", now.getVersion().getName());
            v.addProperty("protocol", now.getVersion().getProtocol());
            out.add("version", v);
            now.getPlayers().ifPresent(p -> {
                com.google.gson.JsonObject players = new com.google.gson.JsonObject();
                players.addProperty("max", p.getMax());
                players.addProperty("online", p.getOnline());
                com.google.gson.JsonArray sample = new com.google.gson.JsonArray();
                for (com.velocitypowered.api.proxy.server.ServerPing.SamplePlayer one : p.getSample()) {
                    com.google.gson.JsonObject who = new com.google.gson.JsonObject();
                    who.addProperty("name", one.getName());
                    who.addProperty("id", one.getId().toString());
                    sample.add(who);
                }
                if (!sample.isEmpty()) {
                    players.add("sample", sample);
                }
                out.add("players", players);
            });
            out.add("description", net.kyori.adventure.text.serializer.gson.GsonComponentSerializer.gson().serializeToTree(now.getDescriptionComponent()));
            now.getFavicon().ifPresent(f -> out.addProperty("favicon", f.getBase64Url()));
            return out.toString();
        } catch (Throwable t) {
            failed(null, "answering the server list", t);
            return null;
        }
    }

    /** One backend's cached status JSON as Velocity's ServerPing, or a blank one when none is known. */
    public static com.velocitypowered.api.proxy.server.ServerPing serverPing(String json) {
        com.velocitypowered.api.proxy.server.ServerPing.Builder made = com.velocitypowered.api.proxy.server.ServerPing.builder()
            .version(new com.velocitypowered.api.proxy.server.ServerPing.Version(-1, ""))
            .description(net.kyori.adventure.text.Component.empty());
        if (json == null || json.isEmpty()) {
            return made.build();
        }
        try {
            com.google.gson.JsonObject was = com.google.gson.JsonParser.parseString(json).getAsJsonObject();
            if (was.has("version")) {
                com.google.gson.JsonObject version = was.getAsJsonObject("version");
                made.version(new com.velocitypowered.api.proxy.server.ServerPing.Version(
                    version.has("protocol") ? version.get("protocol").getAsInt() : -1,
                    version.has("name") ? version.get("name").getAsString() : ""));
            }
            if (was.has("players")) {
                com.google.gson.JsonObject people = was.getAsJsonObject("players");
                made.onlinePlayers(people.has("online") ? people.get("online").getAsInt() : 0)
                    .maximumPlayers(people.has("max") ? people.get("max").getAsInt() : 0);
                if (people.has("sample")) {
                    for (com.google.gson.JsonElement one : people.getAsJsonArray("sample")) {
                        com.google.gson.JsonObject who = one.getAsJsonObject();
                        made.samplePlayers(new com.velocitypowered.api.proxy.server.ServerPing.SamplePlayer(
                            who.get("name").getAsString(), UUID.fromString(who.get("id").getAsString())));
                    }
                }
            } else {
                made.nullPlayers();
            }
            if (was.has("description")) {
                made.description(net.kyori.adventure.text.serializer.gson.GsonComponentSerializer.gson().deserializeFromTree(was.get("description")));
            }
            if (was.has("favicon")) {
                made.favicon(new com.velocitypowered.api.util.Favicon(was.get("favicon").getAsString()));
            }
        } catch (Throwable t) {
            failed(null, "reading a backend server's status", t);
        }
        return made.build();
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

    /** Whether a plugin registered a channel for plugin messages. */
    public static boolean hasChannel(String id) { return channels.contains(id); }

    /** The plugin message channels registered by plugins. */
    public static String[] channelNames() { return channels.toArray(new String[0]); }
}
