package titan.bridge;

import java.util.ArrayList;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import java.util.UUID;
import net.kyori.adventure.text.Component;
import org.bukkit.Color;
import org.bukkit.DyeColor;
import org.bukkit.Location;
import org.bukkit.Material;
import org.bukkit.NamespacedKey;
import org.bukkit.entity.Entity;
import org.bukkit.entity.EntityType;
import org.bukkit.entity.Player;
import org.bukkit.inventory.ItemStack;
import org.bukkit.util.EulerAngle;

/**
 * Anything of the world that is not a player, as a plugin holds it: a creature, something lying
 * about, a frame, a boat, a display. What each kind has of its own is under the names plugins know
 * it by; a kind that does not have it answers as the game's data does, with nothing.
 */
public final class Creature extends Breed {
    final int id;
    final String kind;
    double x, y, z;
    boolean removed;
    /** Who killed it, for the moment its death is told of. */
    Player killer;
    /** Who it has set its sights on. */
    org.bukkit.entity.LivingEntity target;
    private int maxAir = 300;
    private int maxNoDamage = 10;
    private double lastDamage;
    final Entity api;
    /** Who shot it, if it is an arrow or the like. */
    org.bukkit.projectiles.ProjectileSource shooter;
    /** The dimension it is in. */
    TitanWorld in = Host.world;
    private UUID uuid;

    @SuppressWarnings("unchecked")
    Creature(int id, String kind, double x, double y, double z) {
        this.id = id;
        this.kind = kind;
        this.x = x;
        this.y = y;
        this.z = z;
        // Held as the kind of creature it is (a Zombie, a Cow), as far as the API has a name for it.
        Class<? extends Entity> as = type().getEntityClass();
        Class<? extends Entity> held = as != null && as.isInterface() ? as : org.bukkit.entity.LivingEntity.class;
        this.api = Stub.of((Class<Entity>) held, this);
    }

    Creature(Told t) {
        this(t.id(), t.kind(), t.x(), t.y(), t.z());
        this.uuid = t.uuid();
        this.in = Host.worlds[t.dim()];
    }

    @Override Entity self() { return api; }
    @Override String kind() { return kind; }
    @Override String who() { return id < 0 ? "-1" : getUniqueId().toString(); }

    @Override Told told() {
        Told t = removed || id < 0 ? null : Told.read(Game.ask("being", uuid != null ? uuid.toString() : String.valueOf(id), ""));
        if (t != null) {
            uuid = t.uuid();
            x = t.x();
            y = t.y();
            z = t.z();
            in = Host.worlds[t.dim()];
        }
        return t;
    }

    private EntityType type() {
        EntityType found = EntityType.fromName(kind);
        if (found == null) {
            try {
                found = EntityType.valueOf(kind.toUpperCase(java.util.Locale.ROOT));
            } catch (IllegalArgumentException e) {
                found = EntityType.UNKNOWN;
            }
        }
        return found;
    }

    /** Everything but players of a dimension, or what of it touches a box about a spot. */
    static List<Creature> in(TitanWorld world, Location at, double dx, double dy, double dz) {
        List<Creature> out = new ArrayList<>();
        String box = at == null ? "" : Game.at(at) + " " + Game.n(dx) + " " + Game.n(dy) + " " + Game.n(dz);
        for (String line : Game.ask("beings", String.valueOf(world.dim), box).split("\n")) {
            Told t = Told.read(line);
            if (t != null) {
                out.add(new Creature(t));
            }
        }
        return out;
    }

    public int getEntityId() { return id; }
    public UUID getUniqueId() {
        if (uuid == null && told() == null) {
            uuid = UUID.randomUUID();
        }
        return uuid;
    }
    public EntityType getType() { return type(); }
    public Component name() { Component own = customName(); return own != null ? own : Component.translatable("entity.minecraft." + kind); }
    public String getName() { String own = getCustomName(); if (own != null) return own; StringBuilder out = new StringBuilder(); for (String w : kind.split("_")) out.append(out.length() > 0 ? " " : "").append(Character.toUpperCase(w.charAt(0))).append(w.substring(1)); return out.toString(); }
    public Component teamDisplayName() { return name(); }
    @Override public org.bukkit.World getWorld() { return in.api; }
    @Override public Location getLocation() { Told t = told(); return t == null ? new Location(in.api, x, y, z) : t.at(); }
    @Override public Location getEyeLocation() { Told t = told(); return t == null ? new Location(in.api, x, y + 1.5, z) : t.at().add(0, t.eye(), 0); }
    public boolean isValid() { return told() != null; }
    public boolean isDead() { return told() == null; }
    public boolean isConnected() { return isValid(); }
    public Player getKiller() { return killer; }
    public void setKiller(Player to) { killer = to; }
    public org.bukkit.entity.LivingEntity getTarget() { return target; }
    public void setTarget(org.bukkit.entity.LivingEntity to) { target = to; }
    @Override public int getMaximumAir() { return maxAir; }
    public void setMaximumAir(int to) { maxAir = Math.max(0, to); }
    public int getMaximumNoDamageTicks() { return maxNoDamage; }
    public void setMaximumNoDamageTicks(int to) { maxNoDamage = Math.max(0, to); }
    public double getLastDamage() { return lastDamage; }
    public void setLastDamage(double to) { lastDamage = Math.max(0, to); }
    public void setNoDamageTicks(int to) { put("HurtTime", (short) Math.max(0, to)); }
    public int getArrowsInBody() { return whole("StuckArrows", whole("ArrowCount", 0)); }
    public void setArrowsInBody(int to) { put("StuckArrows", to); }
    public void setArrowsInBody(int to, boolean update) { setArrowsInBody(to); }

    // ---- Cooldowns, what is stuck in it, and how it is turned ----

    public int getArrowCooldown() { return whole("ArrowCooldown", 0); }
    public void setArrowCooldown(int to) { put("ArrowCooldown", Math.max(0, to)); }
    public int getArrowsStuck() { return getArrowsInBody(); }
    public void setArrowsStuck(int to) { setArrowsInBody(to); }
    public int getNextArrowRemoval() { return whole("NextArrowRemoval", 0); }
    public void setNextArrowRemoval(int to) { put("NextArrowRemoval", Math.max(0, to)); }
    public int getBeeStingerCooldown() { return whole("BeeStingerCooldown", 0); }
    public void setBeeStingerCooldown(int to) { put("BeeStingerCooldown", Math.max(0, to)); }
    public int getBeeStingersInBody() { return whole("BeeStingersInBody", 0); }
    public void setBeeStingersInBody(int to) { put("BeeStingersInBody", Math.max(0, to)); }
    public int getNextBeeStingerRemoval() { return whole("NextBeeStingerRemoval", 0); }
    public void setNextBeeStingerRemoval(int to) { put("NextBeeStingerRemoval", Math.max(0, to)); }
    public int getNoActionTicks() { return whole("NoActionTicks", 0); }
    public void setNoActionTicks(int to) { put("NoActionTicks", Math.max(0, to)); }
    public int getShieldBlockingDelay() { return whole("ShieldBlockingDelay", 0); }
    public void setShieldBlockingDelay(int to) { put("ShieldBlockingDelay", Math.max(0, to)); }
    public float getHurtDirection() { return (float) number("HurtDir", 0); }
    public void setHurtDirection(float to) { put("HurtDir", to); }
    public float getBodyYaw() { return (float) number("BodyYaw", getYaw()); }
    public void setBodyYaw(float to) { put("BodyYaw", to); }
    public boolean isJumping() { return flag("Jumping") || getVelocity().getY() > 0; }
    public void setJumping(boolean to) { flag("Jumping", to); }
    public void setGliding(boolean to) { flag("FallFlying", to); }
    public boolean isSwimming() { return flag("Swimming"); }
    public void setSwimming(boolean to) { flag("Swimming", to); }
    public boolean isRiptiding() { return flag("Riptiding"); }
    public void setRiptiding(boolean to) { flag("Riptiding", to); }
    public boolean isClimbing() {
        if (flag("Climbing")) return true;
        Location at = getLocation();
        if (at == null) return false;
        Material m = at.getBlock().getType();
        return m == Material.LADDER || m == Material.VINE || m == Material.SCAFFOLDING || m == Material.WEEPING_VINES || m == Material.TWISTING_VINES;
    }
    public net.kyori.adventure.util.TriState getFrictionState() {
        Object kept = look("FrictionState");
        return kept == null ? net.kyori.adventure.util.TriState.NOT_SET : net.kyori.adventure.util.TriState.byBoolean(number("FrictionState", 1) != 0);
    }
    public void setFrictionState(net.kyori.adventure.util.TriState to) {
        if (to == null || to == net.kyori.adventure.util.TriState.NOT_SET) Game.drop(who(), "FrictionState");
        else flag("FrictionState", to.toBoolean());
    }

