package titan.bridge;

import java.util.ArrayList;
import java.util.List;
import java.util.UUID;
import org.bukkit.Location;
import org.bukkit.World;
import org.bukkit.entity.Player;

/** A world as plugins see it: one of the three dimensions, or an extra named world backed by one of them. */
public final class TitanWorld {
    /** 0 the overworld, 1 the nether, 2 the end: the dimension Titan's game uses for this world. */
    final int dim;
    private final String name;
    private final org.bukkit.NamespacedKey key;
    private final World.Environment environment;
    private final boolean extra;
    final World api = Stub.of(World.class, this);
    private final UUID id;

    TitanWorld(int dim) {
        this(dim, dim == 1 ? "world_nether" : dim == 2 ? "world_the_end" : "world",
            org.bukkit.NamespacedKey.minecraft(dim == 1 ? "the_nether" : dim == 2 ? "the_end" : "overworld"),
            dim == 1 ? World.Environment.NETHER : dim == 2 ? World.Environment.THE_END : World.Environment.NORMAL, false);
    }

    /** An extra plugin world with its own name, key and UUID, backed by Titan's dimension `dim`. */
    TitanWorld(int dim, String name, org.bukkit.NamespacedKey key, World.Environment environment) {
        this(dim, name, key, environment, true);
    }

    private TitanWorld(int dim, String name, org.bukkit.NamespacedKey key, World.Environment environment, boolean extra) {
        this.dim = dim;
        this.name = name;
        this.key = key;
        this.environment = environment;
        this.extra = extra;
        this.id = UUID.nameUUIDFromBytes(("titan:" + key.asString()).getBytes(java.nio.charset.StandardCharsets.UTF_8));
    }

    public String getName() { return name; }
    public UUID getUID() { return id; }
    public World.Environment getEnvironment() { return environment; }
    public int getMinHeight() { return environment == World.Environment.NORMAL ? -64 : 0; }
    public int getMaxHeight() { return environment == World.Environment.NORMAL ? 320 : 256; }
    public List<Player> getPlayers() {
        List<Player> here = new ArrayList<>();
        for (TitanPlayer one : Host.players.values()) {
            if (one.world() == this) {
                here.add(one.api);
            }
        }
        return here;
    }

    /** Everything about but its players. */
    private List<Creature> creatures() { return Creature.in(this, null, 0, 0, 0); }

    public List<org.bukkit.entity.Entity> getEntities() {
        List<org.bukkit.entity.Entity> out = new ArrayList<>(getPlayers());
        creatures().forEach(c -> out.add(c.api));
        return out;
    }

    public List<org.bukkit.entity.LivingEntity> getLivingEntities() {
        List<org.bukkit.entity.LivingEntity> out = new ArrayList<>(getPlayers());
        creatures().forEach(c -> { if (c.api instanceof org.bukkit.entity.LivingEntity l) out.add(l); });
        return out;
    }

    @SuppressWarnings("unchecked")
    public <T extends org.bukkit.entity.Entity> java.util.Collection<T> getEntitiesByClass(Class<T> kind) {
        List<T> out = new ArrayList<>();
        for (org.bukkit.entity.Entity one : getEntities()) {
            if (kind.isInstance(one)) {
                out.add((T) one);
            }
        }
        return out;
    }

    public java.util.Collection<org.bukkit.entity.Entity> getEntitiesByClasses(Class<?>... kinds) {
        List<org.bukkit.entity.Entity> out = new ArrayList<>();
        for (org.bukkit.entity.Entity one : getEntities()) {
            for (Class<?> kind : kinds) {
                if (kind.isInstance(one)) {
                    out.add(one);
                    break;
                }
            }
        }
        return out;
    }

    public java.util.Collection<org.bukkit.entity.Entity> getNearbyEntities(Location at, double dx, double dy, double dz) {
        List<org.bukkit.entity.Entity> out = new ArrayList<>();
        for (Creature c : Creature.in(this, at, dx, dy, dz)) {
            out.add(c.api);
        }
        for (Player one : getPlayers()) {
            Location p = one.getLocation();
            if (Math.abs(p.getX() - at.getX()) <= dx && Math.abs(p.getY() - at.getY()) <= dy && Math.abs(p.getZ() - at.getZ()) <= dz) {
                out.add(one);
            }
        }
        return out;
    }

    public int getEntityCount() { return getEntities().size(); }

    private static final org.bukkit.entity.EntityType[] KINDS = org.bukkit.entity.EntityType.values();

    /** Something made here, with what the game's data has of it (nothing, for one like any other). */
    @SuppressWarnings("unchecked")
    <T extends org.bukkit.entity.Entity> T make(Location at, String kind, java.util.Map<String, Object> with) {
        if (at.getYaw() != 0 || at.getPitch() != 0) {
            with.putIfAbsent("Rotation", new ArrayList<Object>(List.of(at.getYaw(), at.getPitch())));
        }
        String got = Game.ask("make", dim + " " + Game.at(at) + " " + kind, with.isEmpty() ? "" : Nbt.write(with));
        Being.Told told = Being.Told.read(got);
        if (told == null) {
            // (Lightning and the like: there and gone.)
            if (kind.equals("lightning_bolt")) {
                Game.run(dim, "summon lightning_bolt " + Game.at(at));
                Creature gone = new Creature(-1, kind, at.getX(), at.getY(), at.getZ());
                gone.in = this;
                return (T) gone.api;
            }
            throw new IllegalArgumentException("Titan cannot make a " + kind);
        }
        return (T) new Creature(told).api;
    }

    <T extends org.bukkit.entity.Entity> T make(Location at, Class<T> kind, java.util.Map<String, Object> with) {
        for (org.bukkit.entity.EntityType type : KINDS) {
            if (type.getEntityClass() == kind) {
                return make(at, type.getKey().getKey(), with);
            }
        }
        // (A kind of kinds: an arrow, for one, is any of three.)
        for (org.bukkit.entity.EntityType type : KINDS) {
            if (type.getEntityClass() != null && kind.isAssignableFrom(type.getEntityClass())) {
                return make(at, type.getKey().getKey(), with);
            }
        }
        throw new IllegalArgumentException("Titan cannot make a " + kind.getSimpleName());
    }

    private static java.util.Map<String, Object> none() { return new java.util.LinkedHashMap<>(); }
    public org.bukkit.entity.Entity spawnEntity(Location at, org.bukkit.entity.EntityType type) { return make(at, type.getKey().getKey(), none()); }
    public org.bukkit.entity.Entity spawnEntity(Location at, org.bukkit.entity.EntityType type, boolean randomize) { return spawnEntity(at, type); }
    public org.bukkit.entity.Entity spawnEntity(Location at, org.bukkit.entity.EntityType type, org.bukkit.event.entity.CreatureSpawnEvent.SpawnReason why) { return spawnEntity(at, type); }
    public <T extends org.bukkit.entity.Entity> T spawn(Location at, Class<T> kind) { return make(at, kind, none()); }
    public <T extends org.bukkit.entity.Entity> T spawn(Location at, Class<T> kind, java.util.function.Consumer<? super T> first) {
        T made = spawn(at, kind);
        if (first != null) {
            first.accept(made);
        }
        return made;
    }
    public <T extends org.bukkit.entity.Entity> T spawn(Location at, Class<T> kind, org.bukkit.event.entity.CreatureSpawnEvent.SpawnReason why) { return spawn(at, kind); }
    public <T extends org.bukkit.entity.Entity> T spawn(Location at, Class<T> kind, org.bukkit.event.entity.CreatureSpawnEvent.SpawnReason why, java.util.function.Consumer<? super T> first) { return spawn(at, kind, first); }
    public <T extends org.bukkit.entity.Entity> T spawn(Location at, Class<T> kind, java.util.function.Consumer<? super T> first, org.bukkit.event.entity.CreatureSpawnEvent.SpawnReason why) { return spawn(at, kind, first); }
    public <T extends org.bukkit.entity.LivingEntity> T spawn(Location at, Class<T> kind, org.bukkit.event.entity.CreatureSpawnEvent.SpawnReason why, boolean randomize, java.util.function.Consumer<? super T> first) { return spawn(at, kind, first); }

    public org.bukkit.entity.Item dropItem(Location at, org.bukkit.inventory.ItemStack stack, java.util.function.Consumer<? super org.bukkit.entity.Item> first) { return drop(at, stack, first, 0, 0.2, 0); }
    public org.bukkit.entity.Item dropItem(Location at, org.bukkit.inventory.ItemStack stack) { return dropItem(at, stack, null); }
    public org.bukkit.entity.Item dropItemNaturally(Location at, org.bukkit.inventory.ItemStack stack) { return dropItemNaturally(at, stack, null); }
    public org.bukkit.entity.Item dropItemNaturally(Location at, org.bukkit.inventory.ItemStack stack, java.util.function.Consumer<? super org.bukkit.entity.Item> first) {
        java.util.concurrent.ThreadLocalRandom dice = java.util.concurrent.ThreadLocalRandom.current();
        return drop(at.clone().add(dice.nextDouble(-0.25, 0.25), dice.nextDouble(-0.25, 0.25) - 0.125, dice.nextDouble(-0.25, 0.25)), stack, first, dice.nextDouble(-0.1, 0.1), 0.2, dice.nextDouble(-0.1, 0.1));
    }
    private org.bukkit.entity.Item drop(Location at, org.bukkit.inventory.ItemStack stack, java.util.function.Consumer<? super org.bukkit.entity.Item> first, double vx, double vy, double vz) {
        if (Slots.nothing(stack)) {
            throw new IllegalArgumentException("Cannot drop air");
        }
        java.util.Map<String, Object> with = none();
        with.put("Item", Nbt.read(Items.of(stack).text()));
        with.put("PickupDelay", (short) 10);
        with.put("Motion", new ArrayList<Object>(List.of(vx, vy, vz)));
        org.bukkit.entity.Item made = make(at, "item", with);
        if (first != null) {
            first.accept(made);
        }
        return made;
    }

    public org.bukkit.entity.FallingBlock spawnFallingBlock(Location at, org.bukkit.block.data.BlockData of) { java.util.Map<String, Object> with = none(); with.put("BlockState", Creature.state(of)); with.put("Time", 1); return make(at, "falling_block", with); }
    public org.bukkit.entity.FallingBlock spawnFallingBlock(Location at, org.bukkit.Material of, byte data) { return spawnFallingBlock(at, of.createBlockData()); }
    public org.bukkit.entity.Arrow spawnArrow(Location at, org.bukkit.util.Vector way, float speed, float spread) { return spawnArrow(at, way, speed, spread, org.bukkit.entity.Arrow.class); }
    public <T extends org.bukkit.entity.AbstractArrow> T spawnArrow(Location at, org.bukkit.util.Vector way, float speed, float spread, Class<T> kind) {
        java.util.Random dice = new java.util.Random();
        org.bukkit.util.Vector go = way.clone().normalize().add(new org.bukkit.util.Vector(dice.nextGaussian(), dice.nextGaussian(), dice.nextGaussian()).multiply(0.0075 * spread)).multiply(speed);
        java.util.Map<String, Object> with = none();
        with.put("Motion", new ArrayList<Object>(List.of(go.getX(), go.getY(), go.getZ())));
        return make(at, kind, with);
    }

    public org.bukkit.entity.LightningStrike strikeLightning(Location at) { return make(at, "lightning_bolt", none()); }
    /** (Only seen and heard.) */
    public org.bukkit.entity.LightningStrike strikeLightningEffect(Location at) { return make(at, "lightning_bolt", none()); }

    public boolean createExplosion(double x, double y, double z, float power, boolean fire, boolean breaks, org.bukkit.entity.Entity by) { return !Game.ask("explode", dim + " " + Game.n(x) + " " + Game.n(y) + " " + Game.n(z) + " " + Game.n(power), (fire ? "1" : "0") + (breaks ? "1" : "0")).isEmpty(); }
    public boolean createExplosion(double x, double y, double z, float power, boolean fire, boolean breaks) { return createExplosion(x, y, z, power, fire, breaks, null); }
    public boolean createExplosion(double x, double y, double z, float power, boolean fire) { return createExplosion(x, y, z, power, fire, true, null); }
    public boolean createExplosion(double x, double y, double z, float power) { return createExplosion(x, y, z, power, false, true, null); }
    public boolean createExplosion(Location at, float power, boolean fire, boolean breaks, org.bukkit.entity.Entity by) { return createExplosion(at.getX(), at.getY(), at.getZ(), power, fire, breaks, by); }
    public boolean createExplosion(Location at, float power, boolean fire, boolean breaks) { return createExplosion(at, power, fire, breaks, null); }
    public boolean createExplosion(Location at, float power, boolean fire) { return createExplosion(at, power, fire, true, null); }
    public boolean createExplosion(Location at, float power) { return createExplosion(at, power, false, true, null); }
    public boolean createExplosion(org.bukkit.entity.Entity by, Location at, float power, boolean fire, boolean breaks) { return createExplosion(at, power, fire, breaks, by); }
    public boolean createExplosion(org.bukkit.entity.Entity by, Location at, float power, boolean fire, boolean breaks, boolean leaveOut) { return createExplosion(at, power, fire, breaks, by); }
    public boolean createExplosion(org.bukkit.entity.Entity by, Location at, float power, boolean fire) { return createExplosion(at, power, fire, true, by); }
    public boolean createExplosion(org.bukkit.entity.Entity by, Location at, float power) { return createExplosion(at, power, false, true, by); }
    public boolean createExplosion(org.bukkit.entity.Entity by, float power, boolean fire, boolean breaks) { return createExplosion(by.getLocation(), power, fire, breaks, by); }
    public boolean createExplosion(org.bukkit.entity.Entity by, float power, boolean fire) { return createExplosion(by.getLocation(), power, fire, true, by); }
    public boolean createExplosion(org.bukkit.entity.Entity by, float power) { return createExplosion(by.getLocation(), power, false, true, by); }

