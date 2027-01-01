package titan.bridge;

import java.io.File;
import java.util.ArrayList;
import java.util.Collection;
import java.util.List;
import java.util.UUID;
import java.util.logging.Logger;
import net.kyori.adventure.text.Component;
import org.bukkit.Server;
import org.bukkit.World;
import org.bukkit.command.CommandMap;
import org.bukkit.command.CommandSender;
import org.bukkit.command.ConsoleCommandSender;
import org.bukkit.command.PluginCommand;
import org.bukkit.entity.Player;
import org.bukkit.plugin.PluginManager;
import org.bukkit.plugin.ServicesManager;
import org.bukkit.plugin.SimpleServicesManager;
import org.bukkit.plugin.messaging.Messenger;
import org.bukkit.plugin.messaging.StandardMessenger;
import org.bukkit.scheduler.BukkitScheduler;

/** The server, as plugins see it. */
public final class TitanServer {
    // (Under the name Paper's own server goes by: plugins look at it to tell where they are.)
    final Server api = Subclass.named(Subclass.CRAFT + ".CraftServer", Handles.CraftServer.class, this);
    /** What the game's own server would be: there is none, so it is Titan's. */
    public Object getServer() { return this; }
    private final ServicesManager services = new SimpleServicesManager();
    private final Messenger messenger = new StandardMessenger();
    private final Logger logger = Logger.getLogger("Titan");
    private final Thread main = Thread.currentThread();

    public String getName() { return "Titan"; }
    public String getVersion() { return Host.backend.setting("version") + " (MC: " + getMinecraftVersion() + ")"; }
    public String getBukkitVersion() { return getMinecraftVersion() + "-R0.1-SNAPSHOT"; }
    public String getMinecraftVersion() { return Host.backend.setting("minecraft"); }
    public Logger getLogger() { return logger; }
    public PluginManager getPluginManager() { return Host.plugins.api; }
    public BukkitScheduler getScheduler() { return Host.scheduler.api; }
    public io.papermc.paper.threadedregions.scheduler.AsyncScheduler getAsyncScheduler() { return Host.scheduler.modern.async; }
    public io.papermc.paper.threadedregions.scheduler.GlobalRegionScheduler getGlobalRegionScheduler() { return Host.scheduler.modern.global; }
    public io.papermc.paper.threadedregions.scheduler.RegionScheduler getRegionScheduler() { return Host.scheduler.modern.region; }
    public boolean isOwnedByCurrentRegion(org.bukkit.World world, int cx, int cz) { return Host.onMain(); }
    public boolean isOwnedByCurrentRegion(org.bukkit.Location at) { return Host.onMain(); }
    public boolean isOwnedByCurrentRegion(org.bukkit.entity.Entity entity) { return Host.onMain(); }
    public boolean isGlobalTickThread() { return Host.onMain(); }
    public ServicesManager getServicesManager() { return services; }
    public Messenger getMessenger() { return messenger; }
    public ConsoleCommandSender getConsoleSender() { return Host.console.api; }
    public CommandMap getCommandMap() { return Host.commands; }
    // Scoreboards and the bars across the top of the screen (see Board and Bars).
    /** What a score counts: plugins' own are kept by the plugin, whatever the name says. */
    public static final class Counted {
        final String name;
        Counted(String name) { this.name = name; }
        public String getName() { return name; }
        public boolean isReadOnly() { return false; }
        public org.bukkit.scoreboard.RenderType getDefaultRenderType() { return name.equals("health") ? org.bukkit.scoreboard.RenderType.HEARTS : org.bukkit.scoreboard.RenderType.INTEGER; }
        @Override public boolean equals(Object other) { return other instanceof Counted c && c.name.equals(name); }
        @Override public int hashCode() { return name.hashCode(); }
    }

    public org.bukkit.scoreboard.Criteria getScoreboardCriteria(String name) { return Stub.of(org.bukkit.scoreboard.Criteria.class, new Counted(name)); }
    private final org.bukkit.scoreboard.ScoreboardManager boards = Stub.of(org.bukkit.scoreboard.ScoreboardManager.class, new Board.Manager());
    public org.bukkit.scoreboard.ScoreboardManager getScoreboardManager() { return boards; }
    public org.bukkit.boss.BossBar createBossBar(String title, org.bukkit.boss.BarColor colour, org.bukkit.boss.BarStyle style, org.bukkit.boss.BarFlag... flags) { return new Bars.Bar(null, title, colour, style, flags).api; }
    private final java.util.Map<org.bukkit.NamespacedKey, Bars.Bar> bars = new java.util.concurrent.ConcurrentHashMap<>();
    public org.bukkit.boss.KeyedBossBar createBossBar(org.bukkit.NamespacedKey key, String title, org.bukkit.boss.BarColor colour, org.bukkit.boss.BarStyle style, org.bukkit.boss.BarFlag... flags) { Bars.Bar made = new Bars.Bar(key, title, colour, style, flags); bars.put(key, made); return made.api; }
    public org.bukkit.boss.KeyedBossBar getBossBar(org.bukkit.NamespacedKey key) { Bars.Bar one = bars.get(key); return one == null ? null : one.api; }
    public boolean removeBossBar(org.bukkit.NamespacedKey key) { Bars.Bar one = bars.remove(key); if (one != null) one.removeAll(); return one != null; }
    public java.util.Iterator<org.bukkit.boss.KeyedBossBar> getBossBars() { List<org.bukkit.boss.KeyedBossBar> all = new java.util.ArrayList<>(); bars.values().forEach(b -> all.add(b.api)); return all.iterator(); }

    // Inventories plugins make to show players (see Menu).
    private static Component words(String title) { return title == null ? Component.text("Chest") : net.kyori.adventure.text.serializer.legacy.LegacyComponentSerializer.legacySection().deserialize(title); }
    public org.bukkit.inventory.Inventory createInventory(org.bukkit.inventory.InventoryHolder holder, int size, Component title) {
        if (size < 9 || size > 54 || size % 9 != 0) {
            throw new IllegalArgumentException("Size for custom inventory must be a multiple of 9 between 9 and 54 slots (got " + size + ")");
        }
        return new Menu(holder, org.bukkit.event.inventory.InventoryType.CHEST, size, title == null ? Component.text("Chest") : title).api;
    }

    public org.bukkit.inventory.Inventory createInventory(org.bukkit.inventory.InventoryHolder holder, int size) { return createInventory(holder, size, (Component) null); }
    public org.bukkit.inventory.Inventory createInventory(org.bukkit.inventory.InventoryHolder holder, int size, String title) { return createInventory(holder, size, words(title)); }
    public org.bukkit.inventory.Inventory createInventory(org.bukkit.inventory.InventoryHolder holder, org.bukkit.event.inventory.InventoryType type, Component title) {
        if (!type.isCreatable()) {
            throw new IllegalArgumentException("InventoryType." + type + " is not creatable and doesn't have an InventoryView");
        }
        return new Menu(holder, type, type.getDefaultSize(), title == null ? type.defaultTitle() : title).api;
    }
    public org.bukkit.inventory.Inventory createInventory(org.bukkit.inventory.InventoryHolder holder, org.bukkit.event.inventory.InventoryType type) { return createInventory(holder, type, (Component) null); }
    public org.bukkit.inventory.Inventory createInventory(org.bukkit.inventory.InventoryHolder holder, org.bukkit.event.inventory.InventoryType type, String title) { return createInventory(holder, type, words(title)); }

