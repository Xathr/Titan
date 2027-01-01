package titan.bridge;

import java.util.ArrayList;
import java.util.Collection;
import java.util.LinkedHashMap;
import java.util.LinkedHashSet;
import java.util.List;
import java.util.Map;
import java.util.Set;
import java.util.UUID;
import net.kyori.adventure.text.Component;
import org.bukkit.Location;
import org.bukkit.Material;
import org.bukkit.NamespacedKey;
import org.bukkit.attribute.Attribute;
import org.bukkit.attribute.AttributeInstance;
import org.bukkit.attribute.AttributeModifier;
import org.bukkit.entity.Entity;
import org.bukkit.entity.Player;
import org.bukkit.inventory.EntityEquipment;
import org.bukkit.inventory.EquipmentSlot;
import org.bukkit.inventory.ItemStack;
import org.bukkit.persistence.PersistentDataContainer;
import org.bukkit.potion.PotionEffect;
import org.bukkit.potion.PotionEffectType;
import org.bukkit.util.Vector;

/**
 * What players and everything else that lives or lies about have in common. It is all asked of the
 * server as it is wanted, in the game's own terms (what {@code /data} shows of it), and nothing is
 * kept here.
 */
public abstract class Being {
    /** An entity as the server tells of it in one line. */
    record Told(int id, String kind, int dim, double x, double y, double z, UUID uuid, float yaw, float pitch, double eye, double wide, double tall, int mount, int[] riders) {
        static Told read(String line) {
            if (line == null || line.isEmpty()) {
                return null;
            }
            String[] w = line.split(" ");
            String[] on = w.length > 13 && !w[13].isEmpty() ? w[13].split(",") : new String[0];
            int[] riders = new int[on.length];
            for (int i = 0; i < on.length; i++) riders[i] = Integer.parseInt(on[i]);
            return new Told(Integer.parseInt(w[0]), w[1], Integer.parseInt(w[2]), Double.parseDouble(w[3]), Double.parseDouble(w[4]), Double.parseDouble(w[5]), UUID.fromString(w[6]), Float.parseFloat(w[7]), Float.parseFloat(w[8]), Double.parseDouble(w[9]), Double.parseDouble(w[10]), Double.parseDouble(w[11]), Integer.parseInt(w[12]), riders);
        }

        Location at() { return new Location(Host.worlds[dim].api, x, y, z, yaw, pitch); }
    }

    /** What the server and its commands know it by. */
    abstract String who();
    abstract Entity self();

    Told told() { return Told.read(Game.ask("being", who(), "")); }

    /** The entity of a number or id: a player as the player they are. */
    static Entity of(String who) {
        Told t = Told.read(Game.ask("being", who, ""));
        return t == null ? null : of(t);
    }

    static Entity of(Told t) {
        TitanPlayer player = Host.players.get(t.uuid);
        return player != null ? player.api : new Creature(t).api;
    }

    static String who(Entity entity) { return Stub.behind(Subclass.behind(entity)) instanceof Being b ? b.who() : entity.getUniqueId().toString(); }

    // ---- Its data ----

    Object look(String path) { return Game.look(who(), path); }
    double number(String path, double otherwise) { return Nbt.number(look(path), otherwise); }
    boolean flag(String path) { return number(path, 0) != 0; }
    void put(String path, Object value) { Game.put(who(), path, value); }
    void flag(String path, boolean to) { put(path, (byte) (to ? 1 : 0)); }
    Game.Done run(String line) { return Game.run(0, line); }

    // ---- Where it is ----

    public Location getLocation() { Told t = told(); return t == null ? null : t.at(); }
    public Location getLocation(Location into) { Location now = getLocation(); if (into != null && now != null) into.set(now.getX(), now.getY(), now.getZ()).setRotation(now.getYaw(), now.getPitch()).setWorld(now.getWorld()); return into; }
    public double getX() { Location at = getLocation(); return at == null ? 0 : at.getX(); }
    public double getY() { Location at = getLocation(); return at == null ? 0 : at.getY(); }
    public double getZ() { Location at = getLocation(); return at == null ? 0 : at.getZ(); }
    public float getYaw() { Location at = getLocation(); return at == null ? 0 : at.getYaw(); }
    public float getPitch() { Location at = getLocation(); return at == null ? 0 : at.getPitch(); }
    public org.bukkit.Chunk getChunk() { Location at = getLocation(); return at == null ? null : at.getChunk(); }
    public double getHeight() { Told t = told(); return t == null ? 0 : t.tall; }
    public double getWidth() { Told t = told(); return t == null ? 0 : t.wide; }
    public double getEyeHeight() { Told t = told(); return t == null ? 0 : t.eye; }
    public double getEyeHeight(boolean ignorePose) { return getEyeHeight(); }
    public Location getEyeLocation() { Told t = told(); return t == null ? null : t.at().add(0, t.eye, 0); }
    public org.bukkit.util.BoundingBox getBoundingBox() { Told t = told(); return t == null ? new org.bukkit.util.BoundingBox() : org.bukkit.util.BoundingBox.of(new Vector(t.x, t.y + t.tall / 2, t.z), t.wide / 2, t.tall / 2, t.wide / 2); }
    public org.bukkit.block.BlockFace getFacing() { return new org.bukkit.block.BlockFace[] {org.bukkit.block.BlockFace.SOUTH, org.bukkit.block.BlockFace.WEST, org.bukkit.block.BlockFace.NORTH, org.bukkit.block.BlockFace.EAST}[Math.floorMod(Math.round(getYaw() / 90), 4)]; }
    public Vector getVelocity() { return look("Motion") instanceof List<?> m && m.size() == 3 ? new Vector(Nbt.number(m.get(0), 0), Nbt.number(m.get(1), 0), Nbt.number(m.get(2), 0)) : new Vector(); }
    public void setVelocity(Vector to) { put("Motion", new ArrayList<Object>(List.of(to.getX(), to.getY(), to.getZ()))); }
    public void setRotation(float yaw, float pitch) { run("rotate " + who() + " " + Game.n(yaw) + " " + Game.n(pitch)); }
    public void lookAt(double x, double y, double z, io.papermc.paper.entity.LookAnchor anchor) {
        Location from = anchor == io.papermc.paper.entity.LookAnchor.EYES ? getEyeLocation() : getLocation();
        if (from == null) return;
        double dx = x - from.getX(), dy = y - from.getY(), dz = z - from.getZ();
        double flat = Math.hypot(dx, dz);
        if (flat < 1.0e-6 && Math.abs(dy) < 1.0e-6) return;
        setRotation((float) Math.toDegrees(Math.atan2(-dx, dz)), (float) -Math.toDegrees(Math.atan2(dy, flat)));
    }
    public boolean isOnGround() { return flag("OnGround"); }

    private Material inside(double up) { Location at = getLocation(); return at == null ? Material.AIR : at.add(0, up, 0).getBlock().getType(); }
    public boolean isInWater() { Location at = getLocation(); if (at == null) return false; org.bukkit.block.Block b = at.getBlock(); return b.getType() == Material.WATER || b.getBlockData() instanceof org.bukkit.block.data.Waterlogged w && w.isWaterlogged(); }
    public boolean isUnderWater() { return inside(getEyeHeight()) == Material.WATER; }
    public boolean isInLava() { return inside(0) == Material.LAVA; }
    public boolean isInRain() { Location at = getLocation(); return at != null && at.getWorld().hasStorm() && at.getBlockY() > at.getWorld().getHighestBlockYAt(at); }
    public boolean isInPowderedSnow() { return inside(0) == Material.POWDER_SNOW; }

