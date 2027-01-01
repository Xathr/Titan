package titan.proxy;

import com.velocitypowered.api.proxy.Player;
import com.velocitypowered.api.proxy.crypto.IdentifiedKey;
import com.velocitypowered.api.proxy.messages.ChannelIdentifier;
import com.velocitypowered.api.proxy.server.PingOptions;
import com.velocitypowered.api.proxy.server.RegisteredServer;
import com.velocitypowered.api.proxy.server.ServerInfo;
import com.velocitypowered.api.proxy.server.ServerPing;
import com.velocitypowered.api.proxy.server.ServerPing.Builder;
import com.velocitypowered.api.proxy.server.ServerPing.Players;
import com.velocitypowered.api.proxy.server.ServerPing.SamplePlayer;
import com.velocitypowered.api.proxy.server.ServerPing.Version;
import java.net.InetSocketAddress;
import java.util.ArrayList;
import java.util.Collection;
import java.util.Collections;
import java.util.List;
import java.util.Optional;
import java.util.UUID;
import java.util.concurrent.CompletableFuture;
import net.kyori.adventure.text.Component;

/** What the bridge asks of the proxy itself. */
public interface Backend {
    /** A line for the proxy's log: 0 for information, 1 a warning, 2 an error. */
    void log(int level, String line);

    /** Shows a player text (with section-sign colour codes). */
    void tell(String player, String text);

    void kick(String player, String reason);

    /** Sends a player to one of the proxy's servers; false if there is no server of that name. */
    boolean send(String player, String server);

    /** Runs a line as the proxy's console would. */
    void command(String line);

    /** Who is on, each as "name uuid server address protocol", then after a tab what each is known by (a skin): "name=value|signature". */
    String[] online();

    /** The servers behind the proxy, each as "name address". */
    String[] servers();

    /** A command plugins add, so that the proxy offers it. */
    void registerCommand(String name, String plugin);

    /** Whether a player is one of the proxy's admins. */
    boolean isAdmin(String player);

    /** A setting or fact of the proxy by name: version, bind, motd, max_players, online_mode. */
    String setting(String name);

    /** The cached status JSON of one backend server, or "" when it has none. */
    default String serverPing(String server) {
        return setting("ping:" + server);
    }

    /** A plugin message from this player to the server they are on. */
    default void message(String player, String channel, byte[] data) { }

    /** A backend server of the proxy, as Velocity's ServerInfo sees it. */
    default ServerInfo serverInfo(String name) {
        for (String line : servers()) {
            String[] parts = line.split("\\s+");
            if (parts.length >= 2 && parts[0].equals(name)) {
                String address = parts[1];
                int colon = address.lastIndexOf(':');
                try {
                    if (colon > 0) {
                        return new ServerInfo(name, new InetSocketAddress(address.substring(0, colon), Integer.parseInt(address.substring(colon + 1))));
                    }
                } catch (NumberFormatException e) {
                    // an address without a port, or one we could not read
                }
                return new ServerInfo(name, new InetSocketAddress(address, 25565));
            }
        }
        return new ServerInfo(name, new InetSocketAddress(name, 25565));
    }

    /** The status of a backend server, from the players the proxy knows and its settings. */
    default ServerPing pingOf(String server) {
        int online = 0;
        int protocol = 0;
        List<SamplePlayer> sample = new ArrayList<>();
        for (String line : online()) {
            String[] parts = line.split("\\s+");
            if (parts.length >= 5 && parts[2].equals(server)) {
                online++;
                try {
                    protocol = Integer.parseInt(parts[4]);
                } catch (NumberFormatException e) {
                    // no protocol recorded for this player
                }
                try {
                    sample.add(new SamplePlayer(parts[0], UUID.fromString(parts[1])));
                } catch (IllegalArgumentException e) {
                    // no usable id for the sample
                }
            }
        }
        int max;
        try {
            max = Integer.parseInt(setting("max_players"));
        } catch (NumberFormatException e) {
            max = online;
        }
        return ServerPing.builder()
                .version(new Version(protocol, setting("version")))
                .onlinePlayers(online)
                .maximumPlayers(max)
                .samplePlayers(sample.toArray(new SamplePlayer[0]))
                .description(Component.text(setting("motd")))
                .build();
    }

    /** A stand-in for one of the proxy's registered servers. */
    default RegisteredServer registered(String name) {
        return Stub.of(RegisteredServer.class, new Status(this, name));
    }

    /** A stand-in for a player's signing key, as Velocity's IdentifiedKey sees it. */
    default IdentifiedKey identifiedKey() {
        return Stub.of(IdentifiedKey.class, new Key());
    }

    /** What Velocity knows of a player's signed key. */
    final class Key {
        public java.security.PublicKey getSignedPublicKey() { return null; }
        public boolean verifyDataSignature(byte[] data, byte[]... signature) { return false; }
        public UUID getSignatureHolder() { return null; }
        public IdentifiedKey.Revision getKeyRevision() { return null; }
    }

    /** The server info, status and channels of one backend server, from what the bridge knows. */
    final class Status {
        private final Backend backend;
        private final String name;

        Status(Backend backend, String name) {
            this.backend = backend;
            this.name = name;
        }

        public String getName() { return backend.serverInfo(name).getName(); }
        public InetSocketAddress getAddress() { return backend.serverInfo(name).getAddress(); }
        public ServerInfo getServerInfo() { return backend.serverInfo(name); }
        public Collection<Player> getPlayersConnected() { return Collections.emptyList(); }

        public CompletableFuture<ServerPing> ping() { return CompletableFuture.completedFuture(backend.pingOf(name)); }
        public CompletableFuture<ServerPing> ping(PingOptions options) { return ping(); }

        public boolean sendPluginMessage(ChannelIdentifier channel, byte[] data) {
            for (String line : backend.online()) {
                String[] parts = line.split("\\s+");
                if (parts.length >= 3 && parts[2].equals(name)) {
                    backend.message(parts[0], channel.getId(), data);
                    return true;
                }
            }
            return false;
        }

        public Version getVersion() { return backend.pingOf(name).getVersion(); }
        public Optional<Players> getPlayers() { return backend.pingOf(name).getPlayers(); }
        public Component getDescriptionComponent() { return backend.pingOf(name).getDescriptionComponent(); }
        public Optional<com.velocitypowered.api.util.ModInfo> getModinfo() { return Optional.empty(); }
        public Builder asBuilder() { return backend.pingOf(name).asBuilder(); }

        public int getOnline() { return getPlayers().map(Players::getOnline).orElse(0); }
        public int getMax() { return getPlayers().map(Players::getMax).orElse(0); }
        public List<SamplePlayer> getSample() { return getPlayers().map(Players::getSample).orElse(Collections.emptyList()); }
    }
}
