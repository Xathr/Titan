package titan.bridge;

import java.util.ArrayList;
import java.util.List;
import java.util.UUID;
import net.kyori.adventure.text.Component;
import net.kyori.adventure.text.serializer.gson.GsonComponentSerializer;
import net.kyori.adventure.text.serializer.legacy.LegacyComponentSerializer;
import org.bukkit.block.Block;
import org.bukkit.block.BlockState;
import org.bukkit.entity.Entity;
import org.bukkit.entity.Projectile;
import org.bukkit.event.Cancellable;
import org.bukkit.event.Event;

/**
 * What happens in the world that plugins may listen for, made into the events they know: each comes
 * with words about it (see {@code heard.rs}). "no" if a plugin would have it not happen, "=" and
 * what is to come of it instead, or nothing.
 */
final class News {
    private News() { }

    private static String out(Event event) {
        Host.plugins.callEvent(event);
        return event instanceof Cancellable c && c.isCancelled() ? "no" : null;
    }

    private static TitanWorld world(String dim) { return Host.worlds[Math.max(0, Math.min(2, Integer.parseInt(dim)))]; }
    private static Block block(TitanWorld in, String[] w, int i) { return new TitanBlock(in, Integer.parseInt(w[i]), Integer.parseInt(w[i + 1]), Integer.parseInt(w[i + 2])).api; }
    private static String after(String about) { int at = about.indexOf('\n'); return at < 0 ? "" : about.substring(at + 1); }
    private static double d(String s) { return Double.parseDouble(s); }
    /** Bytes written as pairs of hex digits, as {@code heard.rs} sends them. */
    private static byte[] hex(String text) {
        byte[] out = new byte[text.length() / 2];
        for (int i = 0; i < out.length; i++) {
            out[i] = (byte) Integer.parseInt(text.substring(i * 2, i * 2 + 2), 16);
        }
        return out;
    }
    private static String command(String line) { return line.startsWith("/") ? line.substring(1) : line; }