    public List<Entity> getNearbyEntities(double dx, double dy, double dz) {
        Location at = getLocation();
        List<Entity> out = at == null ? new ArrayList<>() : new ArrayList<>(at.getWorld().getNearbyEntities(at, dx, dy, dz));
        out.remove(self());
        return out;
    }

    public org.bukkit.World getWorld() { Told t = told(); return Host.worlds[t == null ? 0 : t.dim].api; }

    public boolean teleport(Location to) {
        return Game.run(Game.world(to.getWorld()).dim, "tp " + who() + " " + Game.at(to) + " " + Game.n(to.getYaw()) + " " + Game.n(Math.max(-90, Math.min(90, to.getPitch())))).worked();
    }
    public boolean teleport(Location to, org.bukkit.event.player.PlayerTeleportEvent.TeleportCause cause) { return teleport(to); }
    public boolean teleport(Location to, org.bukkit.event.player.PlayerTeleportEvent.TeleportCause cause, io.papermc.paper.entity.TeleportFlag... flags) { return teleport(to, cause); }
    public boolean teleport(Entity to) { return teleport(to.getLocation()); }
    public boolean teleport(Entity to, org.bukkit.event.player.PlayerTeleportEvent.TeleportCause cause) { return teleport(to.getLocation(), cause); }
    public java.util.concurrent.CompletableFuture<Boolean> teleportAsync(Location to, org.bukkit.event.player.PlayerTeleportEvent.TeleportCause cause, io.papermc.paper.entity.TeleportFlag... flags) { return java.util.concurrent.CompletableFuture.completedFuture(teleport(to, cause)); }

    // ---- Riding ----

    public List<Entity> getPassengers() { Told t = told(); List<Entity> out = new ArrayList<>(); if (t != null) for (int id : t.riders) { Entity one = of(String.valueOf(id)); if (one != null) out.add(one); } return out; }
    public Entity getPassenger() { List<Entity> all = getPassengers(); return all.isEmpty() ? null : all.get(0); }
    public boolean addPassenger(Entity one) { return run("ride " + who(one) + " mount " + who()).worked(); }
    public boolean setPassenger(Entity one) { eject(); return addPassenger(one); }
    public boolean removePassenger(Entity one) { return getPassengers().contains(one) && run("ride " + who(one) + " dismount").worked(); }
    public boolean isEmpty() { Told t = told(); return t == null || t.riders.length == 0; }
    public boolean eject() { boolean any = false; for (Entity one : getPassengers()) any |= run("ride " + who(one) + " dismount").worked(); return any; }
    public Entity getVehicle() { Told t = told(); return t == null || t.mount < 0 ? null : of(String.valueOf(t.mount)); }
    public boolean isInsideVehicle() { Told t = told(); return t != null && t.mount >= 0; }
    public boolean leaveVehicle() { return run("ride " + who() + " dismount").worked(); }

    // ---- How it is shown, and what is so of it ----

    public Component customName() { return Nbt.words(look("CustomName")); }
    public void customName(Component to) { if (to == null) Game.drop(who(), "CustomName"); else put("CustomName", Nbt.of(to)); }
    public String getCustomName() { Component name = customName(); return name == null ? null : Meta.legacy(name); }
    public void setCustomName(String to) { customName(to == null || to.isEmpty() ? null : net.kyori.adventure.text.serializer.legacy.LegacyComponentSerializer.legacySection().deserialize(to)); }
    public boolean isCustomNameVisible() { return flag("CustomNameVisible"); }
    public void setCustomNameVisible(boolean to) { flag("CustomNameVisible", to); }
    public boolean isGlowing() { return flag("Glowing"); }
    public void setGlowing(boolean to) { flag("Glowing", to); }
    public boolean isSilent() { return flag("Silent"); }
    public void setSilent(boolean to) { flag("Silent", to); }
    public boolean isInvulnerable() { return flag("Invulnerable"); }
    public boolean isMarkedInvulnerable() { return isInvulnerable(); }
    public void setInvulnerable(boolean to) { flag("Invulnerable", to); }
    public boolean hasGravity() { return !flag("NoGravity"); }
    public void setGravity(boolean to) { flag("NoGravity", !to); }
    public boolean isInvisible() { return flag("Invisible") || hasPotionEffect(PotionEffectType.INVISIBILITY); }
    public void setInvisible(boolean to) { flag("Invisible", to); }
    public int getFireTicks() { return (int) number("Fire", -1); }
    public int getMaxFireTicks() { return 1; }
    public void setFireTicks(int to) { put("Fire", (short) to); }
    public boolean isVisualFire() { return flag("HasVisualFire"); }
    public net.kyori.adventure.util.TriState getVisualFire() { return look("HasVisualFire") == null ? net.kyori.adventure.util.TriState.NOT_SET : net.kyori.adventure.util.TriState.byBoolean(flag("HasVisualFire")); }
    public void setVisualFire(boolean to) { flag("HasVisualFire", to); }
    public void setVisualFire(net.kyori.adventure.util.TriState to) { if (to == null || to == net.kyori.adventure.util.TriState.NOT_SET) Game.drop(who(), "HasVisualFire"); else flag("HasVisualFire", to.toBoolean()); }
    public int getFreezeTicks() { return (int) number("TicksFrozen", 0); }
    public int getMaxFreezeTicks() { return 140; }
    public void setFreezeTicks(int to) { put("TicksFrozen", to); }
    public boolean isFrozen() { return getFreezeTicks() >= getMaxFreezeTicks(); }
    public float getFallDistance() { return (float) number("fall_distance", 0); }
    public void setFallDistance(float to) { put("fall_distance", (double) to); }
    public int getPortalCooldown() { return (int) number("PortalCooldown", 0); }
    public void setPortalCooldown(int to) { put("PortalCooldown", to); }
    public int getTicksLived() { return (int) number("Age", 0); }
    public void setTicksLived(int to) { put("Age", to); }
    public int getRemainingAir() { return (int) number("Air", 300); }
    public void setRemainingAir(int to) { put("Air", (short) to); }
    public int getMaximumAir() { return (int) number("MaxAir", 300); }
    public Set<String> getScoreboardTags() { Set<String> out = new LinkedHashSet<>(); if (look("Tags") instanceof List<?> l) l.forEach(t -> out.add(String.valueOf(t))); return out; }
    public boolean addScoreboardTag(String tag) { return run("tag " + who() + " add " + tag).worked(); }
    public boolean removeScoreboardTag(String tag) { return run("tag " + who() + " remove " + tag).worked(); }
    public boolean isPersistent() { return true; }
    public void setPersistent(boolean to) { flag("PersistenceRequired", to); }
    public String getScoreboardEntryName() { return self() instanceof Player p ? p.getName() : who(); }
    public Component teamDisplayName() { Component name = customName(); return name == null ? Component.text(getScoreboardEntryName()) : name; }
    public String getAsString() { return Nbt.write(look("")); }
    public io.papermc.paper.threadedregions.scheduler.EntityScheduler getScheduler() { return Host.scheduler.modern.entity; }
    public org.bukkit.Server getServer() { return Host.server; }
    public boolean isInWorld() { return told() != null; }
    public boolean isTicking() { return isInWorld(); }
    public Set<Player> getTrackedBy() { Location at = getLocation(); Set<Player> out = new LinkedHashSet<>(); if (at != null) for (Player p : at.getWorld().getPlayers()) if (!p.equals(self()) && p.getLocation().distanceSquared(at) < 128 * 128) out.add(p); return out; }
    public boolean isTrackedBy(Player one) { return getTrackedBy().contains(one); }
    public Set<Player> getTrackedPlayers() { return getTrackedBy(); }
    public org.bukkit.Sound getSwimSound() { return org.bukkit.Sound.ENTITY_GENERIC_SWIM; }

