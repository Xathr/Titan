package titan.bridge;

import java.util.UUID;
import net.kyori.adventure.text.Component;
import net.kyori.adventure.text.serializer.legacy.LegacyComponentSerializer;
import org.bukkit.Location;
import org.bukkit.Server;
import org.bukkit.World;
import org.bukkit.entity.EntityType;
import org.bukkit.entity.Player;

/** A player in the world, as plugins see one. */
public final class TitanPlayer extends Being {
    final String name;
    final UUID uuid;
    final Player api;
    final TitanInventory inventory = new TitanInventory(this);
    /** Where the player was when last heard of moving. */
    Location last;

    TitanPlayer(String name, UUID uuid) {
        this.name = name;
        this.uuid = uuid;
        this.before = Known.here(uuid);
        // Titan's own word on permissions, until a plugin (LuckPerms, say) puts its own in its place.
        this.api = Subclass.player(this, new org.bukkit.permissions.PermissibleBase(new Operator()));
    }

    /** Text with its colours as section-sign codes, any colour at all kept (as §#rrggbb, which Titan reads). */
    private static final LegacyComponentSerializer WORDS = LegacyComponentSerializer.builder().character('§').hexColors().build();

    static String plain(Component text) {
        return text == null ? "" : WORDS.serialize(text);
    }

    public String getName() { return name; }
    public UUID getUniqueId() { return uuid; }
    /** The name a plugin has given the player to be shown by (a nickname), or their own. */
    private Component shown;

    public String getDisplayName() { return shown == null ? name : plain(shown); }
    public void setDisplayName(String to) { shown = to == null ? null : LegacyComponentSerializer.legacySection().deserialize(to); }
    public void displayName(Component to) { shown = to; }
    private java.net.InetSocketAddress address;
    public java.net.InetSocketAddress getAddress() {
        if (address == null) {
            String[] at = Host.backend.ask("address", name, "").split(" ");
            if (at.length != 2) {
                return new java.net.InetSocketAddress(java.net.InetAddress.getLoopbackAddress(), 0);
            }
            address = new java.net.InetSocketAddress(at[0], Integer.parseInt(at[1]));
        }
        return address;
    }
    public Handles.ServerPlayer getHandle() { return new Handles.ServerPlayer(Wire.of(getAddress())); }
    public void addChannel(String channel) { channels.add(channel); }
    public void removeChannel(String channel) { channels.remove(channel); }
    public Component name() { return Component.text(name); }
    public Component displayName() { return shown == null ? Component.text(name) : shown; }
    public Component teamDisplayName() { return Component.text(name); }
    public EntityType getType() { return EntityType.PLAYER; }
    public Player getPlayer() { return api; }
    public boolean isOnline() { return Host.players.containsKey(uuid); }
    public boolean isValid() { return isOnline(); }
    public boolean isConnected() { return isOnline(); }

    public void sendMessage(String text) { Host.backend.tell(name, text == null ? "" : text); }
    public void sendMessage(String... lines) { for (String l : lines) sendMessage(l); }
    public void sendMessage(UUID from, String text) { sendMessage(text); }
    public void sendMessage(UUID from, String... lines) { sendMessage(lines); }
    public void sendMessage(Component text) { if (text != null) Host.backend.tellRich(name, net.kyori.adventure.text.serializer.gson.GsonComponentSerializer.gson().serialize(text)); }
    public void sendRawMessage(String text) { sendMessage(text); }
    public void sendActionBar(Component text) { Host.backend.actionBar(name, plain(text)); }
    public void sendActionBar(String text) { Host.backend.actionBar(name, text == null ? "" : text); }
    public void sendPlainMessage(String text) { sendMessage(text); }

    public void kickPlayer(String reason) { Host.backend.kick(name, reason == null ? "" : reason); }
    public void kick() { Host.backend.kick(name, ""); }
    public void kick(Component reason) { Host.backend.kick(name, plain(reason)); }
    public void kick(Component reason, org.bukkit.event.player.PlayerKickEvent.Cause cause) { kick(reason); }
    public java.net.SocketAddress getSocketAddress() { return getAddress(); }
    public java.net.InetSocketAddress getHAProxyAddress() { return null; }

    public boolean isOp() { return Host.backend.isOp(name); }
    // Until Titan has permissions of its own, plugins' own defaults decide: see Host.allowed.
    public boolean hasPermission(String permission) {
        org.bukkit.permissions.PermissibleBase perm = Subclass.perm(api);
        // A plugin's own answer if one has taken permissions over, or something was set on this player; else the defaults.
        return perm.getClass() != org.bukkit.permissions.PermissibleBase.class || perm.isPermissionSet(permission) ? perm.hasPermission(permission) : Host.allowed(permission, isOp());
    }

    public boolean hasPermission(org.bukkit.permissions.Permission permission) {
        org.bukkit.permissions.PermissibleBase perm = Subclass.perm(api);
        return perm.getClass() != org.bukkit.permissions.PermissibleBase.class || perm.isPermissionSet(permission) ? perm.hasPermission(permission) : permission.getDefault().getValue(isOp());
    }

    public boolean isPermissionSet(String permission) { return Subclass.perm(api).isPermissionSet(permission); }
    public boolean isPermissionSet(org.bukkit.permissions.Permission permission) { return Subclass.perm(api).isPermissionSet(permission); }
    public org.bukkit.permissions.PermissionAttachment addAttachment(org.bukkit.plugin.Plugin plugin) { return Subclass.perm(api).addAttachment(plugin); }
    public org.bukkit.permissions.PermissionAttachment addAttachment(org.bukkit.plugin.Plugin plugin, int ticks) { return Subclass.perm(api).addAttachment(plugin, ticks); }
    public org.bukkit.permissions.PermissionAttachment addAttachment(org.bukkit.plugin.Plugin plugin, String name, boolean value) { return Subclass.perm(api).addAttachment(plugin, name, value); }
    public org.bukkit.permissions.PermissionAttachment addAttachment(org.bukkit.plugin.Plugin plugin, String name, boolean value, int ticks) { return Subclass.perm(api).addAttachment(plugin, name, value, ticks); }
    public void removeAttachment(org.bukkit.permissions.PermissionAttachment attachment) { Subclass.perm(api).removeAttachment(attachment); }
    public void recalculatePermissions() { Subclass.perm(api).recalculatePermissions(); }
    public java.util.Set<org.bukkit.permissions.PermissionAttachmentInfo> getEffectivePermissions() { return Subclass.perm(api).getEffectivePermissions(); }

    /** Whether the player is an operator, for what decides permissions to ask. */
    private final class Operator implements org.bukkit.permissions.ServerOperator {
        @Override public boolean isOp() { return TitanPlayer.this.isOp(); }
        @Override public void setOp(boolean op) { }
    }

    /** The list of commands the player's game holds is sent afresh: what they may use has changed. */
    public void updateCommands() { Host.backend.refreshCommands(name); }

    public boolean performCommand(String line) {
        Host.backend.commandAs(name, line);
        return true;
    }

    public void chat(String text) {
        if (text.startsWith("/")) {
            performCommand(text.substring(1));
        } else {
            Host.backend.broadcast("<" + name + "> " + text);
        }
    }

    /** The dimension they were in when last told of going to another. */
    TitanWorld was = Host.world;

    /** The dimension they are in. */
    TitanWorld world() {
        double[] at = Host.backend.state(name);
        return at == null ? Host.world : Host.worlds[Math.max(0, Math.min(2, (int) at[8]))];
    }

    @Override public World getWorld() { return world().api; }

    public Location getLocation() {
        double[] at = Host.backend.state(name);
        return at == null ? new Location(Host.world.api, 0, 0, 0) : new Location(Host.worlds[Math.max(0, Math.min(2, (int) at[8]))].api, at[0], at[1], at[2], (float) at[3], (float) at[4]);
    }

    // Flying by a plugin's leave, whatever their game mode.
    private boolean mayFly;
    private boolean flying;
    public boolean getAllowFlight() { return mayFly || getGameMode() == org.bukkit.GameMode.CREATIVE || getGameMode() == org.bukkit.GameMode.SPECTATOR; }
    public void setAllowFlight(boolean may) { mayFly = may; flying &= may; Host.backend.flight(name, mayFly, flying); }
    public boolean isFlying() { return flying; }
    public void setFlying(boolean now) { flying = now && getAllowFlight(); Host.backend.flight(name, mayFly, flying); }

    private double state(int which, double otherwise) {
        double[] all = Host.backend.state(name);
        return all == null ? otherwise : all[which];
    }