    /** What a player does, the first word being who they are. */
    static String of(TitanPlayer player, String what, String[] w, String about) {
        org.bukkit.entity.Player api = player.api;
        switch (what) {
            case "held": return out(new org.bukkit.event.player.PlayerItemHeldEvent(api, Integer.parseInt(w[1]), Integer.parseInt(w[2])));
            case "sneak": out(new org.bukkit.event.player.PlayerToggleSneakEvent(api, w[1].equals("true"))); return null;
            case "sprint": out(new org.bukkit.event.player.PlayerToggleSprintEvent(api, w[1].equals("true"))); return null;
            case "mode": return out(new org.bukkit.event.player.PlayerGameModeChangeEvent(api, org.bukkit.GameMode.getByValue(Integer.parseInt(w[1])), org.bukkit.event.player.PlayerGameModeChangeEvent.Cause.UNKNOWN, null));
            case "eat": return out(new org.bukkit.event.player.PlayerItemConsumeEvent(api, Items.api(Items.read(after(about))), w[1].equals("true") ? org.bukkit.inventory.EquipmentSlot.OFF_HAND : org.bukkit.inventory.EquipmentSlot.HAND));
            case "food": {
                var event = new org.bukkit.event.entity.FoodLevelChangeEvent(api, Integer.parseInt(w[1]), player.inventory.getItemInMainHand());
                return out(event) != null ? "no" : "=" + event.getFoodLevel();
            }
            case "swap": return out(new org.bukkit.event.player.PlayerSwapHandItemsEvent(api, player.inventory.getItemInOffHand(), player.inventory.getItemInMainHand()));
            case "kick": {
                var words = LegacyComponentSerializer.legacySection();
                var event = new org.bukkit.event.player.PlayerKickEvent(api, words.deserialize(after(about)), Component.text(player.name + " left the game"), org.bukkit.event.player.PlayerKickEvent.Cause.UNKNOWN);
                return out(event) != null ? "no" : "=" + words.serialize(event.reason());
            }
            case "to_bed": {
                var event = new org.bukkit.event.player.PlayerBedEnterEvent(api, block(player.world(), w, 1), org.bukkit.event.player.PlayerBedEnterEvent.BedEnterResult.OK, null);
                return out(event);
            }
            case "got_up": return out(new org.bukkit.event.player.PlayerBedLeaveEvent(api, block(player.world(), w, 1), true));
            case "stop_using_item": return out(new io.papermc.paper.event.player.PlayerStopUsingItemEvent(api, Items.api(Items.read(after(about))), 0));
            case "launch_projectile": return out(new com.destroystokyo.paper.event.player.PlayerLaunchProjectileEvent(api, Items.api(Items.read(after(about))), Stub.of(org.bukkit.entity.Projectile.class, new Creature(-1, w[1], api.getLocation().getX(), api.getLocation().getY(), api.getLocation().getZ()))));
            case "fail_move": {
                org.bukkit.Location from = new org.bukkit.Location(player.world().api, d(w[1]), d(w[2]), d(w[3]));
                org.bukkit.Location to = new org.bukkit.Location(player.world().api, d(w[4]), d(w[5]), d(w[6]));
                return out(new io.papermc.paper.event.player.PlayerFailMoveEvent(api, io.papermc.paper.event.player.PlayerFailMoveEvent.FailReason.MOVED_WRONGLY, true, false, from, to));
            }
            case "velocity": return out(new org.bukkit.event.player.PlayerVelocityEvent(api, new org.bukkit.util.Vector(d(w[1]), d(w[2]), d(w[3]))));
            case "shear_block": return out(new io.papermc.paper.event.block.PlayerShearBlockEvent(api, block(player.world(), w, 2), player.inventory.getItemInMainHand(), org.bukkit.inventory.EquipmentSlot.HAND, new ArrayList<>()));
            case "anvil_damaged": return out(new com.destroystokyo.paper.event.block.AnvilDamagedEvent(Windows.real(player).api, block(player.world(), w, 2).getBlockData()));
            case "channel_register": {
                if (player.channels.add(w[1])) out(new org.bukkit.event.player.PlayerRegisterChannelEvent(api, w[1]));
                return null;
            }
            case "channel_unregister": {
                if (player.channels.remove(w[1])) out(new org.bukkit.event.player.PlayerUnregisterChannelEvent(api, w[1]));
                return null;
            }
            case "plugin_message": {
                // (No PluginMessageEvent in this Paper API: the messenger dispatches to listeners, and
                // "no" keeps Host.pluginMessage from dispatching the same bytes a second time.)
                Host.server.getMessenger().dispatchIncomingMessage(api, w[1], hex(after(about)));
                return "no";
            }
            default: return null;
        }
    }

    /** Who asks after the server. */
    public static final class Asker {
        private final java.net.InetSocketAddress from;
        private final int protocol;
        Asker(java.net.InetSocketAddress from, int protocol) { this.from = from; this.protocol = protocol; }
        public java.net.SocketAddress getSocketAddress() { return from; }
        public java.net.InetSocketAddress getAddress() { return from; }
        public int getProtocolVersion() { return protocol; }
        public java.net.InetSocketAddress getVirtualHost() { return null; }
        public boolean isLegacy() { return false; }
    }