    // (The last thing that hurt it, as a plugin last said.)
    private org.bukkit.event.entity.EntityDamageEvent hurt;
    public org.bukkit.event.entity.EntityDamageEvent getLastDamageCause() { return hurt; }
    public void setLastDamageCause(org.bukkit.event.entity.EntityDamageEvent to) { hurt = to; }

    // What plugins keep on it while it is here, which NBT cannot hold.
    private org.bukkit.event.entity.EntityRemoveEvent.Cause removal;
    private org.bukkit.event.entity.CreatureSpawnEvent.SpawnReason spawnedBy;
    private Location origin;
    private final Map<net.kyori.adventure.key.Key, java.util.function.Predicate<Entity>> allies = new LinkedHashMap<>();

    /** What plugins keep on it for good. */
    public PersistentDataContainer getPersistentDataContainer() {
        return new Pdc(Nbt.map(look("data.BukkitValues")), kept -> { if (kept.isEmpty()) Game.drop(who(), "data.BukkitValues"); else put("data.BukkitValues", kept); }).api;
    }

    // ---- Health ----

    public double getHealth() { return number("Health", 0); }
    public void setHealth(double to) {
        if (to < 0 || to > getMaxHealth()) {
            throw new IllegalArgumentException("Health value (" + to + ") must be between 0 and " + getMaxHealth());
        }
        if (to == 0) kill(); else put("Health", (float) to);
    }
    public void heal(double more) { heal(more, org.bukkit.event.entity.EntityRegainHealthEvent.RegainReason.CUSTOM); }
    public void heal(double more, org.bukkit.event.entity.EntityRegainHealthEvent.RegainReason why) { setHealth(Math.min(getMaxHealth(), getHealth() + more)); }
    public void kill() { removal = org.bukkit.event.entity.EntityRemoveEvent.Cause.DEATH; run("kill " + who()); }
    public void remove() { removal = org.bukkit.event.entity.EntityRemoveEvent.Cause.PLUGIN; run("kill " + who()); }
    public void damage(double much) { run("damage " + who() + " " + Game.n(Math.max(0, much))); }
    public void damage(double much, Entity by) { run("damage " + who() + " " + Game.n(Math.max(0, much)) + (by == null ? "" : " minecraft:" + (by instanceof Player ? "player_attack" : "mob_attack") + " by " + who(by))); }
    public void damage(double much, org.bukkit.damage.DamageSource source) {
        Entity by = source.getCausingEntity();
        run("damage " + who() + " " + Game.n(Math.max(0, much)) + " " + source.getDamageType().getKey() + (by == null ? "" : " by " + who(by)));
    }
    private double trait(Attribute which, double otherwise) { AttributeInstance found = getAttribute(which); return found == null ? otherwise : found.getValue(); }
    public double getMaxHealth() { return trait(Attribute.MAX_HEALTH, 20); }
    public void setMaxHealth(double to) { AttributeInstance one = getAttribute(Attribute.MAX_HEALTH); if (one != null) one.setBaseValue(to); }
    public void resetMaxHealth() { AttributeInstance one = getAttribute(Attribute.MAX_HEALTH); if (one != null) one.setBaseValue(one.getDefaultValue()); }
    public double getAbsorptionAmount() { return number("AbsorptionAmount", 0); }
    public void setAbsorptionAmount(double to) { put("AbsorptionAmount", (float) to); }
    public int getNoDamageTicks() { return (int) number("HurtTime", 0); }

    // ---- Attributes ----

    public AttributeInstance getAttribute(Attribute which) {
        Trait one = new Trait(which);
        return one.ask("base get") == null ? null : one.api;
    }

    /** One of its numbers (its most health, its speed), and what is added to it. */
    public final class Trait {
        final Attribute of;
        final AttributeInstance api = Stub.of(AttributeInstance.class, this);
        Trait(Attribute of) { this.of = of; }

        // (What the command says of it ends with the number in full.)
        private Double ask(String how) {
            String said = run("attribute " + who() + " " + of.getKey() + " " + how).said();
            int cut = said.lastIndexOf(" is ");
            try {
                return said.startsWith("!") || cut < 0 ? null : Double.valueOf(said.substring(cut + 4).trim());
            } catch (NumberFormatException e) {
                return null;
            }
        }

        public Attribute getAttribute() { return of; }
        public double getValue() { Double v = ask("get"); return v == null ? 0 : v; }
        public double getBaseValue() { Double v = ask("base get"); return v == null ? 0 : v; }
        public void setBaseValue(double to) { run("attribute " + who() + " " + of.getKey() + " base set " + Game.n(to)); }
        public double getDefaultValue() {
            // (What it is without its own: set back, read, and as it was again.)
            double now = getBaseValue();
            run("attribute " + who() + " " + of.getKey() + " base reset");
            double usual = getBaseValue();
            if (now != usual) setBaseValue(now);
            return usual;
        }
        public Collection<AttributeModifier> getModifiers() {
            List<AttributeModifier> out = new ArrayList<>();
            if (look("attributes") instanceof List<?> all) {
                for (Object one : all) {
                    if (of.getKey().toString().equals(Nbt.map(one).get("id")) && Nbt.map(one).get("modifiers") instanceof List<?> with) with.forEach(m -> out.add(Meta.modifier(m)));
                }
            }
            return out;
        }
        public AttributeModifier getModifier(net.kyori.adventure.key.Key key) { return getModifiers().stream().filter(m -> m.getKey().asString().equals(key.asString())).findFirst().orElse(null); }
        public AttributeModifier getModifier(UUID id) { return getModifiers().stream().filter(m -> m.getUniqueId().equals(id)).findFirst().orElse(null); }
        public void addModifier(AttributeModifier with) {
            Map<String, Object> m = Meta.modifier(with);
            if (!run("attribute " + who() + " " + of.getKey() + " modifier add " + m.get("id") + " " + Game.n(with.getAmount()) + " " + m.get("operation")).worked()) {
                throw new IllegalArgumentException("Modifier is already applied on this attribute!");
            }
        }
        public void addTransientModifier(AttributeModifier with) { addModifier(with); }
        public void removeModifier(net.kyori.adventure.key.Key key) { run("attribute " + who() + " " + of.getKey() + " modifier remove " + key.asString()); }
        public void removeModifier(AttributeModifier with) { removeModifier((net.kyori.adventure.key.Key) with.getKey()); }
        public void removeModifier(UUID id) { AttributeModifier one = getModifier(id); if (one != null) removeModifier(one); }
    }

    // ---- Effects ----

