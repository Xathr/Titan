package titan.proxy;

import com.velocitypowered.api.command.CommandManager;
import com.velocitypowered.api.event.EventManager;
import com.velocitypowered.api.plugin.PluginManager;
import com.velocitypowered.api.proxy.ConsoleCommandSource;
import com.velocitypowered.api.proxy.Player;
import com.velocitypowered.api.proxy.ProxyServer;
import com.velocitypowered.api.proxy.server.PingOptions;
import com.velocitypowered.api.proxy.server.RegisteredServer;
import com.velocitypowered.api.proxy.server.ServerInfo;
import com.velocitypowered.api.proxy.server.ServerPing;
import com.velocitypowered.api.scheduler.Scheduler;
import com.velocitypowered.api.util.ProxyVersion;
import java.net.InetSocketAddress;
import java.util.ArrayList;
import java.util.Collection;
import java.util.HashSet;
import java.util.List;
import java.util.Locale;
import java.util.Map;
import java.util.Optional;
import java.util.Set;
import java.util.UUID;
import java.util.concurrent.CompletableFuture;
import java.util.concurrent.ConcurrentHashMap;
import net.kyori.adventure.text.Component;

/** The proxy, as Velocity plugins see it. */
public final class Proxy {
    final ProxyServer api = Stub.of(ProxyServer.class, this);
    final EventManager events = Stub.of(EventManager.class, Host.events);
    final CommandManager commandManager = Stub.of(CommandManager.class, Host.commands);
    final Scheduler scheduler = Stub.of(Scheduler.class, Host.scheduler);
    final People.Console console = new People.Console();
    private final Map<String, People.Place> places = new ConcurrentHashMap<>();
    private final Map<String, Remote> registered = new ConcurrentHashMap<>();

    /** One of the proxy's servers by name, as the proxy has them now. */
    People.Place place(String name) {
        for (String line : Host.backend.servers()) {
            String[] w = line.split(" ", 2);
            if (w[0].equalsIgnoreCase(name)) {
                return places.computeIfAbsent(w[0], n -> new People.Place(n, w.length > 1 ? w[1] : "127.0.0.1:25565"));
            }
        }
        Remote added = registered.get(name);
        return added == null ? null : added.place;
    }

    public Optional<Player> getPlayer(String name) {
        for (People.One one : Host.players.values()) {
            if (one.name.equalsIgnoreCase(name)) {
                return Optional.of(one.api);
            }
        }
        return Optional.empty();
    }

    public Optional<Player> getPlayer(UUID id) { People.One one = Host.players.get(id); return one == null ? Optional.empty() : Optional.of(one.api); }
    public Collection<Player> getAllPlayers() { List<Player> out = new ArrayList<>(); Host.players.values().forEach(p -> out.add(p.api)); return out; }
    public int getPlayerCount() { return Host.players.size(); }
    public Optional<RegisteredServer> getServer(String name) {
        Remote added = registered.get(name);
        if (added != null) {
            return Optional.of(added.api);
        }
        People.Place one = place(name);
        return one == null ? Optional.empty() : Optional.of(one.api);
    }

    public Collection<RegisteredServer> getAllServers() {
        List<RegisteredServer> out = new ArrayList<>();
        Set<String> seen = new HashSet<>();
        for (String line : Host.backend.servers()) {
            String name = line.split(" ", 2)[0];
            if (seen.add(name.toLowerCase(Locale.ROOT))) {
                People.Place one = place(name);
                if (one != null) {
                    out.add(one.api);
                }
            }
        }
        for (Map.Entry<String, Remote> entry : registered.entrySet()) {
            if (seen.add(entry.getKey().toLowerCase(Locale.ROOT))) {
                out.add(entry.getValue().api);
            }
        }
        return out;
    }

    public Collection<Player> matchPlayer(String start) {
        List<Player> out = new ArrayList<>();
        Host.players.values().forEach(p -> { if (p.name.toLowerCase(Locale.ROOT).startsWith(start.toLowerCase(Locale.ROOT))) out.add(p.api); });
        return out;
    }

    public Collection<RegisteredServer> matchServer(String start) {
        List<RegisteredServer> out = new ArrayList<>();
        getAllServers().forEach(s -> { if (s.getServerInfo().getName().toLowerCase(Locale.ROOT).startsWith(start.toLowerCase(Locale.ROOT))) out.add(s); });
        return out;
    }