    /** What happens with no player to it. */
    static String of(String what, String[] w, String about) {
        switch (what) {
            case "console": {
                var event = new org.bukkit.event.server.ServerCommandEvent(Host.console.api, after(about));
                return out(event) != null ? "no" : "=" + event.getCommand();
            }
            case "ping": return ping(w, after(about).split("\n", 2));
            case "sky": {
                org.bukkit.World world = Host.worlds[0].api;
                return out(w[0].equals("true") ? new org.bukkit.event.weather.ThunderChangeEvent(world, w[1].equals("true"), org.bukkit.event.weather.ThunderChangeEvent.Cause.UNKNOWN) : new org.bukkit.event.weather.WeatherChangeEvent(world, w[1].equals("true"), org.bukkit.event.weather.WeatherChangeEvent.Cause.UNKNOWN));
            }
            case "born": {
                Entity it = Being.of(w[0]);
                if (it == null) return null;
                if (w.length > 1 && !w[1].isEmpty() && More.HEARD.contains("com.destroystokyo.paper.event.entity.PreCreatureSpawnEvent") && it instanceof org.bukkit.entity.LivingEntity
                    && out(new com.destroystokyo.paper.event.entity.PreCreatureSpawnEvent(it.getLocation(), it.getType(), org.bukkit.event.entity.CreatureSpawnEvent.SpawnReason.valueOf(w[1]))) != null) return "no";
                if (w.length > 1 && !w[1].isEmpty() && it instanceof org.bukkit.entity.LivingEntity living && out(new org.bukkit.event.entity.CreatureSpawnEvent(living, org.bukkit.event.entity.CreatureSpawnEvent.SpawnReason.valueOf(w[1]))) != null) return "no";
                return out(new com.destroystokyo.paper.event.entity.EntityAddToWorldEvent(it, it.getWorld()));
            }
            case "launch": return Being.of(w[0]) instanceof Projectile one ? out(new org.bukkit.event.entity.ProjectileLaunchEvent(one)) : null;
            case "land": {
                TitanWorld in = world(w[0]);
                Creature it = new Creature(Integer.parseInt(w[1]), w[2], Double.parseDouble(w[3]), Double.parseDouble(w[4]), Double.parseDouble(w[5]));
                it.in = in;
                it.shooter = Being.of(w[6]) instanceof org.bukkit.projectiles.ProjectileSource by ? by : null;
                if (!(it.api instanceof Projectile thrown)) return null;
                Entity victim = w[7].equals("-1") ? null : Being.of(w[7]);
                return out(new org.bukkit.event.entity.ProjectileHitEvent(thrown, victim, w.length > 10 ? block(in, w, 8) : null, null));
            }
            case "decay": return out(new org.bukkit.event.block.LeavesDecayEvent(block(world(w[0]), w, 1)));
            case "form", "grow", "spread", "fade": {
                TitanWorld in = world(w[0]);
                Block at = block(in, w, 1);
                BlockState after = TitanBlock.placed(in, at.getX(), at.getY(), at.getZ(), w[4]).getState();
                return out(switch (what) {
                    case "form" -> new org.bukkit.event.block.BlockFormEvent(at, after);
                    case "spread" -> new org.bukkit.event.block.BlockSpreadEvent(at, block(in, w, 5), after);
                    case "fade" -> new org.bukkit.event.block.BlockFadeEvent(at, after);
                    default -> new org.bukkit.event.block.BlockGrowEvent(at, after);
                });
            }
            case "chunks_in", "chunks_out": {
                for (int i = 0; i + 2 < w.length; i += 3) {
                    org.bukkit.Chunk chunk = world(w[i]).api.getChunkAt(Integer.parseInt(w[i + 1]), Integer.parseInt(w[i + 2]));
                    Host.plugins.callEvent(what.equals("chunks_in") ? new org.bukkit.event.world.ChunkLoadEvent(chunk, false) : new org.bukkit.event.world.ChunkUnloadEvent(chunk));
                    if (what.equals("chunks_in") && More.HEARD.contains("org.bukkit.event.world.EntitiesLoadEvent")) Host.plugins.callEvent(new org.bukkit.event.world.EntitiesLoadEvent(chunk, List.of(chunk.getEntities())));
                    if (what.equals("chunks_out") && More.HEARD.contains("org.bukkit.event.world.EntitiesUnloadEvent")) Host.plugins.callEvent(new org.bukkit.event.world.EntitiesUnloadEvent(chunk, List.of(chunk.getEntities())));
                }
                return null;
            }
            case "knockback": {
                Entity it = Being.of(w[1]);
                return it == null ? null : out(new io.papermc.paper.event.entity.EntityKnockbackEvent(it, io.papermc.paper.event.entity.EntityKnockbackEvent.Cause.UNKNOWN, new org.bukkit.util.Vector(d(w[3]), d(w[4]), d(w[5]))));
            }
            case "entity_move": {
                if (!(Being.of(w[1]) instanceof org.bukkit.entity.LivingEntity it)) return null;
                TitanWorld in = world(w[0]);
                return out(new io.papermc.paper.event.entity.EntityMoveEvent(it, new org.bukkit.Location(in.api, d(w[2]), d(w[3]), d(w[4])), new org.bukkit.Location(in.api, d(w[5]), d(w[6]), d(w[7]))));
            }
            case "air_change": {
                Entity it = Being.of(w[1]);
                return it == null ? null : out(new org.bukkit.event.entity.EntityAirChangeEvent(it, Integer.parseInt(w[2])));
            }
            case "broadcast": {
                java.util.Set<org.bukkit.command.CommandSender> to = new java.util.HashSet<>(org.bukkit.Bukkit.getOnlinePlayers());
                to.add(Host.console.api);
                var event = new org.bukkit.event.server.BroadcastMessageEvent(!Host.server.isPrimaryThread(), after(about), to);
                return out(event) != null ? "no" : "=" + event.getMessage().replace("\n", " ");
            }
            case "command_preprocess": {
                // (For the console, ServerCommandEvent has already been called of the line in "console".)
                if (w[0].isEmpty()) return null;
                TitanPlayer player = Host.players.get(UUID.fromString(w[0]));
                if (player == null) return null;
                var event = new org.bukkit.event.player.PlayerCommandPreprocessEvent(player.api, "/" + after(about));
                return out(event) != null ? "no" : "=" + command(event.getMessage());
            }
            case "server_load":
                return out(new org.bukkit.event.server.ServerLoadEvent(org.bukkit.event.server.ServerLoadEvent.LoadType.STARTUP));
            default: return null;
        }
    }

