package titan.proxy;

import com.velocitypowered.api.command.CommandManager;
import com.velocitypowered.api.event.EventManager;
import com.velocitypowered.api.plugin.PluginManager;
import com.velocitypowered.api.proxy.ConsoleCommandSource;
import com.velocitypowered.api.proxy.Player;
import com.velocitypowered.api.proxy.ProxyServer;
import com.velocitypowered.api.proxy.server.RegisteredServer;
import com.velocitypowered.api.scheduler.Scheduler;
import com.velocitypowered.api.util.ProxyVersion;
import java.net.InetSocketAddress;
import java.util.ArrayList;
import java.util.Collection;
import java.util.List;
import java.util.Locale;
import java.util.Map;
import java.util.Optional;
import java.util.UUID;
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

    /** One of the proxy's servers by name, as the proxy has them now. */
    People.Place place(String name) {
        for (String line : Host.backend.servers()) {
            String[] w = line.split(" ", 2);
            if (w[0].equalsIgnoreCase(name)) {
                return places.computeIfAbsent(w[0], n -> new People.Place(n, w.length > 1 ? w[1] : "127.0.0.1:25565"));
            }
        }
        return null;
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
    public Optional<RegisteredServer> getServer(String name) { People.Place one = place(name); return one == null ? Optional.empty() : Optional.of(one.api); }

    public Collection<RegisteredServer> getAllServers() {
        List<RegisteredServer> out = new ArrayList<>();
        for (String line : Host.backend.servers()) {
            People.Place one = place(line.split(" ", 2)[0]);
            if (one != null) {
                out.add(one.api);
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

    public InetSocketAddress getBoundAddress() {
        String bind = Host.backend.setting("bind");
        int cut = bind.lastIndexOf(':');
        try {
            return new InetSocketAddress(bind.substring(0, Math.max(0, cut)), Integer.parseInt(bind.substring(cut + 1)));
        } catch (RuntimeException e) {
            return new InetSocketAddress(25565);
        }
    }
}