    public double getHealth() { return state(5, 20); }
    /** How full they are, 0 to 20. */
    public int getFoodLevel() { return (int) state(6, 20); }
    private void vital(String what, double to) { ask("vital", what + " " + Game.n(to)); }
    public void setFoodLevel(int to) { vital("food", to); }
    public float getSaturation() { return (float) number("foodSaturationLevel", 5); }
    public void setSaturation(float to) { vital("saturation", to); }
    public float getExhaustion() { return (float) number("foodExhaustionLevel", 0); }
    public void setExhaustion(float to) { vital("exhaustion", to); }
    @Override public void setAbsorptionAmount(double to) { vital("absorption", to); }
    @Override public void setRemainingAir(int to) { vital("air", to); }
    @Override public void setFireTicks(int ticks) { if (ticks > 0) Host.backend.ignite(name, (ticks + 19) / 20); else ask("douse", ""); }
    @Override public void setVelocity(org.bukkit.util.Vector to) { ask("shove", to.getX() + " " + to.getY() + " " + to.getZ()); }
    public boolean isDead() { return getHealth() <= 0; }
    public boolean isBanned() { return java.util.Arrays.asList(Host.backend.listed("banned")).contains(name); }
    public boolean isWhitelisted() { return java.util.Arrays.asList(Host.backend.listed("whitelist")).contains(name); }

    private int maxNoDamage = 20;
    public int getMaximumNoDamageTicks() { return maxNoDamage; }
    public void setMaximumNoDamageTicks(int to) { maxNoDamage = Math.max(0, to); }
    public void setNoDamageTicks(int to) { put("HurtTime", (short) Math.max(0, Math.min(to, maxNoDamage))); }
    public boolean getCanPickupItems() { return flag("CanPickUpLoot"); }
    public void setCanPickupItems(boolean to) { flag("CanPickUpLoot", to); }
    private Player killer;
    public Player getKiller() { return killer; }
    public void setKiller(Player who) { killer = who; }

    @Override public void setHealth(double to) {
        if (to < 0 || to > getMaxHealth()) {
            throw new IllegalArgumentException("Health value (" + to + ") must be between 0 and " + getMaxHealth());
        }
        if (to == 0) kill(); else vital("health", to);
    }

    public org.bukkit.GameMode getGameMode() {
        return switch ((int) state(7, 0)) {
            case 1 -> org.bukkit.GameMode.CREATIVE;
            case 2 -> org.bukkit.GameMode.ADVENTURE;
            case 3 -> org.bukkit.GameMode.SPECTATOR;
            default -> org.bukkit.GameMode.SURVIVAL;
        };
    }

    private org.bukkit.GameMode previous;
    public org.bukkit.GameMode getPreviousGameMode() { return previous; }

    public void setGameMode(org.bukkit.GameMode mode) {
        previous = getGameMode();
        Host.backend.setGameMode(name, switch (mode) {
            case CREATIVE -> 1;
            case ADVENTURE -> 2;
            case SPECTATOR -> 3;
            default -> 0;
        });
    }

    public void setOp(boolean op) { Host.backend.command((op ? "op " : "deop ") + name); }
    String ask(String what, String more) { String got = Host.backend.ask(what, name, more); return got == null ? "" : got; }

    /** More of the player from the server, a number of a row: see `plugin_more` on the other side. */
    private double more(int which, double otherwise) {
        String[] all = ask("more", "").split(" ");
        try { return all.length > which ? Double.parseDouble(all[which]) : otherwise; } catch (NumberFormatException e) { return otherwise; }
    }

    public int getEntityId() { try { return Integer.parseInt(ask("entity_id", "")); } catch (NumberFormatException e) { return 0; } }
    public int getLevel() { return (int) more(0, 0); }
    public float getExp() { return (float) more(1, 0); }
    public int getTotalExperience() { return (int) more(2, 0); }
    public int calculateTotalExperiencePoints() { return getTotalExperience(); }
    public void setLevel(int level) { Host.backend.command("xp set " + name + " " + Math.max(0, level) + " levels"); }
    public void setExp(float part) { if (part < 0 || part > 1) throw new IllegalArgumentException("Experience progress must be between 0.0 and 1.0 (" + part + ")"); Host.backend.command("xp set " + name + " " + Math.min(getExpToLevel() - 1, Math.round(part * getExpToLevel())) + " points"); }
    public int getExpToLevel() { int l = getLevel(); return l >= 30 ? 112 + (l - 30) * 9 : l >= 15 ? 37 + (l - 15) * 5 : 7 + l * 2; }
    public int getExperiencePointsNeededForNextLevel() { return getExpToLevel(); }
    public void setExperienceLevelAndProgress(int points) { setTotalExperience(points); }
    public void giveExp(int points, boolean mend) { giveExp(points); }
    public void giveExpLevels(int levels) { Host.backend.command("xp add " + name + " " + levels + " levels"); }
    public void giveExp(int points) { Host.backend.command("xp add " + name + " " + points + " points"); }
    public void setTotalExperience(int points) { Host.backend.command("xp set " + name + " 0 levels"); Host.backend.command("xp set " + name + " 0 points"); giveExp(Math.max(0, points)); }
    public boolean isSneaking() { return more(3, 0) == 1; }
    public boolean isSprinting() { return more(4, 0) == 1; }
    @Override public boolean isGliding() { return more(5, 0) == 1; }
    public boolean isSwimming() { return more(6, 0) == 1; }
    @Override public int getFireTicks() { return more(8, 0) == 1 ? 20 : 0; }
    public int getPing() { return (int) more(9, 0); }
    @Override public float getFallDistance() { return (float) more(12, 0); }
    @Override public void setFallDistance(float fallen) { ask("fell", String.valueOf(fallen)); }
    // (Whether the night may pass without them. Titan counts every sleeper, so this is only remembered.)
    private boolean sleepingIgnored;
    public void setSleepingIgnored(boolean ignored) { sleepingIgnored = ignored; }
    public boolean isSleepingIgnored() { return sleepingIgnored; }
    private boolean affectsSpawning = true;
    public boolean getAffectsSpawning() { return affectsSpawning; }
    public void setAffectsSpawning(boolean to) { affectsSpawning = to; }
    private static float speed(float to) { if (to < -1 || to > 1) throw new IllegalArgumentException(to + " is too " + (to < 0 ? "low" : "high")); return to; }
    public float getWalkSpeed() { return (float) more(10, 1) * 0.2f; }
    public void setWalkSpeed(float to) { ask("pace", "walk " + speed(to) / 0.2f); }
    public float getFlySpeed() { return (float) more(11, 1) * 0.1f; }
    public void setFlySpeed(float to) { ask("pace", "fly " + speed(to) / 0.1f); }

    // A time and a weather of their own: only their game is told.
    private Long time;
    private boolean relative = true;
    private org.bukkit.WeatherType weather;
    public void setPlayerTime(long to, boolean with) { time = to; relative = with; showTime(); }
    public void resetPlayerTime() { time = null; relative = true; showTime(); }
    void showTime() { if (time != null || shownTime) { shownTime = time != null; ask("own_time", time == null ? "" : (relative ? "+" : "=") + time); } }
    private boolean shownTime;
    public long getPlayerTimeOffset() { return time == null ? 0 : time; }
    public boolean isPlayerTimeRelative() { return relative; }
    public long getPlayerTime() { return time == null ? world().getTime() : relative ? world().getTime() + time : time; }
    public void setPlayerWeather(org.bukkit.WeatherType to) { weather = to; ask("own_weather", to == org.bukkit.WeatherType.DOWNFALL ? "1" : "0"); }
    public void resetPlayerWeather() { weather = null; ask("own_weather", ""); }
    public org.bukkit.WeatherType getPlayerWeather() { return weather; }

    // ---- Who they do not see ----

    private final java.util.Map<UUID, java.util.Set<Object>> hidden = new java.util.concurrent.ConcurrentHashMap<>();
    // (The older calls name no plugin.)
    public void hidePlayer(Player other) { hide(this, other); }
    public void showPlayer(Player other) { show(this, other); }
    public void hidePlayer(org.bukkit.plugin.Plugin by, Player other) { hide(by, other); }
    public void showPlayer(org.bukkit.plugin.Plugin by, Player other) { show(by, other); }
    public void hideEntity(org.bukkit.plugin.Plugin by, org.bukkit.entity.Entity other) { hide(by, other); }
    public void showEntity(org.bukkit.plugin.Plugin by, org.bukkit.entity.Entity other) { show(by, other); }

