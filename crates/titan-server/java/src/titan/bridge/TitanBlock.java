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
        Material found = name == null ? null : Material.matchMaterial(name);
        return found == null ? Material.AIR : found;
    }

    public int getX() { return x; }
    public int getY() { return y; }
    public int getZ() { return z; }
    public World getWorld() { return world.api; }
    public Location getLocation() { return new Location(world.api, x, y, z); }
    public Material getType() { return soon != null ? getBlockData().getMaterial() : material(Host.backend.block(world.dim, x, y, z)); }
    public void setType(Material to) { Host.backend.setBlock(world.dim, x, y, z, to.getKey().toString()); }
    public void setType(Material to, boolean physics) { setType(to); }
    public org.bukkit.block.PistonMoveReaction getPistonMoveReaction() {
        String how = Host.backend.ask("push", world.dim + " " + x + " " + y + " " + z, "");
        return how.isEmpty() ? org.bukkit.block.PistonMoveReaction.MOVE : org.bukkit.block.PistonMoveReaction.valueOf(how);
    }
    public org.bukkit.block.data.BlockData getBlockData() { String now = soon != null ? soon : Host.backend.blockState(world.dim, x, y, z); return new TitanBlockData(now == null ? "minecraft:air" : now).api; }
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
    public boolean breakNaturally() { Host.backend.command("setblock " + x + " " + y + " " + z + " minecraft:air destroy"); return true; }
    public String translationKey() { return "block.minecraft." + getType().getKey().getKey(); }
    @Override public boolean equals(Object other) { return other instanceof TitanBlock b && b.world == world && b.x == x && b.y == y && b.z == z; }
    @Override public int hashCode() { return (x * 31 + y) * 31 + z; }
    @Override public String toString() { return "TitanBlock{" + x + "," + y + "," + z + "}"; }
}