    public org.bukkit.inventory.Merchant createMerchant() { return new Windows.Shop(null).api; }
    public org.bukkit.inventory.Merchant createMerchant(Component title) { return new Windows.Shop(title).api; }
    public org.bukkit.inventory.Merchant createMerchant(String title) { return new Windows.Shop(title == null ? null : words(title)).api; }

    /** Somebody who may not be on: their name and id, and the player themselves if they are. */
    public static final class Away {
        final java.util.UUID id;
        final String name;
        Away(java.util.UUID id, String name) { this.id = id; this.name = name != null ? name : Known.of(id).name; }
        private TitanPlayer on() { return Host.players.get(id); }
        public java.util.UUID getUniqueId() { return id; }
        public String getName() { return name; }
        public boolean isOnline() { return on() != null; }
        public boolean isConnected() { return on() != null; }
        public org.bukkit.entity.Player getPlayer() { TitanPlayer on = on(); return on == null ? null : on.api; }
        public boolean hasPlayedBefore() { return Known.of(id).before; }
        public boolean isOp() { return name != null && Host.backend.isOp(name); }
        public boolean isBanned() { return name != null && java.util.Arrays.asList(Host.backend.listed("banned")).contains(name); }
        public boolean isWhitelisted() { return name != null && java.util.Arrays.asList(Host.backend.listed("whitelist")).contains(name); }
        public long getFirstPlayed() { return Known.of(id).first; }
        public long getLastPlayed() { return Known.of(id).last; }
        public long getLastSeen() { return Known.of(id).last; }
        public long getLastLogin() { return Known.of(id).last; }
        public com.destroystokyo.paper.profile.PlayerProfile getPlayerProfile() { return Profile.of(id, name); }
        public void setOp(boolean to) { Host.backend.command((to ? "op " : "deop ") + name); }
        public void setWhitelisted(boolean to) { Host.backend.command("whitelist " + (to ? "add " : "remove ") + name); }
        public org.bukkit.persistence.PersistentDataContainer getPersistentDataContainer() { return Pdc.stored(id.toString()); }
        public int getStatistic(org.bukkit.Statistic what) { return Stats.get(id, what, null); }
        public int getStatistic(org.bukkit.Statistic what, org.bukkit.Material of) { return Stats.get(id, what, of); }
        public int getStatistic(org.bukkit.Statistic what, org.bukkit.entity.EntityType of) { return Stats.get(id, what, of); }
        public void setStatistic(org.bukkit.Statistic what, int to) { Stats.set(id, what, null, to); }
        public void setStatistic(org.bukkit.Statistic what, org.bukkit.Material of, int to) { Stats.set(id, what, of, to); }
        public void setStatistic(org.bukkit.Statistic what, org.bukkit.entity.EntityType of, int to) { Stats.set(id, what, of, to); }
        public java.util.Map<String, Object> serialize() { return new java.util.LinkedHashMap<>(java.util.Map.of("UUID", id.toString())); }
        public org.bukkit.Location getBedSpawnLocation() { return null; }
        public org.bukkit.Location getRespawnLocation() { return null; }
        public org.bukkit.Location getRespawnLocation(boolean load) { return null; }
        public org.bukkit.Location getLastDeathLocation() { return null; }
        public org.bukkit.Location getLocation() { return null; }
        @Override public boolean equals(Object other) { return other instanceof Away a && a.id.equals(id); }
        @Override public int hashCode() { return id.hashCode(); }
    }

    /** By name: whoever is on by that name, else the id the game gives a name when it cannot ask (an offline server's). */
    public org.bukkit.OfflinePlayer getOfflinePlayer(String name) {
        for (TitanPlayer on : Host.players.values()) {
            if (on.name.equalsIgnoreCase(name)) {
                return on.api;
            }
        }
        java.util.UUID known = Known.id(name);
        return Stub.of(org.bukkit.OfflinePlayer.class, new Away(known != null ? known : java.util.UUID.nameUUIDFromBytes(("OfflinePlayer:" + name).getBytes(java.nio.charset.StandardCharsets.UTF_8)), name));
    }

    public org.bukkit.OfflinePlayer getOfflinePlayer(java.util.UUID id) {
        TitanPlayer on = Host.players.get(id);
        return on != null ? on.api : Stub.of(org.bukkit.OfflinePlayer.class, new Away(id, null));
    }

    /** Somebody of whom both are known. */
    org.bukkit.OfflinePlayer known(java.util.UUID id, String name) { TitanPlayer on = Host.players.get(id); return on != null ? on.api : Stub.of(org.bukkit.OfflinePlayer.class, new Away(id, name)); }

    public org.bukkit.OfflinePlayer getOfflinePlayerIfCached(String name) {
        for (TitanPlayer on : Host.players.values()) {
            if (on.name.equalsIgnoreCase(name)) {
                return on.api;
            }
        }
        java.util.UUID known = Known.id(name);
        return known == null ? null : getOfflinePlayer(known);
    }

    public org.bukkit.OfflinePlayer[] getOfflinePlayers() { return Known.all().stream().map(this::getOfflinePlayer).toArray(org.bukkit.OfflinePlayer[]::new); }

    public com.destroystokyo.paper.profile.PlayerProfile createProfile(java.util.UUID id) { return Profile.of(id, null); }
    public com.destroystokyo.paper.profile.PlayerProfile createProfile(String name) { return Profile.of(null, name); }
    public com.destroystokyo.paper.profile.PlayerProfile createProfile(java.util.UUID id, String name) { return Profile.of(id, name); }
    public com.destroystokyo.paper.profile.PlayerProfile createProfileExact(java.util.UUID id, String name) { return Profile.of(id, name); }

    /** The help the game's own /help would show, which Titan has its own of: what plugins add to it is taken and left. */
    public static final class Help {
        public void registerHelpTopicFactory(Class<?> commandClass, org.bukkit.help.HelpTopicFactory<?> factory) { }
        public void addTopic(org.bukkit.help.HelpTopic topic) { }
        public void clear() { }
        public org.bukkit.help.HelpTopic getHelpTopic(String name) { return null; }
        public java.util.Collection<org.bukkit.help.HelpTopic> getHelpTopics() { return List.of(); }
        public List<String> getIgnoredPlugins() { return List.of(); }
    }

    /** A tag of the game's (logs, wool and so on): what is in it, as Titan has it. */
    public static final class GameTag {
        final org.bukkit.NamespacedKey key;
        final java.util.Set<String> names;
        private java.util.Set<org.bukkit.Keyed> values;

        GameTag(String kind, org.bukkit.NamespacedKey key) {
            this.key = key;
            this.names = java.util.Set.of(Host.backend.tag(kind, key.toString()));
        }

        public boolean isTagged(org.bukkit.Keyed item) { return item != null && names.contains(item.getKey().toString()); }

        public java.util.Set<org.bukkit.Keyed> getValues() {
            if (values == null) {
                java.util.Set<org.bukkit.Keyed> found = new java.util.LinkedHashSet<>();
                for (String name : names) {
                    org.bukkit.Material one = org.bukkit.Material.matchMaterial(name);
                    if (one != null) {
                        found.add(one);
                    }
                }
                values = java.util.Collections.unmodifiableSet(found);
            }
            return values;
        }

        public org.bukkit.NamespacedKey getKey() { return key; }
        public net.kyori.adventure.key.Key key() { return key; }
        @Override public boolean equals(Object other) { return other instanceof GameTag t && t.key.equals(key); }
        @Override public int hashCode() { return key.hashCode(); }
    }

