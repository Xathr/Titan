package titan.proxy;

import com.velocitypowered.api.command.CommandSource;
import com.velocitypowered.api.permission.PermissionFunction;
import com.velocitypowered.api.permission.Tristate;
import com.velocitypowered.api.proxy.ConnectionRequestBuilder;
import com.velocitypowered.api.proxy.ConsoleCommandSource;
import com.velocitypowered.api.proxy.Player;
import com.velocitypowered.api.proxy.ServerConnection;
import com.velocitypowered.api.proxy.player.ChatSession;
import com.velocitypowered.api.proxy.player.TabList;
import com.velocitypowered.api.proxy.player.TabListEntry;
import com.velocitypowered.api.proxy.server.RegisteredServer;
import com.velocitypowered.api.proxy.server.ServerInfo;
import com.velocitypowered.api.util.GameProfile;
import com.velocitypowered.api.util.ModInfo;
import java.net.InetSocketAddress;
import java.util.ArrayList;
import java.util.Collection;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Locale;
import java.util.Map;
import java.util.Optional;
import java.util.UUID;
import java.util.concurrent.CompletableFuture;
import net.kyori.adventure.text.Component;
import net.kyori.adventure.text.serializer.legacy.LegacyComponentSerializer;

/** The players, the servers behind the proxy and the console, as plugins hold them. */
public final class People {
    private People() { }

    /** Text with its colours as section-sign codes, any colour kept (as §#rrggbb, which the proxy reads). */
    private static final LegacyComponentSerializer WORDS = LegacyComponentSerializer.builder().character('§').hexColors().build();

    static String plain(Component text) {
        return text == null ? "" : WORDS.serialize(text);
    }

    /** One of what a player is known by, as the proxy writes it: "name=value", "|signature" after it when signed. */
    static String line(GameProfile.Property one) {
        return one.getName() + "=" + one.getValue() + (one.getSignature() == null ? "" : "|" + one.getSignature());
    }

    /** Those back as properties (nothing for a line that is not one). */
    static List<GameProfile.Property> properties(String[] lines) {
        List<GameProfile.Property> out = new ArrayList<>();
        for (String line : lines) {
            int cut = line.indexOf('=');
            if (cut <= 0) {
                continue;
            }
            String name = line.substring(0, cut);
            String rest = line.substring(cut + 1);
            int bar = rest.indexOf('|');
            out.add(bar < 0 ? new GameProfile.Property(name, rest, null) : new GameProfile.Property(name, rest.substring(0, bar), rest.substring(bar + 1)));
        }
        return out;
    }

    /** What a player is known by as the proxy last said of them: nothing if they are not there. */
    private static List<GameProfile.Property> carried(String name) {
        for (String line : Host.backend.online()) {
            String[] w = line.split("\t", -1);
            if (!w[0].startsWith(name + " ")) {
                continue;
            }
            List<GameProfile.Property> out = new ArrayList<>();
            for (int i = 1; i < w.length; i++) {
                out.addAll(properties(new String[] {w[i]}));
            }
            return out;
        }
        return List.of();
    }

    /** One line of what the proxy says of who is on: "name uuid server address protocol". */
    private static String[] line(String name) {
        for (String line : Host.backend.online()) {
            String[] w = line.split(" ");
            if (w[0].equals(name)) {
                return w;
            }
        }
        return null;
    }

    private static InetSocketAddress address(String text) {
        int cut = text.lastIndexOf(':');
        try {
            return cut < 0 ? InetSocketAddress.createUnresolved(text, 25565) : InetSocketAddress.createUnresolved(text.substring(0, cut).replace("[", "").replace("]", ""), Integer.parseInt(text.substring(cut + 1)));
        } catch (NumberFormatException e) {
            return InetSocketAddress.createUnresolved(text, 25565);
        }
    }