    // ---- What a straight way meets ----

    private static final org.bukkit.block.BlockFace[] SIDES = {org.bukkit.block.BlockFace.DOWN, org.bukkit.block.BlockFace.UP, org.bukkit.block.BlockFace.NORTH, org.bukkit.block.BlockFace.SOUTH, org.bukkit.block.BlockFace.WEST, org.bukkit.block.BlockFace.EAST};

    private org.bukkit.util.RayTraceResult blocks(double x, double y, double z, org.bukkit.util.Vector way, double far, boolean fluids, boolean solidOnly) {
        String got = Game.ask("ray", dim + " " + Game.n(x) + " " + Game.n(y) + " " + Game.n(z) + " " + way.getX() + " " + way.getY() + " " + way.getZ() + " " + Game.n(far), (fluids ? "1" : "0") + (solidOnly ? "1" : "0"));
        String[] w = got.split(" ");
        return w.length != 7 ? null : new org.bukkit.util.RayTraceResult(new org.bukkit.util.Vector(Double.parseDouble(w[4]), Double.parseDouble(w[5]), Double.parseDouble(w[6])), getBlockAt(Integer.parseInt(w[0]), Integer.parseInt(w[1]), Integer.parseInt(w[2])), SIDES[Integer.parseInt(w[3])]);
    }
    public org.bukkit.util.RayTraceResult rayTraceBlocks(Location from, org.bukkit.util.Vector way, double far) { return rayTraceBlocks(from, way, far, org.bukkit.FluidCollisionMode.NEVER, false); }
    public org.bukkit.util.RayTraceResult rayTraceBlocks(Location from, org.bukkit.util.Vector way, double far, org.bukkit.FluidCollisionMode fluids) { return rayTraceBlocks(from, way, far, fluids, false); }
    public org.bukkit.util.RayTraceResult rayTraceBlocks(Location from, org.bukkit.util.Vector way, double far, org.bukkit.FluidCollisionMode fluids, boolean solidOnly) { return blocks(from.getX(), from.getY(), from.getZ(), way, far, fluids != org.bukkit.FluidCollisionMode.NEVER, solidOnly); }
    public org.bukkit.util.RayTraceResult rayTraceBlocks(io.papermc.paper.math.Position from, org.bukkit.util.Vector way, double far, org.bukkit.FluidCollisionMode fluids, boolean solidOnly, java.util.function.Predicate<? super org.bukkit.block.Block> may) { org.bukkit.util.RayTraceResult hit = blocks(from.x(), from.y(), from.z(), way, far, fluids != org.bukkit.FluidCollisionMode.NEVER, solidOnly); return hit == null || may == null || may.test(hit.getHitBlock()) ? hit : null; }

    public org.bukkit.util.RayTraceResult rayTraceEntities(Location from, org.bukkit.util.Vector way, double far) { return rayTraceEntities(from, way, far, 0, null); }
    public org.bukkit.util.RayTraceResult rayTraceEntities(Location from, org.bukkit.util.Vector way, double far, double wider) { return rayTraceEntities(from, way, far, wider, null); }
    public org.bukkit.util.RayTraceResult rayTraceEntities(Location from, org.bukkit.util.Vector way, double far, java.util.function.Predicate<? super org.bukkit.entity.Entity> may) { return rayTraceEntities(from, way, far, 0, may); }
    public org.bukkit.util.RayTraceResult rayTraceEntities(Location from, org.bukkit.util.Vector way, double far, double wider, java.util.function.Predicate<? super org.bukkit.entity.Entity> may) {
        org.bukkit.util.Vector start = from.toVector(), step = way.clone().normalize();
        org.bukkit.util.BoundingBox all = org.bukkit.util.BoundingBox.of(start, start).expandDirectional(step.clone().multiply(far)).expand(wider + 1);
        org.bukkit.util.RayTraceResult best = null;
        double near = Double.MAX_VALUE;
        for (org.bukkit.entity.Entity one : getNearbyEntities(all, may)) {
            org.bukkit.util.RayTraceResult hit = one.getBoundingBox().expand(wider).rayTrace(start, step, far);
            if (hit != null && hit.getHitPosition().distanceSquared(start) < near) {
                near = hit.getHitPosition().distanceSquared(start);
                best = new org.bukkit.util.RayTraceResult(hit.getHitPosition(), one, hit.getHitBlockFace());
            }
        }
        return best;
    }
    public org.bukkit.util.RayTraceResult rayTrace(Location from, org.bukkit.util.Vector way, double far, org.bukkit.FluidCollisionMode fluids, boolean solidOnly, double wider, java.util.function.Predicate<? super org.bukkit.entity.Entity> may) {
        org.bukkit.util.RayTraceResult wall = rayTraceBlocks(from, way, far, fluids, solidOnly);
        org.bukkit.util.RayTraceResult one = rayTraceEntities(from, way, wall == null ? far : wall.getHitPosition().distance(from.toVector()), wider, may);
        return one != null ? one : wall;
    }

    public java.util.Collection<org.bukkit.entity.Entity> getNearbyEntities(Location at, double dx, double dy, double dz, java.util.function.Predicate<? super org.bukkit.entity.Entity> may) { java.util.Collection<org.bukkit.entity.Entity> out = getNearbyEntities(at, dx, dy, dz); if (may != null) out.removeIf(one -> !may.test(one)); return out; }
    public java.util.Collection<org.bukkit.entity.Entity> getNearbyEntities(org.bukkit.util.BoundingBox box) { return getNearbyEntities(box, null); }
    public java.util.Collection<org.bukkit.entity.Entity> getNearbyEntities(org.bukkit.util.BoundingBox box, java.util.function.Predicate<? super org.bukkit.entity.Entity> may) { return getNearbyEntities(new Location(api, box.getCenterX(), box.getCenterY(), box.getCenterZ()), box.getWidthX() / 2, box.getHeight() / 2, box.getWidthZ() / 2, may); }
    public org.bukkit.entity.Entity getEntity(UUID id) { org.bukkit.entity.Entity one = Being.of(id.toString()); return one != null && one.getWorld() == api ? one : null; }

    /** What a plugin made the nether's or the end's spawn, till the server stops: the game keeps one for the overworld only. */
    private Location spawn;

    /** Where players new to the world appear (the overworld's, where a plugin has not said otherwise for the other two). */
    public Location getSpawnLocation() {
        if (spawn != null) {
            return spawn.clone();
        }
        String[] at = ask("spawn", "").split(" ");
        try {
            return at.length == 3 ? new Location(api, Double.parseDouble(at[0]), Double.parseDouble(at[1]), Double.parseDouble(at[2])) : new Location(api, 0, 64, 0);
        } catch (NumberFormatException e) {
            return new Location(api, 0, 64, 0);
        }
    }
    public org.bukkit.block.Block getBlockAt(int x, int y, int z) { return new TitanBlock(this, x, y, z).api; }
    public org.bukkit.block.Block getBlockAt(Location at) { return getBlockAt(at.getBlockX(), at.getBlockY(), at.getBlockZ()); }
    public org.bukkit.Material getType(int x, int y, int z) { return new TitanBlock(this, x, y, z).getType(); }
    public org.bukkit.Material getType(Location at) { return getType(at.getBlockX(), at.getBlockY(), at.getBlockZ()); }
    public void setType(int x, int y, int z, org.bukkit.Material to) { Host.backend.setBlock(dim, x, y, z, to.getKey().toString()); }
    public void setType(Location at, org.bukkit.Material to) { setType(at.getBlockX(), at.getBlockY(), at.getBlockZ(), to); }
    public org.bukkit.block.data.BlockData getBlockData(int x, int y, int z) { return new TitanBlock(this, x, y, z).getBlockData(); }
    public org.bukkit.block.data.BlockData getBlockData(Location at) { return getBlockData(at.getBlockX(), at.getBlockY(), at.getBlockZ()); }
    public void setBlockData(int x, int y, int z, org.bukkit.block.data.BlockData to) { Host.backend.setBlock(dim, x, y, z, to.getAsString()); }
    public void setBlockData(Location at, org.bukkit.block.data.BlockData to) { setBlockData(at.getBlockX(), at.getBlockY(), at.getBlockZ(), to); }
    /** The edge of the world, which is one and the same for all three dimensions: asked and set as {@code /worldborder} does. */
    public final class Border {
        private double[] now() { double[] out = {0, 0, 59999968, 59999968, 0, 0.2, 5, 5, 300}; String[] w = Game.ask("border", "", "").split(" "); for (int i = 0; w.length == 9 && i < 9; i++) out[i] = Double.parseDouble(w[i]); return out; }
        private void set(String how) { Game.run("worldborder " + how); }
        public Location getCenter() { double[] b = now(); return new Location(api, b[0], 0, b[1]); }
        public void setCenter(double x, double z) { set("center " + Game.n(x) + " " + Game.n(z)); }
        public void setCenter(Location at) { setCenter(at.getX(), at.getZ()); }
        public double getSize() { return now()[2]; }
        public void setSize(double to) { set("set " + Game.n(to)); }
        public void setSize(double to, long seconds) { set("set " + Game.n(to) + " " + seconds); }
        public void setSize(double to, java.util.concurrent.TimeUnit unit, long time) { setSize(to, unit.toSeconds(time)); }
        public void changeSize(double to, long ticks) { set("set " + Game.n(to) + " " + ticks + "t"); }
        public void reset() { setCenter(0, 0); setSize(getMaxSize()); setDamageAmount(0.2); setDamageBuffer(5); setWarningDistance(5); setWarningTime(15); }
        public double getMaxSize() { return 59999968; }
        public double getMaxCenterCoordinate() { return 29999984; }
        public boolean isInside(Location at) { double[] b = now(); return at.getX() >= b[0] - b[2] / 2 && at.getX() < b[0] + b[2] / 2 && at.getZ() >= b[1] - b[2] / 2 && at.getZ() < b[1] + b[2] / 2; }
        public double getDamageAmount() { return now()[5]; }
        public void setDamageAmount(double to) { set("damage amount " + Game.n(to)); }
        public double getDamageBuffer() { return now()[6]; }
        public void setDamageBuffer(double to) { set("damage buffer " + Game.n(to)); }
        public int getWarningDistance() { return (int) now()[7]; }
        public void setWarningDistance(int to) { set("warning distance " + to); }
        public int getWarningTime() { return (int) now()[8] / 20; }
        public void setWarningTime(int to) { set("warning time " + to); }
        public void setWarningTimeTicks(int to) { setWarningTime(to / 20); }
        public int getWarningTimeTicks() { return (int) now()[8]; }
        public World getWorld() { return api; }
    }

    public org.bukkit.NamespacedKey getKey() { return key; }
    public net.kyori.adventure.key.Key key() { return key; }

    private final org.bukkit.WorldBorder border = Stub.of(org.bukkit.WorldBorder.class, new Border());
    public org.bukkit.WorldBorder getWorldBorder() { return border; }

    static String source(Object category) { String s = String.valueOf(category).toLowerCase(java.util.Locale.ROOT); return switch (s) { case "records" -> "record"; case "blocks" -> "block"; case "players" -> "player"; default -> s; }; }
    /** A sound for whoever is near enough to hear it. */
    private void heard(double x, double y, double z, String sound, Object category, float volume, float pitch) {
        double far = 16 * Math.max(1, volume);
        for (TitanPlayer one : Host.players.values()) {
            Location at = one.getLocation();
            if (at != null && at.getWorld() == api && Math.pow(at.getX() - x, 2) + Math.pow(at.getY() - y, 2) + Math.pow(at.getZ() - z, 2) < far * far) {
                Game.run(dim, "playsound " + sound + " " + source(category) + " " + one.name + " " + Game.n(x) + " " + Game.n(y) + " " + Game.n(z) + " " + Game.n(Math.max(0, volume)) + " " + Game.n(Math.max(0, Math.min(2, pitch))));
            }
        }
    }
    public void playSound(Location at, String sound, org.bukkit.SoundCategory category, float volume, float pitch) { if (at != null) heard(at.getX(), at.getY(), at.getZ(), sound, category, volume, pitch); }
    public void playSound(Location at, org.bukkit.Sound sound, org.bukkit.SoundCategory category, float volume, float pitch) { playSound(at, sound.getKey().toString(), category, volume, pitch); }
    public void playSound(Location at, org.bukkit.Sound sound, float volume, float pitch) { playSound(at, sound, org.bukkit.SoundCategory.BLOCKS, volume, pitch); }
    public void playSound(Location at, String sound, float volume, float pitch) { playSound(at, sound, org.bukkit.SoundCategory.BLOCKS, volume, pitch); }
    public void playSound(Location at, org.bukkit.Sound sound, org.bukkit.SoundCategory category, float volume, float pitch, long seed) { playSound(at, sound, category, volume, pitch); }
    public void playSound(Location at, String sound, org.bukkit.SoundCategory category, float volume, float pitch, long seed) { playSound(at, sound, category, volume, pitch); }
    public void playSound(org.bukkit.entity.Entity by, org.bukkit.Sound sound, float volume, float pitch) { playSound(by.getLocation(), sound, volume, pitch); }
    public void playSound(org.bukkit.entity.Entity by, String sound, float volume, float pitch) { playSound(by.getLocation(), sound, volume, pitch); }
    public void playSound(org.bukkit.entity.Entity by, org.bukkit.Sound sound, org.bukkit.SoundCategory category, float volume, float pitch) { playSound(by.getLocation(), sound, category, volume, pitch); }
    public void playSound(org.bukkit.entity.Entity by, String sound, org.bukkit.SoundCategory category, float volume, float pitch) { playSound(by.getLocation(), sound, category, volume, pitch); }
    public void playSound(org.bukkit.entity.Entity by, org.bukkit.Sound sound, org.bukkit.SoundCategory category, float volume, float pitch, long seed) { playSound(by, sound, category, volume, pitch); }
    public void playSound(org.bukkit.entity.Entity by, String sound, org.bukkit.SoundCategory category, float volume, float pitch, long seed) { playSound(by, sound, category, volume, pitch); }
    public void playSound(net.kyori.adventure.sound.Sound sound, double x, double y, double z) { heard(x, y, z, sound.name().asString(), sound.source(), sound.volume(), sound.pitch()); }
    public void playNote(Location at, org.bukkit.Instrument instrument, org.bukkit.Note note) { if (instrument.getSound() != null) playSound(at, instrument.getSound(), org.bukkit.SoundCategory.RECORDS, 3, note.getPitch()); }