    public boolean addPotionEffect(PotionEffect e) {
        String seconds = e.isInfinite() ? "infinite" : String.valueOf(Math.max(1, (e.getDuration() + 19) / 20));
        return run("effect give " + who() + " " + e.getType().getKey() + " " + seconds + " " + Math.max(0, Math.min(255, e.getAmplifier())) + " " + !e.hasParticles()).worked();
    }
    public boolean addPotionEffect(PotionEffect e, boolean force) { return addPotionEffect(e); }
    public boolean addPotionEffects(Collection<PotionEffect> all) { boolean ok = true; for (PotionEffect e : all) ok &= addPotionEffect(e); return ok; }
    public void removePotionEffect(PotionEffectType type) { run("effect clear " + who() + " " + type.getKey()); }
    public boolean clearActivePotionEffects() { return run("effect clear " + who()).worked(); }
    public Collection<PotionEffect> getActivePotionEffects() { List<PotionEffect> out = new ArrayList<>(); if (look("active_effects") instanceof List<?> all) for (Object one : all) { PotionEffect e = Meta.effect(one); if (e != null) out.add(e); } return out; }
    public PotionEffect getPotionEffect(PotionEffectType type) { for (PotionEffect e : getActivePotionEffects()) if (e.getType().equals(type)) return e; return null; }
    public boolean hasPotionEffect(PotionEffectType type) { return getPotionEffect(type) != null; }

    // ---- What it looks at ----

    /** Steps along where it looks, a block at a time, until one is what is wanted. */
    private List<org.bukkit.block.Block> along(int far) {
        List<org.bukkit.block.Block> out = new ArrayList<>();
        Location eye = getEyeLocation();
        if (eye != null) {
            org.bukkit.util.BlockIterator walk = new org.bukkit.util.BlockIterator(eye.getWorld(), eye.toVector(), eye.getDirection(), 0, Math.max(1, Math.min(200, far)));
            while (walk.hasNext()) out.add(walk.next());
        }
        return out;
    }

    public List<org.bukkit.block.Block> getLineOfSight(Set<Material> through, int far) {
        List<org.bukkit.block.Block> out = new ArrayList<>();
        for (org.bukkit.block.Block b : along(far)) {
            out.add(b);
            if (through == null ? !b.getType().isAir() : !through.contains(b.getType())) break;
        }
        return out;
    }
    public org.bukkit.block.Block getTargetBlock(Set<Material> through, int far) { List<org.bukkit.block.Block> all = getLineOfSight(through, far); return all.isEmpty() ? null : all.get(all.size() - 1); }
    public List<org.bukkit.block.Block> getLastTwoTargetBlocks(Set<Material> through, int far) { List<org.bukkit.block.Block> all = getLineOfSight(through, far); return new ArrayList<>(all.subList(Math.max(0, all.size() - 2), all.size())); }
    public org.bukkit.util.RayTraceResult rayTraceBlocks(double far) { return rayTraceBlocks(far, org.bukkit.FluidCollisionMode.NEVER); }
    public org.bukkit.util.RayTraceResult rayTraceBlocks(double far, org.bukkit.FluidCollisionMode fluids) { Location eye = getEyeLocation(); return eye == null ? null : eye.getWorld().rayTraceBlocks(eye, eye.getDirection(), far, fluids); }
    public org.bukkit.block.Block getTargetBlockExact(int far) { return getTargetBlockExact(far, org.bukkit.FluidCollisionMode.NEVER); }
    public org.bukkit.block.Block getTargetBlockExact(int far, org.bukkit.FluidCollisionMode fluids) { org.bukkit.util.RayTraceResult hit = rayTraceBlocks(far, fluids); return hit == null ? null : hit.getHitBlock(); }
    public org.bukkit.block.BlockFace getTargetBlockFace(int far) { return getTargetBlockFace(far, org.bukkit.FluidCollisionMode.NEVER); }
    public org.bukkit.block.BlockFace getTargetBlockFace(int far, org.bukkit.FluidCollisionMode fluids) { org.bukkit.util.RayTraceResult hit = rayTraceBlocks(far, fluids); return hit == null ? null : hit.getHitBlockFace(); }
    public org.bukkit.util.RayTraceResult rayTraceEntities(int far) { return rayTraceEntities(far, false); }
    public org.bukkit.util.RayTraceResult rayTraceEntities(int far, boolean ignoreBlocks) {
        Location eye = getEyeLocation();
        if (eye == null) return null;
        org.bukkit.util.RayTraceResult hit = eye.getWorld().rayTraceEntities(eye, eye.getDirection(), far, 0, one -> !one.equals(self()));
        org.bukkit.util.RayTraceResult wall = hit == null || ignoreBlocks ? null : rayTraceBlocks(far);
        return wall != null && wall.getHitPosition().distanceSquared(eye.toVector()) < hit.getHitPosition().distanceSquared(eye.toVector()) ? null : hit;
    }
    public Entity getTargetEntity(int far) { return getTargetEntity(far, false); }
    public Entity getTargetEntity(int far, boolean ignoreBlocks) { org.bukkit.util.RayTraceResult hit = rayTraceEntities(far, ignoreBlocks); return hit == null ? null : hit.getHitEntity(); }
    public boolean hasLineOfSight(Entity other) { return hasLineOfSight(other instanceof org.bukkit.entity.LivingEntity l ? l.getEyeLocation() : other.getLocation()); }
    public boolean hasLineOfSight(Location to) {
        Location eye = getEyeLocation();
        if (eye == null || to.getWorld() != eye.getWorld()) return false;
        Vector way = to.toVector().subtract(eye.toVector());
        double far = way.length();
        return far < 0.01 || far <= 128 && eye.getWorld().rayTraceBlocks(eye, way, far) == null;
    }

    // ---- What it wears and holds ----

    private static final EquipmentSlot[] WORN = {EquipmentSlot.HAND, EquipmentSlot.OFF_HAND, EquipmentSlot.FEET, EquipmentSlot.LEGS, EquipmentSlot.CHEST, EquipmentSlot.HEAD, EquipmentSlot.BODY, EquipmentSlot.SADDLE};