    private final java.util.Map<String, org.bukkit.Tag<?>> tags = new java.util.concurrent.ConcurrentHashMap<>();

    /** The API says "blocks" and "items" where the game's data says "block" and "item". */
    private static String tagKind(String registry) { return registry.endsWith("s") ? registry.substring(0, registry.length() - 1) : registry; }

    @SuppressWarnings({"unchecked", "rawtypes"})
    public <T extends org.bukkit.Keyed> org.bukkit.Tag<T> getTag(String registry, org.bukkit.NamespacedKey tag, Class<T> kind) {
        return (org.bukkit.Tag<T>) tags.computeIfAbsent(registry + " " + tag, k -> (org.bukkit.Tag) Stub.of(org.bukkit.Tag.class, new GameTag(tagKind(registry), tag)));
    }

    public <T extends org.bukkit.Keyed> Iterable<org.bukkit.Tag<T>> getTags(String registry, Class<T> kind) {
        List<org.bukkit.Tag<T>> all = new java.util.ArrayList<>();
        for (String name : Host.backend.tagNames(tagKind(registry))) {
            org.bukkit.NamespacedKey key = org.bukkit.NamespacedKey.fromString(name);
            if (key != null) {
                all.add(getTag(registry, key, kind));
            }
        }
        return all;
    }

    /** One who is banned; what is changed of it counts once it is saved. */
    public static final class Banned {
        final boolean address;
        final String target;
        private String reason;
        Banned(boolean address, String target, String reason) { this.address = address; this.target = target; this.reason = reason; }
        public String getTarget() { return target; }
        public Object getBanTarget() { try { return address ? java.net.InetAddress.getByName(target) : Profile.of(Known.id(target), target); } catch (java.net.UnknownHostException e) { return null; } }
        public String getReason() { return reason != null ? reason : "Banned by an operator."; }
        public void setReason(String to) { reason = to; }
        public String getSource() { return "Server"; }
        public java.util.Date getCreated() { return new java.util.Date(0); }
        public java.util.Date getExpiration() { return null; }
        public void save() { Host.backend.command((address ? "ban-ip " : "ban ") + target + " " + getReason()); }
        public void remove() { Host.backend.command((address ? "pardon-ip " : "pardon ") + target); }
        @Override public boolean equals(Object other) { return other instanceof Banned b && b.address == address && b.target.equals(target); }
        @Override public int hashCode() { return target.hashCode(); }
    }

    /** The server's list of who is banned, by name or by address: read from Titan's, and changed by its own commands. */
    public static final class Bans {
        final boolean addresses;
        Bans(boolean addresses) { this.addresses = addresses; }
        /** Who is on it, and why where that was said. */
        private java.util.Map<String, String> now() {
            java.util.Map<String, String> out = new java.util.TreeMap<>(String.CASE_INSENSITIVE_ORDER);
            for (String line : Host.backend.listed(addresses ? "banned-ips" : "banned")) { String[] w = line.split(" ", 2); out.put(w[0], w.length > 1 ? w[1] : ""); }
            return out;
        }
        private static String said(Object target) { return target instanceof com.destroystokyo.paper.profile.PlayerProfile p ? p.getName() : target instanceof java.net.InetAddress a ? a.getHostAddress() : String.valueOf(target); }
        public boolean isBanned(String target) { return target != null && now().containsKey(target); }
        public boolean isBanned(Object target) { return isBanned(said(target)); }
        public org.bukkit.BanEntry<?> getBanEntry(String target) { return isBanned(target) ? entry(target) : null; }
        public org.bukkit.BanEntry<?> getBanEntry(Object target) { return getBanEntry(said(target)); }
        private org.bukkit.BanEntry<?> entry(String target) { return Stub.of(org.bukkit.BanEntry.class, new Banned(addresses, target, java.util.Objects.requireNonNullElse(now().get(target), "").isEmpty() ? null : now().get(target))); }
        public org.bukkit.BanEntry<?> addBan(String target, String reason, java.util.Date until, String source) { Host.backend.command((addresses ? "ban-ip " : "ban ") + target + (reason == null ? "" : " " + reason)); return entry(target); }
        public org.bukkit.BanEntry<?> addBan(Object target, String reason, java.util.Date until, String source) { return addBan(said(target), reason, until, source); }
        public void pardon(String target) { Host.backend.command((addresses ? "pardon-ip " : "pardon ") + target); }
        public void pardon(Object target) { pardon(said(target)); }
        public java.util.Set<org.bukkit.BanEntry<?>> getBanEntries() { java.util.Set<org.bukkit.BanEntry<?>> out = new java.util.HashSet<>(); now().keySet().forEach(n -> out.add(entry(n))); return out; }
        public java.util.Set<org.bukkit.BanEntry<?>> getEntries() { return getBanEntries(); }
    }

    @SuppressWarnings("unchecked")
    public <B extends org.bukkit.BanList<?>> B getBanList(org.bukkit.BanList.Type type) { return (B) Stub.of(org.bukkit.BanList.class, new Bans(type == org.bukkit.BanList.Type.IP)); }
    private java.util.Set<org.bukkit.OfflinePlayer> named(String list) {
        java.util.Set<org.bukkit.OfflinePlayer> out = new java.util.LinkedHashSet<>();
        for (String name : Host.backend.listed(list)) {
            out.add(getOfflinePlayer(name));
        }
        return out;
    }

    public java.util.Set<org.bukkit.OfflinePlayer> getOperators() { return named("ops"); }
    public java.util.Set<org.bukkit.OfflinePlayer> getBannedPlayers() { return named("banned"); }
    public java.util.Set<org.bukkit.OfflinePlayer> getWhitelistedPlayers() { return named("whitelist"); }
    public java.util.Set<String> getIPBans() { return new java.util.LinkedHashSet<>(java.util.Arrays.asList(Host.backend.listed("banned-ips"))); }
    public void banIP(String address) { Host.backend.command("ban-ip " + address); }
    public void unbanIP(String address) { Host.backend.command("pardon-ip " + address); }
    public void banIP(java.net.InetAddress address) { if (address != null) banIP(address.getHostAddress()); }
    public void unbanIP(java.net.InetAddress address) { if (address != null) unbanIP(address.getHostAddress()); }

    private final org.bukkit.help.HelpMap help = Stub.of(org.bukkit.help.HelpMap.class, new Help());
    public org.bukkit.help.HelpMap getHelpMap() { return help; }
    public File getWorldContainer() { return new File("."); }
    public File getPluginsFolder() { return Host.folder; }
    public File getUpdateFolderFile() { return new File(Host.folder, "update"); }
    public String getUpdateFolder() { return "update"; }
    public boolean isPrimaryThread() { return Host.onMain(); }
    public boolean isStopping() { return Host.stopping; }
    public int getCurrentTick() { return Host.ticks; }
    private static double asked(String what, double otherwise) {
        try { return Double.parseDouble(Host.backend.ask(what, "", "")); } catch (NumberFormatException | NullPointerException e) { return otherwise; }
    }