    private boolean collidable = true;
    private final java.util.Set<UUID> collidableExemptions = java.util.concurrent.ConcurrentHashMap.newKeySet();
    public boolean isCollidable() { return collidable; }
    public void setCollidable(boolean to) { collidable = to; }
    public java.util.Set<UUID> getCollidableExemptions() { return java.util.Collections.unmodifiableSet(collidableExemptions); }

    /** Where it looks and what it hits. */
    public org.bukkit.block.Block getTargetBlock(int maxDistance, com.destroystokyo.paper.block.TargetBlockInfo.FluidMode fluidMode) {
        com.destroystokyo.paper.block.TargetBlockInfo info = getTargetBlockInfo(maxDistance, fluidMode);
        return info == null ? null : info.getBlock();
    }
    public org.bukkit.block.BlockFace getTargetBlockFace(int maxDistance, com.destroystokyo.paper.block.TargetBlockInfo.FluidMode fluidMode) {
        com.destroystokyo.paper.block.TargetBlockInfo info = getTargetBlockInfo(maxDistance, fluidMode);
        return info == null ? null : info.getBlockFace();
    }
    public com.destroystokyo.paper.block.TargetBlockInfo getTargetBlockInfo(int maxDistance) { return getTargetBlockInfo(maxDistance, com.destroystokyo.paper.block.TargetBlockInfo.FluidMode.NEVER); }
    public com.destroystokyo.paper.block.TargetBlockInfo getTargetBlockInfo(int maxDistance, com.destroystokyo.paper.block.TargetBlockInfo.FluidMode fluidMode) {
        org.bukkit.util.RayTraceResult hit = rayTraceBlocks(maxDistance, fluidMode == null ? org.bukkit.FluidCollisionMode.NEVER : fluidMode.bukkit);
        return hit == null || hit.getHitBlock() == null ? null : new com.destroystokyo.paper.block.TargetBlockInfo(hit.getHitBlock(), hit.getHitBlockFace());
    }
    public com.destroystokyo.paper.entity.TargetEntityInfo getTargetEntityInfo(int maxDistance) { return getTargetEntityInfo(maxDistance, false); }
    public com.destroystokyo.paper.entity.TargetEntityInfo getTargetEntityInfo(int maxDistance, boolean ignoreBlocks) {
        org.bukkit.util.RayTraceResult hit = rayTraceEntities(maxDistance, ignoreBlocks);
        return hit == null || hit.getHitEntity() == null ? null : new com.destroystokyo.paper.entity.TargetEntityInfo(hit.getHitEntity(), hit.getHitPosition());
    }

    public void lookAt(Location to) { if (to != null) lookAt(to.getX(), to.getY(), to.getZ(), io.papermc.paper.entity.LookAnchor.EYES); }
    public void lookAt(Location to, float yawSpeed, float pitchSpeed) { lookAt(to); }
    public void lookAt(Entity to) { if (to != null) lookAt(to.getLocation()); }
    public void lookAt(Entity to, float yawSpeed, float pitchSpeed) { lookAt(to); }
    public void lookAt(double x, double y, double z) { lookAt(x, y, z, io.papermc.paper.entity.LookAnchor.EYES); }
    public void lookAt(double x, double y, double z, float yawSpeed, float pitchSpeed) { lookAt(x, y, z); }

    /** Its lead, a creature or a fence post. */
    public Entity getLeashHolder() {
        UUID by = id(look("leash.UUID"));
        if (by != null) return of(by.toString());
        if (!isLeashed()) return null;
        return look("leash") instanceof int[] n && n.length == 3 ? Stub.of(Entity.class, new Tied(n[0], n[1], n[2])) : null;
    }
    public boolean setLeashHolder(Entity to) {
        if (to == null) Game.drop(who(), "leash");
        else put("leash", new LinkedHashMap<>(Map.of("UUID", Profile.ints(to.getUniqueId()))));
        return true;
    }

    /** What it is doing with its hands. */
    private ItemStack active() { ItemStack one = Items.api(Items.read(look("active_item"))); return one == null ? Items.stack(Material.AIR, 0) : one; }
    public ItemStack getActiveItem() { return active(); }
    public ItemStack getItemInUse() { return active(); }
    public int getActiveItemRemainingTime() { return whole("active_item_remaining", 0); }
    public void setActiveItemRemainingTime(int to) { put("active_item_remaining", Math.max(0, to)); }
    public int getItemInUseTicks() { return getActiveItemRemainingTime(); }
    public void setItemInUseTicks(int to) { setActiveItemRemainingTime(to); }
    public int getItemUseRemainingTime() { return getActiveItemRemainingTime(); }
    public int getActiveItemUsedTime() { return whole("active_item_used", 0); }
    public boolean hasActiveItem() { return getActiveItemRemainingTime() > 0 || !Slots.nothing(active()); }
    public org.bukkit.inventory.EquipmentSlot getActiveItemHand() { return "offhand".equals(look("active_item_hand")) ? org.bukkit.inventory.EquipmentSlot.OFF_HAND : org.bukkit.inventory.EquipmentSlot.HAND; }
    public int getHandRaisedTime() { return hasActiveItem() ? getActiveItemUsedTime() : 0; }
    public boolean isHandRaised() { return hasActiveItem(); }
    public org.bukkit.inventory.EquipmentSlot getHandRaised() { return isHandRaised() ? getActiveItemHand() : null; }
    public boolean canUseEquipmentSlot(org.bukkit.inventory.EquipmentSlot slot) { return slot != null; }
    public void startUsingItem(org.bukkit.inventory.EquipmentSlot hand) {
        ItemStack one = getEquipment().getItem(hand == org.bukkit.inventory.EquipmentSlot.OFF_HAND ? org.bukkit.inventory.EquipmentSlot.OFF_HAND : org.bukkit.inventory.EquipmentSlot.HAND);
        if (Slots.nothing(one)) return;
        put("active_item", Nbt.read(Items.of(one).text()));
        put("active_item_hand", hand == org.bukkit.inventory.EquipmentSlot.OFF_HAND ? "offhand" : "mainhand");
        put("active_item_remaining", 20);
        put("active_item_used", 0);
    }
    public void clearActiveItem() {
        Game.drop(who(), "active_item");
        Game.drop(who(), "active_item_hand");
        Game.drop(who(), "active_item_remaining");
        Game.drop(who(), "active_item_used");
    }
    public void completeUsingActiveItem() {
        org.bukkit.inventory.EquipmentSlot hand = getActiveItemHand();
        clearActiveItem();
        swingHand(hand);
    }
    public void swingHand(org.bukkit.inventory.EquipmentSlot hand) {
        if (hand == org.bukkit.inventory.EquipmentSlot.OFF_HAND) swingOffHand(); else swingMainHand();
    }
    public void swingHand(org.bukkit.inventory.EquipmentSlot hand, io.papermc.paper.datacomponent.item.SwingAnimation animation) { swingHand(hand); }