    private void hide(Object by, org.bukkit.entity.Entity other) {
        if (other.getUniqueId().equals(uuid)) {
            return;
        }
        hidden.computeIfAbsent(other.getUniqueId(), u -> java.util.concurrent.ConcurrentHashMap.newKeySet()).add(by);
        ask("hide", Being.who(other));
        if (More.HEARD.contains("org.bukkit.event.player.PlayerHideEntityEvent")) Host.plugins.callEvent(new org.bukkit.event.player.PlayerHideEntityEvent(api, other));
    }

    private void show(Object by, org.bukkit.entity.Entity other) {
        java.util.Set<Object> all = hidden.get(other.getUniqueId());
        if (all != null && all.remove(by) && all.isEmpty()) {
            hidden.remove(other.getUniqueId());
            ask("unhide", Being.who(other));
            if (More.HEARD.contains("org.bukkit.event.player.PlayerShowEntityEvent")) Host.plugins.callEvent(new org.bukkit.event.player.PlayerShowEntityEvent(api, other));
        }
    }

    public boolean canSee(Player other) { return !hidden.containsKey(other.getUniqueId()); }
    public boolean canSee(org.bukkit.entity.Entity other) { return !hidden.containsKey(other.getUniqueId()); }

    /** Somebody came in or went to another dimension, and with that would be seen again. */
    static void hideAgain(TitanPlayer came) {
        for (TitanPlayer one : Host.players.values()) {
            if (one == came) {
                one.hidden.keySet().forEach(other -> one.ask("hide", other.toString()));
            } else if (one.hidden.containsKey(came.uuid)) {
                one.ask("hide", came.uuid.toString());
            }
        }
    }

    // ---- What the game's data does not let be changed of a player ----

    private void effect(org.bukkit.potion.PotionEffectType type, int level, boolean on) { run(on ? "effect give " + uuid + " " + type.getKey() + " infinite " + level + " true" : "effect clear " + uuid + " " + type.getKey()); }
    @Override public boolean isGlowing() { return hasPotionEffect(org.bukkit.potion.PotionEffectType.GLOWING); }
    @Override public void setGlowing(boolean to) { effect(org.bukkit.potion.PotionEffectType.GLOWING, 0, to); }
    @Override public void setInvisible(boolean to) { effect(org.bukkit.potion.PotionEffectType.INVISIBILITY, 0, to); }
    @Override public boolean isInvulnerable() { return flag("Invulnerable") || getGameMode() == org.bukkit.GameMode.CREATIVE || getGameMode() == org.bukkit.GameMode.SPECTATOR; }
    private Component custom;
    private boolean customShown;
    @Override public Component customName() { return custom; }
    @Override public void customName(Component to) { custom = to; }
    @Override public boolean isCustomNameVisible() { return customShown; }
    @Override public void setCustomNameVisible(boolean to) { customShown = to; }
    @Override public org.bukkit.persistence.PersistentDataContainer getPersistentDataContainer() { return Pdc.stored(uuid.toString()); }

    // ---- When they were here, and where they come back to ----

    private final boolean before;
    public boolean hasPlayedBefore() { return before; }
    public long getFirstPlayed() { return Known.of(uuid).first; }
    public long getLastPlayed() { return Known.of(uuid).last; }
    public long getLastLogin() { return Known.of(uuid).last; }
    public long getLastSeen() { return System.currentTimeMillis(); }

    private Location kept(String what) {
        java.util.Map<String, Object> m = Nbt.map(look(what));
        TitanWorld in = m.get("dimension") == null ? null : switch (String.valueOf(m.get("dimension")).replace("minecraft:", "")) { case "the_nether" -> Host.worlds[1]; case "the_end" -> Host.worlds[2]; default -> Host.worlds[0]; };
        return in != null && m.get("pos") instanceof int[] at && at.length == 3 ? new Location(in.api, at[0], at[1], at[2], (float) Nbt.number(m.get("yaw"), 0), (float) Nbt.number(m.get("pitch"), 0)) : null;
    }
    public Location getRespawnLocation() { return kept("respawn"); }
    public Location getRespawnLocation(boolean load) { return getRespawnLocation(); }
    public Location getPotentialRespawnLocation() { return getRespawnLocation(); }
    public Location getBedSpawnLocation() { return getRespawnLocation(); }
    public Location getPotentialBedLocation() { return getRespawnLocation(); }
    public Location getLastDeathLocation() { return kept("LastDeathLocation"); }
    public void setRespawnLocation(Location at) { if (at != null) Game.run(Game.world(at.getWorld()).dim, "spawnpoint " + uuid + " " + at.getBlockX() + " " + at.getBlockY() + " " + at.getBlockZ() + " " + Game.n(at.getYaw())); }
    public void setRespawnLocation(Location at, boolean force) { setRespawnLocation(at); }
    public void setBedSpawnLocation(Location at) { setRespawnLocation(at); }
    public void setBedSpawnLocation(Location at, boolean force) { setRespawnLocation(at); }

    // ---- What only their game is shown ----

    private static String where(Location at) { return at.getBlockX() + " " + at.getBlockY() + " " + at.getBlockZ(); }
    public void sendBlockChange(Location at, org.bukkit.block.data.BlockData to) { ask("show_block", where(at) + "|" + to.getAsString()); }
    public void sendBlockChange(Location at, org.bukkit.Material to, byte data) { sendBlockChange(at, to.createBlockData()); }
    public void sendBlockChanges(java.util.Collection<org.bukkit.block.BlockState> all) { all.forEach(b -> sendBlockChange(b.getLocation(), b.getBlockData())); }
    public void sendBlockChanges(java.util.Collection<org.bukkit.block.BlockState> all, boolean light) { sendBlockChanges(all); }
    public void sendMultiBlockChange(java.util.Map<? extends io.papermc.paper.math.Position, org.bukkit.block.data.BlockData> all) { all.forEach((at, to) -> sendBlockChange(new Location(null, at.x(), at.y(), at.z()), to)); }
    public void openBook(org.bukkit.inventory.ItemStack book) { if (!Slots.nothing(book)) ask("book", Items.of(book).text()); }
    public void openBook(net.kyori.adventure.inventory.Book book) {
        org.bukkit.inventory.ItemStack made = Items.stack(org.bukkit.Material.WRITTEN_BOOK, 1);
        made.editMeta(org.bukkit.inventory.meta.BookMeta.class, m -> { m.title(book.title()); m.author(book.author()); m.pages(book.pages()); });
        openBook(made);
    }

    public <T> void spawnParticle(org.bukkit.Particle particle, Location at, int count) { TitanWorld.particle(name, particle, at.getX(), at.getY(), at.getZ(), count, 0, 0, 0, 0, null, false); }
    public <T> void spawnParticle(org.bukkit.Particle particle, double x, double y, double z, int count) { TitanWorld.particle(name, particle, x, y, z, count, 0, 0, 0, 0, null, false); }
    public <T> void spawnParticle(org.bukkit.Particle particle, Location at, int count, T data) { TitanWorld.particle(name, particle, at.getX(), at.getY(), at.getZ(), count, 0, 0, 0, 0, data, false); }
    public <T> void spawnParticle(org.bukkit.Particle particle, double x, double y, double z, int count, T data) { TitanWorld.particle(name, particle, x, y, z, count, 0, 0, 0, 0, data, false); }
    public void spawnParticle(org.bukkit.Particle particle, Location at, int count, double dx, double dy, double dz) { TitanWorld.particle(name, particle, at.getX(), at.getY(), at.getZ(), count, dx, dy, dz, 1, null, false); }
    public void spawnParticle(org.bukkit.Particle particle, double x, double y, double z, int count, double dx, double dy, double dz) { TitanWorld.particle(name, particle, x, y, z, count, dx, dy, dz, 1, null, false); }
    public <T> void spawnParticle(org.bukkit.Particle particle, Location at, int count, double dx, double dy, double dz, T data) { TitanWorld.particle(name, particle, at.getX(), at.getY(), at.getZ(), count, dx, dy, dz, 1, data, false); }
    public <T> void spawnParticle(org.bukkit.Particle particle, double x, double y, double z, int count, double dx, double dy, double dz, T data) { TitanWorld.particle(name, particle, x, y, z, count, dx, dy, dz, 1, data, false); }
    public void spawnParticle(org.bukkit.Particle particle, Location at, int count, double dx, double dy, double dz, double extra) { TitanWorld.particle(name, particle, at.getX(), at.getY(), at.getZ(), count, dx, dy, dz, extra, null, false); }
    public void spawnParticle(org.bukkit.Particle particle, double x, double y, double z, int count, double dx, double dy, double dz, double extra) { TitanWorld.particle(name, particle, x, y, z, count, dx, dy, dz, extra, null, false); }
    public <T> void spawnParticle(org.bukkit.Particle particle, Location at, int count, double dx, double dy, double dz, double extra, T data) { TitanWorld.particle(name, particle, at.getX(), at.getY(), at.getZ(), count, dx, dy, dz, extra, data, false); }
    public <T> void spawnParticle(org.bukkit.Particle particle, double x, double y, double z, int count, double dx, double dy, double dz, double extra, T data) { TitanWorld.particle(name, particle, x, y, z, count, dx, dy, dz, extra, data, false); }
    public <T> void spawnParticle(org.bukkit.Particle particle, Location at, int count, double dx, double dy, double dz, double extra, T data, boolean force) { TitanWorld.particle(name, particle, at.getX(), at.getY(), at.getZ(), count, dx, dy, dz, extra, data, force); }
    public <T> void spawnParticle(org.bukkit.Particle particle, double x, double y, double z, int count, double dx, double dy, double dz, double extra, T data, boolean force) { TitanWorld.particle(name, particle, x, y, z, count, dx, dy, dz, extra, data, force); }