    /** A player on the proxy. */
    public static final class One {
        final String name;
        final UUID uuid;
        /** What they are known by besides that (their skin), once asked for. */
        private volatile List<GameProfile.Property> known;
        /** How their permissions are decided: nobody has any, until a plugin says otherwise as they come in. */
        PermissionFunction permissions = PermissionFunction.ALWAYS_UNDEFINED;
        /** The tab list header and footer a plugin set, and the entries it added. */
        private volatile Component header = Component.empty();
        private volatile Component footer = Component.empty();
        final TabEntries tabs = new TabEntries(this);
        final Player api = Stub.of(Player.class, this);

        One(String name, UUID uuid) {
            this.name = name;
            this.uuid = uuid;
        }

        public String getUsername() { return name; }
        public UUID getUniqueId() { return uuid; }
        public UUID uuid() { return uuid; }
        public GameProfile getGameProfile() { return new GameProfile(uuid, name, getGameProfileProperties()); }
        public List<GameProfile.Property> getGameProfileProperties() {
            List<GameProfile.Property> made = known;
            if (made == null) {
                try {
                    made = carried(name);
                } catch (Throwable t) {
                    // A proxy that cannot say has nothing to add.
                    made = List.of();
                }
                known = made;
            }
            return made;
        }
        public Locale getEffectiveLocale() { return Locale.ENGLISH; }
        public boolean isActive() { return line(name) != null; }
        public boolean isOnlineMode() { return "true".equals(Host.backend.setting("online_mode")); }
        public long getPing() { return -1; }
        public String getClientBrand() { return null; }
        public com.velocitypowered.api.proxy.player.PlayerSettings getPlayerSettings() { return Stub.of(com.velocitypowered.api.proxy.player.PlayerSettings.class, new Settings()); }
        public boolean hasSentPlayerSettings() { return true; }
        public Optional<ModInfo> getModInfo() { return Optional.empty(); }
        public boolean sendPluginMessage(com.velocitypowered.api.proxy.messages.ChannelIdentifier channel, byte[] data) {
            Host.backend.message(name, channel.getId(), data);
            return true;
        }
        public TabList getTabList() { return tabs.api; }
        public Component getPlayerListHeader() { return header; }
        public Component getPlayerListFooter() { return footer; }
        public void clearPlayerListHeaderAndFooter() { tabs.clearHeaderAndFooter(); }
        public InetSocketAddress getRemoteAddress() { String[] w = line(name); return address(w == null ? "0.0.0.0:0" : w[3]); }
        public Optional<InetSocketAddress> getVirtualHost() { return Optional.empty(); }
        public Tristate getPermissionValue(String permission) { return permissions.getPermissionValue(permission); }
        public boolean hasPermission(String permission) { return getPermissionValue(permission).asBoolean(); }
        public void sendMessage(Component text) { Host.backend.tell(name, plain(text)); }
        public void sendPlainMessage(String text) { Host.backend.tell(name, text == null ? "" : text); }
        public void sendRichMessage(String text) { sendMessage(net.kyori.adventure.text.minimessage.MiniMessage.miniMessage().deserialize(text)); }
        public void sendActionBar(Component text) { Host.backend.tell(name, plain(text)); }
        public void disconnect(Component why) { Host.backend.kick(name, plain(why)); }

        public Optional<ServerConnection> getCurrentServer() {
            String[] w = line(name);
            if (w == null || w[2].equals("-")) {
                return Optional.empty();
            }
            Place on = Host.proxy.place(w[2]);
            return on == null ? Optional.empty() : Optional.of(Stub.of(ServerConnection.class, new On(this, on)));
        }

        public ConnectionRequestBuilder createConnectionRequest(RegisteredServer to) { return Stub.of(ConnectionRequestBuilder.class, new Going(this, to)); }
        @Override public boolean equals(Object other) { return other instanceof One o && o.uuid.equals(uuid); }
        @Override public int hashCode() { return uuid.hashCode(); }
        @Override public String toString() { return name; }
    }

    /** What a player's game is set to, as far as the proxy can say: the usual. */
    public static final class Settings {
        public Locale getLocale() { return Locale.US; }
        public byte getViewDistance() { return 10; }
        public boolean hasChatColors() { return true; }
        public boolean isClientListingAllowed() { return true; }
        public boolean isTextFilteringEnabled() { return false; }
    }

