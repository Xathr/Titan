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
    @Override public boolean equals(Object other) { return other == this; }
    @Override public int hashCode() { return id.hashCode(); }
    @Override public String toString() { return "TitanWorld{world}"; }
}