    /** Striking, knocking back and what it sounds like. */
    public void attack(Entity to) {
        if (to != null && !to.equals(self())) {
            run("damage " + Being.who(to) + " 1 minecraft:mob_attack by " + who());
            swingMainHand();
        }
    }
    public void playHurtAnimation(float yaw) { setHurtDirection(yaw); broadcastHurtAnimation(null); }
    public void knockback(double x, double y, double z) { setVelocity(getVelocity().add(new org.bukkit.util.Vector(x, y, z))); }
    public void broadcastSlotBreak(org.bukkit.inventory.EquipmentSlot slot) { broadcastSlotBreak(slot, null); }
    public void broadcastSlotBreak(org.bukkit.inventory.EquipmentSlot slot, java.util.Collection<Player> to) {
        Location at = getLocation();
        if (at == null) return;
        for (Player one : to == null ? getTrackedBy() : to) if (Stub.behind(one) instanceof TitanPlayer player) player.playSound(at, org.bukkit.Sound.ENTITY_ITEM_BREAK, getSoundCategory(), 1, 1);
    }
    public void playPickupItemAnimation(org.bukkit.entity.Item item) { playPickupItemAnimation(item, 1); }
    public void playPickupItemAnimation(org.bukkit.entity.Item item, int amount) {
        Location at = getLocation();
        if (at == null) return;
        for (Player one : getTrackedBy()) if (Stub.behind(one) instanceof TitanPlayer player) player.playSound(at, org.bukkit.Sound.ENTITY_EXPERIENCE_ORB_PICKUP, getSoundCategory(), 1, 1);
    }
    public ItemStack damageItemStack(ItemStack stack, int amount) {
        if (stack == null || stack.getType().isAir() || amount <= 0) return stack;
        ItemStack one = stack.clone();
        if (one.getItemMeta() instanceof org.bukkit.inventory.meta.Damageable worn) {
            int max = one.getType().getMaxDurability();
            int now = worn.getDamage() + amount;
            if (max > 0 && now >= max) return Items.stack(Material.AIR, 0);
            worn.setDamage(now);
            one.setItemMeta(worn);
        }
        return one;
    }
    public void damageItemStack(org.bukkit.inventory.EquipmentSlot slot, int amount) {
        if (slot == null) return;
        getEquipment().setItem(slot, damageItemStack(getEquipment().getItem(slot), amount));
    }
    public float getSoundVolume() { return 1f; }
    public float getSoundPitch() { return 1f; }
    public org.bukkit.Sound getHurtSound() { return getHurtSound(null); }
    public org.bukkit.Sound getHurtSound(org.bukkit.damage.DamageSource source) { return sound("HURT", org.bukkit.Sound.ENTITY_GENERIC_HURT); }
    public org.bukkit.Sound getDeathSound() { return sound("DEATH", org.bukkit.Sound.ENTITY_GENERIC_DEATH); }
    public org.bukkit.Sound getFallDamageSoundSmall() { return org.bukkit.Sound.ENTITY_GENERIC_SMALL_FALL; }
    public org.bukkit.Sound getFallDamageSoundBig() { return org.bukkit.Sound.ENTITY_GENERIC_BIG_FALL; }
    public org.bukkit.Sound getFallDamageSound(int height) { return height > 4 ? getFallDamageSoundBig() : getFallDamageSoundSmall(); }
    public org.bukkit.Sound getDrinkingSound(ItemStack to) { return org.bukkit.Sound.ENTITY_GENERIC_DRINK; }
    public org.bukkit.Sound getEatingSound(ItemStack to) { return org.bukkit.Sound.ENTITY_GENERIC_EAT; }

    /** How fast it is moving relative to the way it looks. */
    private double motion(double sx, double sz) { org.bukkit.util.Vector v = getVelocity(); return v.getX() * sx + v.getZ() * sz; }
    public float getForwardsMovement() { double r = Math.toRadians(getYaw()); return (float) motion(Math.sin(r), Math.cos(r)); }
    public float getSidewaysMovement() { double r = Math.toRadians(getYaw()); return (float) motion(Math.cos(r), -Math.sin(r)); }
    public float getUpwardsMovement() { return (float) getVelocity().getY(); }

    /** What it remembers and what happened to it in a fight. */
    private final Map<org.bukkit.NamespacedKey, Object> memories = new java.util.concurrent.ConcurrentHashMap<>();
    @SuppressWarnings("unchecked")
    public <T> T getMemory(org.bukkit.entity.memory.MemoryKey<T> key) { return key == null ? null : (T) memories.get(key.getKey()); }
    public <T> void setMemory(org.bukkit.entity.memory.MemoryKey<T> key, T value) {
        if (key == null) return;
        if (value == null) memories.remove(key.getKey()); else memories.put(key.getKey(), value);
    }
    public io.papermc.paper.world.damagesource.CombatTracker getCombatTracker() { return new Tracker().api; }

    public net.kyori.adventure.key.Key getWaypointStyle() { return named(look("waypoint_style")); }
    public void setWaypointStyle(net.kyori.adventure.key.Key to) { if (to == null) Game.drop(who(), "waypoint_style"); else put("waypoint_style", to.asString()); }
    public org.bukkit.Color getWaypointColor() { return look("waypoint_color") instanceof Number n ? org.bukkit.Color.fromARGB(n.intValue()) : null; }
    public void setWaypointColor(org.bukkit.Color to) { if (to == null) Game.drop(who(), "waypoint_color"); else put("waypoint_color", to.asARGB()); }

    // ---- What mobs do ----

    public boolean shouldDespawnInPeaceful() { return getRemoveWhenFarAway(); }
    public void setDespawnInPeacefulOverride(net.kyori.adventure.util.TriState to) {
        if (to == null || to == net.kyori.adventure.util.TriState.NOT_SET) Game.drop(who(), "DespawnInPeaceful");
        else put("DespawnInPeaceful", to.name());
    }
    public net.kyori.adventure.util.TriState getDespawnInPeacefulOverride() {
        Object kept = look("DespawnInPeaceful");
        if (kept == null) return net.kyori.adventure.util.TriState.NOT_SET;
        return "TRUE".equalsIgnoreCase(String.valueOf(kept)) ? net.kyori.adventure.util.TriState.TRUE
            : "FALSE".equalsIgnoreCase(String.valueOf(kept)) ? net.kyori.adventure.util.TriState.FALSE : net.kyori.adventure.util.TriState.NOT_SET;
    }
    public boolean isInDaylight() {
        Location at = getLocation();
        return at != null && at.getWorld().isDayTime() && at.getBlock().getLightFromSky() >= 15;
    }
    public int getHeadRotationSpeed() { return 10; }
    public int getMaxHeadPitch() { return 70; }
    public boolean isAggressive() { return flag("Aggressive") || isAngry(); }
    public void setAggressive(boolean to) { flag("Aggressive", to); }
    public com.destroystokyo.paper.entity.Pathfinder getPathfinder() { return new Paths().api; }

    // ---- What they drop when they die ----

    private static <K extends org.bukkit.Keyed> K registry(Class<K> as, String name) {
        org.bukkit.Registry<K> all = Host.server.getRegistry(as);
        return all == null ? null : all.get(NamespacedKey.fromString(name));
    }
    public org.bukkit.loot.LootTable getLootTable() { Object kept = look("LootTable"); return kept == null ? null : registry(org.bukkit.loot.LootTable.class, String.valueOf(kept)); }
    public void setLootTable(org.bukkit.loot.LootTable to) { setLootTable(to, 0L); }
    public void setLootTable(org.bukkit.loot.LootTable to, long seed) {
        if (to == null) clearLootTable();
        else { put("LootTable", to.getKey().toString()); put("LootTableSeed", seed); }
    }
    public boolean hasLootTable() { return look("LootTable") != null; }
    public void clearLootTable() { Game.drop(who(), "LootTable"); Game.drop(who(), "LootTableSeed"); }
    public long getSeed() { return (long) number("LootTableSeed", 0); }
    public void setSeed(long to) { put("LootTableSeed", to); }

    public void kill(org.bukkit.damage.DamageSource source) { kill(); }

    public void sendMessage(String text) { }
    public void sendMessage(String... text) { }
    public void sendMessage(Component text) { }
    public boolean isOp() { return false; }
    public boolean hasPermission(String permission) { return false; }

    /** What plugins pinned on creatures, by their number. */
    private static final Map<Integer, Kept> PINNED = new java.util.concurrent.ConcurrentHashMap<>();

    public void setMetadata(String key, org.bukkit.metadata.MetadataValue value) {
        if (id < 0) {
            return;
        }
        // (Those long gone are let go of, now and then.)
        if (PINNED.size() >= 512 && !PINNED.containsKey(id)) {
            PINNED.keySet().removeIf(other -> Game.ask("being", String.valueOf(other), "").isEmpty());
        }
        PINNED.computeIfAbsent(id, n -> new Kept()).set(key, value);
    }

    public List<org.bukkit.metadata.MetadataValue> getMetadata(String key) { Kept kept = PINNED.get(id); return kept == null ? List.of() : kept.get(key); }
    public boolean hasMetadata(String key) { Kept kept = PINNED.get(id); return kept != null && kept.has(key); }
    public void removeMetadata(String key, org.bukkit.plugin.Plugin plugin) { Kept kept = PINNED.get(id); if (kept != null) { kept.remove(key, plugin); } }

    public void remove() {
        if (!removed && id >= 0) {
            Game.ask("gone", who(), "");
            removed = true;
        }
    }

    public Entity copy() { return copy(getLocation()); }
    public Entity copy(Location at) { Map<String, Object> all = Nbt.map(look("")); all.keySet().removeAll(List.of("UUID", "Pos", "id")); return in.make(at, kind, all); }

