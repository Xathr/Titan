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
    public org.bukkit.Chunk getChunk() { return getLocation().getChunk(); }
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
    public int getMaximumAir() { return 300; }
    public Set<String> getScoreboardTags() { Set<String> out = new LinkedHashSet<>(); if (look("Tags") instanceof List<?> l) l.forEach(t -> out.add(String.valueOf(t))); return out; }
    public boolean addScoreboardTag(String tag) { return run("tag " + who() + " add " + tag).worked(); }
    public boolean removeScoreboardTag(String tag) { return run("tag " + who() + " remove " + tag).worked(); }
    public boolean isPersistent() { return true; }
    public void setPersistent(boolean to) { flag("PersistenceRequired", to); }
    public String getScoreboardEntryName() { return who(); }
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
    public void kill() { run("kill " + who()); }
    public void remove() { kill(); }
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

    static NamespacedKey named(Object value) { return value == null ? null : NamespacedKey.fromString(String.valueOf(value)); }
}