    // ---- Windows ----

    /** The window of a workstation, which works wherever they are; unless forced, only at such a block. */
    private org.bukkit.inventory.InventoryView window(String kind, Location at, boolean force) {
        if (!force) {
            String there = (at == null ? getLocation() : at).getBlock().getType().getKey().getKey();
            if (!there.equals(kind) && !(kind.equals("anvil") && there.endsWith("_anvil"))) {
                return null;
            }
        }
        return openWork(new Windows.Look(this, kind, at, null, null));
    }

    public org.bukkit.inventory.InventoryView openMerchant(org.bukkit.entity.Villager who, boolean force) { return openMerchant((org.bukkit.inventory.Merchant) who, force); }

    public org.bukkit.inventory.InventoryView openMerchant(org.bukkit.inventory.Merchant who, boolean force) {
        if (who.isTrading()) {
            if (!force) {
                return null;
            }
            who.getTrader().closeInventory();
        }
        return openWork(new Windows.Look(this, "merchant", null, null, who));
    }

    public boolean setWindowProperty(org.bukkit.inventory.InventoryView.Property what, int to) { return getOpenInventory().setProperty(what, to); }
    public org.bukkit.inventory.InventoryView openWorkbench(Location at, boolean force) { return window("crafting_table", at, force); }
    public org.bukkit.inventory.InventoryView openAnvil(Location at, boolean force) { return window("anvil", at, force); }
    public org.bukkit.inventory.InventoryView openEnchanting(Location at, boolean force) { return window("enchanting_table", at, force); }
    public org.bukkit.inventory.InventoryView openCartographyTable(Location at, boolean force) { return window("cartography_table", at, force); }
    public org.bukkit.inventory.InventoryView openGrindstone(Location at, boolean force) { return window("grindstone", at, force); }
    public org.bukkit.inventory.InventoryView openLoom(Location at, boolean force) { return window("loom", at, force); }
    public org.bukkit.inventory.InventoryView openSmithingTable(Location at, boolean force) { return window("smithing_table", at, force); }
    public org.bukkit.inventory.InventoryView openStonecutter(Location at, boolean force) { return window("stonecutter", at, force); }
    public org.bukkit.inventory.Inventory getEnderChest() { return new Slots.Held(uuid.toString(), 200, 27, org.bukkit.event.inventory.InventoryType.ENDER_CHEST, api, null).api; }

    public org.bukkit.inventory.ItemStack getItemInHand() { return inventory.getItemInMainHand(); }
    public void setItemInHand(org.bukkit.inventory.ItemStack to) { inventory.setItemInMainHand(to); }
    public org.bukkit.inventory.ItemStack getItemOnCursor() { return Windows.cursor(this); }
    public void setItemOnCursor(org.bukkit.inventory.ItemStack to) { Windows.cursor(this, to); }
    public boolean isHandRaised() { return false; }
    public boolean isBlocking() { return false; }
    public org.bukkit.inventory.MainHand getMainHand() { return org.bukkit.inventory.MainHand.RIGHT; }
    public int getSleepTicks() { return isSleeping() ? 1 : 0; }
    public int getClientViewDistance() { return Host.serverImpl.getViewDistance(); }
    public int getViewDistance() { return Host.serverImpl.getViewDistance(); }
    public String getClientBrandName() { return null; }
    public boolean isTransferred() { return false; }
    public boolean dropItem(boolean all) { return false; }
    public java.util.Map<String, Object> serialize() { return new java.util.LinkedHashMap<>(java.util.Map.of("name", name)); }
    @Override public void swingMainHand() { super.swingMainHand(); }

    /** The place of a sound, for one that is not at the player. */
    @Override Player self() { return api; }
    @Override String who() { return uuid.toString(); }

    public double getX() { return state(0, 0); }
    public double getY() { return state(1, 0); }
    public double getZ() { return state(2, 0); }
    public float getYaw() { return (float) state(3, 0); }
    public float getPitch() { return (float) state(4, 0); }

    // The words over and under the list of players.
    private String header = "", footer = "";
    private void tab() { Host.backend.ask("tab", name, header + "\u0000" + footer); }
    public void setPlayerListHeaderFooter(String over, String under) { header = over == null ? "" : over; footer = under == null ? "" : under; tab(); }
    public void setPlayerListHeader(String over) { header = over == null ? "" : over; tab(); }
    public void setPlayerListFooter(String under) { footer = under == null ? "" : under; tab(); }
    public String getPlayerListHeader() { return header.isEmpty() ? null : header; }
    public String getPlayerListFooter() { return footer.isEmpty() ? null : footer; }
    public void sendPlayerListHeaderAndFooter(Component over, Component under) { setPlayerListHeaderFooter(plain(over), plain(under)); }
    public void sendPlayerListHeader(Component over) { setPlayerListHeader(plain(over)); }
    public void sendPlayerListFooter(Component under) { setPlayerListFooter(plain(under)); }
    public Component playerListHeader() { return header.isEmpty() ? null : WORDS.deserialize(header); }
    public Component playerListFooter() { return footer.isEmpty() ? null : WORDS.deserialize(footer); }

    public void resetTitle() { Host.backend.command("title " + name + " reset"); }
    public void clearTitle() { Host.backend.command("title " + name + " clear"); }
    public void hideTitle() { clearTitle(); }

    public void sendTitle(com.destroystokyo.paper.Title title) {
        String under = title.getSubtitle() == null ? "" : net.md_5.bungee.api.chat.BaseComponent.toLegacyText(title.getSubtitle());
        sendTitle(net.md_5.bungee.api.chat.BaseComponent.toLegacyText(title.getTitle()), under, title.getFadeIn(), title.getStay(), title.getFadeOut());
    }

    public void stopSound(String sound) { ask("stop_sound", sound); }
    public void stopSound(String sound, org.bukkit.SoundCategory category) { stopSound(sound); }
    public void stopSound(org.bukkit.Sound sound) { stopSound(sound.getKey().toString()); }
    public void stopSound(org.bukkit.Sound sound, org.bukkit.SoundCategory category) { stopSound(sound); }
    public void stopAllSounds() { ask("stop_sound", ""); }

    // Plugin messages: bytes on a named channel, to and from the player's game (or the proxy before it).
    final java.util.Set<String> channels = java.util.concurrent.ConcurrentHashMap.newKeySet();
    public java.util.Set<String> getListeningPluginChannels() { return java.util.Set.copyOf(channels); }

    public void sendPluginMessage(org.bukkit.plugin.Plugin source, String channel, byte[] message) {
        org.bukkit.plugin.messaging.StandardMessenger.validatePluginMessage(Host.server.getMessenger(), source, channel, message);
        String named = org.bukkit.plugin.messaging.StandardMessenger.validateAndCorrectChannel(channel);
        ask("payload", named + "\u0000" + java.util.HexFormat.of().formatHex(message));
    }

    private final Kept pinned = new Kept();
    public void setMetadata(String key, org.bukkit.metadata.MetadataValue value) { pinned.set(key, value); }
    public java.util.List<org.bukkit.metadata.MetadataValue> getMetadata(String key) { return pinned.get(key); }
    public boolean hasMetadata(String key) { return pinned.has(key); }
    public void removeMetadata(String key, org.bukkit.plugin.Plugin plugin) { pinned.remove(key, plugin); }
    public com.destroystokyo.paper.profile.PlayerProfile getPlayerProfile() { return Profile.of(uuid, name); }
    public java.util.Locale locale() { return java.util.Locale.ENGLISH; }
    public String getLocale() { return "en_us"; }

    public void sendTitle(String title, String subtitle) { sendTitle(title, subtitle, 10, 70, 20); }
    public void sendTitle(String title, String subtitle, int in, int stay, int out) { Host.backend.title(name, title == null ? "" : title, subtitle == null ? "" : subtitle, in, stay, out); }

