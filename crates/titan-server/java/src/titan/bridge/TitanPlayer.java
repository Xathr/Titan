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
public final class TitanPlayer {
    final String name;
    final UUID uuid;
    final Player api;
    final TitanInventory inventory = new TitanInventory(this);
    /** Where the player was when last heard of moving. */
    Location last;

    TitanPlayer(String name, UUID uuid) {
        this.name = name;
        this.uuid = uuid;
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
    public Location getRespawnLocation() { return null; }
    public Location getRespawnLocation(boolean load) { return null; }
    public Location getPotentialRespawnLocation() { return null; }
    // Nobody rides a player here, and breath is the game's usual fifteen seconds.
    public boolean isEmpty() { return true; }
    public boolean eject() { return false; }
    public int getMaximumAir() { return 300; }
    public Location getBedSpawnLocation() { return null; }
    public String getPlayerListName() { return name; }
    public Component name() { return Component.text(name); }
    public Component displayName() { return shown == null ? Component.text(name) : shown; }
    public Component teamDisplayName() { return Component.text(name); }
    public Server getServer() { return Host.server; }
    public EntityType getType() { return EntityType.PLAYER; }
    public Player getPlayer() { return api; }
    public boolean isOnline() { return Host.players.containsKey(uuid); }
    public boolean isValid() { return isOnline(); }
    public boolean isDead() { return false; }
    public boolean isConnected() { return isOnline(); }
    public boolean hasPlayedBefore() { return true; }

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

    public World getWorld() { return world().api; }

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

    // Potion effects are given and taken by the game's own command; which a player has is not read back yet.
    public boolean addPotionEffect(org.bukkit.potion.PotionEffect effect) {
        String seconds = effect.isInfinite() ? "infinite" : String.valueOf(Math.max(1, effect.getDuration() / 20));
        Host.backend.command("effect give " + name + " " + effect.getType().getKey() + " " + seconds + " " + Math.max(0, effect.getAmplifier()) + " " + !effect.hasParticles());
        return true;
    }

    public boolean addPotionEffect(org.bukkit.potion.PotionEffect effect, boolean force) { return addPotionEffect(effect); }
    public boolean addPotionEffects(java.util.Collection<org.bukkit.potion.PotionEffect> effects) { effects.forEach(this::addPotionEffect); return true; }
    public void removePotionEffect(org.bukkit.potion.PotionEffectType type) { Host.backend.command("effect clear " + name + " " + type.getKey()); }
    public boolean clearActivePotionEffects() { Host.backend.command("effect clear " + name); return true; }
    public java.util.Collection<org.bukkit.potion.PotionEffect> getActivePotionEffects() { return new java.util.ArrayList<>(); }
    public boolean hasPotionEffect(org.bukkit.potion.PotionEffectType type) { return false; }
    public org.bukkit.potion.PotionEffect getPotionEffect(org.bukkit.potion.PotionEffectType type) { return null; }

    private double state(int which, double otherwise) {
        double[] all = Host.backend.state(name);
        return all == null ? otherwise : all[which];
    }

    public double getHealth() { return state(5, 20); }
    public double getMaxHealth() { return 20; }
    public int getFoodLevel() { return (int) state(6, 20); }
    /** Fuller, that is: Titan has no way to make a player hungrier from here. */
    public void setFoodLevel(int to) { int more = to - getFoodLevel(); if (more > 0) Host.backend.feed(name, more); }
    public void setFireTicks(int ticks) { if (ticks > 0) Host.backend.ignite(name, (ticks + 19) / 20); }
    public boolean isBanned() { return java.util.Arrays.asList(Host.backend.listed("banned")).contains(name); }
    public boolean isWhitelisted() { return java.util.Arrays.asList(Host.backend.listed("whitelist")).contains(name); }
    public void setHealth(double to) { Host.backend.command("damage " + name + " " + Math.max(0, getHealth() - to)); }

    public org.bukkit.GameMode getGameMode() {
        return switch ((int) state(7, 0)) {
            case 1 -> org.bukkit.GameMode.CREATIVE;
            case 2 -> org.bukkit.GameMode.ADVENTURE;
            case 3 -> org.bukkit.GameMode.SPECTATOR;
            default -> org.bukkit.GameMode.SURVIVAL;
        };
    }

    public void setGameMode(org.bukkit.GameMode mode) {
        Host.backend.setGameMode(name, switch (mode) {
            case CREATIVE -> 1;
            case ADVENTURE -> 2;
            case SPECTATOR -> 3;
            default -> 0;
        });
    }

    public void setOp(boolean op) { Host.backend.command((op ? "op " : "deop ") + name); }
    private String ask(String what, String more) { String got = Host.backend.ask(what, name, more); return got == null ? "" : got; }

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
    public void giveExpLevels(int levels) { Host.backend.command("xp add " + name + " " + levels + " levels"); }
    public void giveExp(int points) { Host.backend.command("xp add " + name + " " + points + " points"); }
    public void setTotalExperience(int points) { Host.backend.command("xp set " + name + " 0 levels"); Host.backend.command("xp set " + name + " 0 points"); giveExp(Math.max(0, points)); }
    public boolean isSneaking() { return more(3, 0) == 1; }
    public boolean isSprinting() { return more(4, 0) == 1; }
    public boolean isGliding() { return more(5, 0) == 1; }
    public boolean isSwimming() { return more(6, 0) == 1; }
    public int getFireTicks() { return more(8, 0) == 1 ? 20 : 0; }
    public int getPing() { return (int) more(9, 0); }
    public float getFallDistance() { return (float) more(12, 0); }
    public void setFallDistance(float fallen) { ask("fell", String.valueOf(fallen)); }
    public boolean isInWater() { return getLocation().getBlock().getType() == org.bukkit.Material.WATER; }
    // (Whether the night may pass without them. Titan counts every sleeper, so this is only remembered.)
    private boolean sleepingIgnored;
    public void setSleepingIgnored(boolean ignored) { sleepingIgnored = ignored; }
    public boolean isSleepingIgnored() { return sleepingIgnored; }
    public boolean getAffectsSpawning() { return true; }
    // (Every player has the world's own time and weather: Titan shows nobody another.)
    public long getPlayerTimeOffset() { return 0; }
    public boolean isPlayerTimeRelative() { return true; }
    public long getPlayerTime() { return world().getTime(); }
    public org.bukkit.WeatherType getPlayerWeather() { return null; }

    /** One of the player's numbers (their most health, their speed), as plugins hold it. */
    public final class Trait {
        final org.bukkit.attribute.Attribute of;
        final double usual;
        double base;
        final org.bukkit.attribute.AttributeInstance api = Stub.of(org.bukkit.attribute.AttributeInstance.class, this);
        Trait(org.bukkit.attribute.Attribute of, double usual) { this.of = of; this.usual = usual; this.base = usual; }
        public org.bukkit.attribute.Attribute getAttribute() { return of; }
        public double getBaseValue() { return base; }
        public double getValue() { return base; }
        public double getDefaultValue() { return usual; }
        public void setBaseValue(double to) { base = to; Host.backend.command("attribute " + name + " " + of.getKey() + " base set " + to); }
        public java.util.Collection<org.bukkit.attribute.AttributeModifier> getModifiers() { return new java.util.ArrayList<>(); }
        public org.bukkit.attribute.AttributeModifier getModifier(net.kyori.adventure.key.Key key) { return null; }
        public org.bukkit.attribute.AttributeModifier getModifier(java.util.UUID id) { return null; }
    }

    /** What the game gives a player of each, before anything changes it. */
    private static final java.util.Map<String, Double> USUAL = java.util.Map.ofEntries(
        java.util.Map.entry("max_health", 20.0), java.util.Map.entry("movement_speed", 0.1), java.util.Map.entry("attack_damage", 1.0),
        java.util.Map.entry("attack_speed", 4.0), java.util.Map.entry("armor", 0.0), java.util.Map.entry("armor_toughness", 0.0),
        java.util.Map.entry("luck", 0.0), java.util.Map.entry("knockback_resistance", 0.0), java.util.Map.entry("scale", 1.0),
        java.util.Map.entry("step_height", 0.6), java.util.Map.entry("gravity", 0.08), java.util.Map.entry("safe_fall_distance", 3.0),
        java.util.Map.entry("fall_damage_multiplier", 1.0), java.util.Map.entry("jump_strength", 0.42), java.util.Map.entry("block_interaction_range", 4.5),
        java.util.Map.entry("entity_interaction_range", 3.0), java.util.Map.entry("block_break_speed", 1.0), java.util.Map.entry("max_absorption", 0.0),
        java.util.Map.entry("mining_efficiency", 0.0), java.util.Map.entry("sneaking_speed", 0.3), java.util.Map.entry("oxygen_bonus", 0.0),
        java.util.Map.entry("water_movement_efficiency", 0.0), java.util.Map.entry("submerged_mining_speed", 0.2), java.util.Map.entry("sweeping_damage_ratio", 0.0),
        java.util.Map.entry("burning_time", 1.0), java.util.Map.entry("explosion_knockback_resistance", 0.0), java.util.Map.entry("movement_efficiency", 0.0),
        java.util.Map.entry("attack_knockback", 0.0));
    private final java.util.Map<String, Trait> traits = new java.util.concurrent.ConcurrentHashMap<>();

    /** Nothing for a number players do not have. What a plugin sets is kept; what else changes it (a potion, armour) is not seen from here. */
    public org.bukkit.attribute.AttributeInstance getAttribute(org.bukkit.attribute.Attribute wanted) {
        String key = wanted.getKey().getKey();
        Double usual = USUAL.get(key);
        return usual == null ? null : traits.computeIfAbsent(key, k -> new Trait(wanted, usual)).api;
    }
    public double getX() { return state(0, 0); }
    public double getY() { return state(1, 0); }
    public double getZ() { return state(2, 0); }
    public float getYaw() { return (float) state(3, 0); }
    public float getPitch() { return (float) state(4, 0); }
    // (Nobody is hidden from anybody: Titan has no way to yet.)
    public boolean canSee(Player other) { return true; }
    public boolean canSee(org.bukkit.entity.Entity other) { return true; }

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
    public com.destroystokyo.paper.profile.PlayerProfile getPlayerProfile() { return TitanServer.profile(uuid, name); }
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

    public java.util.List<org.bukkit.entity.Entity> getPassengers() { return java.util.List.of(); }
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

    public void playSound(Location at, org.bukkit.Sound sound, float volume, float pitch) { Host.backend.sound(name, sound.getKey().toString(), volume, pitch); }
    public void playSound(Location at, org.bukkit.Sound sound, org.bukkit.SoundCategory category, float volume, float pitch) { playSound(at, sound, volume, pitch); }
    public void playSound(Location at, String sound, float volume, float pitch) { Host.backend.sound(name, sound, volume, pitch); }
    public void playSound(Location at, String sound, org.bukkit.SoundCategory category, float volume, float pitch) { playSound(at, sound, volume, pitch); }
    public void playSound(org.bukkit.entity.Entity at, org.bukkit.Sound sound, float volume, float pitch) { Host.backend.sound(name, sound.getKey().toString(), volume, pitch); }
    public void playSound(net.kyori.adventure.sound.Sound sound) { Host.backend.sound(name, sound.name().asString(), sound.volume(), sound.pitch()); }

    public org.bukkit.inventory.PlayerInventory getInventory() { return inventory.api; }
    public io.papermc.paper.threadedregions.scheduler.EntityScheduler getScheduler() { return Host.scheduler.modern.entity; }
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

    public org.bukkit.inventory.InventoryView openInventory(org.bukkit.inventory.Inventory what) {
        if (!(Stub.behind(what) instanceof Menu menu)) {
            return null;
        }
        Menu.View next = new Menu.View(menu, this);
        org.bukkit.event.inventory.InventoryOpenEvent event = new org.bukkit.event.inventory.InventoryOpenEvent(next.api);
        Host.plugins.callEvent(event);
        if (event.isCancelled()) {
            return null;
        }
        if (view != null) {
            closing.add(view);
        }
        view = next;
        if (!menu.viewers.contains(this)) {
            menu.viewers.add(this);
        }
        menu.show();
        Host.backend.menuOpen(name, menu.id, menu.size, plain(menu.title));
        return next.api;
    }

    public void openInventory(org.bukkit.inventory.InventoryView what) { if (Stub.behind(what) instanceof Menu.View v) openInventory(v.menu.api); }
    public org.bukkit.inventory.InventoryView getOpenInventory() { return view == null ? null : view.api; }
    public void closeInventory() { if (view != null) Host.backend.menuClose(name); }
    public void closeInventory(org.bukkit.event.inventory.InventoryCloseEvent.Reason why) { closeInventory(); }

    public Location getEyeLocation() { return getLocation().add(0, 1.62, 0); }

    public boolean teleport(Location to) {
        // Plugins hear of it first, and may send them elsewhere or nowhere.
        org.bukkit.event.player.PlayerTeleportEvent event = new org.bukkit.event.player.PlayerTeleportEvent(api, getLocation(), to, org.bukkit.event.player.PlayerTeleportEvent.TeleportCause.PLUGIN);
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

    public java.util.concurrent.CompletableFuture<Boolean> teleportAsync(Location to) { return java.util.concurrent.CompletableFuture.completedFuture(teleport(to)); }
    public java.util.concurrent.CompletableFuture<Boolean> teleportAsync(Location to, org.bukkit.event.player.PlayerTeleportEvent.TeleportCause cause) { return teleportAsync(to); }

    public boolean teleport(Location to, org.bukkit.event.player.PlayerTeleportEvent.TeleportCause cause) { return teleport(to); }

    @Override public boolean equals(Object other) { return other instanceof TitanPlayer p && p.uuid.equals(uuid); }
    @Override public int hashCode() { return uuid.hashCode(); }
    @Override public String toString() { return "TitanPlayer{" + name + "}"; }
}