    private static UUID id(Object ints) { return ints instanceof int[] n && n.length == 4 ? new UUID((long) n[0] << 32 | n[1] & 0xffffffffL, (long) n[2] << 32 | n[3] & 0xffffffffL) : null; }
    private int whole(String path, int otherwise) { return (int) number(path, otherwise); }

    // ---- What thinks ----

    public boolean hasAI() { return !flag("NoAI"); }
    public void setAI(boolean to) { flag("NoAI", !to); }
    public boolean isAware() { return hasAI(); }
    public void setAware(boolean to) { setAI(to); }
    public boolean getRemoveWhenFarAway() { return !flag("PersistenceRequired"); }
    public void setRemoveWhenFarAway(boolean to) { flag("PersistenceRequired", !to); }
    public boolean isPersistenceRequired() { return flag("PersistenceRequired"); }
    public void setPersistenceRequired(boolean to) { flag("PersistenceRequired", to); }
    public boolean getCanPickupItems() { return flag("CanPickUpLoot"); }
    public void setCanPickupItems(boolean to) { flag("CanPickUpLoot", to); }
    public boolean isLeftHanded() { return flag("LeftHanded"); }
    public void setLeftHanded(boolean to) { flag("LeftHanded", to); }

    // Young and grown.
    private boolean counts() { return kind.contains("zombie") && !kind.contains("horse") || kind.equals("husk") || kind.equals("drowned") || kind.contains("piglin") || kind.equals("zoglin"); }
    public int getAge() { return whole("Age", 0); }
    public void setAge(int to) { put("Age", to); }
    public boolean getAgeLock() { return flag("AgeLocked"); }
    public void setAgeLock(boolean to) { flag("AgeLocked", to); }
    public boolean isBaby() { return counts() ? flag("IsBaby") : getAge() < 0; }
    public boolean isAdult() { return !isBaby(); }
    public void setBaby() { setBaby(true); }
    public void setAdult() { setBaby(false); }
    public void setBaby(boolean to) { if (counts()) flag("IsBaby", to); else setAge(to ? -24000 : 0); }
    public boolean canBreed() { return getAge() == 0; }
    public void setBreed(boolean to) { setAge(to ? 0 : 6000); }
    public int getLoveModeTicks() { return whole("InLove", 0); }
    public void setLoveModeTicks(int to) { put("InLove", to); }
    public boolean isLoveMode() { return getLoveModeTicks() > 0; }

    // Tame ones.
    public UUID getOwnerUniqueId() { return shooter instanceof Entity one ? one.getUniqueId() : id(look("Owner")); }
    public boolean isTamed() { return id(look("Owner")) != null || flag("Tame"); }
    public void setTamed(boolean to) { if (!to) Game.drop(who(), "Owner"); else if (look("Tame") != null) flag("Tame", true); }
    /** (Whose it is: the player for one that is tame, an id for something thrown down.) */
    public Object getOwner() { UUID whose = getOwnerUniqueId(); return kind.equals("item") ? whose : whose == null ? null : Host.server.getOfflinePlayer(whose); }
    public void setOwner(org.bukkit.entity.AnimalTamer to) { if (to == null) Game.drop(who(), "Owner"); else put("Owner", Profile.ints(to.getUniqueId())); }
    public void setOwner(UUID to) { if (to == null) Game.drop(who(), "Owner"); else put("Owner", Profile.ints(to)); }
    public boolean isSitting() { return flag("Sitting"); }
    public void setSitting(boolean to) { flag("Sitting", to); }
    public DyeColor getCollarColor() { return DyeColor.getByWoolData((byte) whole("CollarColor", 14)); }
    public void setCollarColor(DyeColor to) { put("CollarColor", to.getWoolData()); }

    // Sheep, slimes, creepers and the like.
    public Object getColor() { if (kind.contains("arrow")) { Object c = look("item.components.\"minecraft:potion_contents\".custom_color"); return c == null ? null : Color.fromRGB((int) Nbt.number(c, 0) & 0xffffff); } if (kind.equals("horse") || kind.contains("llama")) return coat(); return DyeColor.getByWoolData((byte) whole("Color", 0)); }
    public void setColor(DyeColor to) { put("Color", to.getWoolData()); }
    public boolean isSheared() { return flag("Sheared"); }
    public void setSheared(boolean to) { flag("Sheared", to); }
    public int getSize() { return whole("Size", 0) + (kind.equals("phantom") ? 0 : 1); }
    public void setSize(int to) { put("Size", kind.equals("phantom") ? to : to - 1); }
    public boolean isPowered() { return flag("powered"); }
    public void setPowered(boolean to) { flag("powered", to); }
    public int getExplosionRadius() { return whole("ExplosionRadius", 3); }
    public void setExplosionRadius(int to) { put("ExplosionRadius", (byte) to); }
    public int getMaxFuseTicks() { return whole("Fuse", 30); }
    public void setMaxFuseTicks(int to) { put("Fuse", (short) to); }
    public boolean isIgnited() { return flag("ignited"); }
    public void setIgnited(boolean to) { flag("ignited", to); }
    public void ignite() { setIgnited(true); }

    // Villagers.
    private String trade(String what, String otherwise) { Object v = look("VillagerData." + what); return v == null ? otherwise : String.valueOf(v); }
    public org.bukkit.entity.Villager.Profession getProfession() { return org.bukkit.Registry.VILLAGER_PROFESSION.get(named(trade("profession", "minecraft:none"))); }
    public void setProfession(org.bukkit.entity.Villager.Profession to) { put("VillagerData.profession", to.getKey().toString()); }
    public org.bukkit.entity.Villager.Profession getVillagerProfession() { return getProfession(); }
    public void setVillagerProfession(org.bukkit.entity.Villager.Profession to) { setProfession(to); }
    public org.bukkit.entity.Villager.Type getVillagerType() { return org.bukkit.Registry.VILLAGER_TYPE.get(named(trade("type", "minecraft:plains"))); }
    public void setVillagerType(org.bukkit.entity.Villager.Type to) { put("VillagerData.type", to.getKey().toString()); }
    public int getVillagerLevel() { return whole("VillagerData.level", 1); }
    public void setVillagerLevel(int to) { put("VillagerData.level", to); }
    public int getVillagerExperience() { return whole("Xp", 0); }
    public void setVillagerExperience(int to) { put("Xp", to); }

    // ---- Wider mob APIs, by kind ----

    private boolean shouldBurnInDay = true;
    private long dancingUntil;

    private static int[] spot(Location at) { return at == null ? null : new int[]{(int) Math.floor(at.getX()), (int) Math.floor(at.getY()), (int) Math.floor(at.getZ())}; }
    private Location spot(Object kept) { return kept instanceof int[] n && n.length == 3 ? new Location(getWorld(), n[0], n[1], n[2]) : null; }

    // Villagers: levels, trades, restocking, sleep and reputation.
    public boolean increaseLevel(int to) { setVillagerLevel(getVillagerLevel() + Math.max(1, to)); return true; }
    public boolean addTrades(int to) { return to > 0; }
    public int getRestocksToday() { return whole("RestocksToday", 0); }
    public void setRestocksToday(int to) { put("RestocksToday", Math.max(0, to)); }
    public boolean sleep(Location at) { if (at != null) teleport(at); flag("Sleeping", true); return true; }
    public void wakeup() { flag("Sleeping", false); }
    public void shakeHead() { }
    public void updateDemand() { }
    public void restock() { setRestocksToday(2); }
    public org.bukkit.entity.ZombieVillager zombify() {
        Map<String, Object> all = Nbt.map(look(""));
        all.keySet().removeAll(List.of("UUID", "Pos", "id"));
        return in.make(getLocation(), "zombie_villager", all) instanceof org.bukkit.entity.ZombieVillager z ? z : null;
    }
    private final Map<UUID, com.destroystokyo.paper.entity.villager.Reputation> reputations = new java.util.concurrent.ConcurrentHashMap<>();
    public com.destroystokyo.paper.entity.villager.Reputation getReputation(UUID by) { return by == null ? null : reputations.get(by); }
    public Map<UUID, com.destroystokyo.paper.entity.villager.Reputation> getReputations() { return java.util.Collections.unmodifiableMap(reputations); }
    public void setReputation(UUID by, com.destroystokyo.paper.entity.villager.Reputation to) { if (by != null) { if (to == null) reputations.remove(by); else reputations.put(by, to); } }
    public void setReputations(Map<UUID, com.destroystokyo.paper.entity.villager.Reputation> to) { reputations.clear(); if (to != null) reputations.putAll(to); }
    public void clearReputations() { reputations.clear(); }