    public void showTitle(net.kyori.adventure.title.Title title) {
        net.kyori.adventure.title.Title.Times times = title.times();
        int in = times == null ? 10 : (int) (times.fadeIn().toMillis() / 50);
        int stay = times == null ? 70 : (int) (times.stay().toMillis() / 50);
        int out = times == null ? 20 : (int) (times.fadeOut().toMillis() / 50);
        Host.backend.title(name, plain(title.title()), plain(title.subtitle()), in, stay, out);
    }

    public void playEffect(Location at, org.bukkit.Effect effect, int data) { shown(at, effect, String.valueOf(data)); }
    public <T> void playEffect(Location at, org.bukkit.Effect effect, T data) { shown(at, effect, said(data)); }

    /** What goes with an effect, as the game counts it: a side, a colour, or the block it is of (by name). */
    static String said(Object data) {
        if (data instanceof org.bukkit.block.BlockFace face) {
            return switch (face) { case DOWN -> "0"; case NORTH -> "2"; case SOUTH -> "3"; case WEST -> "4"; case EAST -> "5"; default -> "1"; };
        }
        if (data instanceof org.bukkit.Color color) {
            return String.valueOf(color.asRGB());
        }
        if (data instanceof org.bukkit.Material material) {
            return material.getKey().getKey();
        }
        if (data instanceof org.bukkit.block.data.BlockData block) {
            return block.getMaterial().getKey().getKey();
        }
        return data instanceof Number n ? String.valueOf(n.intValue()) : "0";
    }

    void shown(Location at, org.bukkit.Effect effect, String data) { ask("effect", effect.getId() + " " + at.getBlockX() + " " + at.getBlockY() + " " + at.getBlockZ() + " " + data); }


    public org.bukkit.inventory.PlayerInventory getInventory() { return inventory.api; }
    private final Player.Spigot spigot = new Player.Spigot() {
        // (Where a message is to show: in chat, or above the hotbar.)
        @Override public void sendMessage(net.md_5.bungee.api.ChatMessageType where, net.md_5.bungee.api.chat.BaseComponent... components) {
            String text = net.md_5.bungee.api.chat.BaseComponent.toLegacyText(components);
            if (where == net.md_5.bungee.api.ChatMessageType.ACTION_BAR) {
                Host.backend.actionBar(name, text);
            } else {
                TitanPlayer.this.sendMessage(text);
            }
        }

        @Override public void sendMessage(net.md_5.bungee.api.ChatMessageType where, net.md_5.bungee.api.chat.BaseComponent component) { sendMessage(where, new net.md_5.bungee.api.chat.BaseComponent[] {component}); }
        @Override public void sendMessage(net.md_5.bungee.api.ChatMessageType where, java.util.UUID from, net.md_5.bungee.api.chat.BaseComponent component) { sendMessage(where, component); }
        @Override public void sendMessage(net.md_5.bungee.api.ChatMessageType where, java.util.UUID from, net.md_5.bungee.api.chat.BaseComponent... components) { sendMessage(where, components); }
        @Override public int getPing() { return 0; }
        @Override public void sendMessage(net.md_5.bungee.api.chat.BaseComponent component) { TitanPlayer.this.sendMessage(net.md_5.bungee.api.chat.BaseComponent.toLegacyText(component)); }
        @Override public void sendMessage(net.md_5.bungee.api.chat.BaseComponent... components) { TitanPlayer.this.sendMessage(net.md_5.bungee.api.chat.BaseComponent.toLegacyText(components)); }
        @Override public void sendMessage(java.util.UUID from, net.md_5.bungee.api.chat.BaseComponent component) { sendMessage(component); }
        @Override public void sendMessage(java.util.UUID from, net.md_5.bungee.api.chat.BaseComponent... components) { sendMessage(components); }
    };
    public Player.Spigot spigot() { return spigot; }
    public void updateInventory() { }
    public void addCustomChatCompletions(java.util.Collection<String> words) { Host.backend.chatCompletions(name, 0, String.join("\n", words)); }
    public void removeCustomChatCompletions(java.util.Collection<String> words) { Host.backend.chatCompletions(name, 1, String.join("\n", words)); }
    public void setCustomChatCompletions(java.util.Collection<String> words) { Host.backend.chatCompletions(name, 2, String.join("\n", words)); }

    /** The scoreboard this player is shown: the one everybody starts on, until a plugin gives them another. */
    Board board = Board.MAIN;

    public org.bukkit.scoreboard.Scoreboard getScoreboard() { return board.api; }

    public void setScoreboard(org.bukkit.scoreboard.Scoreboard to) {
        if (Stub.behind(to) instanceof Board next && next != board) {
            board.hide(this);
            board = next;
            next.show(this);
        }
    }

    public void showBossBar(net.kyori.adventure.bossbar.BossBar bar) { Bars.show(this, bar); }
    public void hideBossBar(net.kyori.adventure.bossbar.BossBar bar) { Bars.hide(this, bar); }

    /** The menu the player has open, and those being closed to make way for it (the server says when each is shut). */
    Menu.View view;
    final java.util.ArrayDeque<Menu.View> closing = new java.util.ArrayDeque<>();

    /** The window of the game's own a plugin opened for them last. */
    Windows.Look work;
    /** Those the server has yet to shut, by number. */
    final java.util.Map<Long, Windows.Look> works = new java.util.concurrent.ConcurrentHashMap<>();

    /** One of the game's own windows is opened by a plugin: those who listen hear of it here, and not from the server. */
    private org.bukkit.inventory.InventoryView openWork(Windows.Look next) {
        var event = new org.bukkit.event.inventory.InventoryOpenEvent(next.api);
        Host.plugins.callEvent(event);
        if (event.isCancelled()) {
            return null;
        }
        if (work != null && work.waits()) {
            left(work);
        }
        if (view != null) {
            closing.add(view);
            view = null;
        }
        if (next.shop != null) {
            next.shop.trader = this;
            next.shop.offer();
        }
        work = next;
        next.ask(event.titleOverride() != null ? event.titleOverride() : next.called != null || next.shop == null ? next.called : next.title());
        return next.api;
    }

    /** That window is shut. */
    void left(Windows.Look shut) {
        works.remove(shut.token());
        shut.gone();
        if (work == shut) {
            work = null;
        }
    }

    public org.bukkit.inventory.InventoryView openInventory(org.bukkit.inventory.Inventory what) {
        Object behind = Stub.behind(what);
        Menu menu = behind instanceof Menu one ? one : behind instanceof Slots other ? Menu.onto(other, what) : null;
        if (menu == null) {
            return null;
        }
        return open(new Menu.View(menu, this));
    }

    private org.bukkit.inventory.InventoryView open(Menu.View next) {
        Menu menu = next.menu;
        org.bukkit.event.inventory.InventoryOpenEvent event = new org.bukkit.event.inventory.InventoryOpenEvent(next.api);
        Host.plugins.callEvent(event);
        if (event.isCancelled()) {
            return null;
        }
        if (work != null && work.waits()) {
            left(work);
        }
        if (view != null) {
            closing.add(view);
        }
        view = next;
        if (!menu.viewers.contains(this)) {
            menu.viewers.add(this);
        }
        menu.show();
        Host.backend.menuOpen(name, menu.id, menu.screen, Windows.json(event.titleOverride() != null ? event.titleOverride() : next.title()));
        return next.api;
    }

    public void openInventory(org.bukkit.inventory.InventoryView what) {
        Object behind = Stub.behind(what);
        if (behind instanceof Windows.Sight one && one.player != this) {
            throw new IllegalArgumentException("The given InventoryView is not of this player");
        }
        if (behind instanceof Menu.View v) {
            open(v);
        } else if (behind instanceof Windows.Look look && look.token() != 0) {
            openWork(look);
        }
    }

    /** (With nothing open it is their own things they look at.) */
    public org.bukkit.inventory.InventoryView getOpenInventory() { return Windows.of(this).api; }
    public void closeInventory() { boolean waits = work != null && work.waits(); if (waits) left(work); if (view != null || waits || !Game.ask("window", uuid.toString(), "").isEmpty()) Host.backend.menuClose(name); }
    public void closeInventory(org.bukkit.event.inventory.InventoryCloseEvent.Reason why) { closeInventory(); }

    @Override public Location getEyeLocation() { return getLocation().add(0, getEyeHeight(), 0); }
    @Override public double getEyeHeight() { return isGliding() || isSwimming() ? 0.4 : isSneaking() ? 1.27 : 1.62; }
    public double getEyeHeight(boolean ignorePose) { return ignorePose ? 1.62 : getEyeHeight(); }