    // How long the weather lasts, in ticks.
    private int left(int which) { String[] n = Game.ask("skies", "", "").split(" "); return dim == 0 && environment == World.Environment.NORMAL && n.length == 3 ? Integer.parseInt(n[which]) : 0; }
    private void left(int which, int ticks) { if (dim == 0 && environment == World.Environment.NORMAL) Game.ask("skies", "", which + " " + Math.max(0, ticks)); }
    public int getClearWeatherDuration() { return left(0); }
    public void setClearWeatherDuration(int ticks) { left(0, ticks); }
    public int getWeatherDuration() { return left(1); }
    public void setWeatherDuration(int ticks) { left(1, ticks); }
    public int getThunderDuration() { return left(2); }
    public void setThunderDuration(int ticks) { left(2, ticks); }

    // What it is like.
    public boolean isNatural() { return environment == World.Environment.NORMAL; }
    public boolean hasSkyLight() { return environment == World.Environment.NORMAL; }
    public boolean hasSkylight() { return environment == World.Environment.NORMAL; }
    public boolean hasCeiling() { return environment == World.Environment.NETHER; }
    public boolean isUltraWarm() { return environment == World.Environment.NETHER; }
    public boolean isPiglinSafe() { return environment == World.Environment.NETHER; }
    public boolean isBedWorks() { return environment == World.Environment.NORMAL; }
    public boolean isRespawnAnchorWorks() { return environment == World.Environment.NETHER; }
    public boolean hasRaids() { return environment != World.Environment.NETHER; }
    public boolean isFixedTime() { return environment != World.Environment.NORMAL; }
    public boolean isDayTime() { return environment == World.Environment.NORMAL && (getTime() < 12542 || getTime() > 23459); }
    public boolean isHardcore() { return HARDCORE[dim] || Host.server.isHardcore(); }
    public boolean hasBonusChest() { return false; }
    public boolean isAutoSave() { return true; }
    public void setAutoSave(boolean to) { }
    public int getPlayerCount() { return getPlayers().size(); }
    public long getGameTime() { return Game.run(dim, "time query gametime").value(); }
    public io.papermc.paper.world.MoonPhase getMoonPhase() { return io.papermc.paper.world.MoonPhase.getPhase(getFullTime()); }
    public boolean getAllowMonsters() { return getDifficulty() != org.bukkit.Difficulty.PEACEFUL && !"false".equals(getGameRuleValue("spawn_monsters")); }
    public boolean getAllowAnimals() { return !"false".equals(getGameRuleValue("spawn_mobs")); }
    public void setFullTime(long to) { setTime(to); }
    public org.bukkit.persistence.PersistentDataContainer getPersistentDataContainer() { return Pdc.stored(extra ? "world_" + key.asString() : "world_" + dim); }
    private static final Kept[] PINNED = {new Kept(), new Kept(), new Kept()};
    public void setMetadata(String key, org.bukkit.metadata.MetadataValue value) { PINNED[dim].set(key, value); }
    public List<org.bukkit.metadata.MetadataValue> getMetadata(String key) { return PINNED[dim].get(key); }
    public boolean hasMetadata(String key) { return PINNED[dim].has(key); }
    public void removeMetadata(String key, org.bukkit.plugin.Plugin plugin) { PINNED[dim].remove(key, plugin); }
    public void sendGameEvent(org.bukkit.entity.Entity by, org.bukkit.GameEvent what, org.bukkit.util.Vector at) { }
    public void sendPluginMessage(org.bukkit.plugin.Plugin source, String channel, byte[] message) { for (Player one : getPlayers()) one.sendPluginMessage(source, channel, message); }
    private final World.Spigot spigot = new World.Spigot() {
        @Override public org.bukkit.entity.LightningStrike strikeLightning(Location at, boolean silent) { return TitanWorld.this.strikeLightning(at); }
        @Override public org.bukkit.entity.LightningStrike strikeLightningEffect(Location at, boolean silent) { return TitanWorld.this.strikeLightningEffect(at); }
    };
    public World.Spigot spigot() { return spigot; }
    public org.bukkit.block.BlockState getBlockState(int x, int y, int z) { return getBlockAt(x, y, z).getState(); }
    public org.bukkit.block.BlockState getBlockState(Location at) { return at.getBlock().getState(); }
    public org.bukkit.block.BlockState getBlockState(org.bukkit.util.Vector at) { return getBlockAt((int) at.getX(), (int) at.getY(), (int) at.getZ()).getState(); }
    public org.bukkit.block.data.BlockData getBlockData(org.bukkit.util.Vector at) { return getBlockData((int) at.getX(), (int) at.getY(), (int) at.getZ()); }
    public void setBlockData(org.bukkit.util.Vector at, org.bukkit.block.data.BlockData to) { setBlockData((int) at.getX(), (int) at.getY(), (int) at.getZ(), to); }
    public io.papermc.paper.block.fluid.FluidData getFluidData(io.papermc.paper.math.Position at) { return getFluidData(at.blockX(), at.blockY(), at.blockZ()); }
    public io.papermc.paper.block.fluid.FluidData getFluidData(Location at) { return getFluidData(at.getBlockX(), at.getBlockY(), at.getBlockZ()); }
    public org.bukkit.entity.Entity spawnEntity(Location at, org.bukkit.entity.EntityType type, org.bukkit.event.entity.CreatureSpawnEvent.SpawnReason why, java.util.function.Consumer<? super org.bukkit.entity.Entity> first) { org.bukkit.entity.Entity made = spawnEntity(at, type); if (first != null) first.accept(made); return made; }
    public <T extends org.bukkit.entity.Entity> java.util.Collection<T> getEntitiesByClass(Class<T>... kinds) { java.util.Set<T> out = new java.util.LinkedHashSet<>(); for (Class<T> one : kinds) out.addAll(getEntitiesByClass(one)); return out; }
    public <T extends org.bukkit.entity.Entity> T spawn(Location at, Class<T> kind, boolean randomize, java.util.function.Consumer<? super T> first) { return spawn(at, kind, first); }

    // Chunks kept going.
    /** Which plugins asked for which. */
    private static final java.util.Map<String, java.util.Set<org.bukkit.plugin.Plugin>> TICKETS = new java.util.concurrent.ConcurrentHashMap<>();
    private String chunk(int x, int z) { return dim + " " + x + " " + z; }
    public boolean isChunkLoaded(int x, int z) { return "1".equals(Game.ask("loaded", chunk(x, z), "")); }
    public boolean isChunkLoaded(org.bukkit.Chunk one) { return isChunkLoaded(one.getX(), one.getZ()); }
    public boolean isChunkInUse(int x, int z) { return isChunkLoaded(x, z); }
    public boolean isChunkForceLoaded(int x, int z) { return "1".equals(Game.ask("keep_chunk", chunk(x, z), "")); }
    public void setChunkForceLoaded(int x, int z, boolean to) { Game.ask("keep_chunk", chunk(x, z), to ? "1" : "0"); }
    public boolean addPluginChunkTicket(int x, int z, org.bukkit.plugin.Plugin by) { java.util.Set<org.bukkit.plugin.Plugin> all = TICKETS.computeIfAbsent(chunk(x, z), k -> java.util.concurrent.ConcurrentHashMap.newKeySet()); if (all.isEmpty()) setChunkForceLoaded(x, z, true); return all.add(by); }
    public boolean removePluginChunkTicket(int x, int z, org.bukkit.plugin.Plugin by) { java.util.Set<org.bukkit.plugin.Plugin> all = TICKETS.get(chunk(x, z)); if (all == null || !all.remove(by)) return false; if (all.isEmpty()) setChunkForceLoaded(x, z, false); return true; }
    public void removePluginChunkTickets(org.bukkit.plugin.Plugin by) { for (String key : TICKETS.keySet()) { String[] n = key.split(" "); if (n[0].equals(String.valueOf(dim))) removePluginChunkTicket(Integer.parseInt(n[1]), Integer.parseInt(n[2]), by); } }
    public java.util.Collection<org.bukkit.plugin.Plugin> getPluginChunkTickets(int x, int z) { return List.copyOf(TICKETS.getOrDefault(chunk(x, z), java.util.Set.of())); }
    public java.util.Collection<org.bukkit.Chunk> getForceLoadedChunks() {
        List<org.bukkit.Chunk> out = new ArrayList<>();
        for (String line : ask("chunks", String.valueOf(dim)).split("\n")) {
            String[] w = line.split(" ");
            if (w.length == 2) {
                int cx = Integer.parseInt(w[0]), cz = Integer.parseInt(w[1]);
                if (isChunkForceLoaded(cx, cz)) out.add(getChunkAt(cx, cz));
            }
        }
        return out;
    }
    public java.util.Collection<org.bukkit.entity.Player> getPlayersSeeingChunk(int x, int z) {
        int far = getViewDistance();
        List<org.bukkit.entity.Player> out = new ArrayList<>();
        for (Player one : getPlayers()) {
            Location at = one.getLocation();
            if (Math.abs((at.getBlockX() >> 4) - x) <= far && Math.abs((at.getBlockZ() >> 4) - z) <= far) out.add(one);
        }
        return out;
    }
    public java.util.Collection<org.bukkit.Chunk> getIntersectingChunks(org.bukkit.util.BoundingBox box) {
        List<org.bukkit.Chunk> out = new ArrayList<>();
        int minX = (int) Math.floor(box.getMinX()) >> 4, maxX = (int) Math.floor(box.getMaxX()) >> 4;
        int minZ = (int) Math.floor(box.getMinZ()) >> 4, maxZ = (int) Math.floor(box.getMaxZ()) >> 4;
        for (int x = minX; x <= maxX; x++) for (int z = minZ; z <= maxZ; z++) out.add(getChunkAt(x, z));
        return out;
    }
    public void loadChunk(org.bukkit.Chunk one) { }
    public boolean unloadChunk(int x, int z) { return true; }
    public boolean unloadChunk(int x, int z, boolean save) { return true; }
    public boolean unloadChunk(org.bukkit.Chunk one) { return true; }
    public boolean unloadChunkRequest(int x, int z) { return true; }
    public org.bukkit.ChunkSnapshot getEmptyChunkSnapshot(int x, int z, boolean biomes, boolean temperatures) { return Stub.of(org.bukkit.ChunkSnapshot.class, new Shot(x, z, true)); }

    /** A chunk to look at from any thread. (It is not copied: what it shows is what is there when it is asked.) */
    public final class Shot {
        final int x, z;
        final boolean empty;
        final long at = getFullTime();
        Shot(int x, int z, boolean empty) { this.x = x; this.z = z; this.empty = empty; }
        private int state(int bx, int y, int bz) { return empty ? 0 : Host.backend.stateAt(dim, x * 16 + bx, y, z * 16 + bz); }
        public int getX() { return x; }
        public int getZ() { return z; }
        public String getWorldName() { return getName(); }
        public net.kyori.adventure.key.Key getWorldKey() { return getKey(); }
        public org.bukkit.Material getBlockType(int bx, int y, int bz) { return empty ? org.bukkit.Material.AIR : States.kind(state(bx, y, bz)); }
        public org.bukkit.block.data.BlockData getBlockData(int bx, int y, int bz) { return empty ? org.bukkit.Material.AIR.createBlockData() : new TitanBlockData(States.text(state(bx, y, bz))).api; }
        public int getData(int bx, int y, int bz) { return 0; }
        public int getBlockSkyLight(int bx, int y, int bz) { return empty ? 15 : getBlockAt(x * 16 + bx, y, z * 16 + bz).getLightFromSky(); }
        public int getBlockEmittedLight(int bx, int y, int bz) { return empty ? 0 : getBlockAt(x * 16 + bx, y, z * 16 + bz).getLightFromBlocks(); }
        public int getHighestBlockYAt(int bx, int bz) { return empty ? getMinHeight() : TitanWorld.this.getHighestBlockYAt(x * 16 + bx, z * 16 + bz); }
        public org.bukkit.block.Biome getBiome(int bx, int bz) { return getBiome(bx, 64, bz); }
        public org.bukkit.block.Biome getBiome(int bx, int y, int bz) { return TitanWorld.this.getBiome(x * 16 + bx, y, z * 16 + bz); }
        public long getCaptureFullTime() { return at; }
        public boolean isSectionEmpty(int section) { int from = getMinHeight() + section * 16; for (int i = 0; i < 4096; i++) if (!getBlockType(i & 15, from + (i >> 8), i >> 4 & 15).isAir()) return false; return true; }
        public boolean contains(org.bukkit.block.data.BlockData one) { for (int y = getMinHeight(); y < getMaxHeight(); y++) for (int i = 0; i < 256; i++) if (getBlockData(i & 15, y, i >> 4).equals(one)) return true; return false; }
        public boolean contains(org.bukkit.block.Biome one) { for (int y = getMinHeight(); y < getMaxHeight(); y += 4) for (int i = 0; i < 16; i++) if (getBiome((i & 3) * 4, y, (i >> 2) * 4).equals(one)) return true; return false; }
    }