    /** Ticks a second over the last minute (the server keeps the one figure, given for each of the three spans). */
    public double[] getTPS() { double tps = Math.min(20, asked("tps", 20)); return new double[] {tps, tps, tps}; }
    /** How long each of the last hundred ticks took, in nanoseconds (nothing for those there have not been yet). */
    public long[] getTickTimes() {
        long[] out = new long[100];
        int at = 0;
        for (String one : Host.backend.ask("ticks", "", "").split(" ")) {
            if (!one.isEmpty() && at < out.length) {
                out[at++] = Long.parseLong(one);
            }
        }
        return out;
    }
    public double getAverageTickTime() { return asked("mspt", 0); }
    private int idle;
    public int getIdleTimeout() { return idle; }
    public void setIdleTimeout(int seconds) { idle = Math.max(0, seconds); }
    /** Vanilla tries one spawn per category per tick (the defaults on {@link Server} all come here). */
    public int getTicksPerSpawns(org.bukkit.entity.SpawnCategory category) { return 1; }
    public java.nio.file.Path getLevelDirectory() { return new File(Host.backend.setting("world_dir")).getAbsoluteFile().toPath(); }
    public int getMaxWorldSize() { return 29999984; }
    public boolean getGenerateStructures() { return true; }
    private int spawnRadius = -1;
    public int getSpawnRadius() { return spawnRadius >= 0 ? spawnRadius : number("spawn_protection"); }
    public void setSpawnRadius(int to) { spawnRadius = Math.max(0, to); }

    public org.bukkit.GameMode getDefaultGameMode() {
        return switch (Host.backend.setting("default_gamemode")) {
            case "creative" -> org.bukkit.GameMode.CREATIVE;
            case "adventure" -> org.bukkit.GameMode.ADVENTURE;
            case "spectator" -> org.bukkit.GameMode.SPECTATOR;
            default -> org.bukkit.GameMode.SURVIVAL;
        };
    }

    public org.bukkit.entity.Entity getEntity(java.util.UUID id) { return Being.of(id.toString()); }

    /** Whoever a selector ({@code @e[type=cow]}) finds, as somebody. */
    public List<org.bukkit.entity.Entity> selectEntities(CommandSender by, String selector) {
        String got = Game.ask("select", selector, by instanceof org.bukkit.entity.Entity one ? Being.who(one) : "");
        if (got.startsWith("!")) {
            throw new IllegalArgumentException("Could not parse selector: " + selector);
        }
        List<org.bukkit.entity.Entity> out = new ArrayList<>();
        for (String line : got.split("\n")) {
            Being.Told told = Being.Told.read(line);
            if (told != null) {
                out.add(Being.of(told));
            }
        }
        return out;
    }

    public com.destroystokyo.paper.profile.PlayerProfile createPlayerProfile(java.util.UUID id) { return Profile.of(id, null); }
    public com.destroystokyo.paper.profile.PlayerProfile createPlayerProfile(String name) { return Profile.of(null, name); }
    public com.destroystokyo.paper.profile.PlayerProfile createPlayerProfile(java.util.UUID id, String name) { return Profile.of(id, name); }

    private String customMotd;
    public String getMotd() { return customMotd != null ? customMotd : Host.backend.setting("motd"); }
    public Component motd() { return Component.text(getMotd()); }
    public void setMotd(String to) { customMotd = to; }
    public void motd(Component to) { customMotd = to == null ? "" : net.kyori.adventure.text.serializer.legacy.LegacyComponentSerializer.legacySection().serialize(to); }
    private int maxPlayers = -1;
    public int getMaxPlayers() { return maxPlayers >= 0 ? maxPlayers : number("max_players"); }
    public void setMaxPlayers(int to) { maxPlayers = Math.max(0, to); }
    public int getPort() { return number("port"); }
    public String getIp() { return ""; }
    public boolean getOnlineMode() { return "true".equals(Host.backend.setting("online_mode")); }
    public int getViewDistance() { return number("view_distance"); }
    public int getSimulationDistance() { return number("simulation_distance"); }

    private static int number(String setting) {
        try {
            return Integer.parseInt(Host.backend.setting(setting));
        } catch (NumberFormatException e) {
            return 0;
        }
    }

    public Collection<? extends Player> getOnlinePlayers() {
        List<Player> out = new ArrayList<>();
        Host.players.values().forEach(p -> out.add(p.api));
        return out;
    }

    public Player getPlayer(String name) {
        Player exact = getPlayerExact(name);
        if (exact != null) {
            return exact;
        }
        String low = name.toLowerCase(java.util.Locale.ROOT);
        for (TitanPlayer p : Host.players.values()) {
            if (p.name.toLowerCase(java.util.Locale.ROOT).startsWith(low)) {
                return p.api;
            }
        }
        return null;
    }

    public Player getPlayerExact(String name) {
        for (TitanPlayer p : Host.players.values()) {
            if (p.name.equalsIgnoreCase(name)) {
                return p.api;
            }
        }
        return null;
    }

    public Player getPlayer(UUID id) {
        TitanPlayer p = Host.players.get(id);
        return p == null ? null : p.api;
    }

    public List<Player> matchPlayer(String name) {
        Player p = getPlayer(name);
        return p == null ? List.of() : List.of(p);
    }

    public List<World> getWorlds() {
        List<World> out = new ArrayList<>();
        for (TitanWorld one : Host.allWorlds()) {
            out.add(one.api);
        }
        return out;
    }

    public World createWorld(org.bukkit.WorldCreator creator) { return Host.createWorld(creator).api; }

    public World getWorld(String name) {
        for (TitanWorld one : Host.allWorlds()) {
            if (one.getName().equalsIgnoreCase(name)) {
                return one.api;
            }
        }
        return null;
    }

    public World getWorld(UUID id) {
        for (TitanWorld one : Host.allWorlds()) {
            if (one.getUID().equals(id)) {
                return one.api;
            }
        }
        return null;
    }

    public World getWorld(net.kyori.adventure.key.Key key) { return getWorld(new org.bukkit.NamespacedKey(key.namespace(), key.value())); }
    public World getWorld(org.bukkit.NamespacedKey key) {
        for (TitanWorld one : Host.allWorlds()) {
            if (one.getKey().equals(key)) {
                return one.api;
            }
        }
        return null;
    }

    public int broadcastMessage(String text) {
        if (More.HEARD.contains("org.bukkit.event.server.BroadcastMessageEvent")) {
            java.util.Set<org.bukkit.command.CommandSender> to = new java.util.HashSet<>(getOnlinePlayers());
            to.add(Host.console.api);
            var event = new org.bukkit.event.server.BroadcastMessageEvent(!isPrimaryThread(), text == null ? "" : text, to);
            Host.plugins.callEvent(event);
            if (event.isCancelled()) {
                return 0;
            }
            text = event.getMessage();
        }
        Host.backend.broadcast(text == null ? "" : text);
        return Host.players.size();
    }

    /** To everybody (or those with a permission), whole: its hover, clicks and all. The console is shown the words. */
    public int broadcast(Component text, String permission) {
        if (text == null) {
            return 0;
        }
        int told = 0;
        for (TitanPlayer one : Host.players.values()) {
            if (permission == null || one.hasPermission(permission)) {
                one.sendMessage(text);
                told++;
            }
        }
        Host.backend.log(0, TitanPlayer.plain(text));
        return told;
    }

    public int broadcast(Component text) { return broadcast(text, null); }
    public int broadcast(String text, String permission) { return broadcast(net.kyori.adventure.text.serializer.legacy.LegacyComponentSerializer.legacySection().deserialize(text == null ? "" : text), permission); }
    public boolean suggestPlayerNamesWhenNullTabCompletions() { return true; }
    public void sendMessage(Component text) { broadcast(text); }

    public boolean dispatchCommand(CommandSender sender, String line) {
        if (Host.commands.dispatch(sender, line)) {
            return true;
        }
        // Not a plugin's: the server's own.
        if (sender instanceof Player player) {
            Host.backend.commandAs(player.getName(), line);
        } else {
            Host.backend.command(line);
        }
        return true;
    }

