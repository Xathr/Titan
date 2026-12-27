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
    final Server api = Subclass.named(Subclass.CRAFT + ".CraftServer", Server.class, this);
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
        public boolean isBanned() { return false; }
        public boolean isWhitelisted() { return true; }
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

    /** A tag of the game's (logs, wool and so on). Titan does not hand these to plugins yet: each is empty. */
    public static final class NoTag {
        final org.bukkit.NamespacedKey key;
        NoTag(org.bukkit.NamespacedKey key) { this.key = key; }
        public boolean isTagged(org.bukkit.Keyed item) { return false; }
        public java.util.Set<org.bukkit.Keyed> getValues() { return java.util.Set.of(); }
        public org.bukkit.NamespacedKey getKey() { return key; }
        public net.kyori.adventure.key.Key key() { return key; }
    }

    @SuppressWarnings({"unchecked", "rawtypes"})
    public <T extends org.bukkit.Keyed> org.bukkit.Tag<T> getTag(String registry, org.bukkit.NamespacedKey tag, Class<T> kind) { return (org.bukkit.Tag<T>) Stub.of(org.bukkit.Tag.class, new NoTag(tag)); }
    public <T extends org.bukkit.Keyed> Iterable<org.bukkit.Tag<T>> getTags(String registry, Class<T> kind) { return List.of(); }
    private final org.bukkit.help.HelpMap help = Stub.of(org.bukkit.help.HelpMap.class, new Help());
    public org.bukkit.help.HelpMap getHelpMap() { return help; }
    public File getWorldContainer() { return new File("."); }
    public File getPluginsFolder() { return Host.folder; }
    public File getUpdateFolderFile() { return new File(Host.folder, "update"); }
    public String getUpdateFolder() { return "update"; }
    public boolean isPrimaryThread() { return Host.onMain(); }
    public boolean isStopping() { return Host.stopping; }
    public int getCurrentTick() { return Host.ticks; }
    public double[] getTPS() { return new double[] {20, 20, 20}; }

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

    public List<World> getWorlds() { return List.of(Host.world.api); }
    public World getWorld(String name) { return "world".equalsIgnoreCase(name) ? Host.world.api : null; }
    public World getWorld(UUID id) { return Host.world.getUID().equals(id) ? Host.world.api : null; }

    public int broadcastMessage(String text) {
        Host.backend.broadcast(text == null ? "" : text);
        return Host.players.size();
    }

    public int broadcast(Component text) { return broadcastMessage(TitanPlayer.plain(text)); }
    public int broadcast(String text, String permission) { return broadcastMessage(text); }
    public int broadcast(Component text, String permission) { return broadcast(text); }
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