    /** A chunk, which to a plugin here is little more than where it is. */
    public final class TitanChunk {
        final int x, z;
        TitanChunk(int x, int z) { this.x = x; this.z = z; }
        public int getX() { return x; }
        public int getZ() { return z; }
        public World getWorld() { return api; }
        public boolean isLoaded() { return isChunkLoaded(x, z); }
        public boolean isEntitiesLoaded() { return true; }
        public boolean unload() { return true; }
        public boolean unload(boolean save) { return true; }
        public org.bukkit.entity.Entity[] getEntities() {
            int high = getMaxHeight() - getMinHeight();
            List<org.bukkit.entity.Entity> out = new ArrayList<>();
            for (org.bukkit.entity.Entity one : getNearbyEntities(new Location(api, x * 16 + 8, getMinHeight() + high / 2.0, z * 16 + 8), 8, high, 8)) {
                Location at = one.getLocation();
                if (at.getBlockX() >> 4 == x && at.getBlockZ() >> 4 == z) out.add(one);
            }
            return out.toArray(new org.bukkit.entity.Entity[0]);
        }
        private List<org.bukkit.block.BlockState> holders(java.util.function.Predicate<? super org.bukkit.block.Block> may) {
            List<org.bukkit.block.BlockState> out = new ArrayList<>();
            for (String line : Game.ask("holders", chunk(x, z), "").split("\n")) {
                String[] n = line.split(" ");
                if (n.length == 3) {
                    org.bukkit.block.Block one = getBlockAt(Integer.parseInt(n[0]), Integer.parseInt(n[1]), Integer.parseInt(n[2]));
                    if (may == null || may.test(one)) out.add(one.getState());
                }
            }
            return out;
        }
        public org.bukkit.block.BlockState[] getTileEntities() { return holders(null).toArray(new org.bukkit.block.BlockState[0]); }
        public org.bukkit.block.BlockState[] getTileEntities(boolean snapshot) { return getTileEntities(); }
        public java.util.Collection<org.bukkit.block.BlockState> getTileEntities(java.util.function.Predicate<? super org.bukkit.block.Block> may, boolean snapshot) { return holders(may); }
        public org.bukkit.ChunkSnapshot getChunkSnapshot() { return Stub.of(org.bukkit.ChunkSnapshot.class, new Shot(x, z, false)); }
        public org.bukkit.ChunkSnapshot getChunkSnapshot(boolean highest, boolean biomes, boolean temperatures) { return getChunkSnapshot(); }
        public org.bukkit.ChunkSnapshot getChunkSnapshot(boolean highest, boolean biomes, boolean temperatures, boolean light) { return getChunkSnapshot(); }
        public boolean isForceLoaded() { return isChunkForceLoaded(x, z); }
        public void setForceLoaded(boolean to) { setChunkForceLoaded(x, z, to); }
        public boolean addPluginChunkTicket(org.bukkit.plugin.Plugin by) { return TitanWorld.this.addPluginChunkTicket(x, z, by); }
        public boolean removePluginChunkTicket(org.bukkit.plugin.Plugin by) { return TitanWorld.this.removePluginChunkTicket(x, z, by); }
        public java.util.Collection<org.bukkit.plugin.Plugin> getPluginChunkTickets() { return TitanWorld.this.getPluginChunkTickets(x, z); }
        public org.bukkit.persistence.PersistentDataContainer getPersistentDataContainer() { return Pdc.stored("chunk_" + dim + "_" + x + "_" + z); }
        public org.bukkit.Chunk.LoadLevel getLoadLevel() { return isLoaded() ? org.bukkit.Chunk.LoadLevel.ENTITY_TICKING : org.bukkit.Chunk.LoadLevel.UNLOADED; }
        public boolean isSlimeChunk() { return new java.util.Random(getSeed() + (long) (x * x * 4987142) + (long) (x * 5947611) + (long) (z * z) * 4392871L + (long) (z * 389711) ^ 987234911L).nextInt(10) == 0; }
        public boolean contains(org.bukkit.block.data.BlockData one) { return getChunkSnapshot().contains(one); }
        public boolean contains(org.bukkit.block.Biome one) { return getChunkSnapshot().contains(one); }
        public java.util.Collection<Player> getPlayersSeeingChunk() { int far = getViewDistance(); List<Player> out = new ArrayList<>(); for (Player one : getPlayers()) { Location at = one.getLocation(); if (Math.abs((at.getBlockX() >> 4) - x) <= far && Math.abs((at.getBlockZ() >> 4) - z) <= far) out.add(one); } return out; }
        public boolean isGenerated() { return true; }
        public boolean load() { return true; }
        public boolean load(boolean generate) { return true; }
        public org.bukkit.block.Block getBlock(int bx, int y, int bz) { return new TitanBlock(TitanWorld.this, x * 16 + bx, y, z * 16 + bz).api; }
        public long getChunkKey() { return (long) x & 0xffffffffL | ((long) z & 0xffffffffL) << 32; }
        @Override public boolean equals(Object other) { return other instanceof TitanChunk c && c.x == x && c.z == z; }
        @Override public int hashCode() { return x * 31 + z; }
    }

    public org.bukkit.Chunk getChunkAt(int x, int z) { return Stub.of(org.bukkit.Chunk.class, new TitanChunk(x, z)); }
    public org.bukkit.Chunk getChunkAt(int x, int z, boolean generate) { return getChunkAt(x, z); }
    public org.bukkit.Chunk getChunkAt(Location at) { return getChunkAt(at.getBlockX() >> 4, at.getBlockZ() >> 4); }
    public org.bukkit.Chunk getChunkAt(org.bukkit.block.Block block) { return getChunkAt(block.getX() >> 4, block.getZ() >> 4); }
    // Titan makes a chunk when it is first wanted and has no queue to wait in: one asked for is there at once.
    public java.util.concurrent.CompletableFuture<org.bukkit.Chunk> getChunkAtAsync(int x, int z) { return java.util.concurrent.CompletableFuture.completedFuture(getChunkAt(x, z)); }
    public java.util.concurrent.CompletableFuture<org.bukkit.Chunk> getChunkAtAsync(int x, int z, boolean generate) { return getChunkAtAsync(x, z); }
    public java.util.concurrent.CompletableFuture<org.bukkit.Chunk> getChunkAtAsync(int x, int z, boolean generate, boolean urgent) { return getChunkAtAsync(x, z); }
    public java.util.concurrent.CompletableFuture<org.bukkit.Chunk> getChunkAtAsync(org.bukkit.block.Block at) { return getChunkAtAsync(at.getX() >> 4, at.getZ() >> 4); }
    public java.util.concurrent.CompletableFuture<org.bukkit.Chunk> getChunkAtAsync(org.bukkit.block.Block at, boolean generate) { return getChunkAtAsync(at.getX() >> 4, at.getZ() >> 4, generate); }
    public java.util.concurrent.CompletableFuture<org.bukkit.Chunk> getChunkAtAsync(Location at) { return getChunkAtAsync(at.getBlockX() >> 4, at.getBlockZ() >> 4); }
    public java.util.concurrent.CompletableFuture<org.bukkit.Chunk> getChunkAtAsync(Location at, boolean generate) { return getChunkAtAsync(at); }
    public java.util.concurrent.CompletableFuture<org.bukkit.Chunk> getChunkAtAsyncUrgently(int x, int z) { return getChunkAtAsync(x, z); }
    public java.util.concurrent.CompletableFuture<org.bukkit.Chunk> getChunkAtAsyncUrgently(Location at) { return getChunkAtAsync(at); }
    public boolean isChunkGenerated(int x, int z) { return true; }
    public boolean loadChunk(int x, int z, boolean generate) { return true; }
    public void loadChunk(int x, int z) { }
    public boolean refreshChunk(int x, int z) { return true; }
    public long getTime() { return Host.backend.time(); }
    public long getFullTime() { return Host.backend.time(); }
    public void setTime(long to) { Host.backend.command("time set " + Math.floorMod(to, 24000L)); }
    /** The pace the game ticks at, as `/tick query` reports it: 1.0 is the usual 20 a second. */
    public float getClockRate(io.papermc.paper.world.WorldClock clock) {
        String said = Game.run(dim, "tick query").said();
        int at = said.indexOf("Target rate: ");
        if (at < 0) return 1f;
        try { return (float) (Double.parseDouble(said.substring(at + 13).split(" ")[0]) / 20.0); } catch (NumberFormatException e) { return 1f; }
    }
    public void setClockRate(io.papermc.paper.world.WorldClock clock, float rate) { Game.run(dim, "tick rate " + Game.n(rate * 20.0f)); }
    public boolean isClockPaused(io.papermc.paper.world.WorldClock clock) { return Game.run(dim, "tick query").said().contains("frozen"); }
    public void setClockPaused(io.papermc.paper.world.WorldClock clock, boolean paused) { Game.run(dim, paused ? "tick freeze" : "tick unfreeze"); }
    public int getSeaLevel() { return 63; }
    /** The folder this world's files are kept in. */
    public java.io.File getWorldFolder() {
        java.io.File dir = new java.io.File(Host.backend.setting(dim == 0 ? "world_dir" : "world_dir_" + dim)).getAbsoluteFile();
        return extra ? new java.io.File(dir, name) : dir;
    }
    public java.nio.file.Path getWorldPath() { return getWorldFolder().toPath(); }
    public boolean setSpawnLocation(int x, int y, int z) {
        if (dim == 0 && !extra) {
            Host.backend.command("setworldspawn " + x + " " + y + " " + z);
        } else {
            spawn = new Location(api, x + 0.5, y, z + 0.5);
        }
        return true;
    }
    public boolean setSpawnLocation(Location at) { return setSpawnLocation(at.getBlockX(), at.getBlockY(), at.getBlockZ()); }
    public boolean setSpawnLocation(int x, int y, int z, float angle) { return setSpawnLocation(x, y, z); }
    public void save() { Host.backend.command("save-all"); }
    public void save(boolean flush) { Host.backend.command(flush ? "save-all flush" : "save-all"); }

    public void playEffect(Location at, org.bukkit.Effect effect, int data) { shown(at, effect, String.valueOf(data), 64); }
    public void playEffect(Location at, org.bukkit.Effect effect, int data, int reach) { shown(at, effect, String.valueOf(data), reach); }
    public <T> void playEffect(Location at, org.bukkit.Effect effect, T data) { shown(at, effect, TitanPlayer.said(data), 64); }
    public <T> void playEffect(Location at, org.bukkit.Effect effect, T data, int reach) { shown(at, effect, TitanPlayer.said(data), reach); }

    private void shown(Location at, org.bukkit.Effect effect, String data, int reach) {
        for (org.bukkit.entity.Player one : api.getPlayers()) {
            if (Stub.behind(one) instanceof TitanPlayer player && one.getLocation().distanceSquared(at) <= (double) reach * reach) {
                player.shown(at, effect, data);
            }
        }
    }

    private static String ask(String what, String about) { String got = Host.backend.ask(what, about, ""); return got == null ? "" : got; }
    public long getSeed() { try { return Long.parseLong(ask("seed", "")); } catch (NumberFormatException e) { return 0; } }

    public org.bukkit.Difficulty getDifficulty() {
        return switch (ask("difficulty", "")) {
            case "peaceful" -> org.bukkit.Difficulty.PEACEFUL;
            case "easy" -> org.bukkit.Difficulty.EASY;
            case "hard" -> org.bukkit.Difficulty.HARD;
            default -> org.bukkit.Difficulty.NORMAL;
        };
    }

    public void setDifficulty(org.bukkit.Difficulty to) { Host.backend.command("difficulty " + to.name().toLowerCase(java.util.Locale.ROOT)); }

    /** 0 clear, 1 rain, 2 thunder. Only an overworld-style world has weather. */
    private int weather() {
        try { return dim == 0 && environment == World.Environment.NORMAL ? Integer.parseInt(ask("weather", "")) : 0; } catch (NumberFormatException e) { return 0; }
    }

    public boolean hasStorm() { return weather() > 0; }
    public boolean isThundering() { return weather() > 1; }
    public boolean isClearWeather() { return weather() == 0; }
    public void setStorm(boolean storm) { if (dim == 0 && environment == World.Environment.NORMAL && storm != hasStorm()) Host.backend.command(storm ? "weather rain" : "weather clear"); }
    public void setThundering(boolean thunder) { if (dim == 0 && environment == World.Environment.NORMAL && thunder != isThundering()) Host.backend.command(thunder ? "weather thunder" : "weather rain"); }

