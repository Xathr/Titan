package titan.bridge;

import java.util.ArrayList;
import java.util.List;
import java.util.UUID;
import net.kyori.adventure.text.Component;
import org.bukkit.Location;
import org.bukkit.entity.Entity;
import org.bukkit.entity.EntityType;
import org.bukkit.entity.Player;

/**
 * A creature of the world as a plugin holds one: what kind it is, its number, and where it
 * was when last looked for. Titan is asked afresh for where it is now; whether it still
 * lives is whether it is still among the creatures near there.
 */
public final class Creature {
    final int id;
    final String kind;
    double x, y, z;
    boolean removed;
    /** Who killed it, for the moment its death is told of. */
    Player killer;
    final Entity api;
    /** Who shot it, if it is an arrow or the like. */
    org.bukkit.projectiles.ProjectileSource shooter;
    /** The dimension it is in. */
    TitanWorld in = Host.world;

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

    /** The creatures within reach of a spot. */
    static List<Creature> near(double x, double y, double z, double reach) {
        List<Creature> out = new ArrayList<>();
        for (String line : Host.backend.entities(x, y, z, reach)) {
            String[] w = line.split(" ");
            out.add(new Creature(Integer.parseInt(w[0]), w[1], Double.parseDouble(w[2]), Double.parseDouble(w[3]), Double.parseDouble(w[4])));
        }
        return out;
    }

    /** Where it is now, if it is still about. */
    private boolean find() {
        if (removed || id < 0) {
            return false;
        }
        for (String line : Host.backend.entities(x, y, z, 64)) {
            String[] w = line.split(" ");
            if (Integer.parseInt(w[0]) == id) {
                x = Double.parseDouble(w[2]);
                y = Double.parseDouble(w[3]);
                z = Double.parseDouble(w[4]);
                return true;
            }
        }
        return false;
    }

    public int getEntityId() { return id; }
    public UUID getUniqueId() { return new UUID(0x7469_7461_6e00_0000L, id); }
    public EntityType getType() { return type(); }
    public String getName() { return kind.replace('_', ' '); }
    public Component name() { return Component.text(getName()); }
    public Component customName() { return null; }
    public String getCustomName() { return null; }
    public org.bukkit.World getWorld() { return in.api; }
    public Location getLocation() { find(); return new Location(in.api, x, y, z); }
    public Location getEyeLocation() { return getLocation().add(0, 1.5, 0); }
    public boolean isValid() { return find(); }
    public boolean isDead() { return !find(); }
    public boolean isEmpty() { return true; }
    public Player getKiller() { return killer; }
    public org.bukkit.Server getServer() { return Host.server; }

    public Entity getSource() { return null; }
    public org.bukkit.projectiles.ProjectileSource getShooter() { return shooter; }
    public UUID getOwnerUniqueId() { return shooter instanceof Entity one ? one.getUniqueId() : null; }

    /** What plugins pinned on creatures, by their number. */
    private static final java.util.Map<Integer, Kept> PINNED = new java.util.concurrent.ConcurrentHashMap<>();

    public void setMetadata(String key, org.bukkit.metadata.MetadataValue value) {
        if (id < 0) {
            return;
        }
        // (Those long gone are let go of, now and then.)
        if (PINNED.size() >= 512 && !PINNED.containsKey(id)) {
            PINNED.keySet().removeIf(other -> !"1".equals(Host.backend.ask("alive", String.valueOf(other), "")));
        }
        PINNED.computeIfAbsent(id, n -> new Kept()).set(key, value);
    }

    public List<org.bukkit.metadata.MetadataValue> getMetadata(String key) { Kept kept = PINNED.get(id); return kept == null ? List.of() : kept.get(key); }
    public boolean hasMetadata(String key) { Kept kept = PINNED.get(id); return kept != null && kept.has(key); }
    public void removeMetadata(String key, org.bukkit.plugin.Plugin plugin) { Kept kept = PINNED.get(id); if (kept != null) { kept.remove(key, plugin); } }

    public void remove() {
        if (!removed && id >= 0) {
            removed = true;
            Host.backend.removeEntity(id);
        }
    }

    public List<Entity> getNearbyEntities(double dx, double dy, double dz) {
        find();
        List<Entity> out = new ArrayList<>();
        for (Creature other : near(x, y, z, Math.max(dx, Math.max(dy, dz)))) {
            if (other.id != id) {
                out.add(other.api);
            }
        }
        return out;
    }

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