    public PluginCommand getPluginCommand(String name) {
        return Host.commands.getCommand(name) instanceof PluginCommand command ? command : null;
    }

    public Component permissionMessage() { return Component.text("You do not have permission to use this command.", net.kyori.adventure.text.format.NamedTextColor.RED); }
    public String getPermissionMessage() { return "\u00a7cYou do not have permission to use this command."; }
    public org.bukkit.inventory.ItemFactory getItemFactory() { return Items.FACTORY; }
    public org.bukkit.block.data.BlockData createBlockData(org.bukkit.Material type) { return new TitanBlockData(Host.backend.defaultState(type.getKey().toString())).api; }
    public org.bukkit.block.data.BlockData createBlockData(String state) { return new TitanBlockData(state.contains("[") ? state : Host.backend.defaultState(state)).api; }
    public org.bukkit.block.data.BlockData createBlockData(org.bukkit.Material type, String properties) { return new TitanBlockData(type.getKey() + (properties == null ? "" : properties)).api; }
    private final org.bukkit.UnsafeValues unsafe = Stub.of(org.bukkit.UnsafeValues.class, new Unsafe());
    public org.bukkit.UnsafeValues getUnsafe() { return unsafe; }

    /** What the API calls unsafe: the odds and ends plugins ask of a server to find out what it is. */
    public static final class Unsafe {
        public String get(Class<?> of, String name) { return Old.now(name, of.getName().replace('.', '/')); }
        public <B extends org.bukkit.Keyed> B get(io.papermc.paper.registry.RegistryKey<B> of, org.bukkit.NamespacedKey key) { return io.papermc.paper.registry.RegistryAccess.registryAccess().getRegistry(of).get(key); }
        public int getDataVersion() { return Integer.parseInt(Host.backend.setting("data_version")); }
        public int getProtocolVersion() { return Integer.parseInt(Host.backend.setting("protocol")); }
        public String getMainLevelName() { return "world"; }
        public boolean isSupportedApiVersion(String version) { return true; }
        public String getTimingsServerName() { return "Titan"; }

        // The names blocks and items had before 1.13 ("LEGACY_WOOD"): the one of today's with the same name, or air.
        public org.bukkit.Material fromLegacy(org.bukkit.Material old) {
            if (old == null || !old.name().startsWith("LEGACY_")) {
                return old;
            }
            org.bukkit.Material now = org.bukkit.Material.getMaterial(old.name().substring(7));
            return now == null ? org.bukkit.Material.AIR : now;
        }

        public org.bukkit.Material fromLegacy(org.bukkit.material.MaterialData old) { return fromLegacy(old.getItemType()); }
        public org.bukkit.Material fromLegacy(org.bukkit.material.MaterialData old, boolean item) { return fromLegacy(old.getItemType()); }
        public org.bukkit.block.data.BlockData fromLegacy(org.bukkit.Material old, byte data) { return Host.server.createBlockData(fromLegacy(old)); }
        public org.bukkit.Material toLegacy(org.bukkit.Material now) { return now; }
        public org.bukkit.Material getMaterial(String name, int version) { return org.bukkit.Material.matchMaterial(name); }
        public org.bukkit.inventory.ItemStack deserializeStack(java.util.Map<String, Object> from) { return Items.deserialize(from); }
        public com.google.gson.JsonObject serializeItemAsJson(org.bukkit.inventory.ItemStack stack) { com.google.gson.JsonObject out = new com.google.gson.JsonObject(); out.addProperty("item", Items.of(stack).text()); return out; }
        public org.bukkit.inventory.ItemStack deserializeItemFromJson(com.google.gson.JsonObject from) { org.bukkit.inventory.ItemStack out = Items.api(Items.read(from.get("item").getAsString())); if (out == null) throw new IllegalArgumentException("Not an item"); return out; }
        /** (The part after the item's name, as /give takes it.) */
        public org.bukkit.inventory.ItemStack modifyItemStack(org.bukkit.inventory.ItemStack stack, String with) { Items.Stack made = Items.read(Game.ask("item_text", stack.getType().getKey() + with, "")); if (made != null) Items.of(stack).parts = made.parts; return stack; }
        public byte[] processClass(org.bukkit.plugin.PluginDescriptionFile of, String path, byte[] bytes) { return bytes; }

    }

    /** What hurt something, as a plugin puts it together and reads it back. */
    public static final class Damage {
        final org.bukkit.damage.DamageType type;
        org.bukkit.entity.Entity causing;
        org.bukkit.entity.Entity direct;
        org.bukkit.Location at;
        final org.bukkit.damage.DamageSource.Builder builder = Stub.of(org.bukkit.damage.DamageSource.Builder.class, this);

        Damage(org.bukkit.damage.DamageType type) { this.type = type; }
        public org.bukkit.damage.DamageSource.Builder withCausingEntity(org.bukkit.entity.Entity entity) { causing = entity; return builder; }
        public org.bukkit.damage.DamageSource.Builder withDirectEntity(org.bukkit.entity.Entity entity) { direct = entity; return builder; }
        public org.bukkit.damage.DamageSource.Builder withDamageLocation(org.bukkit.Location where) { at = where; return builder; }
        public org.bukkit.damage.DamageSource.Builder withDamageContext(java.util.function.Consumer<net.kyori.adventure.pointer.Pointers.Builder> context) { return builder; }
        public org.bukkit.damage.DamageSource build() { return Stub.of(org.bukkit.damage.DamageSource.class, this); }
        public org.bukkit.damage.DamageType getDamageType() { return type; }
        public org.bukkit.entity.Entity getCausingEntity() { return causing; }
        public org.bukkit.entity.Entity getDirectEntity() { return direct == null ? causing : direct; }
        public org.bukkit.Location getDamageLocation() { return at; }
        public org.bukkit.Location getSourceLocation() { return at; }
        public boolean isIndirect() { return direct != null && direct != causing; }
        public float getFoodExhaustion() { return 0.1f; }
        public boolean scalesWithDifficulty() { return false; }
    }