    /** Rules whose old names are not the new ones in other letters. */
    private static final java.util.Map<String, String> RENAMED = java.util.Map.ofEntries(
        java.util.Map.entry("doDaylightCycle", "advance_time"), java.util.Map.entry("doWeatherCycle", "advance_weather"),
        java.util.Map.entry("doMobSpawning", "spawn_mobs"), java.util.Map.entry("doPatrolSpawning", "spawn_patrols"),
        java.util.Map.entry("doInsomnia", "spawn_phantoms"), java.util.Map.entry("doTraderSpawning", "spawn_wandering_traders"),
        java.util.Map.entry("doWardenSpawning", "spawn_wardens"), java.util.Map.entry("doMobLoot", "mob_drops"),
        java.util.Map.entry("doTileDrops", "block_drops"), java.util.Map.entry("doEntityDrops", "entity_drops"),
        java.util.Map.entry("naturalRegeneration", "natural_health_regeneration"), java.util.Map.entry("doImmediateRespawn", "immediate_respawn"),
        java.util.Map.entry("doLimitedCrafting", "limited_crafting"), java.util.Map.entry("doVinesSpread", "spread_vines"),
        java.util.Map.entry("announceAdvancements", "show_advancement_messages"), java.util.Map.entry("spawnRadius", "respawn_radius"),
        java.util.Map.entry("playersSleepingPercentage", "players_sleeping_percentage"),
        java.util.Map.entry("tntExplodes", "tnt_explodes"), java.util.Map.entry("commandBlockOutput", "command_block_output"),
        java.util.Map.entry("logAdminCommands", "log_admin_commands"), java.util.Map.entry("snowAccumulationHeight", "max_snow_accumulation_height"),
        java.util.Map.entry("maxCommandChainLength", "max_command_sequence_length"), java.util.Map.entry("maxCommandForkCount", "max_command_forks"),
        java.util.Map.entry("commandModificationBlockLimit", "max_block_modifications"), java.util.Map.entry("enderPearlsVanishOnDeath", "ender_pearls_vanish_on_death"));

    /** A game rule by a name a plugin gave: its name here and what it is set to. Older names ("keepInventory") are understood where they are the new one in other letters. */
    private static String[] rule(String given) {
        if (given == null) {
            return null;
        }
        String name = given.startsWith("minecraft:") ? given.substring(10) : given;
        String snake = name.replaceAll("([a-z0-9])([A-Z])", "$1_$2").toLowerCase(java.util.Locale.ROOT);
        for (String tried : new String[] {name, snake, RENAMED.getOrDefault(name, snake), snake.startsWith("do_") ? snake.substring(3) : snake}) {
            String value = ask("rule", tried);
            if (!value.isEmpty()) {
                return new String[] {tried, value};
            }
        }
        return null;
    }

    public String getGameRuleValue(String name) { String[] found = rule(name); return found == null ? null : found[1]; }
    public String[] getGameRules() {
        List<String> out = new ArrayList<>();
        for (org.bukkit.GameRule<?> one : org.bukkit.GameRule.values()) {
            if (rule(one) != null) {
                out.add(one.getName());
            }
        }
        return out.toArray(new String[0]);
    }
    public boolean canGenerateStructures() { return true; }
    public boolean isGameRule(String name) { return rule(name) != null; }

    public boolean setGameRuleValue(String name, String value) {
        String[] found = rule(name);
        if (found != null) {
            Host.backend.command("gamerule " + found[0] + " " + value);
        }
        return found != null;
    }

    private static String[] rule(org.bukkit.GameRule<?> wanted) {
        String[] found = rule(wanted.getKey().getKey());
        return found != null ? found : rule(wanted.getName());
    }

    @SuppressWarnings("unchecked")
    public <T> T getGameRuleValue(org.bukkit.GameRule<T> wanted) {
        String[] found = rule(wanted);
        if (found == null) {
            return null;
        }
        // (A rule is either a yes or no, or a number.)
        if (found[1].equals("true") || found[1].equals("false")) {
            return (T) Boolean.valueOf(found[1]);
        }
        try { return (T) Integer.valueOf(found[1]); } catch (NumberFormatException e) { return null; }
    }

    public <T> boolean setGameRule(org.bukkit.GameRule<T> wanted, T value) {
        String[] found = rule(wanted);
        if (found != null) {
            Host.backend.command("gamerule " + found[0] + " " + value);
        }
        return found != null;
    }

    public boolean getPVP() { String[] found = rule("pvp"); return found == null || "true".equals(found[1]); }
    public void setPVP(boolean pvp) { setGameRuleValue("pvp", String.valueOf(pvp)); }

    /** The chunks the server keeps going: those about the players. */
    public org.bukkit.Chunk[] getLoadedChunks() {
        List<org.bukkit.Chunk> out = new ArrayList<>();
        for (String line : ask("chunks", String.valueOf(dim)).split("\n")) {
            String[] w = line.split(" ");
            if (w.length == 2) {
                out.add(getChunkAt(Integer.parseInt(w[0]), Integer.parseInt(w[1])));
            }
        }
        return out.toArray(new org.bukkit.Chunk[0]);
    }

    public int getChunkCount() { return getLoadedChunks().length; }
    // (Nothing in place of the game's own way of making land.)
    public org.bukkit.generator.ChunkGenerator getGenerator() { return null; }
    public org.bukkit.generator.BiomeProvider getBiomeProvider() { return null; }
    public org.bukkit.WorldType getWorldType() { return org.bukkit.WorldType.NORMAL; }
    public int getLogicalHeight() { return dim == 0 ? 384 : dim == 1 ? 128 : 256; }
    public double getCoordinateScale() { return dim == 1 ? 8 : 1; }
    public int getViewDistance() { return VIEW[dim] < 0 ? Host.serverImpl.getViewDistance() : VIEW[dim]; }
    public int getSimulationDistance() { return SIM[dim] < 0 ? Host.serverImpl.getSimulationDistance() : SIM[dim]; }
    public int getHighestBlockYAt(Location at) { return getHighestBlockYAt(at.getBlockX(), at.getBlockZ()); }

    /** The biome at a block, where the land there is in memory (plains where it is not). */
    public org.bukkit.block.Biome getBiome(int x, int y, int z) {
        String name = ask("biome", dim + " " + x + " " + y + " " + z);
        org.bukkit.NamespacedKey key = name.isEmpty() ? null : org.bukkit.NamespacedKey.fromString(name.contains(":") ? name : "minecraft:" + name);
        // (The biomes' own names are made first: looking one up while they are being made goes round in a ring.)
        org.bukkit.block.Biome plains = org.bukkit.block.Biome.PLAINS;
        org.bukkit.block.Biome found = key == null ? null : org.bukkit.Registry.BIOME.get(key);
        return found == null ? plains : found;
    }

    public org.bukkit.block.Biome getComputedBiome(int x, int y, int z) { return getBiome(x, y, z); }
    public org.bukkit.block.Biome getBiome(Location at) { return getBiome(at.getBlockX(), at.getBlockY(), at.getBlockZ()); }
    public org.bukkit.block.Biome getBiome(int x, int z) { return getBiome(x, 64, z); }

    public int getHighestBlockYAt(int x, int z) { return getHighestBlockYAt(x, z, org.bukkit.HeightMap.WORLD_SURFACE); }
    public int getHighestBlockYAt(int x, int z, org.bukkit.HeightMap map) {
        try { return Integer.parseInt(Game.ask("height", dim + " " + x + " " + z, map.name().toLowerCase(java.util.Locale.ROOT).replace("_wg", ""))) - 1; } catch (NumberFormatException e) { return getMinHeight(); }
    }
    public int getHighestBlockYAt(Location at, org.bukkit.HeightMap map) { return getHighestBlockYAt(at.getBlockX(), at.getBlockZ(), map); }
    public org.bukkit.block.Block getHighestBlockAt(int x, int z, org.bukkit.HeightMap map) { return getBlockAt(x, getHighestBlockYAt(x, z, map), z); }
    public org.bukkit.block.Block getHighestBlockAt(Location at, org.bukkit.HeightMap map) { return getHighestBlockAt(at.getBlockX(), at.getBlockZ(), map); }
    public void setBiome(int x, int y, int z, org.bukkit.block.Biome to) { String at = x + " " + y + " " + z; Game.run(dim, "fillbiome " + at + " " + at + " " + to.getKey()); }
    public void setBiome(Location at, org.bukkit.block.Biome to) { setBiome(at.getBlockX(), at.getBlockY(), at.getBlockZ(), to); }
    public void setBiome(int x, int z, org.bukkit.block.Biome to) { for (int y = getMinHeight(); y < getMaxHeight(); y += 4) setBiome(x, y, z, to); }

    private static final java.util.Map<org.bukkit.TreeType, String> TREES = java.util.Map.ofEntries(
        java.util.Map.entry(org.bukkit.TreeType.TREE, "oak"), java.util.Map.entry(org.bukkit.TreeType.BIG_TREE, "fancy_oak"), java.util.Map.entry(org.bukkit.TreeType.REDWOOD, "spruce"),
        java.util.Map.entry(org.bukkit.TreeType.TALL_REDWOOD, "pine"), java.util.Map.entry(org.bukkit.TreeType.MEGA_REDWOOD, "mega_spruce"), java.util.Map.entry(org.bukkit.TreeType.MEGA_PINE, "mega_pine"),
        java.util.Map.entry(org.bukkit.TreeType.BIRCH, "birch"), java.util.Map.entry(org.bukkit.TreeType.TALL_BIRCH, "super_birch_bees"), java.util.Map.entry(org.bukkit.TreeType.JUNGLE, "mega_jungle_tree"),
        java.util.Map.entry(org.bukkit.TreeType.SMALL_JUNGLE, "jungle_tree_no_vine"), java.util.Map.entry(org.bukkit.TreeType.COCOA_TREE, "jungle_tree"), java.util.Map.entry(org.bukkit.TreeType.JUNGLE_BUSH, "jungle_bush"),
        java.util.Map.entry(org.bukkit.TreeType.RED_MUSHROOM, "huge_red_mushroom"), java.util.Map.entry(org.bukkit.TreeType.BROWN_MUSHROOM, "huge_brown_mushroom"), java.util.Map.entry(org.bukkit.TreeType.SWAMP, "swamp_oak"),
        java.util.Map.entry(org.bukkit.TreeType.DARK_OAK, "dark_oak"), java.util.Map.entry(org.bukkit.TreeType.CHORUS_PLANT, "chorus_plant"), java.util.Map.entry(org.bukkit.TreeType.CRIMSON_FUNGUS, "crimson_fungus_planted"),
        java.util.Map.entry(org.bukkit.TreeType.WARPED_FUNGUS, "warped_fungus_planted"));
    public boolean generateTree(Location at, org.bukkit.TreeType kind) { return Game.run(dim, "place feature " + TREES.getOrDefault(kind, kind.name().toLowerCase(java.util.Locale.ROOT)) + " " + at.getBlockX() + " " + at.getBlockY() + " " + at.getBlockZ()).worked(); }
    public boolean generateTree(Location at, java.util.Random dice, org.bukkit.TreeType kind) { return generateTree(at, kind); }

    public org.bukkit.block.Block getHighestBlockAt(int x, int z) { return getBlockAt(x, getHighestBlockYAt(x, z), z); }
    public org.bukkit.block.Block getHighestBlockAt(Location at) { return getHighestBlockAt(at.getBlockX(), at.getBlockZ()); }
    /** Particles as {@code /particle} shows them, to one player or to everybody near. */
    static void particle(String to, int dim, org.bukkit.Particle particle, double x, double y, double z, int count, double dx, double dy, double dz, double extra, Object data, boolean force) {
        String with = "";
        if (data instanceof org.bukkit.Particle.DustTransition d) {
            with = "{from_color:" + d.getColor().asRGB() + ",to_color:" + d.getToColor().asRGB() + ",scale:" + Game.n(d.getSize()) + "}";
        } else if (data instanceof org.bukkit.Particle.DustOptions d) {
            with = "{color:" + d.getColor().asRGB() + ",scale:" + Game.n(d.getSize()) + "}";
        } else if (data instanceof org.bukkit.block.data.BlockData d) {
            with = "{block_state:" + Nbt.write(Creature.state(d)) + "}";
        } else if (data instanceof org.bukkit.inventory.ItemStack d) {
            with = "{item:" + Items.of(d).text() + "}";
        } else if (data instanceof org.bukkit.Color d) {
            with = "{color:" + d.asARGB() + "}";
        } else if (data instanceof org.bukkit.Particle.Spell d) {
            with = "{color:" + d.getColor().asARGB() + ",power:" + Game.n(d.getPower()) + "}";
        } else if (data instanceof Float d) {
            with = (particle == org.bukkit.Particle.SCULK_CHARGE ? "{roll:" : "{power:") + Game.n(d) + "}";
        } else if (data instanceof Integer d) {
            with = "{delay:" + d + "}";
        }
        Game.run(dim, "particle " + particle.getKey() + with + " " + Game.n(x) + " " + Game.n(y) + " " + Game.n(z) + " " + Game.n(dx) + " " + Game.n(dy) + " " + Game.n(dz) + " " + Game.n(extra) + " " + count + (force ? " force" : " normal") + (to == null ? "" : " " + to));
    }
    static void particle(String to, org.bukkit.Particle particle, double x, double y, double z, int count, double dx, double dy, double dz, double extra, Object data, boolean force) {
        TitanPlayer one = null;
        for (TitanPlayer p : Host.players.values()) if (p.name.equals(to)) one = p;
        particle(to, one == null ? 0 : one.world().dim, particle, x, y, z, count, dx, dy, dz, extra, data, force);
    }
    public void spawnParticle(org.bukkit.Particle particle, Location at, int count) { particle(null, dim, particle, at.getX(), at.getY(), at.getZ(), count, 0, 0, 0, 0, null, false); }
    public <T> void spawnParticle(org.bukkit.Particle particle, Location at, int count, T data) { particle(null, dim, particle, at.getX(), at.getY(), at.getZ(), count, 0, 0, 0, 0, data, false); }
    public void spawnParticle(org.bukkit.Particle particle, Location at, int count, double dx, double dy, double dz) { particle(null, dim, particle, at.getX(), at.getY(), at.getZ(), count, dx, dy, dz, 1, null, false); }
    public <T> void spawnParticle(org.bukkit.Particle particle, Location at, int count, double dx, double dy, double dz, T data) { particle(null, dim, particle, at.getX(), at.getY(), at.getZ(), count, dx, dy, dz, 1, data, false); }
    public void spawnParticle(org.bukkit.Particle particle, Location at, int count, double dx, double dy, double dz, double extra) { particle(null, dim, particle, at.getX(), at.getY(), at.getZ(), count, dx, dy, dz, extra, null, false); }
    public <T> void spawnParticle(org.bukkit.Particle particle, Location at, int count, double dx, double dy, double dz, double extra, T data) { particle(null, dim, particle, at.getX(), at.getY(), at.getZ(), count, dx, dy, dz, extra, data, false); }
    public <T> void spawnParticle(org.bukkit.Particle particle, Location at, int count, double dx, double dy, double dz, double extra, T data, boolean force) { particle(null, dim, particle, at.getX(), at.getY(), at.getZ(), count, dx, dy, dz, extra, data, force); }
    public void spawnParticle(org.bukkit.Particle particle, double x, double y, double z, int count) { particle(null, dim, particle, x, y, z, count, 0, 0, 0, 0, null, false); }
    public <T> void spawnParticle(org.bukkit.Particle particle, double x, double y, double z, int count, T data) { particle(null, dim, particle, x, y, z, count, 0, 0, 0, 0, data, false); }
    public void spawnParticle(org.bukkit.Particle particle, double x, double y, double z, int count, double dx, double dy, double dz) { particle(null, dim, particle, x, y, z, count, dx, dy, dz, 1, null, false); }
    public <T> void spawnParticle(org.bukkit.Particle particle, double x, double y, double z, int count, double dx, double dy, double dz, T data) { particle(null, dim, particle, x, y, z, count, dx, dy, dz, 1, data, false); }
    public void spawnParticle(org.bukkit.Particle particle, double x, double y, double z, int count, double dx, double dy, double dz, double extra) { particle(null, dim, particle, x, y, z, count, dx, dy, dz, extra, null, false); }
    public <T> void spawnParticle(org.bukkit.Particle particle, double x, double y, double z, int count, double dx, double dy, double dz, double extra, T data) { particle(null, dim, particle, x, y, z, count, dx, dy, dz, extra, data, false); }
    public <T> void spawnParticle(org.bukkit.Particle particle, double x, double y, double z, int count, double dx, double dy, double dz, double extra, T data, boolean force) { particle(null, dim, particle, x, y, z, count, dx, dy, dz, extra, data, force); }