    @Override public boolean teleport(Location to) { return teleport(to, org.bukkit.event.player.PlayerTeleportEvent.TeleportCause.PLUGIN); }
    @Override public boolean teleport(Location to, org.bukkit.event.player.PlayerTeleportEvent.TeleportCause cause) {
        // Plugins hear of it first, and may send them elsewhere or nowhere.
        org.bukkit.event.player.PlayerTeleportEvent event = new org.bukkit.event.player.PlayerTeleportEvent(api, getLocation(), to, cause);
        Host.plugins.callEvent(event);
        if (event.isCancelled() || event.getTo() == null) {
            return false;
        }
        to = event.getTo();
        TitanWorld there = to.getWorld() != null && Stub.behind(to.getWorld()) instanceof TitanWorld w ? w : world();
        if (there != world()) {
            Host.backend.travel(name, there.dim, to.getX(), to.getY(), to.getZ());
        } else {
            Host.backend.teleport(name, to.getX(), to.getY(), to.getZ(), to.getYaw(), to.getPitch());
        }
        return true;
    }


    // ---- What the game counts ----
    public int getStatistic(org.bukkit.Statistic what) { return Stats.get(uuid, what, null); }
    public void setStatistic(org.bukkit.Statistic what, int to) { Stats.set(uuid, what, null, to); }
    public void incrementStatistic(org.bukkit.Statistic what) { incrementStatistic(what, 1); }
    public void incrementStatistic(org.bukkit.Statistic what, int by) { setStatistic(what, getStatistic(what) + by); }
    public void decrementStatistic(org.bukkit.Statistic what) { incrementStatistic(what, -1); }
    public void decrementStatistic(org.bukkit.Statistic what, int by) { incrementStatistic(what, -by); }
    public int getStatistic(org.bukkit.Statistic what, org.bukkit.Material of) { return Stats.get(uuid, what, of); }
    public void setStatistic(org.bukkit.Statistic what, org.bukkit.Material of, int to) { Stats.set(uuid, what, of, to); }
    public void incrementStatistic(org.bukkit.Statistic what, org.bukkit.Material of) { incrementStatistic(what, of, 1); }
    public void incrementStatistic(org.bukkit.Statistic what, org.bukkit.Material of, int by) { setStatistic(what, of, getStatistic(what, of) + by); }
    public void decrementStatistic(org.bukkit.Statistic what, org.bukkit.Material of) { incrementStatistic(what, of, -1); }
    public void decrementStatistic(org.bukkit.Statistic what, org.bukkit.Material of, int by) { incrementStatistic(what, of, -by); }
    public int getStatistic(org.bukkit.Statistic what, org.bukkit.entity.EntityType of) { return Stats.get(uuid, what, of); }
    public void setStatistic(org.bukkit.Statistic what, org.bukkit.entity.EntityType of, int to) { Stats.set(uuid, what, of, to); }
    public void incrementStatistic(org.bukkit.Statistic what, org.bukkit.entity.EntityType of) { incrementStatistic(what, of, 1); }
    public void incrementStatistic(org.bukkit.Statistic what, org.bukkit.entity.EntityType of, int by) { setStatistic(what, of, getStatistic(what, of) + by); }
    public void decrementStatistic(org.bukkit.Statistic what, org.bukkit.entity.EntityType of) { incrementStatistic(what, of, -1); }
    public void decrementStatistic(org.bukkit.Statistic what, org.bukkit.entity.EntityType of, int by) { incrementStatistic(what, of, -by); }

    // ---- Items left alone for a while ----
    private final java.util.Map<String, Long> resting = new java.util.concurrent.ConcurrentHashMap<>();
    private void rest(net.kyori.adventure.key.Key what, int ticks) { if (ticks < 0) throw new IllegalArgumentException("Cooldown cannot be negative"); if (ticks == 0) resting.remove(what.asString()); else resting.put(what.asString(), Host.ticks + (long) ticks); ask("cooldown", what.asString() + " " + ticks); }
    private int rests(net.kyori.adventure.key.Key what) { Long until = resting.get(what.asString()); return until == null ? 0 : (int) Math.max(0, until - Host.ticks); }
    public void setCooldown(org.bukkit.Material what, int ticks) { rest(what.getKey(), ticks); }
    public int getCooldown(org.bukkit.Material what) { return rests(what.getKey()); }
    public boolean hasCooldown(org.bukkit.Material what) { return getCooldown(what) > 0; }
    public void setCooldown(org.bukkit.inventory.ItemStack what, int ticks) { setCooldown(what.getType(), ticks); }
    public int getCooldown(org.bukkit.inventory.ItemStack what) { return getCooldown(what.getType()); }
    public boolean hasCooldown(org.bukkit.inventory.ItemStack what) { return hasCooldown(what.getType()); }
    public void setCooldown(net.kyori.adventure.key.Key what, int ticks) { rest(what, ticks); }
    public int getCooldown(net.kyori.adventure.key.Key what) { return rests(what); }

    // ---- Recipes in the book ----
    public boolean discoverRecipe(org.bukkit.NamespacedKey one) { return Game.run("recipe give " + name + " " + one); }
    public int discoverRecipes(java.util.Collection<org.bukkit.NamespacedKey> all) { int n = 0; for (org.bukkit.NamespacedKey one : all) if (discoverRecipe(one)) n++; return n; }
    public boolean undiscoverRecipe(org.bukkit.NamespacedKey one) { return Game.run("recipe take " + name + " " + one); }
    public int undiscoverRecipes(java.util.Collection<org.bukkit.NamespacedKey> all) { int n = 0; for (org.bukkit.NamespacedKey one : all) if (undiscoverRecipe(one)) n++; return n; }
    public java.util.Set<org.bukkit.NamespacedKey> getDiscoveredRecipes() { java.util.Set<org.bukkit.NamespacedKey> out = new java.util.HashSet<>(); if (look("recipeBook.recipes") instanceof java.util.List<?> all) all.forEach(n -> out.add(org.bukkit.NamespacedKey.fromString(String.valueOf(n)))); return out; }
    public boolean hasDiscoveredRecipe(org.bukkit.NamespacedKey one) { return getDiscoveredRecipes().contains(one); }

    // ---- A border of one's own ----
    private org.bukkit.WorldBorder border;
    public org.bukkit.WorldBorder getWorldBorder() { return border; }
    public void setWorldBorder(org.bukkit.WorldBorder to) {
        if (border != null && Stub.behind(border) instanceof TitanServer.Border had) had.shown.remove(this);
        border = to;
        if (to != null && Stub.behind(to) instanceof TitanServer.Border own) { own.shown.add(this); ask("own_border", own.text()); } else { ask("own_border", ""); }
    }

    // ---- The rest ----
    String listed;
    public String getPlayerListName() { return listed != null ? listed : name; }
    public Component playerListName() { return listed != null ? WORDS.deserialize(listed) : name(); }
    public void setPlayerListName(String to) { listed = to; ask("list_name", to == null ? "" : to); }
    /** Somebody has come on, and is told what the others are called. */
    static void listed() { for (TitanPlayer one : Host.players.values()) if (one.listed != null) one.ask("list_name", one.listed); }
    public void playerListName(Component to) { setPlayerListName(to == null ? null : plain(to)); }
    private double hearts = 20;
    private boolean scaled;
    public double getHealthScale() { return hearts; }
    public void setHealthScale(double to) { hearts = to; scaled = true; }
    public boolean isHealthScaled() { return scaled; }
    public void setHealthScaled(boolean to) { scaled = to; }
    public void sendHealthUpdate() { }
    public org.bukkit.entity.Entity getSpectatorTarget() { return null; }
    public void setSpectatorTarget(org.bukkit.entity.Entity to) { if (getGameMode() != org.bukkit.GameMode.SPECTATOR) throw new IllegalStateException("Player must be in spectator mode"); Game.run(to == null ? "execute as " + name + " run spectate" : "spectate " + who(to) + " " + name); }
    public void setCompassTarget(Location to) { compass = to; }
    private Location compass;
    public Location getCompassTarget() { return compass != null ? compass : Host.world.getSpawnLocation(); }
    public org.bukkit.inventory.EquipmentSlot getActiveItemHand() { return org.bukkit.inventory.EquipmentSlot.HAND; }
    public void sendRawMessage(java.util.UUID from, String text) { sendMessage(text); }
    public void setWhitelisted(boolean to) { Host.backend.command("whitelist " + (to ? "add " : "remove ") + name); }
    public void transfer(String host, int port) { Game.run("transfer " + host + " " + port + " " + name); }