    /** A player's tab list: the header and footer plugins set and the entries they add, as far as the proxy keeps them. */
    public static final class TabEntries {
        final One who;
        final Map<UUID, TabListEntry> entries = new LinkedHashMap<>();
        final TabList api = Stub.of(TabList.class, this);

        TabEntries(One who) { this.who = who; }

        public void setHeaderAndFooter(Component header, Component footer) {
            who.header = header == null ? Component.empty() : header;
            who.footer = footer == null ? Component.empty() : footer;
        }
        public void clearHeaderAndFooter() { setHeaderAndFooter(Component.empty(), Component.empty()); }
        public void addEntry(TabListEntry entry) {
            if (entry == null || entry.getProfile() == null) {
                return;
            }
            entries.put(entry.getProfile().getId(), Stub.behind(entry) instanceof Entry own ? own.api : entry);
        }
        public Optional<TabListEntry> removeEntry(UUID id) { return Optional.ofNullable(entries.remove(id)); }
        public boolean containsEntry(UUID id) { return entries.containsKey(id); }
        public Optional<TabListEntry> getEntry(UUID id) { return Optional.ofNullable(entries.get(id)); }
        public Collection<TabListEntry> getEntries() { return List.copyOf(entries.values()); }
        public void clearAll() { entries.clear(); }
        public TabListEntry buildEntry(GameProfile profile, Component displayName, int latency, int gameMode,
                ChatSession session, boolean listed, int listOrder, boolean showHat) {
            return new Entry(this, profile, displayName, latency, gameMode, session, listed, listOrder, showHat).api;
        }
    }

    /** One entry in a player's tab list, whose fields a plugin may change afterwards. */
    public static final class Entry {
        final TabEntries list;
        final GameProfile profile;
        private Component displayName;
        private int latency;
        private int gameMode;
        private final ChatSession chatSession;
        private boolean listed;
        private int listOrder;
        private boolean showHat;
        final TabListEntry api = Stub.of(TabListEntry.class, this);

        Entry(TabEntries list, GameProfile profile, Component displayName, int latency, int gameMode,
                ChatSession session, boolean listed, int listOrder, boolean showHat) {
            this.list = list;
            this.profile = profile;
            this.displayName = displayName;
            this.latency = latency;
            this.gameMode = gameMode;
            this.chatSession = session;
            this.listed = listed;
            this.listOrder = listOrder;
            this.showHat = showHat;
        }

        public TabList getTabList() { return list.api; }
        public GameProfile getProfile() { return profile; }
        public ChatSession getChatSession() { return chatSession; }
        public Optional<Component> getDisplayNameComponent() { return Optional.ofNullable(displayName); }
        public TabListEntry setDisplayName(Component name) { displayName = name; return api; }
        public int getLatency() { return latency; }
        public TabListEntry setLatency(int value) { latency = value; return api; }
        public int getGameMode() { return gameMode; }
        public TabListEntry setGameMode(int value) { gameMode = value; return api; }
        public boolean isListed() { return listed; }
        public TabListEntry setListed(boolean value) { listed = value; return api; }
        public int getListOrder() { return listOrder; }
        public TabListEntry setListOrder(int value) { listOrder = value; return api; }
        public boolean isShowHat() { return showHat; }
        public TabListEntry setShowHat(boolean value) { showHat = value; return api; }
    }

    /** Somebody asking for the proxy's entry in the server list: only where they ask from is known. */
    public static final class Asking {
        final String from;
        Asking(String from) { this.from = from; }
        public InetSocketAddress getRemoteAddress() { return address(from); }
        public Optional<InetSocketAddress> getVirtualHost() { return Optional.empty(); }
        public Optional<String> getRawVirtualHost() { return Optional.empty(); }
        public boolean isActive() { return true; }
        public com.velocitypowered.api.network.ProtocolVersion getProtocolVersion() { return com.velocitypowered.api.network.ProtocolVersion.MAXIMUM_VERSION; }
    }