    // ---- Spawning limits and tick intervals ----
    private static final java.util.Map<String, Integer> SPAWN_LIMITS = new java.util.concurrent.ConcurrentHashMap<>();
    private static final java.util.Map<String, Integer> TICKS_PER_SPAWNS = new java.util.concurrent.ConcurrentHashMap<>();
    private String spawnKey(org.bukkit.entity.SpawnCategory kind) { return dim + " " + kind.name(); }
    private static int defaultLimit(org.bukkit.entity.SpawnCategory kind) {
        return switch (kind) {
            case MONSTER -> 70;
            case ANIMAL -> 10;
            case WATER_ANIMAL -> 5;
            case WATER_AMBIENT -> 20;
            case WATER_UNDERGROUND_CREATURE -> 5;
            case AMBIENT -> 15;
            case AXOLOTL -> 4;
            case MISC -> -1;
        };
    }
    private static int defaultTicks(org.bukkit.entity.SpawnCategory kind) {
        return switch (kind) {
            case MONSTER, AXOLOTL, MISC -> 1;
            case ANIMAL -> 400;
            default -> 200;
        };
    }
    public int getSpawnLimit(org.bukkit.entity.SpawnCategory kind) { return SPAWN_LIMITS.getOrDefault(spawnKey(kind), defaultLimit(kind)); }
    public void setSpawnLimit(org.bukkit.entity.SpawnCategory kind, int to) { SPAWN_LIMITS.put(spawnKey(kind), to); }
    public long getTicksPerSpawns(org.bukkit.entity.SpawnCategory kind) { return TICKS_PER_SPAWNS.getOrDefault(spawnKey(kind), defaultTicks(kind)); }
    public void setTicksPerSpawns(org.bukkit.entity.SpawnCategory kind, int to) { TICKS_PER_SPAWNS.put(spawnKey(kind), to); }
    public int getMonsterSpawnLimit() { return getSpawnLimit(org.bukkit.entity.SpawnCategory.MONSTER); }
    public void setMonsterSpawnLimit(int to) { setSpawnLimit(org.bukkit.entity.SpawnCategory.MONSTER, to); }
    public int getAnimalSpawnLimit() { return getSpawnLimit(org.bukkit.entity.SpawnCategory.ANIMAL); }
    public void setAnimalSpawnLimit(int to) { setSpawnLimit(org.bukkit.entity.SpawnCategory.ANIMAL, to); }
    public int getWaterAnimalSpawnLimit() { return getSpawnLimit(org.bukkit.entity.SpawnCategory.WATER_ANIMAL); }
    public void setWaterAnimalSpawnLimit(int to) { setSpawnLimit(org.bukkit.entity.SpawnCategory.WATER_ANIMAL, to); }
    public int getWaterAmbientSpawnLimit() { return getSpawnLimit(org.bukkit.entity.SpawnCategory.WATER_AMBIENT); }
    public void setWaterAmbientSpawnLimit(int to) { setSpawnLimit(org.bukkit.entity.SpawnCategory.WATER_AMBIENT, to); }
    public int getWaterUndergroundCreatureSpawnLimit() { return getSpawnLimit(org.bukkit.entity.SpawnCategory.WATER_UNDERGROUND_CREATURE); }
    public void setWaterUndergroundCreatureSpawnLimit(int to) { setSpawnLimit(org.bukkit.entity.SpawnCategory.WATER_UNDERGROUND_CREATURE, to); }
    public int getAmbientSpawnLimit() { return getSpawnLimit(org.bukkit.entity.SpawnCategory.AMBIENT); }
    public void setAmbientSpawnLimit(int to) { setSpawnLimit(org.bukkit.entity.SpawnCategory.AMBIENT, to); }
    public long getTicksPerAnimalSpawns() { return getTicksPerSpawns(org.bukkit.entity.SpawnCategory.ANIMAL); }
    public void setTicksPerAnimalSpawns(int to) { setTicksPerSpawns(org.bukkit.entity.SpawnCategory.ANIMAL, to); }
    public long getTicksPerMonsterSpawns() { return getTicksPerSpawns(org.bukkit.entity.SpawnCategory.MONSTER); }
    public void setTicksPerMonsterSpawns(int to) { setTicksPerSpawns(org.bukkit.entity.SpawnCategory.MONSTER, to); }
    public long getTicksPerWaterSpawns() { return getTicksPerSpawns(org.bukkit.entity.SpawnCategory.WATER_ANIMAL); }
    public void setTicksPerWaterSpawns(int to) { setTicksPerSpawns(org.bukkit.entity.SpawnCategory.WATER_ANIMAL, to); }
    public long getTicksPerWaterAmbientSpawns() { return getTicksPerSpawns(org.bukkit.entity.SpawnCategory.WATER_AMBIENT); }
    public void setTicksPerWaterAmbientSpawns(int to) { setTicksPerSpawns(org.bukkit.entity.SpawnCategory.WATER_AMBIENT, to); }
    public long getTicksPerWaterUndergroundCreatureSpawns() { return getTicksPerSpawns(org.bukkit.entity.SpawnCategory.WATER_UNDERGROUND_CREATURE); }
    public void setTicksPerWaterUndergroundCreatureSpawns(int to) { setTicksPerSpawns(org.bukkit.entity.SpawnCategory.WATER_UNDERGROUND_CREATURE, to); }
    public long getTicksPerAmbientSpawns() { return getTicksPerSpawns(org.bukkit.entity.SpawnCategory.AMBIENT); }
    public void setTicksPerAmbientSpawns(int to) { setTicksPerSpawns(org.bukkit.entity.SpawnCategory.AMBIENT, to); }
    public void setAllowMonsterSpawning(boolean to) { setGameRuleValue("spawn_monsters", String.valueOf(to)); }
    public void setSpawnFlags(boolean animals, boolean monsters) { setGameRuleValue("spawn_mobs", String.valueOf(animals)); setGameRuleValue("spawn_monsters", String.valueOf(monsters)); }

    private static final boolean[] KEEP_SPAWN = {true, true, true};
    private static final boolean[] HARDCORE = {false, false, false};
    private static final int[] VIEW = {-1, -1, -1}, SIM = {-1, -1, -1}, NO_TICK = {-1, -1, -1}, SEND = {-1, -1, -1};
    public boolean getKeepSpawnInMemory() { return KEEP_SPAWN[dim]; }
    public void setKeepSpawnInMemory(boolean to) { KEEP_SPAWN[dim] = to; }
    public void setHardcore(boolean to) { HARDCORE[dim] = to; }
    public void setViewDistance(int to) { VIEW[dim] = Math.max(2, to); }
    public void setSimulationDistance(int to) { SIM[dim] = Math.max(2, to); }
    public int getNoTickViewDistance() { return NO_TICK[dim] < 0 ? getViewDistance() : NO_TICK[dim]; }
    public void setNoTickViewDistance(int to) { NO_TICK[dim] = Math.max(0, to); }
    public int getSendViewDistance() { return SEND[dim] < 0 ? getViewDistance() : SEND[dim]; }
    public void setSendViewDistance(int to) { SEND[dim] = Math.max(2, to); }

    // ---- Looking for biomes, structures, raids and points of interest ----
    /** Nearby columns are checked in widening rings; the world has no stored index of biomes or structures. */
    private Location findBiome(Location from, int radius, int step, java.util.function.Predicate<org.bukkit.block.Biome> wants) {
        if (from == null || wants == null) return null;
        int stride = Math.max(1, step), limit = Math.max(0, radius);
        int cx = from.getBlockX(), cy = from.getBlockY(), cz = from.getBlockZ();
        if (wants.test(getBiome(cx, cy, cz))) return new Location(api, cx + 0.5, cy, cz + 0.5);
        int checked = 0;
        for (int r = stride; r <= limit && checked < 40000; r += stride) {
            for (int d = -r; d <= r && checked < 40000; d += stride) {
                int[][] ring = {{cx + d, cz - r}, {cx + d, cz + r}, {cx - r, cz + d}, {cx + r, cz + d}};
                for (int[] at : ring) {
                    checked++;
                    if (wants.test(getBiome(at[0], cy, at[1]))) return new Location(api, at[0] + 0.5, cy, at[1] + 0.5);
                }
            }
        }
        return null;
    }
    public Location locateNearestBiome(Location from, org.bukkit.block.Biome wanted, int radius) { return locateNearestBiome(from, wanted, radius, 4); }
    public Location locateNearestBiome(Location from, org.bukkit.block.Biome wanted, int radius, int step) { return findBiome(from, radius, step, b -> b == wanted); }
    public org.bukkit.util.BiomeSearchResult locateNearestBiome(Location from, int radius, org.bukkit.block.Biome... wanted) { return locateNearestBiome(from, radius, 4, wanted); }
    public Location locateNearestPoi(Location from, io.papermc.paper.entity.poi.PoiType kind, int radius) { return locateNearestPoi(from, kind, radius, io.papermc.paper.entity.poi.PoiType.Occupancy.ANY); }
    public java.util.List<io.papermc.paper.entity.poi.PoiSearchResult> locateAllPoiInRange(Location from, java.util.function.Predicate<io.papermc.paper.entity.poi.PoiType> wants, int radius) { return locateAllPoiInRange(from, wants, radius, io.papermc.paper.entity.poi.PoiType.Occupancy.ANY); }
    public org.bukkit.util.BiomeSearchResult locateNearestBiome(Location from, int radius, int step, org.bukkit.block.Biome... wanted) {
        java.util.Set<org.bukkit.block.Biome> all = wanted == null ? java.util.Set.of() : java.util.Set.of(wanted);
        Location at = findBiome(from, radius, step, all::contains);
        if (at == null) return null;
        org.bukkit.block.Biome found = getBiome(at.getBlockX(), at.getBlockY(), at.getBlockZ());
        return Stub.of(org.bukkit.util.BiomeSearchResult.class, new Object() {
            public org.bukkit.block.Biome getBiome() { return found; }
            public Location getLocation() { return at; }
        });
    }
    public org.bukkit.util.BiomeSearchResult locateNearestBiome(Location from, int radius, int horizontal, int step, org.bukkit.block.Biome... wanted) { return locateNearestBiome(from, radius, step, wanted); }
    public Location locateNearestStructure(Location from, org.bukkit.StructureType kind, int radius, boolean findUnexplored) { return null; }
    public org.bukkit.util.StructureSearchResult locateNearestStructure(Location from, org.bukkit.generator.structure.StructureType kind, int radius, boolean findUnexplored) { return null; }
    public org.bukkit.util.StructureSearchResult locateNearestStructure(Location from, org.bukkit.generator.structure.Structure kind, int radius, boolean findUnexplored) { return null; }
    public boolean hasStructureAt(io.papermc.paper.math.Position at, org.bukkit.generator.structure.Structure kind) { return false; }
    public java.util.Collection<org.bukkit.generator.structure.GeneratedStructure> getStructures(int x, int z) { return List.of(); }
    public java.util.Collection<org.bukkit.generator.structure.GeneratedStructure> getStructures(int x, int z, org.bukkit.generator.structure.Structure kind) { return List.of(); }
    public Location locateNearestPoi(Location from, io.papermc.paper.entity.poi.PoiType kind, int radius, io.papermc.paper.entity.poi.PoiType.Occupancy occupancy) { return null; }
    public java.util.List<io.papermc.paper.entity.poi.PoiSearchResult> locateAllPoiInRange(Location from, java.util.function.Predicate<io.papermc.paper.entity.poi.PoiType> wants, int radius, io.papermc.paper.entity.poi.PoiType.Occupancy occupancy) { return List.of(); }
    public org.bukkit.Raid locateNearestRaid(Location from, int radius) { return null; }
    public org.bukkit.Raid getRaid(int id) { return null; }
    public List<org.bukkit.Raid> getRaids() { return List.of(); }
    public org.bukkit.boss.DragonBattle getEnderDragonBattle() { return null; }