    /** Its hands and armour. */
    public final class Gear {
        final EntityEquipment api = Stub.of(EntityEquipment.class, this);
        private final Slots.Held slots = new Slots.Held(who(), 300, 8, org.bukkit.event.inventory.InventoryType.PLAYER, null, null);
        private int of(EquipmentSlot slot) { return List.of(WORN).indexOf(slot); }
        private ItemStack some(int at) { ItemStack one = slots.getItem(at); return one == null ? Items.stack(Material.AIR, 0) : one; }
        public Entity getHolder() { return self(); }
        public ItemStack getItem(EquipmentSlot slot) { return some(of(slot)); }
        public void setItem(EquipmentSlot slot, ItemStack to) { slots.setItem(of(slot), to); }
        public void setItem(EquipmentSlot slot, ItemStack to, boolean silent) { setItem(slot, to); }
        public ItemStack getItemInMainHand() { return some(0); }
        public void setItemInMainHand(ItemStack to) { slots.setItem(0, to); }
        public void setItemInMainHand(ItemStack to, boolean silent) { slots.setItem(0, to); }
        public ItemStack getItemInHand() { return some(0); }
        public void setItemInHand(ItemStack to) { slots.setItem(0, to); }
        public ItemStack getItemInOffHand() { return some(1); }
        public void setItemInOffHand(ItemStack to) { slots.setItem(1, to); }
        public void setItemInOffHand(ItemStack to, boolean silent) { slots.setItem(1, to); }
        public ItemStack getBoots() { return slots.getItem(2); }
        public void setBoots(ItemStack to) { slots.setItem(2, to); }
        public void setBoots(ItemStack to, boolean silent) { slots.setItem(2, to); }
        public ItemStack getLeggings() { return slots.getItem(3); }
        public void setLeggings(ItemStack to) { slots.setItem(3, to); }
        public void setLeggings(ItemStack to, boolean silent) { slots.setItem(3, to); }
        public ItemStack getChestplate() { return slots.getItem(4); }
        public void setChestplate(ItemStack to) { slots.setItem(4, to); }
        public void setChestplate(ItemStack to, boolean silent) { slots.setItem(4, to); }
        public ItemStack getHelmet() { return slots.getItem(5); }
        public void setHelmet(ItemStack to) { slots.setItem(5, to); }
        public void setHelmet(ItemStack to, boolean silent) { slots.setItem(5, to); }
        public ItemStack[] getArmorContents() { return new ItemStack[] {some(2), some(3), some(4), some(5)}; }
        public void setArmorContents(ItemStack[] to) { for (int i = 0; i < 4; i++) slots.setItem(2 + i, to != null && i < to.length ? to[i] : null); }
        public void clear() { for (int i = 0; i < 8; i++) if (slots.read(i) != null) slots.setItem(i, null); }
        private String name(EquipmentSlot slot) { return new String[] {"mainhand", "offhand", "feet", "legs", "chest", "head", "body", "saddle"}[of(slot)]; }
        public float getDropChance(EquipmentSlot slot) { return (float) number("drop_chances." + name(slot), 0.085); }
        public void setDropChance(EquipmentSlot slot, float to) { put("drop_chances." + name(slot), to); }
        public float getItemInMainHandDropChance() { return getDropChance(EquipmentSlot.HAND); }
        public void setItemInMainHandDropChance(float to) { setDropChance(EquipmentSlot.HAND, to); }
        public float getItemInHandDropChance() { return getDropChance(EquipmentSlot.HAND); }
        public void setItemInHandDropChance(float to) { setDropChance(EquipmentSlot.HAND, to); }
        public float getItemInOffHandDropChance() { return getDropChance(EquipmentSlot.OFF_HAND); }
        public void setItemInOffHandDropChance(float to) { setDropChance(EquipmentSlot.OFF_HAND, to); }
        public float getHelmetDropChance() { return getDropChance(EquipmentSlot.HEAD); }
        public void setHelmetDropChance(float to) { setDropChance(EquipmentSlot.HEAD, to); }
        public float getChestplateDropChance() { return getDropChance(EquipmentSlot.CHEST); }
        public void setChestplateDropChance(float to) { setDropChance(EquipmentSlot.CHEST, to); }
        public float getLeggingsDropChance() { return getDropChance(EquipmentSlot.LEGS); }
        public void setLeggingsDropChance(float to) { setDropChance(EquipmentSlot.LEGS, to); }
        public float getBootsDropChance() { return getDropChance(EquipmentSlot.FEET); }
        public void setBootsDropChance(float to) { setDropChance(EquipmentSlot.FEET, to); }
    }

    public EntityEquipment getEquipment() { return new Gear().api; }

    // ---- The rest of what lives ----

    public void swingMainHand() { run("swing " + who() + " mainhand"); }
    public void swingOffHand() { run("swing " + who() + " offhand"); }
    public boolean isSleeping() { return look("sleeping_pos") != null; }
    public boolean isGliding() { return flag("FallFlying"); }
    public boolean isLeashed() { return look("leash") != null; }
    public <T extends org.bukkit.entity.Projectile> T launchProjectile(Class<? extends T> kind) { return launchProjectile(kind, null); }
    public <T extends org.bukkit.entity.Projectile> T launchProjectile(Class<? extends T> kind, Vector way) { return launchProjectile(kind, way, null); }
    public <T extends org.bukkit.entity.Projectile> T launchProjectile(Class<? extends T> kind, Vector way, java.util.function.Consumer<? super T> first) {
        Location eye = getEyeLocation();
        Vector go = way != null ? way : eye.getDirection().multiply(org.bukkit.entity.AbstractArrow.class.isAssignableFrom(kind) ? 3 : 1.5);
        Map<String, Object> with = new LinkedHashMap<>();
        with.put("Owner", Profile.ints(self().getUniqueId()));
        with.put("Motion", new ArrayList<Object>(List.of(go.getX(), go.getY(), go.getZ())));
        T made = Game.world(eye.getWorld()).make(eye.subtract(0, 0.1, 0), kind, with);
        if (first != null) first.accept(made);
        return made;
    }

    // ---- The rest of what the game asks of any entity ----

    public void setRotation(io.papermc.paper.math.Angle yaw, io.papermc.paper.math.Angle pitch) {
        if (yaw != null && pitch != null) setRotation(yaw.degrees(), pitch.degrees());
    }
    public void lookAt(io.papermc.paper.math.Position at, io.papermc.paper.entity.LookAnchor anchor) {
        if (at != null) lookAt(at.x(), at.y(), at.z(), anchor);
    }

    /** Its number in the world, its type, and whether it is still there. */
    public int getEntityId() { Told t = told(); return t == null ? 0 : t.id; }
    public UUID getUniqueId() { Told t = told(); return t == null ? null : t.uuid; }
    public org.bukkit.entity.EntityType getType() {
        Told t = told();
        if (t == null) return org.bukkit.entity.EntityType.UNKNOWN;
        org.bukkit.entity.EntityType found = org.bukkit.entity.EntityType.fromName(t.kind());
        if (found != null) return found;
        try {
            return org.bukkit.entity.EntityType.valueOf(t.kind().toUpperCase(java.util.Locale.ROOT));
        } catch (IllegalArgumentException e) {
            return org.bukkit.entity.EntityType.UNKNOWN;
        }
    }
    public boolean isDead() { return told() == null; }
    public boolean isValid() { return told() != null; }
    public org.bukkit.event.entity.EntityRemoveEvent.Cause getRemoveEventCause() {
        return removal != null ? removal : isDead() ? org.bukkit.event.entity.EntityRemoveEvent.Cause.DEATH : null;
    }
    public io.papermc.paper.entity.RemovalReason getRemovalReason() {
        org.bukkit.event.entity.EntityRemoveEvent.Cause why = getRemoveEventCause();
        return why == null ? null : why == org.bukkit.event.entity.EntityRemoveEvent.Cause.DEATH ? io.papermc.paper.entity.RemovalReason.KILLED : io.papermc.paper.entity.RemovalReason.DISCARDED;
    }

    /** What a player would get by picking it up, and what it holds as a weapon. */
    public ItemStack getPickItemStack() { Object item = look("Item"); return item == null ? null : Items.api(Items.read(item)); }
    public ItemStack getWeapon() { return getEquipment().getItemInMainHand(); }