    private static String ping(String[] w, String[] said) {
        int protocol = Integer.parseInt(w[4]);
        var from = new java.net.InetSocketAddress(w[0], Integer.parseInt(w[1]));
        var event = new com.destroystokyo.paper.event.server.PaperServerListPingEvent(Stub.of(com.destroystokyo.paper.network.StatusClient.class, new Asker(from, protocol)), GsonComponentSerializer.gson().deserialize(said[1]), Integer.parseInt(w[2]), Integer.parseInt(w[3]), said[0], protocol, Host.server.getServerIcon(), null);
        List<String> before = new ArrayList<>();
        for (org.bukkit.entity.Player one : org.bukkit.Bukkit.getOnlinePlayers()) {
            if (before.size() == 12) break;
            event.getListedPlayers().add(new com.destroystokyo.paper.event.server.PaperServerListPingEvent.ListedPlayerInfo(one.getName(), one.getUniqueId()));
            before.add(one.getName());
        }
        if (out(event) != null) return "no";
        String icon = event.getServerIcon() == null || event.getServerIcon().getData() == null ? "" : event.getServerIcon().getData();
        StringBuilder answer = new StringBuilder().append(event.getNumPlayers()).append(' ').append(event.getMaxPlayers()).append(' ').append(event.getProtocolVersion()).append(' ').append(event.shouldHidePlayers() ? 0 : 1);
        answer.append('\n').append(event.getVersion().replace('\n', ' ')).append('\n').append(GsonComponentSerializer.gson().serialize(event.motd()).replace("\n", "\\n")).append('\n').append(icon);
        for (var one : event.getListedPlayers()) answer.append('\n').append(one.id()).append(' ').append(one.name().replace('\n', ' '));
        return answer.toString();
    }
}