    /** The nearest rod the game would draw a strike to, and where a strike without one lands. */
    public Location findLightningRod(Location at) {
        if (at == null) return null;
        int cx = at.getBlockX(), cy = at.getBlockY(), cz = at.getBlockZ();
        Location best = null;
        double near = Double.MAX_VALUE;
        for (int dx = -16; dx <= 16; dx++) for (int dy = -8; dy <= 16; dy++) for (int dz = -16; dz <= 16; dz++) {
            if (getType(cx + dx, cy + dy, cz + dz) == org.bukkit.Material.LIGHTNING_ROD) {
                double d = dx * dx + dy * dy + dz * dz;
                if (d < near) { near = d; best = new Location(api, cx + dx, cy + dy, cz + dz); }
            }
        }
        return best;
    }
    public Location findLightningTarget(Location at) {
        if (at == null) return null;
        Location rod = findLightningRod(at);
        if (rod != null) return rod;
        return new Location(api, at.getBlockX(), getHighestBlockYAt(at.getBlockX(), at.getBlockZ(), org.bukkit.HeightMap.MOTION_BLOCKING), at.getBlockZ());
    }
    public <T> void spawnParticle(org.bukkit.Particle particle, List<Player> to, Player from, double x, double y, double z, int count, double dx, double dy, double dz, double extra, T data, boolean force) { if (to == null) particle(null, dim, particle, x, y, z, count, dx, dy, dz, extra, data, force); else to.forEach(one -> particle(one.getName(), dim, particle, x, y, z, count, dx, dy, dz, extra, data, force)); }
    public <T> void spawnParticle(org.bukkit.Particle particle, List<Player> to, Player from, double x, double y, double z, int count, double dx, double dy, double dz, double extra, T data) { spawnParticle(particle, to, from, x, y, z, count, dx, dy, dz, extra, data, true); }
    // ---- Numbers, settings and chunk states ----
    private static final boolean[] VOID_DAMAGE = {true, true, true};
    private static final float[] VOID_AMOUNT = {4f, 4f, 4f};
    private static final double[] VOID_OFFSET = {64, 64, 64};
    public boolean isVoidDamageEnabled() { return VOID_DAMAGE[dim]; }
    public void setVoidDamageEnabled(boolean to) { VOID_DAMAGE[dim] = to; }
    public float getVoidDamageAmount() { return VOID_AMOUNT[dim]; }
    public void setVoidDamageAmount(float to) { VOID_AMOUNT[dim] = to; }
    public double getVoidDamageMinBuildHeightOffset() { return VOID_OFFSET[dim]; }
    public void setVoidDamageMinBuildHeightOffset(double to) { VOID_OFFSET[dim] = to; }

    public int getTileEntityCount() {
        int count = 0;
        for (String line : ask("chunks", String.valueOf(dim)).split("\n")) {
            String[] w = line.split(" ");
            if (w.length == 2) count += Game.ask("holders", chunk(Integer.parseInt(w[0]), Integer.parseInt(w[1])), "").split("\n").length;
        }
        return count;
    }
    public int getTickableTileEntityCount() { return getTileEntityCount(); }

    public boolean isPositionLoaded(io.papermc.paper.math.Position at) { return at.isFinite() && isChunkLoaded(at.blockX() >> 4, at.blockZ() >> 4); }
    public org.bukkit.block.Block getBlockAtKey(long key) { return getBlockAt((int) ((key << 38) >> 38), (int) (key >> 52), (int) ((key << 12) >> 38)); }
    public Location getLocationAtKey(long key) { return getBlockAtKey(key).getLocation().add(0.5, 0.5, 0.5); }
    private org.bukkit.Chunk fromKey(long key) { return getChunkAt((int) (key & 0xffffffffL), (int) (key >> 32)); }
    public org.bukkit.Chunk getChunkAt(long key) { return fromKey(key); }
    public org.bukkit.Chunk getChunkAt(long key, boolean generate) { return fromKey(key); }
    public boolean isChunkGenerated(long key) { return isChunkGenerated((int) (key & 0xffffffffL), (int) (key >> 32)); }
    public java.util.Collection<org.bukkit.Chunk> getIntersectingChunks(long from, long to) {
        List<org.bukkit.Chunk> out = new ArrayList<>();
        int x1 = (int) (from & 0xffffffffL), z1 = (int) (from >> 32), x2 = (int) (to & 0xffffffffL), z2 = (int) (to >> 32);
        for (int x = Math.min(x1, x2); x <= Math.max(x1, x2); x++) for (int z = Math.min(z1, z2); z <= Math.max(z1, z2); z++) out.add(getChunkAt(x, z));
        return out;
    }

    public io.papermc.paper.world.chunk.ChunkGenerationState getChunkGenerationState(int x, int z) { return isChunkLoaded(x, z) ? io.papermc.paper.world.chunk.ChunkGenerationState.GENERATED : io.papermc.paper.world.chunk.ChunkGenerationState.NOT_GENERATED; }
    public java.util.concurrent.CompletableFuture<io.papermc.paper.world.chunk.ChunkGenerationState> getChunkGenerationStateAsync(int x, int z) { return java.util.concurrent.CompletableFuture.completedFuture(getChunkGenerationState(x, z)); }
    public void getChunkAtAsync(int x, int z, boolean generate, boolean urgent, java.util.function.Consumer<? super org.bukkit.Chunk> then) { loadChunk(x, z); if (then != null) then.accept(getChunkAt(x, z)); }
    public void getChunksAtAsync(int x1, int z1, int x2, int z2, boolean generate, Runnable done) { for (int x = Math.min(x1, x2); x <= Math.max(x1, x2); x++) for (int z = Math.min(z1, z2); z <= Math.max(z1, z2); z++) loadChunk(x, z); if (done != null) done.run(); }
    public void getChunkAtAsync(int x, int z, org.bukkit.World.ChunkLoadCallback then) { loadChunk(x, z); if (then != null) then.onLoad(getChunkAt(x, z)); }
    public void getChunkAtAsync(Location at, org.bukkit.World.ChunkLoadCallback then) { getChunkAtAsync(at.getBlockX() >> 4, at.getBlockZ() >> 4, then); }
    public void getChunkAtAsync(org.bukkit.block.Block at, org.bukkit.World.ChunkLoadCallback then) { getChunkAtAsync(at.getX() >> 4, at.getZ() >> 4, then); }
    public void getChunkAtAsync(int x, int z, java.util.function.Consumer<? super org.bukkit.Chunk> then) { getChunkAtAsync(x, z, true, false, then); }
    public void getChunkAtAsync(int x, int z, boolean generate, java.util.function.Consumer<? super org.bukkit.Chunk> then) { getChunkAtAsync(x, z, generate, false, then); }
    public void getChunkAtAsync(Location at, java.util.function.Consumer<? super org.bukkit.Chunk> then) { getChunkAtAsync(at.getBlockX() >> 4, at.getBlockZ() >> 4, then); }
    public void getChunkAtAsync(Location at, boolean generate, java.util.function.Consumer<? super org.bukkit.Chunk> then) { getChunkAtAsync(at.getBlockX() >> 4, at.getBlockZ() >> 4, generate, then); }
    public void getChunkAtAsync(org.bukkit.block.Block at, java.util.function.Consumer<? super org.bukkit.Chunk> then) { getChunkAtAsync(at.getX() >> 4, at.getZ() >> 4, then); }
    public void getChunkAtAsync(org.bukkit.block.Block at, boolean generate, java.util.function.Consumer<? super org.bukkit.Chunk> then) { getChunkAtAsync(at.getX() >> 4, at.getZ() >> 4, generate, then); }
    public java.util.concurrent.CompletableFuture<org.bukkit.Chunk> getChunkAtAsyncUrgently(Location at, boolean generate) { return getChunkAtAsync(at, generate); }
    public java.util.concurrent.CompletableFuture<org.bukkit.Chunk> getChunkAtAsyncUrgently(org.bukkit.block.Block at) { return getChunkAtAsync(at); }
    public java.util.concurrent.CompletableFuture<org.bukkit.Chunk> getChunkAtAsyncUrgently(org.bukkit.block.Block at, boolean generate) { return getChunkAtAsync(at, generate); }
    public java.util.concurrent.CompletableFuture<org.bukkit.Chunk> getChunkAtAsyncUrgently(int x, int z, boolean generate) { return getChunkAtAsync(x, z, generate); }
    public java.util.concurrent.CompletableFuture<org.bukkit.Chunk> getChunkAtAsync(Location at, boolean generate, boolean urgent) { return getChunkAtAsync(at, generate); }
    public java.util.concurrent.CompletableFuture<org.bukkit.Chunk> getChunkAtAsync(org.bukkit.block.Block at, boolean generate, boolean urgent) { return getChunkAtAsync(at, generate); }
    public java.util.concurrent.CompletableFuture<org.bukkit.Chunk> getChunkAtAsyncUrgently(io.papermc.paper.math.Position at) { return getChunkAtAsync(at.blockX() >> 4, at.blockZ() >> 4); }
    public java.util.concurrent.CompletableFuture<org.bukkit.Chunk> getChunkAtAsyncUrgently(io.papermc.paper.math.Position at, boolean generate) { return getChunkAtAsync(at.blockX() >> 4, at.blockZ() >> 4, generate); }
    public java.util.concurrent.CompletableFuture<org.bukkit.Chunk> getChunkAtAsync(io.papermc.paper.math.Position at) { return getChunkAtAsync(at.blockX() >> 4, at.blockZ() >> 4); }
    public java.util.concurrent.CompletableFuture<org.bukkit.Chunk> getChunkAtAsync(io.papermc.paper.math.Position at, boolean generate) { return getChunkAtAsync(at.blockX() >> 4, at.blockZ() >> 4, generate); }

    public java.util.Collection<org.bukkit.entity.Player> getPlayersSeeingChunk(org.bukkit.Chunk one) { return getPlayersSeeingChunk(one.getX(), one.getZ()); }
    public java.util.Map<org.bukkit.plugin.Plugin, java.util.Collection<org.bukkit.Chunk>> getPluginChunkTickets() {
        java.util.Map<org.bukkit.plugin.Plugin, java.util.Collection<org.bukkit.Chunk>> out = new java.util.LinkedHashMap<>();
        for (java.util.Map.Entry<String, java.util.Set<org.bukkit.plugin.Plugin>> entry : TICKETS.entrySet()) {
            String[] n = entry.getKey().split(" ");
            if (n[0].equals(String.valueOf(dim))) for (org.bukkit.plugin.Plugin by : entry.getValue()) out.computeIfAbsent(by, k -> new ArrayList<>()).add(getChunkAt(Integer.parseInt(n[1]), Integer.parseInt(n[2])));
        }
        return out;
    }
    public boolean regenerateChunk(int x, int z) { return false; }

    public java.util.Collection<org.bukkit.entity.LivingEntity> getNearbyLivingEntities(Location at, double r) { return getNearbyLivingEntities(at, r, r, r); }
    public java.util.Collection<org.bukkit.entity.LivingEntity> getNearbyLivingEntities(Location at, double r, double y) { return getNearbyLivingEntities(at, r, y, r); }
    public java.util.Collection<org.bukkit.entity.LivingEntity> getNearbyLivingEntities(Location at, double dx, double dy, double dz) { return getNearbyLivingEntities(at, dx, dy, dz, null); }
    public java.util.Collection<org.bukkit.entity.LivingEntity> getNearbyLivingEntities(Location at, double r, java.util.function.Predicate<? super org.bukkit.entity.LivingEntity> may) { return getNearbyLivingEntities(at, r, r, r, may); }
    public java.util.Collection<org.bukkit.entity.LivingEntity> getNearbyLivingEntities(Location at, double r, double y, java.util.function.Predicate<? super org.bukkit.entity.LivingEntity> may) { return getNearbyLivingEntities(at, r, y, r, may); }
    public java.util.Collection<org.bukkit.entity.LivingEntity> getNearbyLivingEntities(Location at, double dx, double dy, double dz, java.util.function.Predicate<? super org.bukkit.entity.LivingEntity> may) {
        List<org.bukkit.entity.LivingEntity> out = new ArrayList<>();
        for (org.bukkit.entity.Entity one : getNearbyEntities(at, dx, dy, dz)) if (one instanceof org.bukkit.entity.LivingEntity live && (may == null || may.test(live))) out.add(live);
        return out;
    }
    public java.util.Collection<Player> getNearbyPlayers(Location at, double r) { return getNearbyPlayers(at, r, r, r); }
    public java.util.Collection<Player> getNearbyPlayers(Location at, double r, double y) { return getNearbyPlayers(at, r, y, r); }
    public java.util.Collection<Player> getNearbyPlayers(Location at, double dx, double dy, double dz) { return getNearbyPlayers(at, dx, dy, dz, null); }
    public java.util.Collection<Player> getNearbyPlayers(Location at, double r, java.util.function.Predicate<? super Player> may) { return getNearbyPlayers(at, r, r, r, may); }
    public java.util.Collection<Player> getNearbyPlayers(Location at, double r, double y, java.util.function.Predicate<? super Player> may) { return getNearbyPlayers(at, r, y, r, may); }
    public java.util.Collection<Player> getNearbyPlayers(Location at, double dx, double dy, double dz, java.util.function.Predicate<? super Player> may) {
        List<Player> out = new ArrayList<>();
        for (org.bukkit.entity.Entity one : getNearbyEntities(at, dx, dy, dz)) if (one instanceof Player p && (may == null || may.test(p))) out.add(p);
        return out;
    }
    public <T extends org.bukkit.entity.Entity> java.util.Collection<T> getNearbyEntitiesByType(Class<? extends T> kind, Location at, double r) { return getNearbyEntitiesByType(kind, at, r, r, r, null); }
    public <T extends org.bukkit.entity.Entity> java.util.Collection<T> getNearbyEntitiesByType(Class<? extends T> kind, Location at, double r, double y) { return getNearbyEntitiesByType(kind, at, r, y, r, null); }
    public <T extends org.bukkit.entity.Entity> java.util.Collection<T> getNearbyEntitiesByType(Class<? extends T> kind, Location at, double dx, double dy, double dz) { return getNearbyEntitiesByType(kind, at, dx, dy, dz, null); }
    public <T extends org.bukkit.entity.Entity> java.util.Collection<T> getNearbyEntitiesByType(Class<? extends T> kind, Location at, double r, java.util.function.Predicate<? super T> may) { return getNearbyEntitiesByType(kind, at, r, r, r, may); }
    public <T extends org.bukkit.entity.Entity> java.util.Collection<T> getNearbyEntitiesByType(Class<? extends T> kind, Location at, double r, double y, java.util.function.Predicate<? super T> may) { return getNearbyEntitiesByType(kind, at, r, y, r, may); }
    @SuppressWarnings("unchecked")
    public <T extends org.bukkit.entity.Entity> java.util.Collection<T> getNearbyEntitiesByType(Class<? extends T> kind, Location at, double dx, double dy, double dz, java.util.function.Predicate<? super T> may) {
        List<T> out = new ArrayList<>();
        for (org.bukkit.entity.Entity one : getNearbyEntities(at, dx, dy, dz)) if (kind.isInstance(one)) { T hit = (T) one; if (may == null || may.test(hit)) out.add(hit); }
        return out;
    }

