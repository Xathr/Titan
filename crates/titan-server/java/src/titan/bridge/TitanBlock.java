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
    public Material getType() { return material(Host.backend.block(world.dim, x, y, z)); }
    public void setType(Material to) { Host.backend.setBlock(world.dim, x, y, z, to.getKey().toString()); }
    public void setType(Material to, boolean physics) { setType(to); }
    public org.bukkit.block.data.BlockData getBlockData() { String now = Host.backend.blockState(world.dim, x, y, z); return new TitanBlockData(now == null ? "minecraft:air" : now).api; }
    public void setBlockData(org.bukkit.block.data.BlockData to) { Host.backend.setBlock(world.dim, x, y, z, to.getAsString()); }
    public void setBlockData(org.bukkit.block.data.BlockData to, boolean physics) { setBlockData(to); }
    public boolean isEmpty() { return getType() == Material.AIR; }
    public boolean isLiquid() { Material m = getType(); return m == Material.WATER || m == Material.LAVA; }
    public boolean isSolid() { return !isEmpty() && !isLiquid(); }
    public Block getRelative(int dx, int dy, int dz) { return new TitanBlock(world, x + dx, y + dy, z + dz).api; }
    public Block getRelative(BlockFace face) { return getRelative(face, 1); }
    public Block getRelative(BlockFace face, int far) { return getRelative(face.getModX() * far, face.getModY() * far, face.getModZ() * far); }
    public boolean breakNaturally() { Host.backend.command("setblock " + x + " " + y + " " + z + " minecraft:air destroy"); return true; }
    public String translationKey() { return "block.minecraft." + getType().getKey().getKey(); }
    @Override public boolean equals(Object other) { return other instanceof TitanBlock b && b.world == world && b.x == x && b.y == y && b.z == z; }
    @Override public int hashCode() { return (x * 31 + y) * 31 + z; }
    @Override public String toString() { return "TitanBlock{" + x + "," + y + "," + z + "}"; }
}