    // Recipes (see Recipes).
    public boolean addRecipe(org.bukkit.inventory.Recipe recipe) { return Recipes.add(recipe); }
    public boolean addRecipe(org.bukkit.inventory.Recipe recipe, boolean tell) { return Recipes.add(recipe); }
    public boolean addRecipes(Iterable<org.bukkit.inventory.Recipe> more) {
        boolean any = false;
        for (org.bukkit.inventory.Recipe one : more) {
            any |= Recipes.add(one);
        }
        return any;
    }
    public org.bukkit.inventory.Recipe getRecipe(org.bukkit.NamespacedKey key) { return Recipes.named(key); }
    public boolean hasRecipe(org.bukkit.NamespacedKey key) { return key != null && Recipes.named(key) != null; }
    public boolean removeRecipe(org.bukkit.NamespacedKey key) { return Recipes.remove(key); }
    public boolean removeRecipe(org.bukkit.NamespacedKey key, boolean tell) { return Recipes.remove(key); }
    public boolean removeRecipes(Iterable<org.bukkit.NamespacedKey> keys) {
        boolean any = false;
        for (org.bukkit.NamespacedKey one : keys) {
            if (one != null) {
                any |= Recipes.remove(one);
            }
        }
        return any;
    }
    public java.util.Iterator<org.bukkit.inventory.Recipe> recipeIterator() { return Recipes.all(); }
    public List<org.bukkit.inventory.Recipe> getRecipesFor(org.bukkit.inventory.ItemStack of) { return Recipes.of(of); }
    public org.bukkit.inventory.Recipe getCraftingRecipe(org.bukkit.inventory.ItemStack[] grid, World world) { return Recipes.crafting(grid); }
    /** A picture for the server list, kept as the list is sent it. */
    public static final class Icon {
        private final String data;
        Icon(byte[] png) { data = png == null || png.length == 0 ? null : "data:image/png;base64," + java.util.Base64.getEncoder().encodeToString(png); }
        public String getData() { return data; }
        public boolean isEmpty() { return data == null; }
    }
    private org.bukkit.util.CachedServerIcon icon;
    public org.bukkit.util.CachedServerIcon getServerIcon() {
        if (icon == null) icon = Stub.of(org.bukkit.util.CachedServerIcon.class, new Icon(null));
        return icon;
    }
    public org.bukkit.util.CachedServerIcon loadServerIcon(java.io.File file) throws Exception { return Stub.of(org.bukkit.util.CachedServerIcon.class, new Icon(java.nio.file.Files.readAllBytes(file.toPath()))); }
    public org.bukkit.util.CachedServerIcon loadServerIcon(java.awt.image.BufferedImage image) throws Exception {
        if (image.getWidth() != 64 || image.getHeight() != 64) throw new IllegalArgumentException("Must be 64 pixels wide and high");
        var out = new java.io.ByteArrayOutputStream();
        javax.imageio.ImageIO.write(image, "PNG", out);
        return Stub.of(org.bukkit.util.CachedServerIcon.class, new Icon(out.toByteArray()));
    }

    /** What a grid makes and what is left lying in it: a bucket of the milk, one less of all else. */
    public static final class Crafted {
        private final org.bukkit.inventory.ItemStack[] grid = new org.bukkit.inventory.ItemStack[9];
        private final org.bukkit.inventory.ItemStack made;
        Crafted(org.bukkit.inventory.ItemStack[] from) {
            made = Recipes.craft(from);
            for (int i = 0; i < 9; i++) {
                org.bukkit.inventory.ItemStack one = i < from.length ? from[i] : null;
                if (Slots.nothing(one)) { grid[i] = Items.stack(org.bukkit.Material.AIR, 0); continue; }
                grid[i] = one.clone();
                if (made.isEmpty()) continue;
                org.bukkit.Material left = one.getType().getCraftingRemainingItem();
                if (one.getAmount() > 1) grid[i].setAmount(one.getAmount() - 1); else grid[i] = left == null ? Items.stack(org.bukkit.Material.AIR, 0) : Items.stack(left, 1);
            }
        }
        public org.bukkit.inventory.ItemStack getResult() { return made; }
        public org.bukkit.inventory.ItemStack[] getResultingMatrix() { return grid; }
        public List<org.bukkit.inventory.ItemStack> getOverflowItems() { return new ArrayList<>(); }
    }
    public org.bukkit.inventory.ItemCraftResult craftItemResult(org.bukkit.inventory.ItemStack[] grid, World world) { return Stub.of(org.bukkit.inventory.ItemCraftResult.class, new Crafted(grid)); }
    public org.bukkit.inventory.ItemCraftResult craftItemResult(org.bukkit.inventory.ItemStack[] grid, World world, Player by) { return craftItemResult(grid, world); }
    public org.bukkit.inventory.ItemStack craftItem(org.bukkit.inventory.ItemStack[] grid, World world) { return Recipes.craft(grid); }
    public org.bukkit.inventory.ItemStack craftItem(org.bukkit.inventory.ItemStack[] grid, World world, Player by) { return Recipes.craft(grid); }
    public void clearRecipes() { Recipes.clear(); }
    public void resetRecipes() { Recipes.clear(); }
    public void updateRecipes() { }
    public void updateResources() { }

    @SuppressWarnings("unchecked")
    public <T extends org.bukkit.Keyed> org.bukkit.Registry<T> getRegistry(Class<T> kind) { return io.papermc.paper.registry.RegistryAccess.registryAccess().getRegistry(kind); }

    private final Server.Spigot spigot = new Server.Spigot() {
        @Override public void broadcast(net.md_5.bungee.api.chat.BaseComponent one) { Host.players.values().forEach(p -> p.spigot().sendMessage(one)); }
        @Override public void broadcast(net.md_5.bungee.api.chat.BaseComponent... all) { Host.players.values().forEach(p -> p.spigot().sendMessage(all)); }
        @Override public void restart() { shutdown(); }
    };
    public Server.Spigot spigot() { return spigot; }
    public void restart() { shutdown(); }

    /** Whether there is a proxy in front, and whether it asks Mojang who players are. */
    public static final class Setup {
        public boolean isProxyEnabled() { String f = Host.backend.setting("forwarding"); return f != null && !f.isEmpty() && !f.equals("none"); }
        public boolean isProxyOnlineMode() { return isProxyEnabled() || "true".equals(Host.backend.setting("online_mode")); }
    }
    public io.papermc.paper.configuration.ServerConfiguration getServerConfig() { return Stub.of(io.papermc.paper.configuration.ServerConfiguration.class, new Setup()); }

    public boolean isOwnedByCurrentRegion(org.bukkit.block.Block block) { return Host.onMain(); }
    public boolean isOwnedByCurrentRegion(org.bukkit.Location at, int chunks) { return Host.onMain(); }
    public boolean isOwnedByCurrentRegion(org.bukkit.World world, int cx, int cz, int chunks) { return Host.onMain(); }
    public boolean isOwnedByCurrentRegion(org.bukkit.World world, int x, int y, int z, int radius) { return Host.onMain(); }

    // The remaining Paper server API: what Titan has comes from its config, the rest stands in.
    public List<String> getInitialEnabledPacks() { return new ArrayList<>(); }
    public List<String> getInitialDisabledPacks() { return new ArrayList<>(); }

    private final org.bukkit.ServerTickManager tickManager = Stub.of(org.bukkit.ServerTickManager.class, new TickManager());
    public org.bukkit.ServerTickManager getServerTickManager() { return tickManager; }

    /** The speed and freeze of the ticks, kept here where the backend has no tick manager of its own. */
    public static final class TickManager {
        private float rate = 20f;
        private boolean frozen;
        public boolean isFrozen() { return frozen; }
        public void setFrozen(boolean to) { frozen = to; Host.backend.command(to ? "tick freeze" : "tick unfreeze"); }
        public void pause() { setFrozen(true); }
        public void unpause() { setFrozen(false); }
        public float getTickRate() { return rate; }
        public void setTickRate(float to) { rate = Math.max(1f, to); }
    }

    public static final class Pack {
        public String getUrl() { return Host.backend.setting("resource_pack"); }
        public String getHash() { return Host.backend.setting("resource_pack_sha1"); }
        public boolean isRequired() { return "true".equals(Host.backend.setting("resource_pack_required")); }
    }
    private final org.bukkit.packs.ResourcePack serverPack = Stub.of(org.bukkit.packs.ResourcePack.class, new Pack());
    public org.bukkit.packs.ResourcePack getServerResourcePack() { return serverPack; }

    private Boolean enforced;
    public boolean isWhitelistEnforced() {
        if (enforced != null) return enforced;
        return "true".equals(Host.backend.setting("enforce_whitelist")) || "true".equals(Host.backend.setting("enforce_allowlist"));
    }
    public void setWhitelistEnforced(boolean to) { enforced = to; }

