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
    public void sendMessage(Component text, net.kyori.adventure.chat.ChatType.Bound bound) { sendMessage(text); }
    public void sendMessage(net.kyori.adventure.chat.SignedMessage signed, net.kyori.adventure.chat.ChatType.Bound bound) { sendMessage(signed.message()); }
    public void sendPlainMessage(String text) { sendMessage(text); }
    public void sendRichMessage(String rich) { sendRichMessage(rich, new net.kyori.adventure.text.minimessage.tag.resolver.TagResolver[0]); }
    public void sendRichMessage(String rich, net.kyori.adventure.text.minimessage.tag.resolver.TagResolver... tags) {
        sendMessage(net.kyori.adventure.text.minimessage.MiniMessage.miniMessage().deserialize(rich == null ? "" : rich, tags));
    }
    public void sendRawMessage(String text) { sendMessage(text); }
    public boolean isOp() { return true; }
    // It may do anything, until a plugin says otherwise.
    private org.bukkit.permissions.PermissibleBase perms;
    private org.bukkit.permissions.PermissibleBase perms() { if (perms == null) perms = new org.bukkit.permissions.PermissibleBase(api); return perms; }
    public boolean hasPermission(String permission) { return perms == null || perms.hasPermission(permission); }
    public boolean hasPermission(org.bukkit.permissions.Permission permission) { return perms == null || perms.hasPermission(permission); }
    public boolean isPermissionSet(String permission) { return perms().isPermissionSet(permission); }
    public boolean isPermissionSet(org.bukkit.permissions.Permission permission) { return perms().isPermissionSet(permission); }
    public org.bukkit.permissions.PermissionAttachment addAttachment(org.bukkit.plugin.Plugin plugin) { return perms().addAttachment(plugin); }
    public org.bukkit.permissions.PermissionAttachment addAttachment(org.bukkit.plugin.Plugin plugin, int ticks) { return perms().addAttachment(plugin, ticks); }
    public org.bukkit.permissions.PermissionAttachment addAttachment(org.bukkit.plugin.Plugin plugin, String name, boolean value) { return perms().addAttachment(plugin, name, value); }
    public org.bukkit.permissions.PermissionAttachment addAttachment(org.bukkit.plugin.Plugin plugin, String name, boolean value, int ticks) { return perms().addAttachment(plugin, name, value, ticks); }
    public void removeAttachment(org.bukkit.permissions.PermissionAttachment attachment) { perms().removeAttachment(attachment); }
    public void recalculatePermissions() { if (perms != null) perms.recalculatePermissions(); }
    public java.util.Set<org.bukkit.permissions.PermissionAttachmentInfo> getEffectivePermissions() { return perms().getEffectivePermissions(); }
    public void setOp(boolean to) { throw new UnsupportedOperationException("Cannot change operator status of server console"); }
    public void sendRawMessage(UUID from, String text) { sendMessage(text); }
    public boolean isConversing() { return false; }
    public boolean beginConversation(org.bukkit.conversations.Conversation with) { return false; }
    public void abandonConversation(org.bukkit.conversations.Conversation with) { }
    public void abandonConversation(org.bukkit.conversations.Conversation with, org.bukkit.conversations.ConversationAbandonedEvent why) { }
    public void acceptConversationInput(String text) { }
    private final org.bukkit.command.CommandSender.Spigot spigot = new org.bukkit.command.CommandSender.Spigot() {
        @Override public void sendMessage(net.md_5.bungee.api.chat.BaseComponent one) { TitanConsole.this.sendMessage(one.toLegacyText()); }
        @Override public void sendMessage(net.md_5.bungee.api.chat.BaseComponent... all) { TitanConsole.this.sendMessage(net.md_5.bungee.api.chat.BaseComponent.toLegacyText(all)); }
        @Override public void sendMessage(UUID from, net.md_5.bungee.api.chat.BaseComponent one) { sendMessage(one); }
        @Override public void sendMessage(UUID from, net.md_5.bungee.api.chat.BaseComponent... all) { sendMessage(all); }
    };
    public org.bukkit.command.CommandSender.Spigot spigot() { return spigot; }
    @Override public String toString() { return "TitanConsole"; }
}