    // Sounds, where they are and as loud as they are there.
    private void heard(double x, double y, double z, String sound, org.bukkit.SoundCategory category, float volume, float pitch) {
        Game.run(Game.world(getWorld()).dim, "playsound " + sound + " " + TitanWorld.source(category) + " " + name + " " + Game.n(x) + " " + Game.n(y) + " " + Game.n(z) + " " + Game.n(Math.max(0, volume)) + " " + Game.n(Math.max(0, Math.min(2, pitch))));
    }
    public void playSound(Location at, org.bukkit.Sound sound, float volume, float pitch) { playSound(at, sound, org.bukkit.SoundCategory.MASTER, volume, pitch); }
    public void playSound(Location at, String sound, float volume, float pitch) { playSound(at, sound, org.bukkit.SoundCategory.MASTER, volume, pitch); }
    public void playSound(Location at, org.bukkit.Sound sound, org.bukkit.SoundCategory category, float volume, float pitch) { playSound(at, sound.getKey().toString(), category, volume, pitch); }
    public void playSound(Location at, String sound, org.bukkit.SoundCategory category, float volume, float pitch) { if (at != null) heard(at.getX(), at.getY(), at.getZ(), sound, category, volume, pitch); }
    public void playSound(Location at, org.bukkit.Sound sound, org.bukkit.SoundCategory category, float volume, float pitch, long seed) { playSound(at, sound, category, volume, pitch); }
    public void playSound(Location at, String sound, org.bukkit.SoundCategory category, float volume, float pitch, long seed) { playSound(at, sound, category, volume, pitch); }
    public void playSound(org.bukkit.entity.Entity by, org.bukkit.Sound sound, float volume, float pitch) { playSound(by.getLocation(), sound, volume, pitch); }
    public void playSound(org.bukkit.entity.Entity by, String sound, float volume, float pitch) { playSound(by.getLocation(), sound, volume, pitch); }
    public void playSound(org.bukkit.entity.Entity by, org.bukkit.Sound sound, org.bukkit.SoundCategory category, float volume, float pitch) { playSound(by.getLocation(), sound, category, volume, pitch); }
    public void playSound(org.bukkit.entity.Entity by, String sound, org.bukkit.SoundCategory category, float volume, float pitch) { playSound(by.getLocation(), sound, category, volume, pitch); }
    public void playSound(org.bukkit.entity.Entity by, org.bukkit.Sound sound, org.bukkit.SoundCategory category, float volume, float pitch, long seed) { playSound(by, sound, category, volume, pitch); }
    public void playSound(org.bukkit.entity.Entity by, String sound, org.bukkit.SoundCategory category, float volume, float pitch, long seed) { playSound(by, sound, category, volume, pitch); }
    public void playSound(net.kyori.adventure.sound.Sound sound, double x, double y, double z) { heard(x, y, z, sound.name().asString(), org.bukkit.SoundCategory.valueOf(java.util.Map.of("record", "RECORDS", "block", "BLOCKS", "player", "PLAYERS").getOrDefault(TitanWorld.source(sound.source()), TitanWorld.source(sound.source()).toUpperCase(java.util.Locale.ROOT))), sound.volume(), sound.pitch()); }
    public void playSound(net.kyori.adventure.sound.Sound sound) { Location at = getLocation(); playSound(sound, at.getX(), at.getY(), at.getZ()); }
    public void playSound(net.kyori.adventure.sound.Sound sound, net.kyori.adventure.sound.Sound.Emitter by) { Location at = by instanceof org.bukkit.entity.Entity one ? one.getLocation() : getLocation(); playSound(sound, at.getX(), at.getY(), at.getZ()); }
    public void playNote(Location at, org.bukkit.Instrument instrument, org.bukkit.Note note) { if (instrument.getSound() != null) playSound(at, instrument.getSound(), org.bukkit.SoundCategory.RECORDS, 3, note.getPitch()); }
    public void playNote(Location at, byte instrument, byte note) { playNote(at, org.bukkit.Instrument.getByType(instrument), new org.bukkit.Note(note)); }
    public void stopSound(org.bukkit.SoundCategory category) { Game.run("stopsound " + name + " " + TitanWorld.source(category)); }

    // ---- Remaining Player / HumanEntity / CommandSender / Audience surface ----

    private int listOrder;
    private int expCooldown;
    private boolean seenWinScreen;
    private net.kyori.adventure.util.TriState flyingFallDamage = net.kyori.adventure.util.TriState.NOT_SET;
    private int viewDistance = -1, simulationDistance = -1, sendViewDistance = -1;
    private int titleIn = 10, titleStay = 70, titleOut = 20;
    private String subtitle = "";
    private int wardenWarningCooldown, wardenTimeSinceLastWarning, wardenWarningLevel;
    private int deathScreenScore;
    private final java.util.Set<UUID> unlisted = java.util.concurrent.ConcurrentHashMap.newKeySet();