    /** A player's being on a server. */
    public static final class On {
        final One who;
        final Place where;

        On(One who, Place where) {
            this.who = who;
            this.where = where;
        }

        public RegisteredServer getServer() { return where.api; }
        public ServerInfo getServerInfo() { return where.info; }
        public Player getPlayer() { return who.api; }
        public Optional<RegisteredServer> getPreviousServer() { return Optional.empty(); }
        public boolean isClientLoaded() { return true; }
    }

    /** A player's being sent to a server. The proxy moves them when it can; a plugin is told at once that it was asked. */
    public static final class Going {
        final One who;
        final RegisteredServer to;

        Going(One who, RegisteredServer to) {
            this.who = who;
            this.to = to;
        }

        public RegisteredServer getServer() { return to; }
        private boolean ask() { return Host.backend.send(who.name, to.getServerInfo().getName()); }
        public void fireAndForget() { ask(); }
        public CompletableFuture<Boolean> connectWithIndication() { return CompletableFuture.completedFuture(ask()); }

        public CompletableFuture<ConnectionRequestBuilder.Result> connect() {
            boolean asked = ask();
            ConnectionRequestBuilder.Status status = asked ? ConnectionRequestBuilder.Status.SUCCESS : ConnectionRequestBuilder.Status.SERVER_DISCONNECTED;
            return CompletableFuture.completedFuture(Stub.of(ConnectionRequestBuilder.Result.class, new Went(status, to)));
        }
    }

    public record Went(ConnectionRequestBuilder.Status status, RegisteredServer to) {
        public ConnectionRequestBuilder.Status getStatus() { return status; }
        public boolean isSuccessful() { return status == ConnectionRequestBuilder.Status.SUCCESS; }
        public Optional<Component> getReasonComponent() { return Optional.empty(); }
        public RegisteredServer getAttemptedConnection() { return to; }
    }

    /** One of the servers behind the proxy. */
    public static final class Place {
        final ServerInfo info;
        final RegisteredServer api = Stub.of(RegisteredServer.class, this);

        Place(String name, String address) {
            this.info = new ServerInfo(name, People.address(address));
        }

        public ServerInfo getServerInfo() { return info; }

        public Collection<Player> getPlayersConnected() {
            List<Player> here = new ArrayList<>();
            for (String line : Host.backend.online()) {
                String[] w = line.split(" ");
                One one = Host.players.get(UUID.fromString(w[1]));
                if (one != null && w[2].equals(info.getName())) {
                    here.add(one.api);
                }
            }
            return here;
        }

        public void sendMessage(Component text) { getPlayersConnected().forEach(p -> p.sendMessage(text)); }
        public CompletableFuture<com.velocitypowered.api.proxy.server.ServerPing> ping() {
            return CompletableFuture.completedFuture(Host.serverPing(Host.backend.serverPing(info.getName())));
        }
        @Override public boolean equals(Object other) { return other instanceof Place p && p.info.equals(info); }
        @Override public int hashCode() { return info.hashCode(); }
        @Override public String toString() { return info.getName(); }
    }

    /** The proxy's own console: it may do anything, and what it is told goes to the log. */
    public static final class Console {
        final ConsoleCommandSource api = Stub.of(ConsoleCommandSource.class, this);
        public Tristate getPermissionValue(String permission) { return Tristate.TRUE; }
        public boolean hasPermission(String permission) { return true; }
        public void sendMessage(Component text) { Host.backend.log(0, plain(text)); }
        public void sendPlainMessage(String text) { Host.backend.log(0, text == null ? "" : text); }
        public void sendRichMessage(String text) { sendMessage(net.kyori.adventure.text.minimessage.MiniMessage.miniMessage().deserialize(text)); }
    }

    /** Whoever a command source is, for telling them something. */
    static void tell(CommandSource to, String words) {
        to.sendMessage(LegacyComponentSerializer.legacySection().deserialize(words));
    }
}