    // Zombies.
    public boolean isVillager() { return flag("IsVillager") || kind.equals("zombie_villager") || look("VillagerData") != null; }
    public void setVillager(boolean to) { flag("IsVillager", to); }
    public void startConverting(UUID by) { if (by != null) put("ConversionTime", 300); }
    public boolean canBreakDoors() { return flag("CanBreakDoors"); }
    public void setCanBreakDoors(boolean to) { flag("CanBreakDoors", to); }
    public boolean supportsBreakingDoors() { return true; }
    public boolean isDrowning() { return whole("DrownedConversionTime", -1) >= 0; }
    public void startDrowning(int to) { put("DrownedConversionTime", Math.max(0, to)); }
    public void stopDrowning() { Game.drop(who(), "DrownedConversionTime"); }
    public boolean isArmsRaised() { return flag("ArmsRaised"); }
    public void setArmsRaised(boolean to) { flag("ArmsRaised", to); }
    public boolean shouldBurnInDay() { return shouldBurnInDay; }
    public void setShouldBurnInDay(boolean to) { shouldBurnInDay = to; }

    // Creepers.
    public void explode() { put("Fuse", (short) 0); }
    public void ignite(org.bukkit.entity.Entity to) { if (to != null) put("Igniter", Profile.ints(to.getUniqueId())); setIgnited(true); }
    public org.bukkit.entity.Entity getIgniter() { UUID by = id(look("Igniter")); return by == null ? null : of(by.toString()); }

    // Piglins and allays: what they barter, want and dance to.
    private final java.util.Set<Material> barterMaterials = java.util.concurrent.ConcurrentHashMap.newKeySet();
    private final java.util.Set<Material> interestMaterials = java.util.concurrent.ConcurrentHashMap.newKeySet();
    public boolean addBarterMaterial(Material to) { return to != null && barterMaterials.add(to); }
    public boolean removeBarterMaterial(Material to) { return to != null && barterMaterials.remove(to); }
    public boolean addMaterialOfInterest(Material to) { return to != null && interestMaterials.add(to); }
    public boolean removeMaterialOfInterest(Material to) { return to != null && interestMaterials.remove(to); }
    public java.util.Set<Material> getInterestList() { return java.util.Collections.unmodifiableSet(interestMaterials); }
    public java.util.Set<Material> getBarterList() { return java.util.Collections.unmodifiableSet(barterMaterials); }
    public boolean isChargingCrossbow() { return flag("ChargingCrossbow"); }
    public void setChargingCrossbow(boolean to) { flag("ChargingCrossbow", to); }
    public boolean isChargingAttack() { return isChargingCrossbow(); }
    public void setChargingAttack(boolean to) { setChargingCrossbow(to); }
    public boolean isJohnny() { return flag("Johnny"); }
    public void setJohnny(boolean to) { flag("Johnny", to); }
    public org.bukkit.entity.Spellcaster.Spell getSpell() { return one(org.bukkit.entity.Spellcaster.Spell.class, "Spell", org.bukkit.entity.Spellcaster.Spell.NONE); }
    public void setSpell(org.bukkit.entity.Spellcaster.Spell to) { one("Spell", to); }
    public float getPeek() { return (float) number("Peek", 0); }
    public void setPeek(float to) { put("Peek", to); }
    public void setDancing(boolean to) { dancingUntil = to ? Long.MAX_VALUE : 0; }
    public void setDancing(long to) { dancingUntil = to > 0 ? System.currentTimeMillis() + to * 50L : 0; }
    public boolean isDancing() { return dancingUntil > System.currentTimeMillis(); }
    public boolean canDuplicate() { return number("CanDuplicate", 1) != 0; }
    public void setCanDuplicate(boolean to) { put("CanDuplicate", (byte) (to ? 1 : 0)); }
    public long getDuplicationCooldown() { return (long) number("DuplicationCooldown", 0); }
    public void setDuplicationCooldown(long to) { put("DuplicationCooldown", to); }
    public void resetDuplicationCooldown() { setDuplicationCooldown(0); }
    public void startDancing() { setDancing(600L); }
    public void startDancing(Location at) { if (at != null) put("jukebox_pos", spot(at)); setDancing(600L); }
    public void stopDancing() { setDancing(0L); Game.drop(who(), "jukebox_pos"); }
    public org.bukkit.entity.Allay duplicateAllay() {
        Map<String, Object> all = Nbt.map(look(""));
        all.keySet().removeAll(List.of("UUID", "Pos", "id"));
        return in.make(getLocation(), "allay", all) instanceof org.bukkit.entity.Allay a ? a : null;
    }
    public Location getJukebox() { return spot(look("jukebox_pos")); }

    // Endermen.
    public boolean teleportRandomly() {
        Location at = getLocation();
        if (at == null) return false;
        double a = Math.random() * Math.PI * 2, r = Math.random() * 16;
        return teleport(at.clone().add(Math.cos(a) * r, 0, Math.sin(a) * r));
    }
    public boolean teleport() { return teleportRandomly(); }
    public boolean teleportTowards(org.bukkit.entity.Entity to) {
        if (to == null) return false;
        Location at = to.getLocation();
        return at != null && teleport(at);
    }
    public org.bukkit.material.MaterialData getCarriedMaterial() {
        org.bukkit.block.data.BlockData b = getCarriedBlock();
        return new org.bukkit.material.MaterialData(b == null ? Material.AIR : b.getMaterial());
    }
    public void setCarriedMaterial(org.bukkit.material.MaterialData to) { setCarriedBlock(to == null ? null : to.getItemType().createBlockData()); }
    public boolean hasBeenStaredAt() { return flag("HasBeenStaredAt"); }
    public void setHasBeenStaredAt(boolean to) { flag("HasBeenStaredAt", to); }

    // Wolves and cats.
    public boolean isWet() { return flag("Wet"); }
    public float getTailAngle() { return 0f; }
    public boolean isInterested() { return flag("Interested"); }
    public void setInterested(boolean to) { flag("Interested", to); }
    public void setVariant(org.bukkit.entity.Wolf.Variant to) { setVariant((Object) to); }
    public void setSoundVariant(org.bukkit.entity.Wolf.SoundVariant to) { setSoundVariant((Object) to); }
    public void setSoundVariant(org.bukkit.entity.Cat.SoundVariant to) { setSoundVariant((Object) to); }
    public void setCatType(org.bukkit.entity.Cat.Type to) { setCatType((Object) to); }
    public void setLyingDown(boolean to) { flag("LyingDown", to); }
    public boolean isLyingDown() { return flag("LyingDown"); }
    public void setHeadUp(boolean to) { flag("HeadUp", to); }
    public boolean isHeadUp() { return flag("HeadUp") || !isLyingDown(); }

    // Wardens.
    private final Map<UUID, Integer> wardenAnger = new java.util.concurrent.ConcurrentHashMap<>();
    public int getAnger(org.bukkit.entity.Entity to) { return to == null ? 0 : wardenAnger.getOrDefault(to.getUniqueId(), 0); }
    public int getHighestAnger() { int max = 0; for (int n : wardenAnger.values()) max = Math.max(max, n); return max; }
    public void increaseAnger(org.bukkit.entity.Entity to, int by) { if (to != null) wardenAnger.merge(to.getUniqueId(), Math.max(0, by), Integer::sum); }
    public void setAnger(org.bukkit.entity.Entity to, int level) { if (to == null) return; if (level <= 0) wardenAnger.remove(to.getUniqueId()); else wardenAnger.put(to.getUniqueId(), level); }
    public void clearAnger(org.bukkit.entity.Entity to) { if (to != null) wardenAnger.remove(to.getUniqueId()); }
    public org.bukkit.entity.LivingEntity getEntityAngryAt() {
        UUID angriest = null; int best = 0;
        for (Map.Entry<UUID, Integer> e : wardenAnger.entrySet()) if (e.getValue() > best) { best = e.getValue(); angriest = e.getKey(); }
        return angriest == null ? null : of(angriest.toString()) instanceof org.bukkit.entity.LivingEntity one ? one : null;
    }
    public void setDisturbanceLocation(Location at) { if (at == null) Game.drop(who(), "disturbance_location"); else put("disturbance_location", spot(at)); }
    public org.bukkit.entity.Warden.AngerLevel getAngerLevel() { org.bukkit.entity.Warden.AngerLevel[] all = org.bukkit.entity.Warden.AngerLevel.values(); return all[Math.min(all.length - 1, getHighestAnger() / 20)]; }

