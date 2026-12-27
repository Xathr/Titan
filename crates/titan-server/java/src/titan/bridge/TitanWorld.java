package titan.bridge;

import java.util.ArrayList;
import java.util.List;
import java.util.UUID;
import org.bukkit.Location;
import org.bukkit.World;
import org.bukkit.entity.Player;

/** The overworld, as plugins see it. */
public final class TitanWorld {
    final World api = Stub.of(World.class, this);
    private final UUID id = UUID.nameUUIDFromBytes("titan:overworld".getBytes(java.nio.charset.StandardCharsets.UTF_8));

    public String getName() { return "world"; }
    public UUID getUID() { return id; }
    public World.Environment getEnvironment() { return World.Environment.NORMAL; }
    public int getMinHeight() { return -64; }
    public int getMaxHeight() { return 320; }
    public List<Player> getPlayers() { return new ArrayList<>(Host.server.getOnlinePlayers()); }
    public Location getSpawnLocation() { return new Location(api, 0, 64, 0); }
    public org.bukkit.block.Block getBlockAt(int x, int y, int z) { return new TitanBlock(x, y, z).api; }
    public org.bukkit.block.Block getBlockAt(Location at) { return getBlockAt(at.getBlockX(), at.getBlockY(), at.getBlockZ()); }
    public org.bukkit.Material getType(int x, int y, int z) { return new TitanBlock(x, y, z).getType(); }
    public org.bukkit.Material getType(Location at) { return getType(at.getBlockX(), at.getBlockY(), at.getBlockZ()); }
    public void setType(int x, int y, int z, org.bukkit.Material to) { Host.backend.setBlock(x, y, z, to.getKey().toString()); }
    public void setType(Location at, org.bukkit.Material to) { setType(at.getBlockX(), at.getBlockY(), at.getBlockZ(), to); }
    public org.bukkit.block.data.BlockData getBlockData(int x, int y, int z) { return new TitanBlock(x, y, z).getBlockData(); }
    public org.bukkit.block.data.BlockData getBlockData(Location at) { return getBlockData(at.getBlockX(), at.getBlockY(), at.getBlockZ()); }
    public void setBlockData(int x, int y, int z, org.bukkit.block.data.BlockData to) { Host.backend.setBlock(x, y, z, to.getAsString()); }
    public void setBlockData(Location at, org.bukkit.block.data.BlockData to) { setBlockData(at.getBlockX(), at.getBlockY(), at.getBlockZ(), to); }
    public long getTime() { return Host.backend.time(); }
    public long getFullTime() { return Host.backend.time(); }
    public void setTime(long to) { Host.backend.command("time set " + Math.floorMod(to, 24000L)); }
    public int getSeaLevel() { return 63; }

    public int getHighestBlockYAt(int x, int z) {
        for (int y = getMaxHeight() - 1; y >= getMinHeight(); y--) {
            String here = Host.backend.block(x, y, z);
            if (here != null && !here.endsWith(":air")) {
                return y;
            }
        }
        return getMinHeight();
    }

    public org.bukkit.block.Block getHighestBlockAt(int x, int z) { return getBlockAt(x, getHighestBlockYAt(x, z), z); }
    public org.bukkit.block.Block getHighestBlockAt(Location at) { return getHighestBlockAt(at.getBlockX(), at.getBlockZ()); }
    public <T> void spawnParticle(org.bukkit.Particle particle, Location at, int count) { Host.backend.particle(particle.getKey().toString(), at.getX(), at.getY(), at.getZ(), count); }
    public <T> void spawnParticle(org.bukkit.Particle particle, double x, double y, double z, int count) { Host.backend.particle(particle.getKey().toString(), x, y, z, count); }
    public void playSound(Location at, org.bukkit.Sound sound, float volume, float pitch) { for (Player p : getPlayers()) p.playSound(at, sound, volume, pitch); }
    public void playSound(Location at, String sound, float volume, float pitch) { for (Player p : getPlayers()) p.playSound(at, sound, volume, pitch); }
    @Override public boolean equals(Object other) { return other == this; }
    @Override public int hashCode() { return id.hashCode(); }
    @Override public String toString() { return "TitanWorld{world}"; }
}