    public org.bukkit.util.RayTraceResult rayTraceEntities(io.papermc.paper.math.Position from, org.bukkit.util.Vector way, double far, double wider, java.util.function.Predicate<? super org.bukkit.entity.Entity> may) { return rayTraceEntities(new Location(api, from.x(), from.y(), from.z()), way, far, wider, may); }
    public org.bukkit.util.RayTraceResult rayTrace(io.papermc.paper.math.Position from, org.bukkit.util.Vector way, double far, org.bukkit.FluidCollisionMode fluids, boolean solidOnly, double wider, java.util.function.Predicate<? super org.bukkit.entity.Entity> entityMay, java.util.function.Predicate<? super org.bukkit.block.Block> blockMay) {
        org.bukkit.util.RayTraceResult wall = blocks(from.x(), from.y(), from.z(), way, far, fluids != org.bukkit.FluidCollisionMode.NEVER, solidOnly);
        if (wall != null && blockMay != null && !blockMay.test(wall.getHitBlock())) wall = null;
        org.bukkit.util.RayTraceResult one = rayTraceEntities(new Location(api, from.x(), from.y(), from.z()), way, wall == null ? far : wall.getHitPosition().distance(new org.bukkit.util.Vector(from.x(), from.y(), from.z())), wider, entityMay);
        return one != null ? one : wall;
    }
    public org.bukkit.util.RayTraceResult rayTrace(java.util.function.Consumer<io.papermc.paper.raytracing.PositionedRayTraceConfigurationBuilder> setup) {
        final Location[] from = {null};
        final org.bukkit.util.Vector[] way = {null};
        final double[] far = {Double.MAX_VALUE}, wider = {0};
        final org.bukkit.FluidCollisionMode[] fluids = {org.bukkit.FluidCollisionMode.NEVER};
        final boolean[] solid = {false};
        final java.util.function.Predicate<? super org.bukkit.entity.Entity>[] entityMay = new java.util.function.Predicate[1];
        final java.util.function.Predicate<? super org.bukkit.block.Block>[] blockMay = new java.util.function.Predicate[1];
        io.papermc.paper.raytracing.PositionedRayTraceConfigurationBuilder builder = Stub.of(io.papermc.paper.raytracing.PositionedRayTraceConfigurationBuilder.class, new Object() {
            public Object start(Location at) { from[0] = at; return null; }
            public Object direction(org.bukkit.util.Vector to) { way[0] = to; return null; }
            public Object maxDistance(double d) { far[0] = d; return null; }
            public Object fluidCollisionMode(org.bukkit.FluidCollisionMode m) { fluids[0] = m; return null; }
            public Object ignorePassableBlocks(boolean b) { solid[0] = b; return null; }
            public Object raySize(double d) { wider[0] = d; return null; }
            public Object entityFilter(java.util.function.Predicate<? super org.bukkit.entity.Entity> p) { entityMay[0] = p; return null; }
            public Object blockFilter(java.util.function.Predicate<? super org.bukkit.block.Block> p) { blockMay[0] = p; return null; }
        });
        if (setup != null) setup.accept(builder);
        if (from[0] == null || way[0] == null) return null;
        return rayTrace(from[0], way[0], far[0], fluids[0], solid[0], wider[0], entityMay[0], blockMay[0]);
    }
    public boolean lineOfSightExists(Location from, Location to) {
        if (from == null || to == null) return false;
        org.bukkit.util.Vector delta = to.toVector().subtract(from.toVector());
        return rayTraceBlocks(from, delta, delta.length(), org.bukkit.FluidCollisionMode.NEVER, true) == null;
    }
    public boolean hasCollisionsIn(org.bukkit.util.BoundingBox box) {
        for (int x = (int) Math.floor(box.getMinX()); x <= Math.floor(box.getMaxX()); x++)
            for (int y = (int) Math.floor(box.getMinY()); y <= Math.floor(box.getMaxY()); y++)
                for (int z = (int) Math.floor(box.getMinZ()); z <= Math.floor(box.getMaxZ()); z++)
                    if (getType(x, y, z).isSolid()) return true;
        return false;
    }
    public io.papermc.paper.block.fluid.FluidData getFluidData(int x, int y, int z) {
        org.bukkit.Material kind = getType(x, y, z);
        org.bukkit.Fluid fluid = kind == org.bukkit.Material.WATER || kind == org.bukkit.Material.BUBBLE_COLUMN ? org.bukkit.Fluid.WATER : kind == org.bukkit.Material.LAVA ? org.bukkit.Fluid.LAVA : org.bukkit.Fluid.EMPTY;
        int level = fluid == org.bukkit.Fluid.EMPTY || !(kind.createBlockData() instanceof org.bukkit.block.data.Levelled l) ? 0 : Math.min(8, l.getLevel());
        return Stub.of(io.papermc.paper.block.fluid.FluidData.class, new Wet(fluid, level));
    }
    private final class Wet {
        final org.bukkit.Fluid fluid;
        final int level;
        Wet(org.bukkit.Fluid fluid, int level) { this.fluid = fluid; this.level = level; }
        public org.bukkit.Fluid getFluidType() { return fluid; }
        public io.papermc.paper.block.fluid.FluidData clone() { return Stub.of(io.papermc.paper.block.fluid.FluidData.class, new Wet(fluid, level)); }
        public org.bukkit.util.Vector computeFlowDirection(Location at) { return new org.bukkit.util.Vector(); }
        public int getLevel() { return level; }
        public float computeHeight(Location at) { return fluid == org.bukkit.Fluid.EMPTY ? 0 : (8 - level) / 9f; }
        public boolean isSource() { return fluid != org.bukkit.Fluid.EMPTY && level == 0; }
    }

    // ---- Entities, audiences, ticks and time ----
    public <T extends org.bukkit.entity.Entity> T createEntity(Location at, Class<T> kind) { return spawn(at, kind); }
    public <T extends org.bukkit.entity.Entity> T addEntity(T one) { return one; }
    public Iterable<? extends net.kyori.adventure.audience.Audience> audiences() { return getPlayers(); }
    public java.util.Set<String> getListeningPluginChannels() { return java.util.Set.of(); }
    public org.bukkit.generator.BiomeProvider vanillaBiomeProvider() {
        return new org.bukkit.generator.BiomeProvider() {
            @Override public org.bukkit.block.Biome getBiome(org.bukkit.generator.WorldInfo info, int x, int y, int z) { return TitanWorld.this.getBiome(x, y, z); }
            @Override public List<org.bukkit.block.Biome> getBiomes(org.bukkit.generator.WorldInfo info) {
                List<org.bukkit.block.Biome> all = new ArrayList<>();
                for (org.bukkit.block.Biome one : org.bukkit.Registry.BIOME) all.add(one);
                return all;
            }
        };
    }
    public boolean generateTree(Location at, org.bukkit.TreeType kind, org.bukkit.BlockChangeDelegate change) { return generateTree(at, kind); }
    public boolean generateTree(Location at, java.util.Random dice, org.bukkit.TreeType kind, java.util.function.Consumer<? super org.bukkit.block.BlockState> then) { return generateTree(at, kind); }
    public boolean generateTree(Location at, java.util.Random dice, org.bukkit.TreeType kind, java.util.function.Predicate<? super org.bukkit.block.BlockState> may) { return generateTree(at, kind); }

    public io.papermc.paper.world.WorldClock getDefaultClock() {
        try { return io.papermc.paper.registry.RegistryAccess.registryAccess().getRegistry(io.papermc.paper.registry.RegistryKey.WORLD_CLOCK).get(org.bukkit.NamespacedKey.minecraft("overworld")); }
        catch (RuntimeException e) { return null; }
    }
    public long getFullTime(io.papermc.paper.world.WorldClock clock) { return getFullTime(); }
    public void setFullTime(io.papermc.paper.world.WorldClock clock, long to) { setFullTime(to); }
    public <T> T getGameRuleDefault(org.bukkit.GameRule<T> wanted) { return wanted.getDefaultValue(); }
    public List<org.bukkit.generator.BlockPopulator> getPopulators() { return List.of(); }
    public java.util.Set<org.bukkit.FeatureFlag> getFeatureFlags() { return java.util.Set.of(org.bukkit.FeatureFlag.VANILLA, org.bukkit.FeatureFlag.UPDATE_1_20, org.bukkit.FeatureFlag.UPDATE_121); }
    public java.util.Collection<org.bukkit.Material> getInfiniburn() { return environment == World.Environment.NETHER ? java.util.Set.of(org.bukkit.Material.NETHERRACK, org.bukkit.Material.BASALT, org.bukkit.Material.BLACKSTONE, org.bukkit.Material.CRIMSON_NYLIUM, org.bukkit.Material.WARPED_NYLIUM, org.bukkit.Material.SOUL_SOIL, org.bukkit.Material.SOUL_SAND) : java.util.Set.of(); }

    /** The climate of a place, from the biome the world says is there. */
    private double climate(int x, int y, int z, boolean humid) {
        org.bukkit.block.Biome biome = getBiome(x, y, z);
        String key = biome.getKey().getKey();
        double hot = switch (key) {
            case "desert", "badlands", "eroded_badlands", "warm_ocean", "deep_warm_ocean", "savanna", "savanna_plateau", "windswept_savanna" -> 2.0;
            case "jungle", "sparse_jungle", "bamboo_jungle" -> 0.95;
            case "swamp", "mangrove_swamp", "plains", "sunflower_plains", "beach", "forest", "birch_forest", "dark_forest" -> 0.8;
            case "taiga", "snowy_taiga", "snowy_plains", "snowy_beach", "frozen_ocean", "deep_frozen_ocean", "ice_spikes", "grove", "snowy_slopes", "jagged_peaks" -> 0.0;
            default -> environment == World.Environment.NETHER ? 2.0 : environment == World.Environment.THE_END ? 0.5 : 0.8;
        };
        double wet = switch (key) {
            case "desert", "badlands", "eroded_badlands", "savanna", "savanna_plateau", "windswept_savanna" -> 0.0;
            case "jungle", "sparse_jungle", "bamboo_jungle", "swamp", "mangrove_swamp" -> 0.9;
            case "plains", "sunflower_plains", "forest", "birch_forest", "dark_forest", "beach", "ocean", "deep_ocean", "river" -> 0.4;
            default -> 0.5;
        };
        return humid ? wet : hot;
    }
    public double getTemperature(int x, int z) { return getTemperature(x, 64, z); }
    public double getTemperature(int x, int y, int z) { return climate(x, y, z, false); }
    public double getHumidity(int x, int z) { return getHumidity(x, 64, z); }
    public double getHumidity(int x, int y, int z) { return climate(x, y, z, true); }

    public void playSound(net.kyori.adventure.sound.Sound sound, io.papermc.paper.math.Position at) { heard(at.x(), at.y(), at.z(), sound.name().asString(), sound.source(), sound.volume(), sound.pitch()); }
    public <T> void spawnParticle(org.bukkit.Particle particle, List<Player> to, Player from, double x, double y, double z, int count, double dx, double dy, double dz, double extra, double extra2, double extra3, T data, boolean force, org.bukkit.Particle.RandomizationType randomization) { spawnParticle(particle, to, from, x, y, z, count, dx, dy, dz, extra, data, force); }

    @Override public boolean equals(Object other) { return other == this; }
    @Override public int hashCode() { return id.hashCode(); }
    @Override public String toString() { return "TitanWorld{" + name + "}"; }
}
