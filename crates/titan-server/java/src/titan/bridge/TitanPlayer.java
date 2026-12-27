package titan.bridge;

import java.util.UUID;
import net.kyori.adventure.text.Component;
import net.kyori.adventure.text.serializer.legacy.LegacyComponentSerializer;
import org.bukkit.Location;
import org.bukkit.Server;
import org.bukkit.World;
import org.bukkit.entity.EntityType;
import org.bukkit.entity.Player;

/** A player in the world, as plugins see one. */
public final class TitanPlayer {
    final String name;
    final UUID uuid;
    final Player api;

    TitanPlayer(String name, UUID uuid) {
        this.name = name;
        this.uuid = uuid;
        this.api = Stub.of(Player.class, this);
    }

    static String plain(Component text) {
        return text == null ? "" : LegacyComponentSerializer.legacySection().serialize(text);
    }

    public String getName() { return name; }
    public UUID getUniqueId() { return uuid; }
    public String getDisplayName() { return name; }
    public String getPlayerListName() { return name; }
    public Component name() { return Component.text(name); }
    public Component displayName() { return Component.text(name); }
    public Component teamDisplayName() { return Component.text(name); }
    public Server getServer() { return Host.server; }
    public EntityType getType() { return EntityType.PLAYER; }
    public Player getPlayer() { return api; }
    public boolean isOnline() { return Host.players.containsKey(uuid); }
    public boolean isValid() { return isOnline(); }
    public boolean isDead() { return false; }
    public boolean isConnected() { return isOnline(); }
    public boolean hasPlayedBefore() { return true; }

    public void sendMessage(String text) { Host.backend.tell(name, text == null ? "" : text); }
    public void sendMessage(String... lines) { for (String l : lines) sendMessage(l); }
    public void sendMessage(UUID from, String text) { sendMessage(text); }
    public void sendMessage(UUID from, String... lines) { sendMessage(lines); }
    public void sendMessage(Component text) { Host.backend.tell(name, plain(text)); }
    public void sendRawMessage(String text) { sendMessage(text); }
    public void sendActionBar(Component text) { sendMessage(text); }
    public void sendPlainMessage(String text) { sendMessage(text); }

    public void kickPlayer(String reason) { Host.backend.kick(name, reason == null ? "" : reason); }
    public void kick() { Host.backend.kick(name, ""); }
    public void kick(Component reason) { Host.backend.kick(name, plain(reason)); }

    public boolean isOp() { return Host.backend.isOp(name); }
    // Until Titan has permissions of its own, an operator may do everything and others what the game lets anyone do.
    public boolean hasPermission(String permission) { return isOp() || Host.allowedByDefault(permission); }
    public boolean hasPermission(org.bukkit.permissions.Permission permission) { return isOp() || permission.getDefault().getValue(false); }
    public boolean isPermissionSet(String permission) { return false; }
    public boolean isPermissionSet(org.bukkit.permissions.Permission permission) { return false; }

    public boolean performCommand(String line) {
        Host.backend.commandAs(name, line);
        return true;
    }

    public void chat(String text) {
        if (text.startsWith("/")) {
            performCommand(text.substring(1));
        } else {
            Host.backend.broadcast("<" + name + "> " + text);
        }
    }

    public World getWorld() { return Host.world.api; }

    public Location getLocation() {
        double[] at = Host.backend.position(name);
        return at == null ? new Location(Host.world.api, 0, 0, 0) : new Location(Host.world.api, at[0], at[1], at[2], (float) at[3], (float) at[4]);
    }

    public Location getEyeLocation() { return getLocation().add(0, 1.62, 0); }

    public boolean teleport(Location to) {
        Host.backend.teleport(name, to.getX(), to.getY(), to.getZ(), to.getYaw(), to.getPitch());
        return true;
    }

    public boolean teleport(Location to, org.bukkit.event.player.PlayerTeleportEvent.TeleportCause cause) { return teleport(to); }

    @Override public boolean equals(Object other) { return other instanceof TitanPlayer p && p.uuid.equals(uuid); }
    @Override public int hashCode() { return uuid.hashCode(); }
    @Override public String toString() { return "TitanPlayer{" + name + "}"; }
}
