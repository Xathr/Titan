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
    private static int slotsOf(org.bukkit.event.inventory.InventoryType type) { return type == org.bukkit.event.inventory.InventoryType.HOPPER ? 5 : Math.max(9, (type.getDefaultSize() + 8) / 9 * 9); }
    public org.bukkit.inventory.Inventory createInventory(org.bukkit.inventory.InventoryHolder holder, int size, Component title) {
        if (size < 9 || size > 54 || size % 9 != 0) {
            throw new IllegalArgumentException("Size for custom inventory must be a multiple of 9 between 9 and 54 slots (got " + size + ")");
        }
        return new Menu(holder, org.bukkit.event.inventory.InventoryType.CHEST, size, title == null ? Component.text("Chest") : title).api;
    }

    public org.bukkit.inventory.Inventory createInventory(org.bukkit.inventory.InventoryHolder holder, int size) { return createInventory(holder, size, (Component) null); }
    public org.bukkit.inventory.Inventory createInventory(org.bukkit.inventory.InventoryHolder holder, int size, String title) { return createInventory(holder, size, words(title)); }
    public org.bukkit.inventory.Inventory createInventory(org.bukkit.inventory.InventoryHolder holder, org.bukkit.event.inventory.InventoryType type, Component title) { return new Menu(holder, type, Math.min(54, slotsOf(type)), title == null ? type.defaultTitle() : title).api; }
    public org.bukkit.inventory.Inventory createInventory(org.bukkit.inventory.InventoryHolder holder, org.bukkit.event.inventory.InventoryType type) { return createInventory(holder, type, (Component) null); }
    public org.bukkit.inventory.Inventory createInventory(org.bukkit.inventory.InventoryHolder holder, org.bukkit.event.inventory.InventoryType type, String title) { return createInventory(holder, type, words(title)); }

    /** Somebody who may not be on: their name and id, and the player themselves if they are. */
    public static final class Away {
        final java.util.UUID id;
        final String name;
        Away(java.util.UUID id, String name) { this.id = id; this.name = name; }
        private TitanPlayer on() { return Host.players.get(id); }
        public java.util.UUID getUniqueId() { return id; }
        public String getName() { return name; }
        public boolean isOnline() { return on() != null; }
        public boolean isConnected() { return on() != null; }
        public org.bukkit.entity.Player getPlayer() { TitanPlayer on = on(); return on == null ? null : on.api; }
        public boolean hasPlayedBefore() { return on() != null; }
        public boolean isOp() { return name != null && Host.backend.isOp(name); }
        public boolean isBanned() { return name != null && java.util.Arrays.asList(Host.backend.listed("banned")).contains(name); }
        public boolean isWhitelisted() { return name != null && java.util.Arrays.asList(Host.backend.listed("whitelist")).contains(name); }
        public long getFirstPlayed() { return 0; }
        public long getLastPlayed() { return 0; }
        public long getLastSeen() { return 0; }
        public long getLastLogin() { return 0; }
        public com.destroystokyo.paper.profile.PlayerProfile getPlayerProfile() { return profile(id, name); }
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
        return Stub.of(org.bukkit.OfflinePlayer.class, new Away(java.util.UUID.nameUUIDFromBytes(("OfflinePlayer:" + name).getBytes(java.nio.charset.StandardCharsets.UTF_8)), name));
    }

    public org.bukkit.OfflinePlayer getOfflinePlayer(java.util.UUID id) {
        TitanPlayer on = Host.players.get(id);
        return on != null ? on.api : Stub.of(org.bukkit.OfflinePlayer.class, new Away(id, null));
    }

    public org.bukkit.OfflinePlayer getOfflinePlayerIfCached(String name) {
        for (TitanPlayer on : Host.players.values()) {
            if (on.name.equalsIgnoreCase(name)) {
                return on.api;
            }
        }
        return null;
    }

    public org.bukkit.OfflinePlayer[] getOfflinePlayers() { return new org.bukkit.OfflinePlayer[0]; }

    /** Who a player is: their id and name. */
    public static final class Profile {
        final java.util.UUID id;
        final String name;
        Profile(java.util.UUID id, String name) { this.id = id; this.name = name; }
        public java.util.UUID getId() { return id; }
        public java.util.UUID getUniqueId() { return id; }
        public String getName() { return name; }
        public java.util.Set<com.destroystokyo.paper.profile.ProfileProperty> getProperties() { return new java.util.HashSet<>(); }
        public boolean hasTextures() { return false; }
        public boolean isComplete() { return id != null && name != null; }
        public boolean complete() { return isComplete(); }
        public boolean complete(boolean textures) { return isComplete(); }
        @Override public boolean equals(Object other) { return other instanceof Profile p && java.util.Objects.equals(p.id, id) && java.util.Objects.equals(p.name, name); }
        @Override public int hashCode() { return java.util.Objects.hash(id, name); }
    }

    static com.destroystokyo.paper.profile.PlayerProfile profile(java.util.UUID id, String name) { return Stub.of(com.destroystokyo.paper.profile.PlayerProfile.class, new Profile(id, name)); }
    public com.destroystokyo.paper.profile.PlayerProfile createProfile(java.util.UUID id) { return profile(id, null); }
    public com.destroystokyo.paper.profile.PlayerProfile createProfile(String name) { return profile(null, name); }
    public com.destroystokyo.paper.profile.PlayerProfile createProfile(java.util.UUID id, String name) { return profile(id, name); }
    public com.destroystokyo.paper.profile.PlayerProfile createProfileExact(java.util.UUID id, String name) { return profile(id, name); }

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

    /** The server's list of who is banned, by name or by address: read from Titan's, and changed by its own commands. */
    public static final class Bans {
        final boolean addresses;
        Bans(boolean addresses) { this.addresses = addresses; }
        private List<String> now() { return java.util.Arrays.asList(Host.backend.listed(addresses ? "banned-ips" : "banned")); }
        private static String said(Object target) { return target instanceof com.destroystokyo.paper.profile.PlayerProfile p ? p.getName() : target instanceof java.net.InetAddress a ? a.getHostAddress() : String.valueOf(target); }
        public boolean isBanned(String target) { return now().stream().anyMatch(n -> n.equalsIgnoreCase(target)); }
        public boolean isBanned(Object target) { return isBanned(said(target)); }
        public org.bukkit.BanEntry<?> getBanEntry(String target) { return null; }
        public org.bukkit.BanEntry<?> getBanEntry(Object target) { return null; }
        public org.bukkit.BanEntry<?> addBan(String target, String reason, java.util.Date until, String source) { Host.backend.command((addresses ? "ban-ip " : "ban ") + target + (reason == null ? "" : " " + reason)); return null; }
        public org.bukkit.BanEntry<?> addBan(Object target, String reason, java.util.Date until, String source) { return addBan(said(target), reason, until, source); }
        public void pardon(String target) { Host.backend.command((addresses ? "pardon-ip " : "pardon ") + target); }
        public void pardon(Object target) { pardon(said(target)); }
        public java.util.Set<org.bukkit.BanEntry<?>> getBanEntries() { return new java.util.HashSet<>(); }
        public java.util.Set<org.bukkit.BanEntry<?>> getEntries() { return new java.util.HashSet<>(); }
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
    public int getIdleTimeout() { return 0; }
    public java.nio.file.Path getLevelDirectory() { return new File(Host.backend.setting("world_dir")).getAbsoluteFile().toPath(); }
    public int getMaxWorldSize() { return 29999984; }
    public boolean getGenerateStructures() { return true; }
    public int getSpawnRadius() { return number("spawn_protection"); }

    public org.bukkit.GameMode getDefaultGameMode() {
        return switch (Host.backend.setting("default_gamemode")) {
            case "creative" -> org.bukkit.GameMode.CREATIVE;
            case "adventure" -> org.bukkit.GameMode.ADVENTURE;
            case "spectator" -> org.bukkit.GameMode.SPECTATOR;
            default -> org.bukkit.GameMode.SURVIVAL;
        };
    }

    /** A player, or a creature near one, by its id. */
    public org.bukkit.entity.Entity getEntity(java.util.UUID id) {
        TitanPlayer player = Host.players.get(id);
        if (player != null) {
            return player.api;
        }
        for (TitanWorld world : Host.worlds) {
            for (org.bukkit.entity.Entity one : world.getEntities()) {
                if (one.getUniqueId().equals(id)) {
                    return one;
                }
            }
        }
        return null;
    }

    public com.destroystokyo.paper.profile.PlayerProfile createPlayerProfile(java.util.UUID id) { return profile(id, null); }
    public com.destroystokyo.paper.profile.PlayerProfile createPlayerProfile(String name) { return profile(null, name); }
    public com.destroystokyo.paper.profile.PlayerProfile createPlayerProfile(java.util.UUID id, String name) { return profile(id, name); }

    public String getMotd() { return Host.backend.setting("motd"); }
    public Component motd() { return Component.text(getMotd()); }
    public int getMaxPlayers() { return number("max_players"); }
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

    public List<World> getWorlds() { return List.of(Host.worlds[0].api, Host.worlds[1].api, Host.worlds[2].api); }

    public World getWorld(String name) {
        for (TitanWorld one : Host.worlds) {
            if (one.getName().equalsIgnoreCase(name)) {
                return one.api;
            }
        }
        return null;
    }

    public World getWorld(UUID id) {
        for (TitanWorld one : Host.worlds) {
            if (one.getUID().equals(id)) {
                return one.api;
            }
        }
        return null;
    }

    public World getWorld(net.kyori.adventure.key.Key key) { return getWorld(new org.bukkit.NamespacedKey(key.namespace(), key.value())); }
    public World getWorld(org.bukkit.NamespacedKey key) {
        for (TitanWorld one : Host.worlds) {
            if (one.getKey().equals(key)) {
                return one.api;
            }
        }
        return null;
    }

    public int broadcastMessage(String text) {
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

    public void shutdown() { Host.backend.command("stop"); }
    public void savePlayers() { Host.backend.command("save-all"); }
    public void reload() { }
    public void reloadData() { }
    public boolean hasWhitelist() { return false; }
    public boolean isHardcore() { return "true".equals(Host.backend.setting("hardcore")); }
    public boolean getAllowFlight() { return "true".equals(Host.backend.setting("allow_flight")); }
    public boolean getAllowNether() { return true; }
    public boolean getAllowEnd() { return true; }
    @Override public String toString() { return "TitanServer"; }
}