    // Ghasts.
    public boolean isCharging() { return flag("Charging"); }
    public void setCharging(boolean to) { flag("Charging", to); }
    public int getExplosionPower() { return whole("ExplosionPower", 1); }
    public void setExplosionPower(int to) { put("ExplosionPower", (byte) to); }

    // Ender dragons.
    public org.bukkit.entity.EnderDragon.Phase getPhase() { org.bukkit.entity.EnderDragon.Phase[] all = org.bukkit.entity.EnderDragon.Phase.values(); return all[Math.max(0, Math.min(all.length - 1, whole("DragonPhase", 0)))]; }
    public void setPhase(org.bukkit.entity.EnderDragon.Phase to) { put("DragonPhase", to.ordinal()); }
    public org.bukkit.boss.DragonBattle getDragonBattle() { return null; }
    public int getDeathAnimationTicks() { return whole("DeathAnimationTime", 0); }
    public Location getPodium() { return spot(look("podium_pos")); }
    public void setPodium(Location at) { if (at == null) Game.drop(who(), "podium_pos"); else put("podium_pos", spot(at)); }

    // Phantoms.
    public UUID getSpawningEntity() { return id(look("SpawningEntity")); }
    public Location getAnchorLocation() { return spot(look("anchor_pos")); }
    public void setAnchorLocation(Location at) { if (at == null) Game.drop(who(), "anchor_pos"); else put("anchor_pos", spot(at)); }

    // Raiders.
    public org.bukkit.Raid getRaid() { return null; }
    public void setRaid(org.bukkit.Raid to) { }
    public int getWave() { return whole("Wave", 0); }
    public void setWave(int to) { put("Wave", to); }
    public org.bukkit.block.Block getPatrolTarget() { Location at = spot(look("patrol_target")); return at == null ? null : at.getBlock(); }
    public void setPatrolTarget(org.bukkit.block.Block to) { if (to == null) Game.drop(who(), "patrol_target"); else put("patrol_target", spot(to.getLocation())); }
    public int getTicksOutsideRaid() { return whole("TicksOutsideRaid", 0); }
    public void setTicksOutsideRaid(int to) { put("TicksOutsideRaid", to); }
    public boolean isCelebrating() { return flag("Celebrating"); }
    public void setCelebrating(boolean to) { flag("Celebrating", to); }
    public org.bukkit.Sound getCelebrationSound() { return sound("CELEBRATE", null); }

    // ---- What was let go of, shot or thrown ----

    private String itemAt() { return switch (kind) { case "item", "item_frame", "glow_item_frame", "potion", "splash_potion", "lingering_potion", "snowball", "egg", "ender_pearl", "eye_of_ender", "fireball", "small_fireball", "experience_bottle" -> "Item"; case "firework_rocket" -> "FireworksItem"; default -> "item"; }; }
    public ItemStack getItemStack() { return stackOr(); }
    public ItemStack getItem() { return stackOr(); }
    private ItemStack stackOr() { if (told != null) return told; ItemStack one = Items.api(Items.read(look(itemAt()))); return one == null ? Items.stack(Material.AIR, 0) : one; }
    public void setItemStack(ItemStack to) { if (Slots.nothing(to)) { if (kind.equals("item")) remove(); else Game.drop(who(), itemAt()); } else put(itemAt(), Nbt.read(Items.of(to).text())); }
    public void setItem(ItemStack to) { setItemStack(to); }
    public void setItem(ItemStack to, boolean sound) { setItemStack(to); }
    public int getPickupDelay() { return whole("PickupDelay", 0); }
    public void setPickupDelay(int to) { put("PickupDelay", (short) Math.min(to, 32767)); }
    public boolean canPlayerPickup() { return getPickupDelay() < 32767; }
    public void setCanPlayerPickup(boolean to) { setPickupDelay(to ? 0 : 32767); }
    public boolean isUnlimitedLifetime() { return whole("Age", 0) == -32768; }
    public void setUnlimitedLifetime(boolean to) { put("Age", (short) (to ? -32768 : 0)); }
    public void setWillAge(boolean to) { setUnlimitedLifetime(!to); }
    public boolean willAge() { return !isUnlimitedLifetime(); }
    public int getTicksLived() { return Math.max(1, whole("Age", 1)); }
    public void setTicksLived(int to) { if (kind.equals("item")) put("Age", (short) to); }
    public UUID getThrower() { return id(look("Thrower")); }
    public void setThrower(UUID to) { if (to != null) put("Thrower", Profile.ints(to)); }
    public int getExperience() { return whole("Value", 0); }
    public void setExperience(int to) { put("Value", (short) to); }
    public Entity getSource() { UUID by = id(look("owner")); return by == null ? null : of(by.toString()); }
    public void setSource(Entity to) { if (to != null) put("owner", Profile.ints(to.getUniqueId())); }
    public int getFuseTicks() { return kind.equals("creeper") ? whole("Fuse", 0) : whole("fuse", 80); }
    public void setFuseTicks(int to) { if (kind.equals("creeper")) put("Fuse", (short) Math.max(0, to)); else put("fuse", (short) to); }
    public org.bukkit.projectiles.ProjectileSource getShooter() {
        if (shooter == null) {
            UUID by = id(look("Owner"));
            shooter = by != null && of(by.toString()) instanceof org.bukkit.projectiles.ProjectileSource source ? source : null;
        }
        return shooter;
    }
    public void setShooter(org.bukkit.projectiles.ProjectileSource to) { shooter = to; if (to instanceof Entity one) put("Owner", Profile.ints(one.getUniqueId())); }
    public double getDamage() { return number("damage", 2); }
    public void setDamage(double to) { put("damage", to); }
    public boolean isCritical() { return flag("crit"); }
    public void setCritical(boolean to) { flag("crit", to); }
    public int getPierceLevel() { return whole("PierceLevel", 0); }
    public void setPierceLevel(int to) { put("PierceLevel", (byte) to); }
    public boolean isInBlock() { return flag("inGround"); }
    public org.bukkit.entity.AbstractArrow.PickupStatus getPickupStatus() { return org.bukkit.entity.AbstractArrow.PickupStatus.values()[Math.max(0, Math.min(2, whole("pickup", 0)))]; }
    public void setPickupStatus(org.bukkit.entity.AbstractArrow.PickupStatus to) { put("pickup", (byte) to.ordinal()); }
    public org.bukkit.inventory.meta.FireworkMeta getFireworkMeta() { return getItem().getItemMeta() instanceof org.bukkit.inventory.meta.FireworkMeta m ? m : null; }
    public void setFireworkMeta(org.bukkit.inventory.meta.FireworkMeta to) { ItemStack rocket = Items.stack(Material.FIREWORK_ROCKET, 1); rocket.setItemMeta(to); put("FireworksItem", Nbt.read(Items.of(rocket).text())); put("LifeTime", 10 * (to.getPower() + 1)); }
    public void detonate() { put("LifeTime", 0); }

    // ---- Blocks that fall or are shown ----

    private String blockAt() { return kind.equals("falling_block") ? "BlockState" : "block_state"; }
    static String state(Object of) {
        Map<String, Object> m = Nbt.map(of);
        StringBuilder out = new StringBuilder(String.valueOf(m.getOrDefault("id", m.getOrDefault("Name", "minecraft:air"))));
        if (m.getOrDefault("properties", m.get("Properties")) instanceof Map<?, ?> all && !all.isEmpty()) {
            out.append('[');
            all.forEach((k, v) -> out.append(out.charAt(out.length() - 1) == '[' ? "" : ",").append(k).append('=').append(v));
            out.append(']');
        }
        return out.toString();
    }
    static Map<String, Object> state(org.bukkit.block.data.BlockData of) {
        TitanBlockData data = (TitanBlockData) Stub.behind(of);
        Map<String, Object> m = new LinkedHashMap<>();
        m.put("id", data.name);
        if (!data.values().isEmpty()) m.put("properties", new LinkedHashMap<>(data.values()));
        return m;
    }
    public org.bukkit.block.data.BlockData getBlockData() { return new TitanBlockData(state(look(blockAt()))).api; }
    public void setBlockData(org.bukkit.block.data.BlockData to) { put(blockAt(), state(to)); }
    public org.bukkit.block.data.BlockData getBlock() { return getBlockData(); }
    public void setBlock(org.bukkit.block.data.BlockData to) { setBlockData(to); }
    public Material getMaterial() { return getBlockData().getMaterial(); }
    public boolean getDropItem() { return number("DropItem", 1) != 0; }
    public void setDropItem(boolean to) { flag("DropItem", to); }
    public boolean getCancelDrop() { return flag("CancelDrop"); }
    public void setCancelDrop(boolean to) { flag("CancelDrop", to); }
    public boolean canHurtEntities() { return flag("HurtEntities"); }
    public void setHurtEntities(boolean to) { flag("HurtEntities", to); }

