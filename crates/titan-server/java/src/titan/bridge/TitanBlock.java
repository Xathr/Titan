package titan.bridge;

import org.bukkit.Location;
import org.bukkit.Material;
import org.bukkit.World;
import org.bukkit.block.Block;
import org.bukkit.block.BlockFace;

/** One block of the overworld, as plugins see it: where it is, what it is, and changing it. */
public final class TitanBlock {
    final TitanWorld world;
    final int x, y, z;
    final Block api = Stub.of(Block.class, this);

    /** What the block is about to be, while plugins are asked whether it may: told of instead of what is there. */
    private String soon;

    /** A block as it will be once placed. */
    static TitanBlock placed(TitanWorld world, int x, int y, int z, String block) {
        TitanBlock out = new TitanBlock(world, x, y, z);
        out.soon = Host.backend.defaultState(block.contains(":") ? block : "minecraft:" + block);
        return out;
    }

    TitanBlock(int x, int y, int z) {
        this(Host.world, x, y, z);
    }

    TitanBlock(TitanWorld world, int x, int y, int z) {
        this.world = world;
        this.x = x;
        this.y = y;
        this.z = z;
    }

    static Material material(String name) {
        return States.named(name);
    }

    public int getX() { return x; }
    public int getY() { return y; }
    public int getZ() { return z; }
    public World getWorld() { return world.api; }
    public Location getLocation() { return new Location(world.api, x, y, z); }
    public Material getType() { return soon != null ? getBlockData().getMaterial() : States.kind(Host.backend.stateAt(world.dim, x, y, z)); }
    public void setType(Material to) { Host.backend.setBlock(world.dim, x, y, z, to.getKey().toString()); }
    public void setType(Material to, boolean physics) { setType(to); }
    public org.bukkit.block.PistonMoveReaction getPistonMoveReaction() {
        String how = Host.backend.ask("push", world.dim + " " + x + " " + y + " " + z, "");
        return how.isEmpty() ? org.bukkit.block.PistonMoveReaction.MOVE : org.bukkit.block.PistonMoveReaction.valueOf(how);
    }
    public org.bukkit.block.data.BlockData getBlockData() { String now = soon != null ? soon : States.text(Host.backend.stateAt(world.dim, x, y, z)); return new TitanBlockData(now == null ? "minecraft:air" : now).api; }
    public void setBlockData(org.bukkit.block.data.BlockData to) { Host.backend.setBlock(world.dim, x, y, z, to.getAsString()); }
    public void setBlockData(org.bukkit.block.data.BlockData to, boolean physics) { setBlockData(to); }
    public boolean isEmpty() { return getType() == Material.AIR; }
    public boolean isLiquid() { Material m = getType(); return m == Material.WATER || m == Material.LAVA; }
    public boolean isSolid() { return !isEmpty() && !isLiquid(); }
    public Block getRelative(int dx, int dy, int dz) { return new TitanBlock(world, x + dx, y + dy, z + dz).api; }
    public Block getRelative(BlockFace face) { return getRelative(face, 1); }
    public Block getRelative(BlockFace face, int far) { return getRelative(face.getModX() * far, face.getModY() * far, face.getModZ() * far); }
    public org.bukkit.block.BlockState getState() { return new Snapshot(this).api; }
    public org.bukkit.block.BlockState getState(boolean snapshot) { return getState(); }
    public Block getBlock() { return api; }
    public org.bukkit.block.BlockState copy() { return getState(); }
    public org.bukkit.block.BlockState copy(Location at) { return at == null ? null : at.getBlock().getState(); }
    public boolean update() { return true; }
    public boolean update(boolean force) { return update(); }
    public boolean update(boolean force, boolean physics) { return update(); }
    public boolean isPlaced() { return true; }
    public org.bukkit.Chunk getChunk() { return world.getChunkAt(x >> 4, z >> 4); }
    /** The light at the block, as "sky block"; nothing where the server has not worked it out. */
    private int light(int which) {
        String[] got = Host.backend.ask("light", world.dim + " " + x + " " + y + " " + z, "").split(" ");
        try { return got.length == 2 ? Integer.parseInt(got[which]) : 0; } catch (NumberFormatException e) { return 0; }
    }
    public byte getLightFromSky() { return (byte) light(0); }
    public byte getLightFromBlocks() { return (byte) light(1); }
    public byte getLightLevel() { return (byte) Math.max(light(0), light(1)); }
    public org.bukkit.block.Biome getBiome() { return world.getBiome(x, y, z); }
    public org.bukkit.block.Biome getComputedBiome() { return getBiome(); }
    public byte getData() { return 0; }
    public BlockFace getFace(Block other) {
        for (BlockFace face : BlockFace.values()) {
            if (x + face.getModX() == other.getX() && y + face.getModY() == other.getY() && z + face.getModZ() == other.getZ()) {
                return face;
            }
        }
        return null;
    }
    private static final Kept.Places PINNED = new Kept.Places();
    public void setMetadata(String key, org.bukkit.metadata.MetadataValue value) { PINNED.at(world.dim, x, y, z, true).set(key, value); }
    public java.util.List<org.bukkit.metadata.MetadataValue> getMetadata(String key) { Kept kept = PINNED.at(world.dim, x, y, z, false); return kept == null ? new java.util.ArrayList<>() : kept.get(key); }
    public boolean hasMetadata(String key) { Kept kept = PINNED.at(world.dim, x, y, z, false); return kept != null && kept.has(key); }
    public void removeMetadata(String key, org.bukkit.plugin.Plugin plugin) { Kept kept = PINNED.at(world.dim, x, y, z, false); if (kept != null) kept.remove(key, plugin); }
    private String place() { return Game.place(world.dim, x, y, z); }
    public java.util.Collection<org.bukkit.inventory.ItemStack> getDrops() { return getDrops(null, null); }
    public java.util.Collection<org.bukkit.inventory.ItemStack> getDrops(org.bukkit.inventory.ItemStack tool) { return getDrops(tool, null); }
    public java.util.Collection<org.bukkit.inventory.ItemStack> getDrops(org.bukkit.inventory.ItemStack tool, org.bukkit.entity.Entity by) {
        java.util.List<org.bukkit.inventory.ItemStack> out = new java.util.ArrayList<>();
        for (String line : Game.ask("drops", place(), Slots.nothing(tool) ? "" : Items.of(tool).text()).split("\n")) {
            org.bukkit.inventory.ItemStack one = line.isEmpty() ? null : Items.api(Items.read(line));
            if (one != null) out.add(one);
        }
        return out;
    }
    public boolean breakNaturally() { return Game.run(world.dim, "setblock " + x + " " + y + " " + z + " minecraft:air destroy").worked(); }
    public boolean breakNaturally(org.bukkit.inventory.ItemStack tool) { return breakNaturally(tool, true); }
    public boolean breakNaturally(boolean effect) { return breakNaturally(); }
    public boolean breakNaturally(boolean effect, boolean xp) { return breakNaturally(); }
    public boolean breakNaturally(org.bukkit.inventory.ItemStack tool, boolean effect) {
        if (isEmpty()) return false;
        java.util.Collection<org.bukkit.inventory.ItemStack> drops = getDrops(tool);
        setType(Material.AIR);
        drops.forEach(one -> world.dropItemNaturally(getLocation(), one));
        return true;
    }
    public boolean breakNaturally(org.bukkit.inventory.ItemStack tool, boolean effect, boolean xp) { return breakNaturally(tool, effect); }
    public boolean breakNaturally(org.bukkit.inventory.ItemStack tool, boolean effect, boolean xp, boolean drop) {
        if (!drop) {
            setType(Material.AIR);
            return true;
        }
        return breakNaturally(tool, effect);
    }
    public boolean isPreferredTool(org.bukkit.inventory.ItemStack tool) { return !getDrops(tool).isEmpty(); }
    public boolean isValidTool(org.bukkit.inventory.ItemStack tool) { return !getDrops(tool).isEmpty(); }
    public boolean isBlockPowered() { return "1".equals(Game.ask("powered", place(), "")); }
    public boolean isBlockIndirectlyPowered() { return isBlockPowered(); }
    private boolean facePowered(BlockFace face) {
        return face != null && "1".equals(Game.ask("powered", world.dim + " " + (x + face.getModX()) + " " + (y + face.getModY()) + " " + (z + face.getModZ()), ""));
    }
    public boolean isBlockFacePowered(BlockFace face) { return facePowered(face); }
    public boolean isBlockFaceIndirectlyPowered(BlockFace face) { return facePowered(face); }
    public int getBlockPower() { return isBlockPowered() ? 15 : 0; }
    public int getBlockPower(BlockFace face) { return isBlockFacePowered(face) ? 15 : 0; }
    public Location getLocation(Location into) { if (into != null) { into.set(x, y, z); into.setWorld(world.api); } return into; }
    public void setBiome(org.bukkit.block.Biome to) { world.setBiome(x, y, z, to); }
    public boolean isBurnable() { return getType().isBurnable(); }
    public boolean isBuildable() { return getType().isSolid(); }
    public boolean isReplaceable() { return new TitanServer.GameTag("block", org.bukkit.NamespacedKey.minecraft("replaceable")).isTagged(getType()); }
    public boolean isCollidable() { return getType().isCollidable(); }
    public boolean isSuffocating() { return getType().isOccluding(); }
    public boolean isPassable() { return !getType().isCollidable(); }
    public boolean canPlace(org.bukkit.block.data.BlockData what) { return isReplaceable(); }
    public boolean applyBoneMeal(BlockFace face) { return false; }
    public String getTranslationKey() { return translationKey(); }
    public org.bukkit.SoundGroup getBlockSoundGroup() { return getBlockData().getSoundGroup(); }
    public org.bukkit.util.BoundingBox getBoundingBox() { return isPassable() ? new org.bukkit.util.BoundingBox() : new org.bukkit.util.BoundingBox(x, y, z, x + 1, y + 1, z + 1); }
    public org.bukkit.util.VoxelShape getCollisionShape() { return getBlockData().getCollisionShape(getLocation()); }
    public void tick() { /* Nothing to schedule on a block without a backing tick queue. */ }
    public void fluidTick() { /* Nothing to schedule on a fluid without a backing tick queue. */ }
    public void randomTick() { /* Nothing to schedule on a block without a backing tick queue. */ }
    public float getBreakSpeed(org.bukkit.entity.Player who) { return 1.0f; }
    public org.bukkit.util.RayTraceResult rayTrace(Location from, org.bukkit.util.Vector way, double far, org.bukkit.FluidCollisionMode fluids) { org.bukkit.util.RayTraceResult hit = world.rayTraceBlocks(from, way, far, fluids, false); return hit != null && api.equals(hit.getHitBlock()) ? hit : null; }
    public double getTemperature() { return 0.8; }
    public double getHumidity() { return 0.4; }
    public String translationKey() { return "block.minecraft." + getType().getKey().getKey(); }
    @Override public boolean equals(Object other) { return other instanceof TitanBlock b && b.world == world && b.x == x && b.y == y && b.z == z; }
    @Override public int hashCode() { return (x * 31 + y) * 31 + z; }
    @Override public String toString() { return "TitanBlock{" + x + "," + y + "," + z + "}"; }
}