    /** What is shown when something happens to it. */
    public void playEffect(org.bukkit.EntityEffect effect) {
        if (effect == null) return;
        Location at = getLocation();
        if (at == null) return;
        switch (effect) {
            case HIT, HURT, ENTITY_ATTACK, THORNS_HURT, HURT_DROWN, HURT_EXPLOSION, HURT_BERRY_BUSH -> broadcastHurtAnimation(getTrackedBy());
            case LOVE_HEARTS, WOLF_HEARTS, VILLAGER_HEART -> getWorld().spawnParticle(org.bukkit.Particle.HEART, at.clone().add(0, getEyeHeight(), 0), 3, 0.5, 0.5, 0.5);
            case DEATH, ENTITY_DEATH, ENTITY_POOF, SPAWN_DEATH_SMOKE, WOLF_SMOKE -> getWorld().spawnParticle(org.bukkit.Particle.SMOKE, at, 8, 0.4, 0.8, 0.4);
            case TAMING_SUCCEEDED, CAT_TAME_SUCCESS, TRUSTING_SUCCEEDED -> getWorld().spawnParticle(org.bukkit.Particle.HEART, at.clone().add(0, getEyeHeight(), 0), 5, 0.4, 0.4, 0.4);
            case TAMING_FAILED, CAT_TAME_FAIL, TRUSTING_FAILED -> getWorld().spawnParticle(org.bukkit.Particle.SMOKE, at.clone().add(0, getEyeHeight(), 0), 3, 0.3, 0.3, 0.3);
            default -> { }
        }
    }
    public org.bukkit.SoundCategory getSoundCategory() {
        org.bukkit.entity.EntityType kind = getType();
        if (kind == org.bukkit.entity.EntityType.PLAYER) return org.bukkit.SoundCategory.PLAYERS;
        Class<?> held = kind == null ? null : kind.getEntityClass();
        if (held != null && org.bukkit.entity.Monster.class.isAssignableFrom(held)) return org.bukkit.SoundCategory.HOSTILE;
        if (held != null && org.bukkit.entity.Ambient.class.isAssignableFrom(held)) return org.bukkit.SoundCategory.AMBIENT;
        return org.bukkit.SoundCategory.NEUTRAL;
    }
    public org.bukkit.Sound getSwimSplashSound() { return org.bukkit.Sound.ENTITY_GENERIC_SPLASH; }
    public org.bukkit.Sound getSwimHighSpeedSplashSound() { return org.bukkit.Sound.ENTITY_GENERIC_SPLASH; }

    /** Visibility, invulnerability and how it moves. */
    public void setVisibleByDefault(boolean to) { flag("HiddenByDefault", !to); }
    public boolean isVisibleByDefault() {
        if (flag("HiddenByDefault")) return false;
        UUID id = getUniqueId();
        for (TitanPlayer one : Host.players.values()) if (id != null && !one.canSee(self())) return false;
        return true;
    }
    public int getInvulnerableTime() { return (int) number("invulnerableTime", 0); }
    public void setInvulnerableTime(int to) { put("invulnerableTime", Math.max(0, to)); }
    public boolean isInvulnerableTo(org.bukkit.damage.DamageSource source) { return isInvulnerable() || getInvulnerableTime() > 0; }
    public void setNoPhysics(boolean to) { flag("NoPhysics", to); }
    public boolean hasNoPhysics() { return flag("NoPhysics"); }
    public boolean isFreezeTickingLocked() { return flag("FreezeTicksLocked"); }
    public void lockFreezeTicks(boolean to) { flag("FreezeTicksLocked", to); }
    public double getDefaultGravity() { return 0.08; }
    public double getGravity() { return hasGravity() ? getDefaultGravity() : 0; }
    public float getAirDrag() { return 0.02f; }
    public org.bukkit.block.PistonMoveReaction getPistonMoveReaction() {
        Object kept = look("PistonMoveReaction");
        if (kept instanceof Number n) return org.bukkit.block.PistonMoveReaction.getById(n.intValue());
        String name = Nbt.readString(kept, null);
        if (name != null) {
            try {
                return org.bukkit.block.PistonMoveReaction.valueOf(name);
            } catch (IllegalArgumentException ignored) {
                // (Not a reaction the game knows.)
            }
        }
        return org.bukkit.block.PistonMoveReaction.MOVE;
    }

    /** How it stands, crouches or lies. */
    public org.bukkit.entity.Pose getPose() {
        String kept = Nbt.readString(look("PoseState"), null);
        if (kept != null) {
            try {
                return org.bukkit.entity.Pose.valueOf(kept);
            } catch (IllegalArgumentException ignored) {
                // (Not a pose the game knows.)
            }
        }
        if (isSneaking()) return org.bukkit.entity.Pose.SNEAKING;
        if (isGliding()) return org.bukkit.entity.Pose.FALL_FLYING;
        if (isSleeping()) return org.bukkit.entity.Pose.SLEEPING;
        return flag("Swimming") ? org.bukkit.entity.Pose.SWIMMING : org.bukkit.entity.Pose.STANDING;
    }
    public boolean isSneaking() { return flag("Sneaking"); }
    public void setSneaking(boolean to) { flag("Sneaking", to); }
    public void setPose(org.bukkit.entity.Pose to, boolean force) {
        if (to == null || to == org.bukkit.entity.Pose.STANDING) Game.drop(who(), "PoseState");
        else put("PoseState", to.name());
        setSneaking(to == org.bukkit.entity.Pose.SNEAKING);
        flag("FallFlying", to == org.bukkit.entity.Pose.FALL_FLYING);
        flag("Swimming", to == org.bukkit.entity.Pose.SWIMMING);
    }
    public boolean hasFixedPose() { return flag("FixedPose") || self() instanceof org.bukkit.entity.ArmorStand stand && stand.isMarker(); }
    public org.bukkit.entity.SpawnCategory getSpawnCategory() { return org.bukkit.entity.SpawnCategory.MISC; }

    /** Copies and snapshots of it, made from its own data. */
    private Entity spawnNew(Location at) {
        org.bukkit.entity.EntityType kind = getType();
        if (at == null || kind == null || kind == org.bukkit.entity.EntityType.UNKNOWN || kind == org.bukkit.entity.EntityType.PLAYER) return null;
        Map<String, Object> with = Nbt.map(Nbt.copy(look("")));
        with.keySet().removeAll(List.of("UUID", "Pos", "id", "Rotation", "Motion"));
        try {
            return Game.world(at.getWorld()).make(at, kind.getKey().getKey(), with);
        } catch (IllegalArgumentException e) {
            return null;
        }
    }
    public Entity copy() { return copy(getLocation()); }
    public Entity copy(Location at) { return spawnNew(at); }
    public org.bukkit.entity.EntitySnapshot createSnapshot() { return Stub.of(org.bukkit.entity.EntitySnapshot.class, this); }
    public org.bukkit.entity.EntityType getEntityType() { return getType(); }
    public Entity createEntity(org.bukkit.World world) { return createEntity(world == null ? null : world.getSpawnLocation()); }
    public Entity createEntity(Location at) { return spawnNew(at); }
    public org.bukkit.entity.Entity.Spigot spigot() { return new org.bukkit.entity.Entity.Spigot(); }