    // ---- Frames and armour stands ----

    public org.bukkit.Rotation getRotation() { return org.bukkit.Rotation.values()[whole("ItemRotation", 0) & 7]; }
    public void setRotation(org.bukkit.Rotation to) { put("ItemRotation", (byte) to.ordinal()); }
    public float getItemDropChance() { return (float) number("ItemDropChance", 1); }
    public void setItemDropChance(float to) { put("ItemDropChance", to); }
    public boolean isFixed() { return flag("Fixed"); }
    public void setFixed(boolean to) { flag("Fixed", to); }
    public boolean isVisible() { return !flag("Invisible"); }
    public void setVisible(boolean to) { flag("Invisible", !to); }
    public boolean isSmall() { return flag("Small"); }
    public void setSmall(boolean to) { flag("Small", to); }
    public boolean hasArms() { return flag("ShowArms"); }
    public void setArms(boolean to) { flag("ShowArms", to); }
    public boolean hasBasePlate() { return !flag("NoBasePlate"); }
    public void setBasePlate(boolean to) { flag("NoBasePlate", !to); }
    public boolean isMarker() { return flag("Marker"); }
    public void setMarker(boolean to) { flag("Marker", to); }
    private EulerAngle pose(String part) { return look("Pose." + part) instanceof List<?> n && n.size() == 3 ? new EulerAngle(Math.toRadians(Nbt.number(n.get(0), 0)), Math.toRadians(Nbt.number(n.get(1), 0)), Math.toRadians(Nbt.number(n.get(2), 0))) : EulerAngle.ZERO; }
    private void pose(String part, EulerAngle to) { put("Pose." + part, new ArrayList<Object>(List.of((float) Math.toDegrees(to.getX()), (float) Math.toDegrees(to.getY()), (float) Math.toDegrees(to.getZ())))); }
    public EulerAngle getHeadPose() { return pose("Head"); }
    public void setHeadPose(EulerAngle to) { pose("Head", to); }
    public EulerAngle getBodyPose() { return pose("Body"); }
    public void setBodyPose(EulerAngle to) { pose("Body", to); }
    public EulerAngle getLeftArmPose() { return pose("LeftArm"); }
    public void setLeftArmPose(EulerAngle to) { pose("LeftArm", to); }
    public EulerAngle getRightArmPose() { return pose("RightArm"); }
    public void setRightArmPose(EulerAngle to) { pose("RightArm", to); }
    public EulerAngle getLeftLegPose() { return pose("LeftLeg"); }
    public void setLeftLegPose(EulerAngle to) { pose("LeftLeg", to); }
    public EulerAngle getRightLegPose() { return pose("RightLeg"); }
    public void setRightLegPose(EulerAngle to) { pose("RightLeg", to); }
    public ItemStack getItem(org.bukkit.inventory.EquipmentSlot slot) { return getEquipment().getItem(slot); }
    public void setItem(org.bukkit.inventory.EquipmentSlot slot, ItemStack to) { getEquipment().setItem(slot, to); }
    public ItemStack getHelmet() { return getEquipment().getHelmet(); }
    public void setHelmet(ItemStack to) { getEquipment().setHelmet(to); }
    public ItemStack getChestplate() { return getEquipment().getChestplate(); }
    public void setChestplate(ItemStack to) { getEquipment().setChestplate(to); }
    public ItemStack getLeggings() { return getEquipment().getLeggings(); }
    public void setLeggings(ItemStack to) { getEquipment().setLeggings(to); }
    public ItemStack getBoots() { return getEquipment().getBoots(); }
    public void setBoots(ItemStack to) { getEquipment().setBoots(to); }
    public ItemStack getItemInHand() { return getEquipment().getItemInMainHand(); }
    public void setItemInHand(ItemStack to) { getEquipment().setItemInMainHand(to); }

    // ---- Displays ----

    public Component text() { Component t = Nbt.words(look("text")); return t == null ? Component.empty() : t; }
    public void text(Component to) { put("text", Nbt.of(to == null ? Component.empty() : to)); }
    public String getText() { return Meta.legacy(text()); }
    public void setText(String to) { text(to == null ? null : net.kyori.adventure.text.serializer.legacy.LegacyComponentSerializer.legacySection().deserialize(to)); }
    public int getLineWidth() { return whole("line_width", 200); }
    public void setLineWidth(int to) { put("line_width", to); }
    public Color getBackgroundColor() { return Color.fromARGB(whole("background", 0x40000000)); }
    public void setBackgroundColor(Color to) { if (to == null) Game.drop(who(), "background"); else put("background", to.asARGB()); }
    public byte getTextOpacity() { return (byte) whole("text_opacity", -1); }
    public void setTextOpacity(byte to) { put("text_opacity", to); }
    public boolean isShadowed() { return flag("shadow"); }
    public void setShadowed(boolean to) { flag("shadow", to); }
    public boolean isSeeThrough() { return flag("see_through"); }
    public void setSeeThrough(boolean to) { flag("see_through", to); }
    public boolean isDefaultBackground() { return flag("default_background"); }
    public void setDefaultBackground(boolean to) { flag("default_background", to); }
    private <E extends Enum<E>> E one(Class<E> of, String path, E otherwise) { Object v = look(path); try { return v == null ? otherwise : Enum.valueOf(of, String.valueOf(v).toUpperCase(java.util.Locale.ROOT)); } catch (IllegalArgumentException e) { return otherwise; } }
    private void one(String path, Enum<?> to) { put(path, to.name().toLowerCase(java.util.Locale.ROOT)); }
    public org.bukkit.entity.TextDisplay.TextAlignment getAlignment() { return one(org.bukkit.entity.TextDisplay.TextAlignment.class, "alignment", org.bukkit.entity.TextDisplay.TextAlignment.CENTER); }
    public void setAlignment(org.bukkit.entity.TextDisplay.TextAlignment to) { one("alignment", to); }
    public org.bukkit.entity.Display.Billboard getBillboard() { return one(org.bukkit.entity.Display.Billboard.class, "billboard", org.bukkit.entity.Display.Billboard.FIXED); }
    public void setBillboard(org.bukkit.entity.Display.Billboard to) { one("billboard", to); }
    private static final List<String> HELD = List.of("none", "thirdperson_lefthand", "thirdperson_righthand", "firstperson_lefthand", "firstperson_righthand", "head", "gui", "ground", "fixed");
    public org.bukkit.entity.ItemDisplay.ItemDisplayTransform getItemDisplayTransform() { return org.bukkit.entity.ItemDisplay.ItemDisplayTransform.values()[Math.max(0, HELD.indexOf(String.valueOf(look("item_display"))))]; }
    public void setItemDisplayTransform(org.bukkit.entity.ItemDisplay.ItemDisplayTransform to) { put("item_display", HELD.get(Math.min(HELD.size() - 1, to.ordinal()))); }
    public float getViewRange() { return (float) number("view_range", 1); }
    public void setViewRange(float to) { put("view_range", to); }
    public float getShadowRadius() { return (float) number("shadow_radius", 0); }
    public void setShadowRadius(float to) { put("shadow_radius", to); }
    public float getShadowStrength() { return (float) number("shadow_strength", 1); }
    public void setShadowStrength(float to) { put("shadow_strength", to); }
    public float getDisplayWidth() { return (float) number("width", 0); }
    public void setDisplayWidth(float to) { put("width", to); }
    public float getDisplayHeight() { return (float) number("height", 0); }
    public void setDisplayHeight(float to) { put("height", to); }
    public int getInterpolationDuration() { return whole("interpolation_duration", 0); }
    public void setInterpolationDuration(int to) { put("interpolation_duration", to); }
    public int getInterpolationDelay() { return whole("start_interpolation", 0); }
    public void setInterpolationDelay(int to) { put("start_interpolation", to); }
    public int getTeleportDuration() { return whole("teleport_duration", 0); }
    public void setTeleportDuration(int to) { put("teleport_duration", to); }
    public Color getGlowColorOverride() { int c = whole("glow_color_override", -1); return c == -1 ? null : Color.fromARGB(c); }
    public void setGlowColorOverride(Color to) { put("glow_color_override", to == null ? -1 : to.asARGB()); }
    public org.bukkit.entity.Display.Brightness getBrightness() { return look("brightness") instanceof Map<?, ?> m ? new org.bukkit.entity.Display.Brightness((int) Nbt.number(m.get("block"), 0), (int) Nbt.number(m.get("sky"), 0)) : null; }
    public void setBrightness(org.bukkit.entity.Display.Brightness to) { if (to == null) Game.drop(who(), "brightness"); else put("brightness", new LinkedHashMap<>(Map.of("block", to.getBlockLight(), "sky", to.getSkyLight()))); }
    private float[] floats(String path, float... otherwise) { if (!(look("transformation." + path) instanceof List<?> l) || l.size() != otherwise.length) return otherwise; for (int i = 0; i < otherwise.length; i++) otherwise[i] = (float) Nbt.number(l.get(i), otherwise[i]); return otherwise; }
    public org.bukkit.util.Transformation getTransformation() {
        float[] t = floats("translation", 0, 0, 0), l = floats("left_rotation", 0, 0, 0, 1), s = floats("scale", 1, 1, 1), r = floats("right_rotation", 0, 0, 0, 1);
        return new org.bukkit.util.Transformation(new org.joml.Vector3f(t[0], t[1], t[2]), new org.joml.Quaternionf(l[0], l[1], l[2], l[3]), new org.joml.Vector3f(s[0], s[1], s[2]), new org.joml.Quaternionf(r[0], r[1], r[2], r[3]));
    }
    public void setTransformation(org.bukkit.util.Transformation to) {
        Map<String, Object> m = new LinkedHashMap<>();
        m.put("translation", new ArrayList<Object>(List.of(to.getTranslation().x, to.getTranslation().y, to.getTranslation().z)));
        m.put("left_rotation", new ArrayList<Object>(List.of(to.getLeftRotation().x, to.getLeftRotation().y, to.getLeftRotation().z, to.getLeftRotation().w)));
        m.put("scale", new ArrayList<Object>(List.of(to.getScale().x, to.getScale().y, to.getScale().z)));
        m.put("right_rotation", new ArrayList<Object>(List.of(to.getRightRotation().x, to.getRightRotation().y, to.getRightRotation().z, to.getRightRotation().w)));
        put("transformation", m);
    }
    public float getInteractionWidth() { return (float) number("width", 1); }
    public void setInteractionWidth(float to) { put("width", to); }
    public float getInteractionHeight() { return (float) number("height", 1); }
    public void setInteractionHeight(float to) { put("height", to); }
    public boolean isResponsive() { return flag("response"); }
    public void setResponsive(boolean to) { flag("response", to); }