    public java.lang.Iterable<? extends net.kyori.adventure.bossbar.BossBar> activeBossBars() { return java.util.List.of(); }
    public int getPlayerListOrder() { return listOrder; }
    public void setPlayerListOrder(int to) { listOrder = to; }
    public java.util.concurrent.CompletableFuture<byte[]> retrieveCookie(org.bukkit.NamespacedKey key) { return java.util.concurrent.CompletableFuture.completedFuture(new byte[0]); }
    public void storeCookie(org.bukkit.NamespacedKey key, byte[] data) { }
    public <E extends org.bukkit.BanEntry<? super com.destroystokyo.paper.profile.PlayerProfile>> E ban(String target, java.util.Date expires, String reason, boolean kick) { return null; }
    public <E extends org.bukkit.BanEntry<? super com.destroystokyo.paper.profile.PlayerProfile>> E ban(String target, java.time.Instant expires, String reason, boolean kick) { return null; }
    public <E extends org.bukkit.BanEntry<? super com.destroystokyo.paper.profile.PlayerProfile>> E ban(String target, java.time.Duration expires, String reason, boolean kick) { return null; }
    public org.bukkit.BanEntry<java.net.InetAddress> banIp(String address, java.util.Date expires, String reason, boolean kick) { return null; }
    public org.bukkit.BanEntry<java.net.InetAddress> banIp(String address, java.time.Instant expires, String reason, boolean kick) { return null; }
    public org.bukkit.BanEntry<java.net.InetAddress> banIp(String address, java.time.Duration expires, String reason, boolean kick) { return null; }
    public void setSneaking(boolean to) { }
    public void setSprinting(boolean to) { }
    public void saveData() { }
    public void loadData() { }
    public java.util.Collection<org.bukkit.entity.EnderPearl> getEnderPearls() { return java.util.List.of(); }
    public org.bukkit.Input getCurrentInput() { return null; }
    public boolean breakBlock(org.bukkit.block.Block block) { return block != null && block.breakNaturally(); }
    public void sendBlockDamage(Location at, float progress, org.bukkit.entity.Entity by) { }
    public void sendBlockDamage(Location at, float progress, int stage) { }
    public void sendEquipmentChange(org.bukkit.entity.LivingEntity entity, org.bukkit.inventory.EquipmentSlot slot, org.bukkit.inventory.ItemStack item) { }
    public void sendEquipmentChange(org.bukkit.entity.LivingEntity entity, java.util.Map<org.bukkit.inventory.EquipmentSlot, org.bukkit.inventory.ItemStack> items) { }
    public void sendSignChange(Location at, java.util.List<? extends Component> lines, org.bukkit.DyeColor color, boolean hasGlowingText) { }
    public void sendSignChange(Location at, String[] lines, org.bukkit.DyeColor color, boolean hasGlowingText) { }
    public void sendPotionEffectChange(org.bukkit.entity.LivingEntity entity, org.bukkit.potion.PotionEffect effect) { }
    public void sendPotionEffectChangeRemove(org.bukkit.entity.LivingEntity entity, org.bukkit.potion.PotionEffectType type) { }
    public void sendMap(org.bukkit.map.MapView map) { }
    public void showWinScreen() { seenWinScreen = true; }
    public boolean hasSeenWinScreen() { return seenWinScreen; }
    public void setHasSeenWinScreen(boolean to) { seenWinScreen = to; }
    public void sendActionBar(char attribute, String message) { sendActionBar("§" + attribute + (message == null ? "" : message)); }
    public void sendActionBar(net.md_5.bungee.api.chat.BaseComponent... parts) { sendActionBar(net.md_5.bungee.api.chat.BaseComponent.toLegacyText(parts)); }
    public void setPlayerListHeaderFooter(net.md_5.bungee.api.chat.BaseComponent[] over, net.md_5.bungee.api.chat.BaseComponent[] under) { setPlayerListHeaderFooter(over == null ? "" : net.md_5.bungee.api.chat.BaseComponent.toLegacyText(over), under == null ? "" : net.md_5.bungee.api.chat.BaseComponent.toLegacyText(under)); }
    public void setPlayerListHeaderFooter(net.md_5.bungee.api.chat.BaseComponent over, net.md_5.bungee.api.chat.BaseComponent under) { setPlayerListHeaderFooter(new net.md_5.bungee.api.chat.BaseComponent[] {over}, new net.md_5.bungee.api.chat.BaseComponent[] {under}); }
    public void setTitleTimes(int in, int stay, int out) { titleIn = in; titleStay = stay; titleOut = out; }
    public void setSubtitle(net.md_5.bungee.api.chat.BaseComponent[] lines) { subtitle = lines == null ? "" : net.md_5.bungee.api.chat.BaseComponent.toLegacyText(lines); }
    public void setSubtitle(net.md_5.bungee.api.chat.BaseComponent line) { setSubtitle(new net.md_5.bungee.api.chat.BaseComponent[] {line}); }
    public void showTitle(net.md_5.bungee.api.chat.BaseComponent[] lines) { sendTitle(lines == null ? "" : net.md_5.bungee.api.chat.BaseComponent.toLegacyText(lines), subtitle, titleIn, titleStay, titleOut); }
    public void showTitle(net.md_5.bungee.api.chat.BaseComponent line) { showTitle(new net.md_5.bungee.api.chat.BaseComponent[] {line}); }
    public void showTitle(net.md_5.bungee.api.chat.BaseComponent[] over, net.md_5.bungee.api.chat.BaseComponent[] under, int in, int stay, int out) { sendTitle(over == null ? "" : net.md_5.bungee.api.chat.BaseComponent.toLegacyText(over), under == null ? "" : net.md_5.bungee.api.chat.BaseComponent.toLegacyText(under), in, stay, out); }
    public void showTitle(net.md_5.bungee.api.chat.BaseComponent over, net.md_5.bungee.api.chat.BaseComponent under, int in, int stay, int out) { showTitle(new net.md_5.bungee.api.chat.BaseComponent[] {over}, new net.md_5.bungee.api.chat.BaseComponent[] {under}, in, stay, out); }
    public void updateTitle(com.destroystokyo.paper.Title title) { sendTitle(title); }
    public void sendHurtAnimation(float yaw) { }
    public void sendLinks(org.bukkit.ServerLinks links) { }
    public int getExpCooldown() { return expCooldown; }
    public void setExpCooldown(int ticks) { expCooldown = ticks; }
    public int applyMending(int points) { return 0; }
    public void sendExperienceChange(float progress) { }
    public void sendExperienceChange(float progress, int level) { }
    public void setFlyingFallDamage(net.kyori.adventure.util.TriState to) { flyingFallDamage = to == null ? net.kyori.adventure.util.TriState.NOT_SET : to; }
    public net.kyori.adventure.util.TriState hasFlyingFallDamage() { return flyingFallDamage; }
    public void resetFlyingTicks() { }
    public boolean isListed(Player other) { return other != null && !unlisted.contains(other.getUniqueId()); }
    public boolean unlistPlayer(Player other) { return other != null && unlisted.add(other.getUniqueId()); }
    public boolean listPlayer(Player other) { return other != null && unlisted.remove(other.getUniqueId()); }
    public void setResourcePack(String url, byte[] hash, String prompt, boolean force) { }
    public void setResourcePack(UUID id, String url, byte[] hash, String prompt, boolean force) { }
    public void setResourcePack(UUID id, String url, byte[] hash, Component prompt, boolean force) { }
    public org.bukkit.event.player.PlayerResourcePackStatusEvent.Status getResourcePackStatus() { return null; }
    public void addResourcePack(UUID id, String url, byte[] hash, String prompt, boolean force) { }
    public void removeResourcePack(UUID id) { }
    public void removeResourcePacks() { }
    public void sendHealthUpdate(double health, int food, float saturation) { sendHealthUpdate(); }
    public <T> void spawnParticle(org.bukkit.Particle particle, double x, double y, double z, int count, double a, double b, double c, double d, double e, double f, T data, boolean force, org.bukkit.Particle.RandomizationType randomization) { spawnParticle(particle, x, y, z, count, a, b, c, e, data, force); }
    public org.bukkit.advancement.AdvancementProgress getAdvancementProgress(org.bukkit.advancement.Advancement advancement) { return null; }
    public void setViewDistance(int distance) { viewDistance = distance; }
    public void setSimulationDistance(int distance) { simulationDistance = distance; }
    public int getSendViewDistance() { return sendViewDistance < 0 ? getClientViewDistance() : sendViewDistance; }
    public void setSendViewDistance(int distance) { sendViewDistance = distance; }
    public void openSign(org.bukkit.block.Sign sign, org.bukkit.block.sign.Side side) { }
    public void openVirtualSign(io.papermc.paper.math.Position at, org.bukkit.block.sign.Side side) { }
    public void showDemoScreen() { }
    public boolean isAllowingServerListings() { return true; }
    public void setPlayerProfile(com.destroystokyo.paper.profile.PlayerProfile profile) { }
    public float getCooldownPeriod() { return 0; }
    public float getCooledAttackStrength(float adjustTicks) { return 1; }
    public void resetCooldown() { }
    public <T> T getClientOption(com.destroystokyo.paper.ClientOption<T> option) { return null; }
    public void sendOpLevel(byte level) { }
    public void addAdditionalChatCompletions(java.util.Collection<String> words) { addCustomChatCompletions(words); }
    public void removeAdditionalChatCompletions(java.util.Collection<String> words) { removeCustomChatCompletions(words); }
    public io.papermc.paper.mods.ModList getModList() { return null; }
    public void setRotation(float yaw, float pitch) { Host.backend.teleport(name, getX(), getY(), getZ(), yaw, pitch); }
    public void setRotation(io.papermc.paper.math.Angle yaw, io.papermc.paper.math.Angle pitch) { setRotation(yaw == null ? getYaw() : yaw.degrees(), pitch == null ? getPitch() : pitch.degrees()); }
    public void lookAt(org.bukkit.entity.Entity target, io.papermc.paper.entity.LookAnchor myEyes, io.papermc.paper.entity.LookAnchor theirEyes) {
        if (target == null) return;
        Location from = getEyeLocation(), to = target.getLocation();
        double dx = to.getX() - from.getX(), dy = to.getY() - from.getY(), dz = to.getZ() - from.getZ();
        double flat = Math.sqrt(dx * dx + dz * dz);
        setRotation((float) Math.toDegrees(Math.atan2(-dx, dz)), (float) -Math.toDegrees(Math.atan2(dy, flat)));
    }
    public void showElderGuardian(boolean visible) { }
    public int getWardenWarningCooldown() { return wardenWarningCooldown; }
    public void setWardenWarningCooldown(int ticks) { wardenWarningCooldown = ticks; }
    public int getWardenTimeSinceLastWarning() { return wardenTimeSinceLastWarning; }
    public void setWardenTimeSinceLastWarning(int ticks) { wardenTimeSinceLastWarning = ticks; }
    public int getWardenWarningLevel() { return wardenWarningLevel; }
    public void setWardenWarningLevel(int level) { wardenWarningLevel = level; }
    public void increaseWardenWarningLevel() { wardenWarningLevel++; }
    public java.time.Duration getIdleDuration() { return java.time.Duration.ZERO; }
    public void resetIdleDuration() { }
    public java.util.Set<java.lang.Long> getSentChunkKeys() { return java.util.Set.of(); }
    public java.util.Set<org.bukkit.Chunk> getSentChunks() { return java.util.Set.of(); }
    public boolean isChunkSent(long key) { return false; }
    public void sendEntityEffect(org.bukkit.EntityEffect effect, org.bukkit.entity.Entity entity) { }
    public io.papermc.paper.entity.PlayerGiveResult give(java.util.Collection<org.bukkit.inventory.ItemStack> items, boolean animate) { return null; }
    public int getDeathScreenScore() { return deathScreenScore; }
    public void setDeathScreenScore(int score) { deathScreenScore = score; }
    public io.papermc.paper.connection.PlayerGameConnection getConnection() { return null; }
    public void unsetFixedPose() { }
    public io.papermc.paper.entity.PlayerPostEffects postEffects() { return null; }

    @Override public boolean equals(Object other) { return other instanceof TitanPlayer p && p.uuid.equals(uuid); }
    @Override public int hashCode() { return uuid.hashCode(); }
    @Override public String toString() { return "TitanPlayer{" + name + "}"; }
}
