package titan.bridge;

import java.util.UUID;
import net.kyori.adventure.text.Component;
import org.bukkit.Server;
import org.bukkit.command.ConsoleCommandSender;

/** The console, for commands typed there and for plugins that write to it. */
public final class TitanConsole {
    final ConsoleCommandSender api = Stub.of(ConsoleCommandSender.class, this);

    public String getName() { return "CONSOLE"; }
    public Component name() { return Component.text("CONSOLE"); }
    public Server getServer() { return Host.server; }
    public void sendMessage(String text) { Host.backend.log(0, text == null ? "" : text); }
    public void sendMessage(String... lines) { for (String l : lines) sendMessage(l); }
    public void sendMessage(UUID from, String text) { sendMessage(text); }
    public void sendMessage(UUID from, String... lines) { sendMessage(lines); }
    public void sendMessage(Component text) { sendMessage(TitanPlayer.plain(text)); }
    public void sendRawMessage(String text) { sendMessage(text); }
    public boolean isOp() { return true; }
    public boolean hasPermission(String permission) { return true; }
    public boolean hasPermission(org.bukkit.permissions.Permission permission) { return true; }
    public boolean isPermissionSet(String permission) { return true; }
    @Override public String toString() { return "TitanConsole"; }
}