    // ---- Those that carry things ----

    public org.bukkit.inventory.Inventory getInventory() { return new Slots.Held(who(), 0, kind.equals("hopper_minecart") ? 5 : 27, kind.equals("hopper_minecart") ? org.bukkit.event.inventory.InventoryType.HOPPER : org.bukkit.event.inventory.InventoryType.CHEST, api instanceof org.bukkit.inventory.InventoryHolder h ? h : null, null).api; }

    @Override public boolean equals(Object other) { return other instanceof Creature c && c.id == id && id >= 0; }
    @Override public int hashCode() { return id; }
    @Override public String toString() { return "Creature{" + kind + " #" + id + "}"; }

    /** A fence post a lead is tied to, standing in for the entity it is tied to. */
    private static final class Tied {
        private final int x, y, z;
        Tied(int x, int y, int z) { this.x = x; this.y = y; this.z = z; }
        public Location getLocation() { return new Location(Host.world.api, x, y, z); }
        public org.bukkit.World getWorld() { return Host.world.api; }
        public double getX() { return x; }
        public double getY() { return y; }
        public double getZ() { return z; }
        public String toString() { return "Creature.Tied{" + x + "," + y + "," + z + "}"; }
    }

    /** What a fight has done to it of late. */
    private final class Tracker {
        final io.papermc.paper.world.damagesource.CombatTracker api = Stub.of(io.papermc.paper.world.damagesource.CombatTracker.class, this);
        public org.bukkit.entity.LivingEntity getEntity() { return self() instanceof org.bukkit.entity.LivingEntity one ? one : null; }
        public List<io.papermc.paper.world.damagesource.CombatEntry> getCombatEntries() { return List.of(); }
        public void setCombatEntries(List<io.papermc.paper.world.damagesource.CombatEntry> to) { }
        public io.papermc.paper.world.damagesource.CombatEntry computeMostSignificantFall() { return null; }
        public boolean isInCombat() { return getCombatDuration() > 0; }
        public boolean isTakingDamage() { return getNoDamageTicks() > 0; }
        public int getCombatDuration() { return Math.max(0, getNoDamageTicks()); }
        public void addCombatEntry(io.papermc.paper.world.damagesource.CombatEntry to) { }
        public Component getDeathMessage() { return name(); }
        public void resetCombatState() { setNoDamageTicks(0); }
        public io.papermc.paper.world.damagesource.FallLocationType calculateFallLocationType() { return io.papermc.paper.world.damagesource.FallLocationType.GENERIC; }
        public int getLastDamageTime() { return (int) Math.max(0, getWorld().getGameTime() - getCombatDuration()); }
    }

    /** A way to a place, as near as the world lets it get. */
    private static final class PathTo implements com.destroystokyo.paper.entity.Pathfinder.PathResult {
        private final Location to;
        PathTo(Location to) { this.to = to; }
        public List<Location> getPoints() { return List.of(to); }
        public int getNextPointIndex() { return 0; }
        public Location getNextPoint() { return to; }
        public Location getFinalPoint() { return to; }
        public boolean canReachFinalPoint() { return to != null; }
    }

    /** Where a mob is told to go. */
    private final class Paths {
        final com.destroystokyo.paper.entity.Pathfinder api = Stub.of(com.destroystokyo.paper.entity.Pathfinder.class, this);
        private boolean openDoors, passDoors, floatOver;
        public org.bukkit.entity.Mob getEntity() { return self() instanceof org.bukkit.entity.Mob one ? one : null; }
        public void stopPathfinding() { }
        public boolean hasPath() { return false; }
        public com.destroystokyo.paper.entity.Pathfinder.PathResult getCurrentPath() { return null; }
        public com.destroystokyo.paper.entity.Pathfinder.PathResult findPath(Location to, int max) { return to == null ? null : new PathTo(to); }
        public com.destroystokyo.paper.entity.Pathfinder.PathResult findPath(Entity to, int max) { return to == null ? null : findPath(to.getLocation(), max); }
        public boolean moveTo(com.destroystokyo.paper.entity.Pathfinder.PathResult path, double speed) {
            Location to = path == null ? null : path.getFinalPoint();
            return to != null && teleport(to);
        }
        public boolean canOpenDoors() { return openDoors; }
        public void setCanOpenDoors(boolean to) { openDoors = to; }
        public boolean canPassDoors() { return passDoors; }
        public void setCanPassDoors(boolean to) { passDoors = to; }
        public boolean canFloat() { return floatOver; }
        public void setCanFloat(boolean to) { floatOver = to; }
    }

    /** Something a player let go of, for the moment its dropping is told of. */
    public static final class Dropped {
        final org.bukkit.inventory.ItemStack stack;
        final TitanPlayer by;
        /** Its number and where it lies, for one that lies there already. */
        int id = -1;
        Location at;
        Dropped(org.bukkit.inventory.ItemStack stack, TitanPlayer by) { this.stack = stack; this.by = by; }
        public int getEntityId() { return id; }
        public UUID getUniqueId() { return new UUID(0x7469_7461_6e01_0000L, id); }
        public boolean isValid() { return true; }
        public boolean isDead() { return false; }
        public org.bukkit.inventory.ItemStack getItemStack() { return stack; }
        public EntityType getType() { return EntityType.ITEM; }
        public Location getLocation() { return at == null ? by.getLocation() : at.clone(); }
        public org.bukkit.World getWorld() { return by.world().api; }
        public UUID getThrower() { return at == null ? by.uuid : null; }
        public int getPickupDelay() { return 40; }
    }

    /** An advancement, by its name. */
    public static final class Done {
        final org.bukkit.NamespacedKey key;
        Done(String id) { this.key = org.bukkit.NamespacedKey.minecraft(id.replace("minecraft:", "")); }
        public org.bukkit.NamespacedKey getKey() { return key; }
        public net.kyori.adventure.key.Key key() { return key; }
        public java.util.Collection<String> getCriteria() { return List.of(); }
    }
}
