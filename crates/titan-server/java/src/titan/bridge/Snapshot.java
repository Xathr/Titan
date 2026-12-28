package titan.bridge;

import org.bukkit.Location;
import org.bukkit.Material;
import org.bukkit.World;
import org.bukkit.block.Block;
import org.bukkit.block.BlockState;
import org.bukkit.block.data.BlockData;

/** A block as it was at one moment (its "state"): a plugin may change the copy, and put it back with `update`. */
public final class Snapshot {
    final TitanBlock block;
    private BlockData data;
    final BlockState api = Stub.of(BlockState.class, this);

    Snapshot(TitanBlock block) {
        this.block = block;
        this.data = block.getBlockData();
    }

    public Block getBlock() { return block.api; }
    public BlockData getBlockData() { return data.clone(); }
    public Material getType() { return data.getMaterial(); }
    public World getWorld() { return block.getWorld(); }
    public int getX() { return block.x; }
    public int getY() { return block.y; }
    public int getZ() { return block.z; }
    public Location getLocation() { return block.getLocation(); }
    public Location getLocation(Location into) { if (into != null) { into.setWorld(getWorld()); into.setX(block.x); into.setY(block.y); into.setZ(block.z); into.setYaw(0); into.setPitch(0); } return into; }
    public org.bukkit.Chunk getChunk() { return block.getChunk(); }
    public byte getLightLevel() { return block.getLightLevel(); }
    public void setBlockData(BlockData to) { data = to.clone(); }
    public void setType(Material to) { data = to.createBlockData(); }
    public boolean isPlaced() { return true; }
    public byte getRawData() { return 0; }
    public BlockState copy() { Snapshot other = new Snapshot(block); other.data = data.clone(); return other.api; }
    public boolean update() { return update(false, true); }
    public boolean update(boolean force) { return update(force, true); }

    /** Puts the copy back. Unless forced, only where the block is still the kind it was. */
    public boolean update(boolean force, boolean physics) {
        if (!force && block.getType() != data.getMaterial()) {
            return false;
        }
        block.setBlockData(data);
        return true;
    }

    @Override public boolean equals(Object other) { return other instanceof Snapshot s && s.block.equals(block) && s.data.equals(data); }
    @Override public int hashCode() { return block.hashCode(); }
    @Override public String toString() { return "Snapshot{" + block + " " + data.getAsString() + "}"; }
}
