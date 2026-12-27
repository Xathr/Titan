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
    /** The edge of the world: the game's own, as wide as the world goes, about the middle. */
    public static final class Border {
        public Location getCenter() { return new Location(Host.world.api, 0, 0, 0); }
        public double getSize() { return 59999968; }
        public double getMaxSize() { return 59999968; }
        public double getMaxCenterCoordinate() { return 29999984; }
        public boolean isInside(Location at) { return Math.abs(at.getX()) < 29999984 && Math.abs(at.getZ()) < 29999984; }
        public double getDamageAmount() { return 0.2; }
        public double getDamageBuffer() { return 5; }
        public int getWarningDistance() { return 5; }
        public int getWarningTime() { return 15; }
        public World getWorld() { return Host.world.api; }
    }

    public org.bukkit.NamespacedKey getKey() { return org.bukkit.NamespacedKey.minecraft("overworld"); }
    public net.kyori.adventure.key.Key key() { return getKey(); }

    private final org.bukkit.WorldBorder border = Stub.of(org.bukkit.WorldBorder.class, new Border());
    public org.bukkit.WorldBorder getWorldBorder() { return border; }

    /** A chunk, which to a plugin here is little more than where it is. */
    public static final class TitanChunk {
        final int x, z;
        TitanChunk(int x, int z) { this.x = x; this.z = z; }
        public int getX() { return x; }
        public int getZ() { return z; }
        public World getWorld() { return Host.world.api; }
        public boolean isLoaded() { return true; }
        public boolean isGenerated() { return true; }
        public boolean load() { return true; }
        public boolean load(boolean generate) { return true; }
        public org.bukkit.block.Block getBlock(int bx, int y, int bz) { return new TitanBlock(x * 16 + bx, y, z * 16 + bz).api; }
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
    public java.util.concurrent.CompletableFuture<org.bukkit.Chunk> getChunkAtAsync(Location at) { return getChunkAtAsync(at.getBlockX() >> 4, at.getBlockZ() >> 4); }
    public java.util.concurrent.CompletableFuture<org.bukkit.Chunk> getChunkAtAsync(Location at, boolean generate) { return getChunkAtAsync(at); }
    public java.util.concurrent.CompletableFuture<org.bukkit.Chunk> getChunkAtAsyncUrgently(int x, int z) { return getChunkAtAsync(x, z); }
    public java.util.concurrent.CompletableFuture<org.bukkit.Chunk> getChunkAtAsyncUrgently(Location at) { return getChunkAtAsync(at); }
    public boolean isChunkLoaded(int x, int z) { return true; }
    public boolean isChunkGenerated(int x, int z) { return true; }
    public boolean loadChunk(int x, int z, boolean generate) { return true; }
    public void loadChunk(int x, int z) { }
    public boolean refreshChunk(int x, int z) { return true; }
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