    private final java.util.Map<Integer, org.bukkit.map.MapView> maps = new java.util.concurrent.ConcurrentHashMap<>();
    private int nextMap = 1;
    public org.bukkit.map.MapView getMap(int id) { return maps.get(id); }
    public org.bukkit.map.MapView createMap(World world) {
        int id = nextMap++;
        Maps.View made = new Maps.View(id, world);
        org.bukkit.map.MapView api = Stub.of(org.bukkit.map.MapView.class, made);
        maps.put(id, api);
        return api;
    }

    /** A map a plugin makes, identified by number and shown through its renderers. */
    public static final class Maps {
        static final class View {
            final int id;
            World world;
            boolean virtual;
            org.bukkit.map.MapView.Scale scale = org.bukkit.map.MapView.Scale.NORMAL;
            final java.util.List<org.bukkit.map.MapRenderer> renderers = new java.util.ArrayList<>();
            View(int id, World world) { this.id = id; this.world = world; }
            public int getId() { return id; }
            public World getWorld() { return world; }
            public void setWorld(World to) { world = to; }
            public boolean isVirtual() { return virtual; }
            public void setVirtual(boolean to) { virtual = to; }
            public org.bukkit.map.MapView.Scale getScale() { return scale; }
            public void setScale(org.bukkit.map.MapView.Scale to) { scale = to; }
            public java.util.List<org.bukkit.map.MapRenderer> getRenderers() { return renderers; }
            public void addRenderer(org.bukkit.map.MapRenderer renderer) { renderers.add(renderer); }
            public void removeRenderer(org.bukkit.map.MapRenderer renderer) { renderers.remove(renderer); }
        }
    }

    private org.bukkit.inventory.ItemStack explorerMap(World world) {
        org.bukkit.inventory.ItemStack stack = Items.stack(org.bukkit.Material.FILLED_MAP, 1);
        if (stack != null && stack.getItemMeta() instanceof org.bukkit.inventory.meta.MapMeta meta) {
            meta.setMapView(createMap(world));
            stack.setItemMeta(meta);
        }
        return stack;
    }
    public org.bukkit.inventory.ItemStack createExplorerMap(World world, org.bukkit.Location location, org.bukkit.StructureType type, int radius, boolean trackPlayer) { return explorerMap(world); }
    public org.bukkit.inventory.ItemStack createExplorerMap(World world, org.bukkit.Location location, org.bukkit.generator.structure.StructureType type, org.bukkit.map.MapCursor.Type cursor, int radius, boolean trackPlayer) { return explorerMap(world); }
    public org.bukkit.inventory.ItemStack createExplorerMap(World world, org.bukkit.Location location, org.bukkit.generator.structure.Structure structure, org.bukkit.map.MapCursor.Type cursor, int radius, boolean trackPlayer) { return explorerMap(world); }

    public boolean forcesDefaultGameMode() { return "true".equals(Host.backend.setting("force_game_mode")); }
    public int getMaxChainedNeighborUpdates() { int at = number("max_chained_neighbor_updates"); return at > 0 ? at : 1_000_000; }
    public int getSpawnLimit(org.bukkit.entity.SpawnCategory category) {
        if (category == null) return -1;
        return switch (category) {
            case MONSTER -> 70;
            case ANIMAL -> 10;
            case WATER_ANIMAL -> 5;
            case WATER_AMBIENT -> 20;
            case AMBIENT -> 15;
            default -> -1;
        };
    }

    private final org.bukkit.ServerLinks serverLinks = Stub.of(org.bukkit.ServerLinks.class, new Object());
    public org.bukkit.ServerLinks getServerLinks() { return serverLinks; }
    private final org.bukkit.entity.EntityFactory entityFactory = Stub.of(org.bukkit.entity.EntityFactory.class, new Object());
    public org.bukkit.entity.EntityFactory getEntityFactory() { return entityFactory; }

    private int pauseTime = -1;
    public int getPauseWhenEmptyTime() { return pauseTime >= 0 ? pauseTime : number("pause_when_empty_seconds") * 20; }
    public void setPauseWhenEmptyTime(int ticks) { pauseTime = Math.max(0, ticks); }

    /** A chunk's worth of blocks for a generator to fill before it is made into a world. */
    public static final class Chunk {
        public org.bukkit.block.data.BlockData getBlockData(int x, int y, int z) { return Host.server.createBlockData(org.bukkit.Material.AIR); }
        public void setBlockData(int x, int y, int z, org.bukkit.block.data.BlockData data) { }
        public void setBlock(int x, int y, int z, org.bukkit.Material material) { }
        public org.bukkit.Material getType(int x, int y, int z) { return org.bukkit.Material.AIR; }
        public int getMinHeight() { return -64; }
        public int getMaxHeight() { return 320; }
    }
    public org.bukkit.generator.ChunkGenerator.ChunkData createChunkData(World world) { return Stub.of(org.bukkit.generator.ChunkGenerator.ChunkData.class, new Chunk()); }

    private final org.bukkit.structure.StructureManager structureManager = Stub.of(org.bukkit.structure.StructureManager.class, new Object());
    public org.bukkit.structure.StructureManager getStructureManager() { return structureManager; }
    public boolean reloadCommandAliases() { return true; }

    private final com.destroystokyo.paper.entity.ai.MobGoals mobGoals = Stub.of(com.destroystokyo.paper.entity.ai.MobGoals.class, new Object());
    public com.destroystokyo.paper.entity.ai.MobGoals getMobGoals() { return mobGoals; }
    private final io.papermc.paper.datapack.DatapackManager datapacks = Stub.of(io.papermc.paper.datapack.DatapackManager.class, new Object());
    public io.papermc.paper.datapack.DatapackManager getDatapackManager() { return datapacks; }

    private final org.bukkit.potion.PotionBrewer potionBrewer = Stub.of(org.bukkit.potion.PotionBrewer.class, new Object());
    public org.bukkit.potion.PotionBrewer getPotionBrewer() { return potionBrewer; }
    public void allowPausing(org.bukkit.plugin.Plugin plugin, boolean allow) { }
    public String getContact() {
        String contact = Host.backend.setting("status_contact_details");
        if (contact == null || contact.isEmpty()) contact = Host.backend.setting("contact");
        return contact == null ? "" : contact;
    }
    public boolean isTickingWorlds() { return false; }
    public boolean isPaused() { return false; }
    public String getWorldType() { return "minecraft:normal"; }
    public org.bukkit.Warning.WarningState getWarningState() { return org.bukkit.Warning.WarningState.DEFAULT; }
    public String getShutdownMessage() { return "Server closed"; }
    public Component shutdownMessage() { return Component.text(getShutdownMessage()); }
    public long getConnectionThrottle() { return -1; }
    public boolean getHideOnlinePlayers() { return "true".equals(Host.backend.setting("hide_online_players")); }
    public boolean isLoggingIPs() { return true; }
    public boolean isAcceptingTransfers() { return "true".equals(Host.backend.setting("accepts_transfers")); }
    public boolean isEnforcingSecureProfiles() { return "true".equals(Host.backend.setting("signed_chat")); }
    public boolean isResourcePackRequired() { return false; }
    public String getResourcePack() { return ""; }
    public String getResourcePackHash() { return ""; }
    public String getResourcePackPrompt() { return ""; }
    public java.util.Map<String, String[]> getCommandAliases() { return new java.util.HashMap<>(); }
    public java.util.UUID getPlayerUniqueId(String name) { return getOfflinePlayer(name).getUniqueId(); }
    // Titan's three dimensions stay loaded; extra worlds plugins made can be unloaded.
    public boolean unloadWorld(String name, boolean save) {
        World world = getWorld(name);
        return world != null && Host.unloadExtraWorld(world);
    }
    public boolean unloadWorld(World world, boolean save) { return Host.unloadExtraWorld(world); }
    public void setWhitelist(boolean to) { Host.backend.command(to ? "whitelist on" : "whitelist off"); }
    public void reloadWhitelist() { Host.backend.command("whitelist reload"); }
    public void reloadPermissions() {
        Host.players.values().forEach(p -> {
            p.recalculatePermissions();
            Host.backend.refreshCommands(p.name);
        });
    }
    public void setDefaultGameMode(org.bukkit.GameMode to) { Host.backend.command("defaultgamemode " + to.name().toLowerCase(java.util.Locale.ROOT)); }
    public void sendPluginMessage(org.bukkit.plugin.Plugin source, String channel, byte[] message) { Host.players.values().forEach(p -> p.sendPluginMessage(source, channel, message)); }
    public java.util.Set<String> getListeningPluginChannels() { java.util.Set<String> all = new java.util.HashSet<>(); Host.players.values().forEach(p -> all.addAll(p.getListeningPluginChannels())); return all; }
    public Iterable<? extends net.kyori.adventure.audience.Audience> audiences() { List<net.kyori.adventure.audience.Audience> all = new ArrayList<>(getOnlinePlayers()); all.add(Host.console.api); return all; }
    /** A border of a plugin's own, to show one player. */
    public org.bukkit.WorldBorder createWorldBorder() { return new Border().api; }

