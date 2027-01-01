package titan.proxy;

import com.google.common.io.ByteStreams;
import com.velocitypowered.api.command.CommandSource;
import com.velocitypowered.api.event.player.PlayerResourcePackStatusEvent;
import com.velocitypowered.api.network.HandshakeIntent;
import com.velocitypowered.api.network.ProtocolState;
import com.velocitypowered.api.network.ProtocolVersion;
import com.velocitypowered.api.permission.PermissionFunction;
import com.velocitypowered.api.permission.Tristate;
import com.velocitypowered.api.proxy.ConnectionRequestBuilder;
import com.velocitypowered.api.proxy.ConsoleCommandSource;
import com.velocitypowered.api.proxy.Player;
import com.velocitypowered.api.proxy.ServerConnection;
import com.velocitypowered.api.proxy.crypto.IdentifiedKey;
import com.velocitypowered.api.proxy.messages.ChannelIdentifier;
import com.velocitypowered.api.proxy.messages.PluginMessageEncoder;
import com.velocitypowered.api.proxy.player.ChatSession;
import com.velocitypowered.api.proxy.player.PlayerSettings;
import com.velocitypowered.api.proxy.player.ResourcePackInfo;
import com.velocitypowered.api.proxy.player.SkinParts;
import com.velocitypowered.api.proxy.player.TabList;
import com.velocitypowered.api.proxy.player.TabListEntry;
import com.velocitypowered.api.proxy.server.PingOptions;
import com.velocitypowered.api.proxy.server.RegisteredServer;
import com.velocitypowered.api.proxy.server.ServerInfo;
import com.velocitypowered.api.util.GameProfile;
import com.velocitypowered.api.util.ModInfo;
import com.velocitypowered.api.util.ServerLink;
import java.net.InetSocketAddress;
import java.util.ArrayList;
import java.util.Collection;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Locale;
import java.util.Map;
import java.util.Optional;
import java.util.Set;
import java.util.UUID;
import java.util.concurrent.CompletableFuture;
import java.util.concurrent.ConcurrentHashMap;
import java.util.function.UnaryOperator;
import net.kyori.adventure.identity.Identity;
import net.kyori.adventure.key.Key;
import net.kyori.adventure.permission.PermissionChecker;
import net.kyori.adventure.pointer.Pointers;
import net.kyori.adventure.sound.Sound;
import net.kyori.adventure.sound.SoundStop;
import net.kyori.adventure.text.Component;
import net.kyori.adventure.text.ComponentLike;
import net.kyori.adventure.text.event.HoverEvent;
import net.kyori.adventure.text.object.PlayerHeadObjectContents;
import net.kyori.adventure.text.serializer.legacy.LegacyComponentSerializer;
import net.kyori.adventure.title.Title;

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
        private volatile Locale locale = Locale.ENGLISH;
        /** Resource packs a plugin offered and the last one the player accepted. */
        private volatile ResourcePackInfo pending;
        private volatile ResourcePackInfo applied;
        /** What plugins have said about this player's client, settings, chat completions and cookies. */
        volatile ModInfo mod;
        volatile String brand;
        volatile boolean loaded = true;
        volatile PlayerSettings settings = Stub.of(PlayerSettings.class, new Settings());
        private volatile List<ServerLink> links = List.of();
        final Set<String> completions = ConcurrentHashMap.newKeySet();
        final Map<Key, byte[]> cookies = new ConcurrentHashMap<>();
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
        public void setGameProfileProperties(List<GameProfile.Property> properties) {
            known = properties == null ? List.of() : List.copyOf(properties);
        }
        public Locale getEffectiveLocale() { return locale; }
        public void setEffectiveLocale(Locale value) { locale = value == null ? Locale.ENGLISH : value; }
        public boolean isActive() { return line(name) != null; }
        public boolean isOnlineMode() { return "true".equals(Host.backend.setting("online_mode")); }
        public long getPing() { return -1; }
        public String getClientBrand() { return brand; }
        public PlayerSettings getPlayerSettings() { return settings; }
        public boolean hasSentPlayerSettings() { return true; }
        public Optional<ModInfo> getModInfo() { return Optional.ofNullable(mod); }
        public IdentifiedKey getIdentifiedKey() { return null; }
        public boolean sendPluginMessage(ChannelIdentifier channel, byte[] data) {
            Host.backend.message(name, channel.getId(), data);
            return true;
        }
        public boolean sendPluginMessage(ChannelIdentifier channel, PluginMessageEncoder encoder) {
            com.google.common.io.ByteArrayDataOutput data = ByteStreams.newDataOutput();
            if (encoder != null) {
                encoder.encode(data);
            }
            return sendPluginMessage(channel, data.toByteArray());
        }
        /** Chat a plugin sends as this player: slash lines run on the proxy, other lines are shown to them. */
        public void spoofChatInput(String input) {
            if (input == null || input.isEmpty()) {
                return;
            }
            if (input.startsWith("/")) {
                Host.backend.command(input.substring(1));
            } else {
                Host.backend.tell(name, input);
            }
        }
        public void addCustomChatCompletions(Collection<String> added) {
            if (added != null) {
                completions.addAll(added);
            }
        }
        public void removeCustomChatCompletions(Collection<String> removed) {
            if (removed != null) {
                completions.removeAll(removed);
            }
        }
        public void setCustomChatCompletions(Collection<String> replacement) {
            completions.clear();
            if (replacement != null) {
                completions.addAll(replacement);
            }
        }
        /** Transfer to another host: if it is one of the proxy's servers, send the player there. */
        public void transferToHost(InetSocketAddress host) {
            if (host == null) {
                return;
            }
            String wanted = host.getHostString() + ":" + host.getPort();
            for (String line : Host.backend.servers()) {
                String[] w = line.split(" ", 2);
                if (w.length > 1 && w[1].equalsIgnoreCase(wanted)) {
                    Host.backend.send(name, w[0]);
                    return;
                }
            }
        }
        public void storeCookie(Key key, byte[] data) {
            if (key != null) {
                cookies.put(key, data == null ? new byte[0] : data.clone());
            }
        }
        public void requestCookie(Key key) {
            if (key != null) {
                Host.events.cookieRequest(api, key);
            }
        }
        public List<ServerLink> getServerLinks() { return links; }
        public void setServerLinks(List<ServerLink> value) { links = value == null ? List.of() : List.copyOf(value); }
        public TabList getTabList() { return tabs.api; }
        public Component getPlayerListHeader() { return header; }
        public Component getPlayerListFooter() { return footer; }
        public void clearPlayerListHeaderAndFooter() { tabs.clearHeaderAndFooter(); }
        public InetSocketAddress getRemoteAddress() { String[] w = line(name); return address(w == null ? "0.0.0.0:0" : w[3]); }
        public Optional<InetSocketAddress> getVirtualHost() { return Optional.empty(); }
        public Optional<String> getRawVirtualHost() { return Optional.empty(); }
        public ProtocolVersion getProtocolVersion() {
            String[] w = line(name);
            if (w != null && w.length > 4) {
                try {
                    return ProtocolVersion.getProtocolVersion(Integer.parseInt(w[4]));
                } catch (NumberFormatException e) {
                    return ProtocolVersion.UNKNOWN;
                }
            }
            return ProtocolVersion.MAXIMUM_VERSION;
        }
        public ProtocolState getProtocolState() { return ProtocolState.PLAY; }
        public HandshakeIntent getHandshakeIntent() { return HandshakeIntent.LOGIN; }
        public UUID getSessionId() { return uuid; }
        public Tristate getPermissionValue(String permission) { return permissions.getPermissionValue(permission); }
        public boolean hasPermission(String permission) { return getPermissionValue(permission).asBoolean(); }
        public Identity identity() { return Identity.identity(uuid); }
        public Key key() { return Key.key("player"); }
        public Pointers pointers() {
            return Pointers.builder()
                    .withDynamic(Identity.UUID, this::uuid)
                    .withDynamic(Identity.NAME, this::getUsername)
                    .withDynamic(Identity.LOCALE, this::getEffectiveLocale)
                    .withDynamic(PermissionChecker.POINTER, this::getPermissionChecker)
                    .build();
        }
        public PermissionChecker getPermissionChecker() {
            return permission -> switch (getPermissionValue(permission)) {
                case TRUE -> net.kyori.adventure.util.TriState.TRUE;
                case FALSE -> net.kyori.adventure.util.TriState.FALSE;
                case UNDEFINED -> net.kyori.adventure.util.TriState.NOT_SET;
            };
        }
        public HoverEvent<HoverEvent.ShowEntity> asHoverEvent(UnaryOperator<HoverEvent.ShowEntity> operator) {
            return HoverEvent.showEntity(operator.apply(HoverEvent.ShowEntity.showEntity(api, uuid, Component.text(name))));
        }
        public void applySkinToPlayerHeadContents(PlayerHeadObjectContents.Builder builder) {
            builder.name(name).id(uuid);
            if (hasSentPlayerSettings()) {
                builder.hat(settings.getSkinParts().hasHat());
            }
        }
        public void clearHeaderAndFooter() { clearPlayerListHeaderAndFooter(); }
        public void sendPlayerListHeader(Component text) {
            header = text == null ? Component.empty() : text;
            tabs.setHeaderAndFooter(header, footer);
        }
        public void sendPlayerListFooter(Component text) {
            footer = text == null ? Component.empty() : text;
            tabs.setHeaderAndFooter(header, footer);
        }
        public void sendPlayerListHeaderAndFooter(Component head, Component foot) {
            header = head == null ? Component.empty() : head;
            footer = foot == null ? Component.empty() : foot;
            tabs.setHeaderAndFooter(header, footer);
        }
        public void sendMessage(Component text) { Host.backend.tell(name, plain(text)); }
        public void sendMessage(ComponentLike text) { sendMessage(text == null ? Component.empty() : text.asComponent()); }
        public void sendActionBar(ComponentLike text) { sendActionBar(text == null ? Component.empty() : text.asComponent()); }
        /** Titles have no separate packet on the proxy: show the heading as chat text. */
        public void showTitle(Title title) {
            if (title != null) {
                Host.backend.tell(name, plain(title.title()));
            }
        }
        public void playSound(Sound sound) { }
        public void stopSound(SoundStop stop) { }
        public void sendPlainMessage(String text) { Host.backend.tell(name, text == null ? "" : text); }
        public void sendRichMessage(String text) { sendMessage(net.kyori.adventure.text.minimessage.MiniMessage.miniMessage().deserialize(text)); }
        public void sendActionBar(Component text) { Host.backend.tell(name, plain(text)); }
        public void disconnect(Component why) { Host.backend.kick(name, plain(why)); }

        public void sendResourcePack(String url) { sendResourcePack(url, null); }
        public void sendResourcePack(String url, byte[] hash) {
            sendResourcePackOffer(Stub.of(ResourcePackInfo.class, new Pack(url, hash)));
        }
        public void sendResourcePackOffer(ResourcePackInfo offer) { pending = offer; }
        public ResourcePackInfo getPendingResourcePack() { return pending; }
        public ResourcePackInfo getAppliedResourcePack() { return applied; }
        public Collection<ResourcePackInfo> getAppliedResourcePacks() {
            return applied == null ? List.of() : List.of(applied);
        }
        public Collection<ResourcePackInfo> getPendingResourcePacks() {
            return pending == null ? List.of() : List.of(pending);
        }
        /** What the player answered a resource pack offer, so applied and pending packs stay in step. */
        void answered(PlayerResourcePackStatusEvent.Status status, ResourcePackInfo pack) {
            if (status == PlayerResourcePackStatusEvent.Status.SUCCESSFUL) {
                applied = pack == null ? pending : pack;
                pending = null;
            } else if (status == PlayerResourcePackStatusEvent.Status.DECLINED
                    || status == PlayerResourcePackStatusEvent.Status.FAILED_DOWNLOAD
                    || status == PlayerResourcePackStatusEvent.Status.INVALID_URL
                    || status == PlayerResourcePackStatusEvent.Status.DISCARDED) {
                pending = null;
            }
        }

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
        public PlayerSettings.ChatMode getChatMode() { return PlayerSettings.ChatMode.SHOWN; }
        public boolean hasChatColors() { return true; }
        public SkinParts getSkinParts() { return new SkinParts((byte) 0x7f); }
        public PlayerSettings.MainHand getMainHand() { return PlayerSettings.MainHand.RIGHT; }
        public boolean isClientListingAllowed() { return true; }
        public boolean isTextFilteringEnabled() { return false; }
        public PlayerSettings.ParticleStatus getParticleStatus() { return PlayerSettings.ParticleStatus.ALL; }
    }

    /** A resource pack a plugin offered, as Velocity tells plugins about it. */
    public static final class Pack {
        final String url;
        final byte[] hash;
        final Component prompt = Component.empty();

        Pack(String url, byte[] hash) {
            this.url = url == null ? "" : url;
            this.hash = hash;
        }

        public UUID getId() { return UUID.nameUUIDFromBytes(url.getBytes(java.nio.charset.StandardCharsets.UTF_8)); }
        public String getUrl() { return url; }
        public Component getPrompt() { return prompt; }
        public boolean getShouldForce() { return false; }
        public byte[] getHash() { return hash; }
        public ResourcePackInfo.Origin getOrigin() { return ResourcePackInfo.Origin.PLUGIN_ON_PROXY; }
        public ResourcePackInfo.Origin getOriginalOrigin() { return ResourcePackInfo.Origin.PLUGIN_ON_PROXY; }
        public ResourcePackInfo.Builder asBuilder() { return builderFor(url); }
        public ResourcePackInfo.Builder asBuilder(String otherUrl) { return builderFor(otherUrl == null ? "" : otherUrl); }

        private ResourcePackInfo.Builder builderFor(String forUrl) {
            Proxy.Pack made = new Proxy.Pack(forUrl);
            made.id = getId();
            made.force = getShouldForce();
            made.hash = hash;
            made.prompt = prompt;
            return made.builder;
        }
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
        private final ProtocolState state;
        private final HandshakeIntent intent;
        private final UUID session;

        Asking(String from) { this(from, ProtocolState.PLAY, HandshakeIntent.LOGIN); }
        Asking(String from, ProtocolState state, HandshakeIntent intent) {
            this.from = from;
            this.state = state;
            this.intent = intent;
            this.session = UUID.randomUUID();
        }
        public InetSocketAddress getRemoteAddress() { return address(from); }
        public Optional<InetSocketAddress> getVirtualHost() { return Optional.empty(); }
        public Optional<String> getRawVirtualHost() { return Optional.empty(); }
        public boolean isActive() { return true; }
        public ProtocolVersion getProtocolVersion() { return ProtocolVersion.MAXIMUM_VERSION; }
        public ProtocolState getProtocolState() { return state; }
        public HandshakeIntent getHandshakeIntent() { return intent; }
        public UUID getSessionId() { return session; }
    }

    /** A session for a player's tab-list entry, as Velocity gives it to plugins. */
    public static final class Session {
        private final UUID id;
        final ChatSession api;

        Session(UUID id) {
            this.id = id == null ? new UUID(0, 0) : id;
            this.api = Stub.of(ChatSession.class, this);
        }

        public UUID getSessionId() { return id; }
        public IdentifiedKey getIdentifiedKey() { return null; }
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
        public boolean isClientLoaded() { return who.loaded; }
        public boolean sendPluginMessage(ChannelIdentifier channel, byte[] data) { return who.sendPluginMessage(channel, data); }
        public boolean sendPluginMessage(ChannelIdentifier channel, PluginMessageEncoder encoder) { return who.sendPluginMessage(channel, encoder); }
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
        public boolean sendPluginMessage(ChannelIdentifier channel, byte[] data) {
            for (Player one : getPlayersConnected()) {
                one.sendPluginMessage(channel, data);
            }
            return true;
        }
        public boolean sendPluginMessage(ChannelIdentifier channel, PluginMessageEncoder encoder) {
            for (Player one : getPlayersConnected()) {
                one.sendPluginMessage(channel, encoder);
            }
            return true;
        }
        public CompletableFuture<com.velocitypowered.api.proxy.server.ServerPing> ping() {
            return CompletableFuture.completedFuture(Host.serverPing(Host.backend.serverPing(info.getName())));
        }
        public CompletableFuture<com.velocitypowered.api.proxy.server.ServerPing> ping(PingOptions options) { return ping(); }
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
