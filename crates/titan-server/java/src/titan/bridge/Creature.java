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
    public int getFuseTicks() { return whole("fuse", 80); }
    public void setFuseTicks(int to) { put("fuse", (short) to); }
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