    /** Where and why it came into the world. */
    public Location getOrigin() {
        if (origin != null) return origin.clone();
        Told t = told();
        if (t != null && look("Origin") instanceof List<?> o && o.size() >= 3) {
            return new Location(Host.worlds[t.dim()].api, Nbt.number(o.get(0), 0), Nbt.number(o.get(1), 0), Nbt.number(o.get(2), 0));
        }
        return getLocation();
    }
    public boolean fromMobSpawner() { return flag("fromMobSpawner"); }
    public org.bukkit.event.entity.CreatureSpawnEvent.SpawnReason getEntitySpawnReason() {
        if (spawnedBy != null) return spawnedBy;
        String kept = Nbt.readString(look("SpawnReason"), null);
        if (kept != null) {
            try {
                return org.bukkit.event.entity.CreatureSpawnEvent.SpawnReason.valueOf(kept);
            } catch (IllegalArgumentException ignored) {
                // (Not a reason the game knows.)
            }
        }
        return org.bukkit.event.entity.CreatureSpawnEvent.SpawnReason.DEFAULT;
    }
    public boolean spawnAt(Location at, org.bukkit.event.entity.CreatureSpawnEvent.SpawnReason why) {
        if (at == null) return false;
        spawnedBy = why;
        origin = at.clone();
        if (isInWorld()) return teleport(at);
        return spawnNew(at) != null;
    }

    /** Where its body would be, and whether that touches anything solid. */
    public boolean collidesAt(Location at) {
        Location now = getLocation();
        if (at == null || now == null) return false;
        return wouldCollideUsing(getBoundingBox().shift(at.getX() - now.getX(), at.getY() - now.getY(), at.getZ() - now.getZ()));
    }
    public boolean wouldCollideUsing(org.bukkit.util.BoundingBox box) {
        if (box == null) return false;
        org.bukkit.World world = getWorld();
        if (world == null) return false;
        int x0 = (int) Math.floor(box.getMinX()), x1 = (int) Math.floor(box.getMaxX());
        int y0 = (int) Math.floor(box.getMinY()), y1 = (int) Math.floor(box.getMaxY());
        int z0 = (int) Math.floor(box.getMinZ()), z1 = (int) Math.floor(box.getMaxZ());
        for (int x = x0; x <= x1; x++) for (int y = y0; y <= y1; y++) for (int z = z0; z <= z1; z++) {
            if (world.getBlockAt(x, y, z).getType().isCollidable()) return true;
        }
        return false;
    }

    /** Hurt animation and who it considers a friend. */
    public void broadcastHurtAnimation(java.util.Collection<Player> to) {
        Location at = getLocation();
        if (at == null) return;
        java.util.Collection<Player> seen = to == null ? getTrackedBy() : to;
        for (Player one : seen) {
            if (Stub.behind(one) instanceof TitanPlayer player) {
                player.playSound(at, org.bukkit.Sound.ENTITY_GENERIC_HURT, getSoundCategory(), 1, 1);
            }
        }
    }
    public boolean isAlliedTo(Entity other) {
        if (other == null) return false;
        if (self().equals(other) || getUniqueId() != null && getUniqueId().equals(other.getUniqueId())) return true;
        if (self() instanceof Player me && other instanceof Player you) {
            org.bukkit.scoreboard.Team team = Host.server.getScoreboardManager().getMainScoreboard().getEntryTeam(me.getName());
            if (team != null && team.hasEntry(you.getName())) return true;
        }
        for (java.util.function.Predicate<Entity> rule : allies.values()) if (rule.test(other)) return true;
        return false;
    }
    public Map<net.kyori.adventure.key.Key, java.util.function.Predicate<Entity>> getAdditionalAlliedRules() { return allies; }
    public void addAdditionalAlliedRule(net.kyori.adventure.key.Key key, java.util.function.Predicate<Entity> rule) { if (key != null && rule != null) allies.put(key, rule); }
    public void removeAdditionalAlliedRule(net.kyori.adventure.key.Key key) { allies.remove(key); }
    public void removeAdditionalAlliedRule(com.destroystokyo.paper.Namespaced key) {
        if (key != null) allies.keySet().removeIf(k -> k.namespace().equals(key.getNamespace()) && k.value().equals(key.getKey()));
    }

    // ---- Parity with Entity and LivingEntity ----

    private final Map<String, List<org.bukkit.metadata.MetadataValue>> metadata = new LinkedHashMap<>();
    private final Set<UUID> collidableExemptions = new LinkedHashSet<>();
    private final Map<org.bukkit.entity.memory.MemoryKey<?>, Object> memories = new LinkedHashMap<>();
    private ItemStack activeItem;
    private int activeItemRemaining;
    private int activeItemUsed;

    public void setMetadata(String metadataKey, org.bukkit.metadata.MetadataValue metadataValue) {
        if (metadataKey == null || metadataValue == null) return;
        metadata.computeIfAbsent(metadataKey, k -> new ArrayList<>()).add(metadataValue);
    }

    public List<org.bukkit.metadata.MetadataValue> getMetadata(String metadataKey) {
        return new ArrayList<>(metadata.getOrDefault(metadataKey, List.of()));
    }

    public boolean hasMetadata(String metadataKey) {
        List<org.bukkit.metadata.MetadataValue> kept = metadata.get(metadataKey);
        return kept != null && !kept.isEmpty();
    }

    public void removeMetadata(String metadataKey, org.bukkit.plugin.Plugin owningPlugin) {
        List<org.bukkit.metadata.MetadataValue> kept = metadata.get(metadataKey);
        if (kept == null) return;
        kept.removeIf(value -> owningPlugin != null && owningPlugin.equals(value.getOwningPlugin()));
        if (kept.isEmpty()) metadata.remove(metadataKey);
    }

    public void sendMessage(String message) { }
    public void sendMessage(String... messages) { if (messages != null) for (String one : messages) sendMessage(one); }
    public void sendMessage(UUID sender, String message) { sendMessage(message); }
    public void sendMessage(UUID sender, String... messages) { sendMessage(messages); }

    public <V> net.kyori.adventure.text.event.HoverEvent<V> asHoverEvent(java.util.function.UnaryOperator<V> op) { return null; }
    public net.kyori.adventure.sound.Sound.Source soundSource() { return net.kyori.adventure.sound.Sound.Source.NEUTRAL; }

    public org.bukkit.block.Block getTargetBlock(int maxDistance, com.destroystokyo.paper.block.TargetBlockInfo.FluidMode fluidMode) {
        return getTargetBlockExact(maxDistance, org.bukkit.FluidCollisionMode.NEVER);
    }
    public org.bukkit.block.BlockFace getTargetBlockFace(int maxDistance, com.destroystokyo.paper.block.TargetBlockInfo.FluidMode fluidMode) {
        return getTargetBlockFace(maxDistance, org.bukkit.FluidCollisionMode.NEVER);
    }
    public com.destroystokyo.paper.block.TargetBlockInfo getTargetBlockInfo(int maxDistance, com.destroystokyo.paper.block.TargetBlockInfo.FluidMode fluidMode) { return null; }
    public com.destroystokyo.paper.entity.TargetEntityInfo getTargetEntityInfo(int maxDistance, boolean ignoreBlocks) { return null; }