    public static final class Border {
        final org.bukkit.WorldBorder api = Stub.of(org.bukkit.WorldBorder.class, this);
        double x, z, size = 59999968, target = 59999968, damage = 0.2, buffer = 5;
        /** When it is as big as it is to be, in milliseconds. */
        long since, ends;
        int blocks = 5, time = 15;
        /** Who is shown it, to be told when it changes. */
        final java.util.Set<TitanPlayer> shown = java.util.concurrent.ConcurrentHashMap.newKeySet();
        private double now() { long at = System.currentTimeMillis(); return at >= ends ? target : size + (target - size) * (at - since) / (ends - since); }
        String text() { return Game.n(x) + " " + Game.n(z) + " " + Game.n(now()) + " " + Game.n(target) + " " + Math.max(0, (ends - System.currentTimeMillis()) / 50) + " " + blocks + " " + time; }
        private void tell() { shown.removeIf(p -> !p.isOnline()); shown.forEach(p -> p.ask("own_border", text())); }
        public World getWorld() { return null; }
        public org.bukkit.Location getCenter() { return new org.bukkit.Location(null, x, 0, z); }
        public void setCenter(double x, double z) { this.x = x; this.z = z; tell(); }
        public void setCenter(org.bukkit.Location at) { setCenter(at.getX(), at.getZ()); }
        public double getSize() { return now(); }
        private void to(double to, long millis) { size = now(); target = to; since = System.currentTimeMillis(); ends = since + millis; tell(); }
        public void setSize(double to) { to(to, 0); }
        public void setSize(double to, long seconds) { to(to, seconds * 1000); }
        public void setSize(double to, java.util.concurrent.TimeUnit unit, long time) { to(to, unit.toMillis(time)); }
        public void changeSize(double to, long ticks) { to(to, ticks * 50); }
        public void reset() { x = z = 0; blocks = 5; time = 15; to(getMaxSize(), 0); }
        public double getMaxSize() { return 59999968; }
        public double getMaxCenterCoordinate() { return 29999984; }
        public boolean isInside(org.bukkit.Location at) { double half = now() / 2; return Math.abs(at.getX() - x) < half && Math.abs(at.getZ() - z) < half; }
        public double getDamageAmount() { return damage; }
        public void setDamageAmount(double to) { damage = to; }
        public double getDamageBuffer() { return buffer; }
        public void setDamageBuffer(double to) { buffer = to; }
        public int getWarningDistance() { return blocks; }
        public void setWarningDistance(int to) { blocks = to; tell(); }
        public int getWarningTime() { return time; }
        public void setWarningTime(int to) { time = to; tell(); }
        public int getWarningTimeTicks() { return time * 20; }
        public void setWarningTimeTicks(int to) { setWarningTime(to / 20); }
    }

    public void shutdown() { Host.backend.command("stop"); }
    public void savePlayers() { Host.backend.command("save-all"); }
    public void reload() { Host.backend.command("reload"); }
    public void reloadData() { }
    public boolean hasWhitelist() { return false; }
    public boolean isHardcore() { return "true".equals(Host.backend.setting("hardcore")); }
    public boolean getAllowFlight() { return "true".equals(Host.backend.setting("allow_flight")); }
    public boolean getAllowNether() { return true; }
    public boolean getAllowEnd() { return true; }

    // Spigot's chat components go to the same players as the rest of the broadcast.
    public void broadcast(net.md_5.bungee.api.chat.BaseComponent one) { spigot().broadcast(one); }
    public void broadcast(net.md_5.bungee.api.chat.BaseComponent... all) { spigot().broadcast(all); }

    /** A sender of a plugin's own, whose messages go where the plugin says. */
    public static final class Sent {
        private final java.util.function.Consumer<? super Component> feedback;
        Sent(java.util.function.Consumer<? super Component> feedback) { this.feedback = feedback; }
        public String getName() { return "Plugin"; }
        public Component name() { return Component.text(getName()); }
        public org.bukkit.Server getServer() { return Host.server; }
        public boolean isOp() { return false; }
        public void sendMessage(Component text) { if (feedback != null && text != null) feedback.accept(text); }
        public void sendMessage(String text) { sendMessage(Component.text(text == null ? "" : text)); }
        public void sendMessage(String... lines) { for (String l : lines) sendMessage(l); }
        public void sendMessage(java.util.UUID from, String text) { sendMessage(text); }
        public void sendMessage(java.util.UUID from, String... lines) { sendMessage(lines); }
        public boolean hasPermission(String permission) { return true; }
        public boolean hasPermission(org.bukkit.permissions.Permission permission) { return true; }
        public boolean isPermissionSet(String permission) { return false; }
        public boolean isPermissionSet(org.bukkit.permissions.Permission permission) { return false; }
    }
    public org.bukkit.command.CommandSender createCommandSender(java.util.function.Consumer<? super Component> feedback) {
        return Stub.of(org.bukkit.command.CommandSender.class, new Sent(feedback));
    }

    /** Registries the game has no list of here still answer by their names. */
    public org.bukkit.advancement.Advancement getAdvancement(org.bukkit.NamespacedKey key) {
        return key == null ? null : getRegistry(org.bukkit.advancement.Advancement.class).get(key);
    }
    public java.util.Iterator<org.bukkit.advancement.Advancement> advancementIterator() {
        return getRegistry(org.bukkit.advancement.Advancement.class).iterator();
    }
    public org.bukkit.loot.LootTable getLootTable(org.bukkit.NamespacedKey key) {
        return key == null ? null : getRegistry(org.bukkit.loot.LootTable.class).get(key);
    }

    private World respawn;
    public void setRespawnWorld(World to) { respawn = to; }
    public World getRespawnWorld() { return respawn != null ? respawn : Host.world.api; }

    @Override public String toString() { return "TitanServer"; }
}