    public ConsoleCommandSource getConsoleCommandSource() { return console.api; }
    public PluginManager getPluginManager() { return Host.plugins.api; }
    public EventManager getEventManager() { return events; }
    public CommandManager getCommandManager() { return commandManager; }
    public Scheduler getScheduler() { return scheduler; }
    public ProxyVersion getVersion() { return new ProxyVersion("Titan Proxy", "Titan", Host.backend.setting("version")); }
    public boolean isShuttingDown() { return Host.stopping; }
    public void shutdown() { Host.backend.command("stop"); }
    public void shutdown(Component why) { shutdown(); }
    public void sendMessage(Component text) { Host.players.values().forEach(p -> p.sendMessage(text)); }

    /** The proxy's settings, as far as plugins ask after them. */
    public static final class Settings {
        public Map<String, String> getServers() {
            Map<String, String> out = new java.util.LinkedHashMap<>();
            for (String line : Host.backend.servers()) {
                String[] w = line.split(" ", 2);
                out.put(w[0], w.length > 1 ? w[1] : "");
            }
            return out;
        }

        public List<String> getAttemptConnectionOrder() { return new ArrayList<>(getServers().keySet()); }
        public Map<String, List<String>> getForcedHosts() { return new java.util.HashMap<>(); }
        public int getShowMaxPlayers() { try { return Integer.parseInt(Host.backend.setting("max_players")); } catch (NumberFormatException e) { return 0; } }
        public boolean isOnlineMode() { return "true".equals(Host.backend.setting("online_mode")); }
        public Component getMotd() { return net.kyori.adventure.text.serializer.legacy.LegacyComponentSerializer.legacySection().deserialize(Host.backend.setting("motd")); }
        public boolean isQueryEnabled() { return false; }
        public int getQueryPort() { return 25565; }
        public String getQueryMap() { return "Titan"; }
        public boolean shouldQueryShowPlugins() { return false; }
        public Optional<com.velocitypowered.api.util.Favicon> getFavicon() { return Optional.empty(); }
        public boolean isAnnounceForge() { return false; }
        public int getCompressionThreshold() { return 256; }
        public int getCompressionLevel() { return -1; }
        public int getLoginRatelimit() { return 3000; }
        public int getConnectTimeout() { return 5000; }
        public int getReadTimeout() { return 30000; }
    }

    private final com.velocitypowered.api.proxy.config.ProxyConfig settings = Stub.of(com.velocitypowered.api.proxy.config.ProxyConfig.class, new Settings());
    public com.velocitypowered.api.proxy.config.ProxyConfig getConfiguration() { return settings; }

    public InetSocketAddress getBoundAddress() {
        String bind = Host.backend.setting("bind");
        int cut = bind.lastIndexOf(':');
        try {
            return new InetSocketAddress(bind.substring(0, Math.max(0, cut)), Integer.parseInt(bind.substring(cut + 1)));
        } catch (RuntimeException e) {
            return new InetSocketAddress(25565);
        }
    }

    public RegisteredServer createRawRegisteredServer(ServerInfo info) { return new Remote(info).api; }

    public RegisteredServer registerServer(ServerInfo info) {
        Remote added = new Remote(info);
        registered.put(info.getName(), added);
        return added.api;
    }

    public void unregisterServer(ServerInfo info) { registered.remove(info.getName()); }

    public void closeListeners() { }

    /** A server a plugin named itself, which can also answer ping() from the proxy's cached status. */
    public static final class Remote {
        final ServerInfo info;
        final People.Place place;
        final RegisteredServer api = Stub.of(RegisteredServer.class, this);

        Remote(ServerInfo info) {
            this.info = info;
            this.place = new People.Place(info.getName(), info.getAddress().getHostString() + ":" + info.getAddress().getPort());
        }

        public ServerInfo getServerInfo() { return info; }
        public Collection<Player> getPlayersConnected() { return place.getPlayersConnected(); }
        public void sendMessage(Component text) { place.sendMessage(text); }
        public CompletableFuture<ServerPing> ping() { return ping(PingOptions.DEFAULT); }
        public CompletableFuture<ServerPing> ping(PingOptions options) {
            return CompletableFuture.completedFuture(Host.serverPing(Host.backend.serverPing(info.getName())));
        }
        @Override public boolean equals(Object other) { return other instanceof Remote r && r.info.equals(info); }
        @Override public int hashCode() { return info.hashCode(); }
        @Override public String toString() { return info.getName(); }
    }
}