    public void setMaximumAir(int to) { put("MaxAir", to); }
    public ItemStack getItemInUse() { return hasActiveItem() ? activeItem : null; }
    public int getItemInUseTicks() { return activeItemUsed; }
    public void setItemInUseTicks(int to) { activeItemUsed = to; }
    public int getArrowCooldown() { return (int) number("ArrowCooldown", 0); }
    public void setArrowCooldown(int to) { put("ArrowCooldown", to); }
    public int getArrowsInBody() { return (int) number("ArrowsInBody", 0); }
    public void setArrowsInBody(int to, boolean update) { put("ArrowsInBody", to); }
    public int getBeeStingerCooldown() { return (int) number("BeeStingerCooldown", 0); }
    public void setBeeStingerCooldown(int to) { put("BeeStingerCooldown", to); }
    public int getBeeStingersInBody() { return (int) number("BeeStingersInBody", 0); }
    public void setBeeStingersInBody(int to) { put("BeeStingersInBody", to); }
    public void setMaximumNoDamageTicks(int to) { put("MaxNoDamageTicks", to); }
    public double getLastDamage() { return number("LastDamage", 0); }
    public void setLastDamage(double to) { put("LastDamage", to); }
    public void setNoDamageTicks(int to) { put("HurtTime", (short) to); }
    public int getNoActionTicks() { return (int) number("NoActionTicks", 0); }
    public void setNoActionTicks(int to) { put("NoActionTicks", to); }
    public void setKiller(Player to) { if (to == null) Game.drop(who(), "Killer"); else put("Killer", Profile.ints(to.getUniqueId())); }

    public void setCanPickupItems(boolean to) { flag("CanPickupItems", to); }
    public boolean setLeashHolder(Entity to) { if (to == null) Game.drop(who(), "leash"); return to == null; }
    public void setGliding(boolean to) { flag("FallFlying", to); }
    public void setSwimming(boolean to) { flag("Swimming", to); }
    public boolean isRiptiding() { return flag("Riptiding"); }
    public void setRiptiding(boolean to) { flag("Riptiding", to); }
    public boolean isClimbing() { return flag("Climbing"); }
    public void setAI(boolean to) { flag("NoAI", !to); }
    public boolean hasAI() { return !flag("NoAI"); }
    public void attack(Entity other) { swingMainHand(); if (other != null) run("damage " + Being.who(other) + " 1 minecraft:mob_attack by " + who()); }
    public void playHurtAnimation(float yaw) { broadcastHurtAnimation(getTrackedBy()); }
    public void setCollidable(boolean to) { flag("Collidable", to); }
    public Set<UUID> getCollidableExemptions() { return new LinkedHashSet<>(collidableExemptions); }

    @SuppressWarnings("unchecked")
    public <T> T getMemory(org.bukkit.entity.memory.MemoryKey<T> key) { return key == null ? null : (T) memories.get(key); }
    public <T> void setMemory(org.bukkit.entity.memory.MemoryKey<T> key, T value) {
        if (key == null) return;
        if (value == null) memories.remove(key); else memories.put(key, value);
    }

    public float getSoundVolume() { return 1.0f; }
    public float getSoundPitch() { return 1.0f; }
    public org.bukkit.Sound getHurtSound() { return org.bukkit.Sound.ENTITY_GENERIC_HURT; }
    public org.bukkit.Sound getHurtSound(org.bukkit.damage.DamageSource source) { return getHurtSound(); }
    public org.bukkit.Sound getDeathSound() { return org.bukkit.Sound.ENTITY_GENERIC_DEATH; }
    public org.bukkit.Sound getFallDamageSound(int height) { return height > 3 ? getFallDamageSoundBig() : getFallDamageSoundSmall(); }
    public org.bukkit.Sound getFallDamageSoundSmall() { return org.bukkit.Sound.ENTITY_GENERIC_SMALL_FALL; }
    public org.bukkit.Sound getFallDamageSoundBig() { return org.bukkit.Sound.ENTITY_GENERIC_BIG_FALL; }
    public org.bukkit.Sound getDrinkingSound(ItemStack item) { return org.bukkit.Sound.ENTITY_GENERIC_DRINK; }
    public org.bukkit.Sound getEatingSound(ItemStack item) { return org.bukkit.Sound.ENTITY_GENERIC_EAT; }
    public boolean canBreatheUnderwater() { return false; }
    public org.bukkit.entity.EntityCategory getCategory() { return null; }
    public float getSidewaysMovement() { return (float) number("sideways_speed", 0); }
    public float getUpwardsMovement() { return (float) number("upwards_speed", 0); }
    public float getForwardsMovement() { return (float) number("forward_speed", 0); }

    public void startUsingItem(EquipmentSlot slot) {
        activeItem = getEquipment().getItem(slot);
        activeItemRemaining = activeItem == null ? 0 : 72000;
        activeItemUsed = 0;
    }
    public void completeUsingActiveItem() { clearActiveItem(); }
    public ItemStack getActiveItem() { return activeItem; }
    public void clearActiveItem() { activeItem = null; activeItemRemaining = 0; activeItemUsed = 0; }
    public int getActiveItemRemainingTime() { return activeItemRemaining; }
    public void setActiveItemRemainingTime(int to) { activeItemRemaining = to; }
    public boolean hasActiveItem() { return activeItem != null; }
    public int getActiveItemUsedTime() { return activeItemUsed; }
    public boolean isJumping() { return flag("Jumping"); }
    public void setJumping(boolean to) { flag("Jumping", to); }
    public void playPickupItemAnimation(org.bukkit.entity.Item item, int amount) { }
    public float getHurtDirection() { return (float) number("HurtDirection", 0); }
    public void setHurtDirection(float to) { put("HurtDirection", to); }
    public void swingHand(EquipmentSlot slot, io.papermc.paper.datacomponent.item.SwingAnimation animation) {
        if (slot == EquipmentSlot.OFF_HAND) swingOffHand(); else swingMainHand();
    }
    public void knockback(double x, double y, double z) { setVelocity(getVelocity().add(new Vector(x, y, z))); }
    public void broadcastSlotBreak(EquipmentSlot slot) { broadcastSlotBreak(slot, getTrackedBy()); }
    public void broadcastSlotBreak(EquipmentSlot slot, java.util.Collection<Player> to) { }
    public ItemStack damageItemStack(ItemStack item, int amount) { return item; }
    public void damageItemStack(EquipmentSlot slot, int amount) { getEquipment().setItem(slot, damageItemStack(getEquipment().getItem(slot), amount)); }
    public float getBodyYaw() { return (float) number("BodyYaw", getYaw()); }
    public void setBodyYaw(float to) { put("BodyYaw", to); }
    public boolean canUseEquipmentSlot(EquipmentSlot slot) { return true; }
    public io.papermc.paper.world.damagesource.CombatTracker getCombatTracker() { return Stub.of(io.papermc.paper.world.damagesource.CombatTracker.class, this); }
    public void setWaypointStyle(net.kyori.adventure.key.Key style) { if (style == null) Game.drop(who(), "waypointStyle"); else put("waypointStyle", style.asString()); }
    public void setWaypointColor(org.bukkit.Color color) { if (color == null) Game.drop(who(), "waypointColor"); else put("waypointColor", color.asRGB()); }
    public net.kyori.adventure.key.Key getWaypointStyle() { return named(look("waypointStyle")); }
    public org.bukkit.Color getWaypointColor() { Object kept = look("waypointColor"); return kept instanceof Number n ? org.bukkit.Color.fromRGB(n.intValue()) : null; }

    static NamespacedKey named(Object value) { return value == null ? null : NamespacedKey.fromString(String.valueOf(value)); }
}
