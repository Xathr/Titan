package titan.bridge;

import java.io.File;
import java.util.HashMap;
import java.util.Map;
import java.util.UUID;
import java.util.concurrent.ConcurrentHashMap;
import java.util.logging.Handler;
import java.util.logging.Level;
import java.util.logging.LogRecord;
import java.util.logging.Logger;
import org.bukkit.Bukkit;
import org.bukkit.command.Command;
import org.bukkit.command.CommandSender;
import org.bukkit.World;
import org.bukkit.command.SimpleCommandMap;
import org.bukkit.event.player.AsyncPlayerChatEvent;
import org.bukkit.event.player.PlayerCommandPreprocessEvent;
import org.bukkit.event.player.PlayerJoinEvent;
import org.bukkit.event.player.PlayerQuitEvent;
import org.bukkit.event.server.ServerLoadEvent;
import org.bukkit.plugin.Plugin;

/**
 * Where Titan and Java plugins meet. Titan calls the static methods here (start, tick, a player
 * joined, a command was typed); plugins reach Titan through {@link Backend}. Everything Titan
 * calls is done one at a time, as plugins expect of the game's main thread.
 */
public final class Host {
    static Backend backend;
    static TitanServer serverImpl;
    static org.bukkit.Server server;
    static Plugins plugins;
    static Scheduler scheduler;
    static TitanConsole console;
    /** The overworld, and all three dimensions with it first. */
    static TitanWorld world;
    static TitanWorld[] worlds;
    /** Extra named worlds made by plugins, by lowercased name. */
    static final Map<String, TitanWorld> extraWorlds = new ConcurrentHashMap<>();
    static SimpleCommandMap commands;
    static File folder;
    static volatile boolean stopping;
    static volatile int ticks;
    static final Map<UUID, TitanPlayer> players = new ConcurrentHashMap<>();
    private static final Object TURN = new Object();
    private static volatile Thread holder;

    private Host() { }

    /** Whether the calling thread is the one Titan is calling in on now. */
    static boolean onMain() {
        return holder == Thread.currentThread();
    }

    static void failed(Object plugin, String doing, Throwable t) {
        String name = plugin instanceof Plugin p ? p.getName() : String.valueOf(plugin);
        // (What went wrong, not the wrapping that calling it by name puts round it.)
        while ((t instanceof java.lang.reflect.InvocationTargetException || t instanceof ExceptionInInitializerError) && t.getCause() != null) {
            t = t.getCause();
        }
        backend.log(2, "The Java plugin " + name + " failed while " + doing + ": " + t + trace(t));
    }

    /** Where something went wrong, and what was behind it: the first few steps of each. */
    static String trace(Throwable t) {
        StringBuilder trace = new StringBuilder();
        int deep = 0;
        for (Throwable at = t; at != null && deep < 6; at = at.getCause(), deep++) {
            if (at != t) {
                trace.append("\n  because of ").append(at);
            }
            StackTraceElement[] frames = at.getStackTrace();
            for (int i = 0; i < Math.min(6, frames.length); i++) {
                trace.append("\n    at ").append(frames[i]);
            }
        }
        return trace.toString();
    }

    /**
     * Whether somebody has a permission, going by what plugins say of it: its own default (for
     * everyone, for operators, for those who are not), or that of a permission it comes with.
     * One no plugin has named is an operator's alone.
     */
    static boolean allowed(String permission, boolean op) {
        if (permission == null || permission.isEmpty()) {
            return true;
        }
        String wanted = permission.toLowerCase(java.util.Locale.ROOT);
        org.bukkit.permissions.Permission known = plugins.getPermission(wanted);
        if (known != null) {
            return known.getDefault().getValue(op);
        }
        for (org.bukkit.permissions.Permission parent : plugins.getPermissions()) {
            Boolean given = parent.getChildren().get(wanted);
            if (given != null && parent.getDefault().getValue(op)) {
                return given;
            }
        }
        return op;
    }

    /** The name of the plugin a command is of. */
    static String owner(Command command) {
        if (command instanceof org.bukkit.command.PluginIdentifiableCommand known) {
            return known.getPlugin().getName();
        }
        return command.getClass().getClassLoader() instanceof PluginLoader loader ? loader.description.getName() : "";
    }

    static void announce(Command command) {
        String owner = owner(command);
        backend.registerCommand(command.getName(), command.getDescription(), owner);
        for (String alias : command.getAliases()) {
            backend.registerCommand(alias, command.getDescription(), owner);
        }
    }

    /** Starts the bridge with native calls into Titan; the server calls this. */
    public static void start(String pluginFolder) {
        start(new Native(), pluginFolder);
    }

    public static void start(Backend to, String pluginFolder) {
        synchronized (TURN) {
            holder = Thread.currentThread();
            backend = to;
            folder = new File(pluginFolder);
            // What plugins log goes to the server's log, under their name.
            Logger root = Logger.getLogger("");
            for (Handler h : root.getHandlers()) {
                root.removeHandler(h);
            }
            root.addHandler(new Handler() {
                @Override
                public void publish(LogRecord record) {
                    int level = record.getLevel().intValue() >= Level.SEVERE.intValue() ? 2 : record.getLevel().intValue() >= Level.WARNING.intValue() ? 1 : 0;
                    String who = record.getLoggerName() == null || record.getLoggerName().isEmpty() || record.getLoggerName().equals("Titan") ? "" : "[" + record.getLoggerName() + "] ";
                    String text = record.getMessage();
                    if (record.getParameters() != null && text != null) {
                        try {
                            text = java.text.MessageFormat.format(text, record.getParameters());
                        } catch (IllegalArgumentException e) {
                            // as it is
                        }
                    }
                    if (record.getThrown() != null) {
                        text = text + ": " + record.getThrown() + trace(record.getThrown());
                    }
                    backend.log(level, who + text);
                }

                @Override
                public void flush() { }

                @Override
                public void close() { }
            });
            // WorldEdit asks by this name for what stands between it and the server (see WorldEditShim).
            System.setProperty("worldedit.bukkit.adapter", WorldEditShim.NAME);
            // What plugins log through Log4j goes to the server's log (it is only set up once one does).
            System.setProperty("log4j2.configurationFactory", "titan.bridge.Log4j");
            System.setProperty("log4j2.disableJmx", "true");
            System.setProperty("log4j.shutdownHookEnabled", "false");
            scheduler = new Scheduler();
            console = new TitanConsole();
            worlds = new TitanWorld[] {new TitanWorld(0), new TitanWorld(1), new TitanWorld(2)};
            world = worlds[0];
            serverImpl = new TitanServer();
            server = serverImpl.api;
            // Whatever is added to the command map, when a plugin starts or later, the server is told of.
            commands = new SimpleCommandMap(server, new HashMap<>()) {
                @Override
                public boolean register(String label, String fallbackPrefix, Command command) {
                    boolean done = super.register(label, fallbackPrefix, command);
                    if (Plugins.ours(command)) {
                        announce(command);
                        backend.registerCommand(label, command.getDescription(), owner(command));
                    }
                    return done;
                }
            };
            plugins = new Plugins();
            Bukkit.setServer(server);
            // Items in configs written by Paper, their meta apart from them.
            org.bukkit.configuration.serialization.ConfigurationSerialization.registerClass(OldMeta.class, "ItemMeta");
            for (String line : backend.online()) {
                String[] parts = line.split(" ");
                UUID id = UUID.fromString(parts[1]);
                TitanPlayer here = new TitanPlayer(parts[0], id);
                players.put(id, here);
                Board.MAIN.viewers.add(here);
            }
            plugins.loadAll(folder);
            plugins.enableAll();
            for (TitanWorld world : worlds) {
                plugins.callEvent(new org.bukkit.event.world.WorldInitEvent(world.api));
                plugins.callEvent(new org.bukkit.event.world.WorldLoadEvent(world.api));
            }
            plugins.callEvent(new ServerLoadEvent(ServerLoadEvent.LoadType.STARTUP));
            holder = null;
        }
        // What starting left behind is cleared, and the memory it took handed back.
        System.gc();
    }

    public static int count() {
        return plugins == null ? 0 : plugins.getPlugins().length;
    }

    /** The names of the plugins there are, each with its version and whether it is on. */
    public static String[] list() {
        Plugin[] all = plugins.getPlugins();
        String[] out = new String[all.length];
        for (int i = 0; i < all.length; i++) {
            org.bukkit.plugin.PluginDescriptionFile about = all[i].getDescription();
            // (And after tabs: what it says of itself, who made it, and where it is from.)
            out[i] = all[i].getName() + " " + about.getVersion() + " " + all[i].isEnabled()
                + "\t" + (about.getDescription() == null ? "" : about.getDescription().replace('\t', ' ').replace('\n', ' '))
                + "\t" + String.join(", ", about.getAuthors())
                + "\t" + (about.getWebsite() == null ? "" : about.getWebsite());
        }
        return out;
    }

    public static void tick() {
        // While a plugin is busy on another thread (a long command, a player joining), the tick
        // does not wait for it: its tasks run a tick later, and the world carries on meanwhile.
        Thread busy = holder;
        if (busy != null && busy != Thread.currentThread()) {
            return;
        }
        synchronized (TURN) {
            holder = Thread.currentThread();
            ticks++;
            scheduler.tick();
            Menu.tick();
            if (ticks % 20 == 0) {
                players.values().forEach(TitanPlayer::showTime);
            }
            holder = null;
        }
    }

    public static void stop() {
        synchronized (TURN) {
            holder = Thread.currentThread();
            stopping = true;
            plugins.disableAll();
            scheduler.stop();
            holder = null;
        }
    }

    public static void joined(String name, String uuid) {
        synchronized (TURN) {
            holder = Thread.currentThread();
            UUID id = UUID.fromString(uuid);
            TitanPlayer player = new TitanPlayer(name, id);
            // Coming in is told of in three steps, as on Paper: plugins load what they keep on
            // the player at the first, may turn them away at the first two, and greet them at the third.
            java.net.InetAddress from = java.net.InetAddress.getLoopbackAddress();
            org.bukkit.event.player.AsyncPlayerPreLoginEvent before = new org.bukkit.event.player.AsyncPlayerPreLoginEvent(name, from, from, id, false, Profile.of(id, name));
            plugins.callEvent(before);
            if (before.getLoginResult() != org.bukkit.event.player.AsyncPlayerPreLoginEvent.Result.ALLOWED) {
                backend.kick(name, TitanPlayer.plain(before.kickMessage()));
                holder = null;
                return;
            }
            players.put(id, player);
            Known.seen(player, false);
            TitanPlayer.listed();
            // (They start on the scoreboard everybody shares, with whatever plugins have put on it.)
            Board.MAIN.show(player);
            org.bukkit.event.player.PlayerLoginEvent login = new org.bukkit.event.player.PlayerLoginEvent(player.api, "", from);
            plugins.callEvent(login);
            if (login.getResult() != org.bukkit.event.player.PlayerLoginEvent.Result.ALLOWED) {
                players.remove(id);
                backend.kick(name, TitanPlayer.plain(login.kickMessage()));
                holder = null;
                return;
            }
            // What is said in chat of their coming is the plugins' to change or to leave unsaid.
            PlayerJoinEvent came = new PlayerJoinEvent(player.api, net.kyori.adventure.text.Component.text(backend.setting("joined:" + name), net.kyori.adventure.text.format.NamedTextColor.YELLOW));
            plugins.callEvent(came);
            TitanPlayer.hideAgain(player);
            if (came.joinMessage() != null && heard(PlayerJoinEvent.class)) {
                // (The server's log has its own line of it already.)
                for (TitanPlayer one : players.values()) {
                    one.sendMessage(came.joinMessage());
                }
            }
            // A plugin has taken permissions over: the commands the player was sent on coming in
            // went by operators alone, so they are sent again by what the plugin gives.
            if (Subclass.perm(player.api).getClass() != org.bukkit.permissions.PermissibleBase.class) {
                backend.refreshCommands(name);
            }
            holder = null;
        }
    }

    public static void left(String uuid) {
        synchronized (TURN) {
            holder = Thread.currentThread();
            TitanPlayer player = players.get(UUID.fromString(uuid));
            if (player != null) {
                Known.seen(player, true);
                PlayerQuitEvent went = new PlayerQuitEvent(player.api, net.kyori.adventure.text.Component.text(backend.setting("left:" + player.name), net.kyori.adventure.text.format.NamedTextColor.YELLOW), PlayerQuitEvent.QuitReason.DISCONNECTED);
                plugins.callEvent(went);
                if (went.quitMessage() != null && heard(PlayerQuitEvent.class)) {
                    players.remove(player.uuid);
                    for (TitanPlayer one : players.values()) {
                        one.sendMessage(went.quitMessage());
                    }
                }
                // (They are on no scoreboard and under no bar any more.)
                player.board.viewers.remove(player);
                Bars.forget(player);
                // (Whatever menu they had open is let go of.)
                for (Menu menu : new java.util.ArrayList<>(Menu.OPEN.values())) {
                    if (menu.viewers.remove(player)) {
                        menu.hide();
                    }
                }
                players.remove(player.uuid);
            }
            holder = null;
        }
    }

    /** What a player said: null if a plugin stopped it, else the text to be said (changed, perhaps). */
    public static String chat(String uuid, String text) {
        synchronized (TURN) {
            holder = Thread.currentThread();
            try {
                TitanPlayer player = players.get(UUID.fromString(uuid));
                if (player == null) {
                    return text;
                }
                AsyncPlayerChatEvent event = new AsyncPlayerChatEvent(false, player.api, text, new java.util.HashSet<>(server.getOnlinePlayers()));
                String usual = event.getFormat();
                plugins.callEvent(event);
                if (event.isCancelled()) {
                    return null;
                }
                // The older way of shaping chat: a pattern for the line, and who is to see it.
                if (!event.getFormat().equals(usual) || event.getRecipients().size() != players.size()) {
                    String line = String.format(event.getFormat(), player.getDisplayName(), event.getMessage());
                    for (org.bukkit.entity.Player to : event.getRecipients()) {
                        to.sendMessage(line);
                    }
                    return "\u0000" + line;
                }
                // And the newer event of the same thing, which Paper plugins listen for instead.
                net.kyori.adventure.text.Component words = net.kyori.adventure.text.Component.text(event.getMessage());
                if (More.HEARD.contains("io.papermc.paper.event.player.AsyncChatDecorateEvent")) {
                    var dressed = new io.papermc.paper.event.player.AsyncChatDecorateEvent(player.api, words);
                    plugins.callEvent(dressed);
                    if (!dressed.isCancelled()) words = dressed.result();
                }
                java.util.Set<net.kyori.adventure.audience.Audience> viewers = new java.util.HashSet<>(server.getOnlinePlayers());
                viewers.add(console.api);
                int everybody = viewers.size();
                io.papermc.paper.chat.ChatRenderer plainly = io.papermc.paper.chat.ChatRenderer.defaultRenderer();
                io.papermc.paper.event.player.AsyncChatEvent modern = new io.papermc.paper.event.player.AsyncChatEvent(false, player.api, viewers, plainly, words, words, net.kyori.adventure.chat.SignedMessage.system(event.getMessage(), words));
                plugins.callEvent(modern);
                if (modern.isCancelled()) {
                    return null;
                }
                // Nothing of how it looks or who sees it was changed: the server says it its own way (and signed, where chat is).
                if (modern.renderer() == plainly && modern.viewers().size() == everybody) {
                    return TitanPlayer.plain(modern.message());
                }
                // A plugin shaped the line (a chat plugin's format, a channel only some are in): each who is to see it is shown it as drawn for them.
                String logged = null;
                for (net.kyori.adventure.audience.Audience viewer : modern.viewers()) {
                    net.kyori.adventure.text.Component line = modern.renderer().render(player.api, player.displayName(), modern.message(), viewer);
                    if (viewer == console.api || Stub.behind(viewer) == console) {
                        logged = TitanPlayer.plain(line);
                    } else {
                        viewer.sendMessage(line);
                    }
                }
                return "\u0000" + (logged != null ? logged : TitanPlayer.plain(modern.renderer().render(player.api, player.displayName(), modern.message(), console.api)));
            } finally {
                holder = null;
            }
        }
    }

    private interface Told {
        boolean of(TitanPlayer player);
    }

    /** Tells the plugins of something a player did; true if one of them stopped it. */
    private static boolean tell(String uuid, Told what) {
        synchronized (TURN) {
            holder = Thread.currentThread();
            try {
                TitanPlayer player = players.get(UUID.fromString(uuid));
                return player != null && what.of(player);
            } catch (Throwable t) {
                failed("a plugin", "being told of what a player did", t);
                return false;
            } finally {
                holder = null;
            }
        }
    }

    public static boolean blockBroken(String uuid, int x, int y, int z) {
        return tell(uuid, player -> {
            org.bukkit.event.block.BlockBreakEvent event = new org.bukkit.event.block.BlockBreakEvent(new TitanBlock(player.world(), x, y, z).api, player.api);
            plugins.callEvent(event);
            return event.isCancelled();
        });
    }

    public static boolean blockPlaced(String uuid, int x, int y, int z, String block) {
        return tell(uuid, player -> {
            org.bukkit.block.Block placed = TitanBlock.placed(player.world(), x, y, z, block).api;
            // (What was there till now, which many plugins ask for.)
            org.bukkit.block.BlockState before = new TitanBlock(player.world(), x, y, z).getState();
            org.bukkit.event.block.BlockPlaceEvent event = new org.bukkit.event.block.BlockPlaceEvent(placed, before, placed.getRelative(0, -1, 0), Items.stack(TitanBlock.material(block), 1), player.api, true, org.bukkit.inventory.EquipmentSlot.HAND);
            plugins.callEvent(event);
            return event.isCancelled() || !event.canBuild();
        });
    }

    private static boolean heard(Class<? extends org.bukkit.event.Event> kind) {
        try {
            return ((org.bukkit.event.HandlerList) kind.getMethod("getHandlerList").invoke(null)).getRegisteredListeners().length > 0;
        } catch (ReflectiveOperationException e) {
            return true;
        }
    }

    /** Tells the server which of the things players do some plugin listens for, so it calls in for no others. */
    private static String told = "";

    static void listening() {
        if (backend == null) {
            return;
        }
        long kinds = (heard(org.bukkit.event.player.PlayerMoveEvent.class) ? 1 : 0)
            | (heard(org.bukkit.event.block.BlockBreakEvent.class) ? 2 : 0)
            | (heard(org.bukkit.event.block.BlockPlaceEvent.class) ? 4 : 0)
            | (heard(org.bukkit.event.player.PlayerInteractEvent.class) ? 8 : 0)
            | (heard(AsyncPlayerChatEvent.class) || heard(io.papermc.paper.event.player.AsyncChatEvent.class) || More.HEARD.contains("io.papermc.paper.event.player.AsyncChatDecorateEvent") ? 16 : 0)
            | (heard(org.bukkit.event.entity.PlayerDeathEvent.class) ? 32 : 0)
            | (heard(org.bukkit.event.player.PlayerRespawnEvent.class) ? 64 : 0)
            | (heard(PlayerJoinEvent.class) ? 128 : 0)
            | (heard(PlayerQuitEvent.class) ? 256 : 0)
            | (heard(org.bukkit.event.entity.EntityDamageEvent.class) || heard(org.bukkit.event.entity.EntityDamageByEntityEvent.class) ? 512 | 1024 : 0)
            | (heard(org.bukkit.event.entity.EntityDeathEvent.class) ? 2048 : 0)
            | (heard(org.bukkit.event.player.PlayerInteractEvent.class) ? 4096 : 0)
            | (heard(org.bukkit.event.player.PlayerDropItemEvent.class) ? 8192 : 0)
            | (heard(org.bukkit.event.player.PlayerChangedWorldEvent.class) ? 16384 : 0)
            | (heard(org.bukkit.event.player.PlayerAdvancementDoneEvent.class) ? 32768 : 0)
            | (heard(org.bukkit.event.player.PlayerInteractEntityEvent.class) || heard(org.bukkit.event.player.PlayerInteractAtEntityEvent.class) || heard(org.bukkit.event.entity.EntityDamageByEntityEvent.class)
                || More.HEARD.contains("io.papermc.paper.event.player.PrePlayerAttackEntityEvent") || heard(org.bukkit.event.hanging.HangingBreakEvent.class) || heard(org.bukkit.event.vehicle.VehicleDamageEvent.class) ? 65536 : 0)
            | (heard(org.bukkit.event.player.PlayerBucketEmptyEvent.class) || heard(org.bukkit.event.player.PlayerBucketFillEvent.class)
                || heard(org.bukkit.event.hanging.HangingPlaceEvent.class) ? 131072 : 0)
            | (heard(org.bukkit.event.entity.EntityExplodeEvent.class) || heard(org.bukkit.event.block.BlockExplodeEvent.class) ? 262144 : 0)
            | (heard(org.bukkit.event.block.BlockIgniteEvent.class) || heard(org.bukkit.event.block.BlockBurnEvent.class)
                || heard(org.bukkit.event.block.BlockSpreadEvent.class) ? 524288 : 0)
            | (heard(org.bukkit.event.block.BlockPistonExtendEvent.class) || heard(org.bukkit.event.block.BlockPistonRetractEvent.class) ? 1 << 20 : 0)
            | (heard(org.bukkit.event.block.BlockFromToEvent.class) ? 1 << 21 : 0)
            | (heard(org.bukkit.event.entity.EntityChangeBlockEvent.class) ? 1 << 22 : 0)
            | (heard(org.bukkit.event.block.SignChangeEvent.class) ? 1 << 23 : 0)
            | (heard(org.bukkit.event.entity.EntityPickupItemEvent.class) || heard(org.bukkit.event.player.PlayerAttemptPickupItemEvent.class)
                || heard(org.bukkit.event.player.PlayerPickupItemEvent.class) || heard(org.bukkit.event.player.PlayerPickupArrowEvent.class) ? 1 << 24 : 0);
        Class<?>[][] more = {
            {org.bukkit.event.player.PlayerItemHeldEvent.class}, {org.bukkit.event.player.PlayerToggleSneakEvent.class}, {org.bukkit.event.player.PlayerToggleSprintEvent.class},
            {org.bukkit.event.player.PlayerGameModeChangeEvent.class}, {org.bukkit.event.player.PlayerItemConsumeEvent.class}, {org.bukkit.event.entity.FoodLevelChangeEvent.class},
            {org.bukkit.event.server.ServerCommandEvent.class}, {org.bukkit.event.server.ServerListPingEvent.class},
            {org.bukkit.event.weather.WeatherChangeEvent.class, org.bukkit.event.weather.ThunderChangeEvent.class},
            {org.bukkit.event.entity.EntitySpawnEvent.class, org.bukkit.event.entity.CreatureSpawnEvent.class, com.destroystokyo.paper.event.entity.PreCreatureSpawnEvent.class, com.destroystokyo.paper.event.entity.EntityAddToWorldEvent.class},
            {org.bukkit.event.player.PlayerSwapHandItemsEvent.class}, {org.bukkit.event.player.PlayerKickEvent.class},
            {org.bukkit.event.player.PlayerBedEnterEvent.class, org.bukkit.event.player.PlayerBedLeaveEvent.class},
            {org.bukkit.event.entity.ProjectileLaunchEvent.class, org.bukkit.event.entity.EntitySpawnEvent.class}, {org.bukkit.event.entity.ProjectileHitEvent.class},
            {org.bukkit.event.block.LeavesDecayEvent.class},
            {org.bukkit.event.block.BlockGrowEvent.class, org.bukkit.event.block.BlockSpreadEvent.class, org.bukkit.event.block.BlockFadeEvent.class},
            {org.bukkit.event.block.BlockFormEvent.class}, {org.bukkit.event.world.ChunkLoadEvent.class, org.bukkit.event.world.ChunkUnloadEvent.class, org.bukkit.event.world.EntitiesLoadEvent.class, org.bukkit.event.world.EntitiesUnloadEvent.class},
            {org.bukkit.event.block.BlockDamageEvent.class},
            {io.papermc.paper.event.player.PlayerStopUsingItemEvent.class}, {com.destroystokyo.paper.event.player.PlayerLaunchProjectileEvent.class},
            {io.papermc.paper.event.player.PlayerFailMoveEvent.class}, {io.papermc.paper.event.block.PlayerShearBlockEvent.class},
            {io.papermc.paper.event.entity.EntityKnockbackEvent.class, org.bukkit.event.entity.EntityKnockbackEvent.class},
            {io.papermc.paper.event.entity.EntityMoveEvent.class}, {org.bukkit.event.player.PlayerVelocityEvent.class},
            {org.bukkit.event.entity.EntityAirChangeEvent.class}, {org.bukkit.event.server.BroadcastMessageEvent.class},
            {com.destroystokyo.paper.event.block.AnvilDamagedEvent.class}};
        for (int i = 0; i < more.length; i++) {
            for (Class<?> one : more[i]) {
                if (heard(one.asSubclass(org.bukkit.event.Event.class))) {
                    kinds |= 1L << 25 + i;
                }
            }
        }
        backend.listening(kinds);
        String names = More.heard();
        if (!names.equals(told)) {
            told = names;
            Game.ask("hears", names, "");
        }
    }

    /** What hurt somebody, as the API names it, from the game's name for the kind of harm. */
    private static org.bukkit.event.entity.EntityDamageEvent.DamageCause cause(String kind) {
        return switch (kind.replace("minecraft:", "")) {
            case "fall", "stalagmite" -> org.bukkit.event.entity.EntityDamageEvent.DamageCause.FALL;
            case "in_fire", "campfire" -> org.bukkit.event.entity.EntityDamageEvent.DamageCause.FIRE;
            case "on_fire" -> org.bukkit.event.entity.EntityDamageEvent.DamageCause.FIRE_TICK;
            case "lava" -> org.bukkit.event.entity.EntityDamageEvent.DamageCause.LAVA;
            case "hot_floor" -> org.bukkit.event.entity.EntityDamageEvent.DamageCause.HOT_FLOOR;
            case "drown" -> org.bukkit.event.entity.EntityDamageEvent.DamageCause.DROWNING;
            case "starve" -> org.bukkit.event.entity.EntityDamageEvent.DamageCause.STARVATION;
            case "in_wall" -> org.bukkit.event.entity.EntityDamageEvent.DamageCause.SUFFOCATION;
            case "out_of_world" -> org.bukkit.event.entity.EntityDamageEvent.DamageCause.VOID;
            case "cactus", "sweet_berry_bush" -> org.bukkit.event.entity.EntityDamageEvent.DamageCause.CONTACT;
            case "magic", "indirect_magic" -> org.bukkit.event.entity.EntityDamageEvent.DamageCause.MAGIC;
            case "wither" -> org.bukkit.event.entity.EntityDamageEvent.DamageCause.WITHER;
            case "freeze" -> org.bukkit.event.entity.EntityDamageEvent.DamageCause.FREEZE;
            case "lightning_bolt" -> org.bukkit.event.entity.EntityDamageEvent.DamageCause.LIGHTNING;
            case "explosion", "player_explosion" -> org.bukkit.event.entity.EntityDamageEvent.DamageCause.ENTITY_EXPLOSION;
            case "arrow", "trident", "thrown", "fireball" -> org.bukkit.event.entity.EntityDamageEvent.DamageCause.PROJECTILE;
            case "mob_attack", "player_attack", "mob_attack_no_aggro", "sting" -> org.bukkit.event.entity.EntityDamageEvent.DamageCause.ENTITY_ATTACK;
            case "generic_kill", "generic" -> org.bukkit.event.entity.EntityDamageEvent.DamageCause.CUSTOM;
            default -> org.bukkit.event.entity.EntityDamageEvent.DamageCause.CUSTOM;
        };
    }

    /**
     * Something a player did or had done to them that plugins listen for: being hurt, hitting
     * another player, killing a creature, using what is in hand, dropping it, going to another
     * dimension, finishing an advancement. True if a plugin would have it not happen.
     */
    public static boolean event(String what, String uuid, String first, String second, double number) {
        return tell(uuid, player -> {
            // (What kind of harm it was is told by the cause; the game's own record of it is left empty.)
            org.bukkit.damage.DamageSource source = new TitanServer.Damage(null).build();
            switch (what) {
                case "damage" -> {
                    org.bukkit.event.entity.EntityDamageEvent event = new org.bukkit.event.entity.EntityDamageEvent(player.api, cause(first), source, number);
                    plugins.callEvent(event);
                    return event.isCancelled();
                }
                case "attack" -> {
                    org.bukkit.entity.Player victim = server.getPlayerExact(first);
                    if (victim == null) {
                        return false;
                    }
                    org.bukkit.event.entity.EntityDamageByEntityEvent event = new org.bukkit.event.entity.EntityDamageByEntityEvent(player.api, victim, org.bukkit.event.entity.EntityDamageEvent.DamageCause.ENTITY_ATTACK, source, 1.0);
                    plugins.callEvent(event);
                    return event.isCancelled();
                }
                case "kill" -> {
                    org.bukkit.Location at = player.getLocation();
                    Creature fallen = new Creature(-1, first, at.getX(), at.getY(), at.getZ());
                    fallen.killer = player.api;
                    if (fallen.api instanceof org.bukkit.entity.LivingEntity living) {
                        plugins.callEvent(new org.bukkit.event.entity.EntityDeathEvent(living, source, new java.util.ArrayList<>()));
                    }
                    return false;
                }
                case "use" -> {
                    org.bukkit.event.player.PlayerInteractEvent event = new org.bukkit.event.player.PlayerInteractEvent(player.api, org.bukkit.event.block.Action.RIGHT_CLICK_AIR, player.inventory.getItemInMainHand(), null, org.bukkit.block.BlockFace.SELF);
                    plugins.callEvent(event);
                    return event.useItemInHand() == org.bukkit.event.Event.Result.DENY;
                }
                case "drop" -> {
                    org.bukkit.Material item = org.bukkit.Material.matchMaterial(first);
                    org.bukkit.entity.Item dropped = Stub.of(org.bukkit.entity.Item.class, new Creature.Dropped(Items.stack(item == null ? org.bukkit.Material.AIR : item, (int) number), player));
                    org.bukkit.event.player.PlayerDropItemEvent event = new org.bukkit.event.player.PlayerDropItemEvent(player.api, dropped);
                    plugins.callEvent(event);
                    return event.isCancelled();
                }
                case "world" -> {
                    TitanWorld from = player.was;
                    player.was = player.world();
                    TitanPlayer.hideAgain(player);
                    plugins.callEvent(new org.bukkit.event.player.PlayerChangedWorldEvent(player.api, from.api));
                }
                case "advance" -> plugins.callEvent(new org.bukkit.event.player.PlayerAdvancementDoneEvent(player.api, Stub.of(org.bukkit.advancement.Advancement.class, new Creature.Done(first))));
                default -> { }
            }
            return false;
        });
    }

    /** A player clicked in a menu a plugin made; true if the plugin would have nothing come of it. */
    public static boolean menuClicked(String uuid, long id, int slot, int button, int mode) {
        return tell(uuid, player -> {
            Menu.View view = player.view;
            if (view == null || view.menu.id != id) {
                return true;
            }
            var event = Windows.click(view, slot, button, mode);
            plugins.callEvent(event);
            return event.isCancelled() || event.getResult() == org.bukkit.event.Event.Result.DENY;
        });
    }

    /** The same of a drag over several of its slots. */
    public static boolean menuDragged(String uuid, long id, boolean oneEach, String slots) {
        return tell(uuid, player -> {
            Menu.View view = player.view;
            if (view == null || view.menu.id != id) {
                return true;
            }
            var event = Windows.drag(view, oneEach, slots);
            plugins.callEvent(event);
            return event.isCancelled();
        });
    }

    /** A click that was let be changed what is in a slot of a menu. */
    public static void menuChanged(long id, int slot, int count, String item) {
        Menu menu = Menu.OPEN.get(id);
        if (menu != null) {
            menu.changed(slot, count > 0 ? item : "");
        }
    }

    /** A player's window on a plugin's menu was shut (by them, or to make way for another). */
    public static void menuClosed(String uuid, long id) {
        tell(uuid, player -> {
            // (One made way for before it was even shown is shut with the one after it.)
            for (boolean last = false; !last;) {
                Menu.View shut = player.closing.poll();
                if (shut == null) {
                    shut = player.view;
                    player.view = null;
                    last = true;
                }
                if (shut == null) {
                    return false;
                }
                last |= shut.menu.id == id;
                plugins.callEvent(new org.bukkit.event.inventory.InventoryCloseEvent(shut.api));
                // (Still looking at the same menu in a new window: it is not let go of.)
                if (player.view == null || player.view.menu != shut.menu) {
                    shut.menu.viewers.remove(player);
                    shut.menu.hide();
                }
            }
            return false;
        });
    }

    /** Whether a plugin that manages permissions gives a player one; false when none has a say. */
    public static boolean permitted(String uuid, String permission) {
        TitanPlayer player = players.get(UUID.fromString(uuid));
        if (player == null) {
            return false;
        }
        org.bukkit.permissions.PermissibleBase perm = Subclass.perm(player.api);
        return (perm.getClass() != org.bukkit.permissions.PermissibleBase.class || perm.isPermissionSet(permission)) && perm.hasPermission(permission);
    }

    /** The first hit of a block; true if a plugin took it for itself. */
    public static boolean hit(String uuid, int x, int y, int z) {
        return tell(uuid, player -> {
            org.bukkit.event.player.PlayerInteractEvent event = new org.bukkit.event.player.PlayerInteractEvent(player.api, org.bukkit.event.block.Action.LEFT_CLICK_BLOCK, player.inventory.getItemInMainHand(), new TitanBlock(player.world(), x, y, z).api, org.bukkit.block.BlockFace.UP);
            plugins.callEvent(event);
            if (event.isCancelled() || event.useInteractedBlock() == org.bukkit.event.Event.Result.DENY) {
                return true;
            }
            if (!heard(org.bukkit.event.block.BlockDamageEvent.class)) {
                return false;
            }
            org.bukkit.event.block.BlockDamageEvent dug = new org.bukkit.event.block.BlockDamageEvent(player.api, event.getClickedBlock(), event.getBlockFace(), player.inventory.getItemInMainHand(), player.api.getGameMode() == org.bukkit.GameMode.CREATIVE);
            plugins.callEvent(dug);
            return dug.isCancelled();
        });
    }

    /** A block was clicked with what is in a hand: 1 if a plugin would have the block not used, 2 if what is in the hand, 3 if neither. */
    public static int interacted(String uuid, int x, int y, int z, boolean offHand) {
        int[] denied = {0};
        tell(uuid, player -> {
            org.bukkit.inventory.EquipmentSlot hand = offHand ? org.bukkit.inventory.EquipmentSlot.OFF_HAND : org.bukkit.inventory.EquipmentSlot.HAND;
            org.bukkit.event.player.PlayerInteractEvent event = new org.bukkit.event.player.PlayerInteractEvent(player.api, org.bukkit.event.block.Action.RIGHT_CLICK_BLOCK, player.inventory.getItem(hand), new TitanBlock(player.world(), x, y, z).api, org.bukkit.block.BlockFace.UP, hand);
            plugins.callEvent(event);
            denied[0] = (event.useInteractedBlock() == org.bukkit.event.Event.Result.DENY ? 1 : 0) | (event.useItemInHand() == org.bukkit.event.Event.Result.DENY ? 2 : 0);
            return false;
        });
        return denied[0];
    }

    private static final org.bukkit.block.BlockFace[] FACES = {org.bukkit.block.BlockFace.DOWN, org.bukkit.block.BlockFace.UP, org.bukkit.block.BlockFace.NORTH, org.bukkit.block.BlockFace.SOUTH, org.bukkit.block.BlockFace.WEST, org.bukkit.block.BlockFace.EAST};

    /**
     * A bucket is about to be emptied into a block ("empty") or filled from it ("fill"), or a
     * frame or painting hung in it ("hang"), by way of a face of the block it is against (that
     * of the block itself for "fill"). True if a plugin would have it not happen.
     */
    public static boolean pouring(String what, String uuid, int x, int y, int z, int face, String item, boolean offHand) {
        return tell(uuid, player -> {
            TitanBlock at = new TitanBlock(player.world(), x, y, z);
            org.bukkit.block.BlockFace way = FACES[Math.max(0, Math.min(5, face))];
            org.bukkit.block.Block against = at.getRelative(way.getOppositeFace());
            org.bukkit.inventory.EquipmentSlot hand = offHand ? org.bukkit.inventory.EquipmentSlot.OFF_HAND : org.bukkit.inventory.EquipmentSlot.HAND;
            org.bukkit.Material kind = TitanBlock.material(item);
            org.bukkit.inventory.ItemStack held = player.inventory.getItem(hand);
            org.bukkit.event.Event event;
            if (what.equals("empty")) {
                event = new org.bukkit.event.player.PlayerBucketEmptyEvent(player.api, at.api, against, way, kind, held, hand);
            } else if (what.equals("fill")) {
                event = new org.bukkit.event.player.PlayerBucketFillEvent(player.api, at.api, at.api, way, kind, held, hand);
            } else {
                Creature hung = new Creature(-1, item, x + 0.5, y + 0.5, z + 0.5);
                hung.in = player.world();
                if (!(hung.api instanceof org.bukkit.entity.Hanging hanging)) {
                    return false;
                }
                event = new org.bukkit.event.hanging.HangingPlaceEvent(hanging, player.api, against, way, hand, held);
            }
            plugins.callEvent(event);
            return ((org.bukkit.event.Cancellable) event).isCancelled();
        });
    }

    /** A player struck (or, not `struck`, used) something that is not a player: a creature, a frame, a boat. True if a plugin would have nothing come of it. */
    public static boolean touched(String uuid, int id, String kind, double x, double y, double z, boolean struck, boolean offHand) {
        return tell(uuid, player -> {
            Creature it = new Creature(id, kind, x, y, z);
            it.in = player.world();
            org.bukkit.damage.DamageSource source = new TitanServer.Damage(null).build();
            org.bukkit.event.Event event;
            if (!struck) {
                // (One click is told of twice: where on the creature it was, and that it was.)
                org.bukkit.inventory.EquipmentSlot hand = offHand ? org.bukkit.inventory.EquipmentSlot.OFF_HAND : org.bukkit.inventory.EquipmentSlot.HAND;
                org.bukkit.event.player.PlayerInteractAtEntityEvent spot = new org.bukkit.event.player.PlayerInteractAtEntityEvent(player.api, it.api, new org.bukkit.util.Vector(0, it.api.getHeight() / 2, 0), hand);
                if (heard(org.bukkit.event.player.PlayerInteractAtEntityEvent.class)) {
                    plugins.callEvent(spot);
                    if (spot.isCancelled()) return true;
                }
                event = new org.bukkit.event.player.PlayerInteractEntityEvent(player.api, it.api, offHand ? org.bukkit.inventory.EquipmentSlot.OFF_HAND : org.bukkit.inventory.EquipmentSlot.HAND);
            } else if (it.api instanceof org.bukkit.entity.Hanging hanging) {
                event = new org.bukkit.event.hanging.HangingBreakByEntityEvent(hanging, player.api, source);
            } else if (it.api instanceof org.bukkit.entity.Vehicle vehicle && !(it.api instanceof org.bukkit.entity.LivingEntity)) {
                event = new org.bukkit.event.vehicle.VehicleDamageEvent(vehicle, source, player.api, 1.0);
            } else {
                if (More.HEARD.contains("io.papermc.paper.event.player.PrePlayerAttackEntityEvent")) {
                    var first = new io.papermc.paper.event.player.PrePlayerAttackEntityEvent(player.api, it.api, it.api instanceof org.bukkit.entity.LivingEntity);
                    plugins.callEvent(first);
                    if (first.isCancelled()) return true;
                }
                event = new org.bukkit.event.entity.EntityDamageByEntityEvent(player.api, it.api, org.bukkit.event.entity.EntityDamageEvent.DamageCause.ENTITY_ATTACK, source, 1.0);
            }
            plugins.callEvent(event);
            return ((org.bukkit.event.Cancellable) event).isCancelled();
        });
    }

    /**
     * Something plugins may want to know of that has no call of its own: what it is, and in words
     * what it is about. Null to let it be, "no" to have it not happen, or what became of it.
     */
    public static String happening(String what, String about) {
        synchronized (TURN) {
            holder = Thread.currentThread();
            try {
                return happened(what, about);
            } catch (Throwable t) {
                failed("a plugin", "being told of something (" + what + ")", t);
                return null;
            } finally {
                holder = null;
            }
        }
    }

    private static TitanWorld worldOf(String dim) { return worlds[Math.max(0, Math.min(2, Integer.parseInt(dim)))]; }

    /** Titan's three dimensions, plus any extra worlds plugins have made. */
    static java.util.List<TitanWorld> allWorlds() {
        java.util.List<TitanWorld> out = new java.util.ArrayList<>(java.util.Arrays.asList(worlds));
        out.addAll(extraWorlds.values());
        return out;
    }

    private static int backingDim(World.Environment env) {
        return env == World.Environment.NETHER ? 1 : env == World.Environment.THE_END ? 2 : 0;
    }

    private static org.bukkit.NamespacedKey worldKey(org.bukkit.WorldCreator creator, String name) {
        org.bukkit.NamespacedKey given = creator.key();
        if (given != null) {
            return given;
        }
        String safe = name.toLowerCase(java.util.Locale.ROOT).replaceAll("[^a-z0-9_.-]", "_");
        return org.bukkit.NamespacedKey.minecraft(safe.isEmpty() || safe.equals("_") ? "world" : safe);
    }

    /** Makes (or returns) an extra named world backed by one of Titan's three dimensions. */
    static TitanWorld createWorld(org.bukkit.WorldCreator creator) {
        String name = creator.name();
        if (name == null || name.isBlank()) {
            throw new IllegalArgumentException("A world needs a name");
        }
        String lower = name.toLowerCase(java.util.Locale.ROOT);
        TitanWorld known = extraWorlds.get(lower);
        if (known != null) {
            return known;
        }
        org.bukkit.NamespacedKey key = worldKey(creator, name);
        for (TitanWorld one : allWorlds()) {
            if (one.getName().equalsIgnoreCase(name) || one.getKey().equals(key)) {
                return one;
            }
        }
        World.Environment env = creator.environment() == null ? World.Environment.NORMAL : creator.environment();
        TitanWorld made = new TitanWorld(backingDim(env), name, key, env);
        extraWorlds.put(lower, made);
        if (plugins != null) {
            plugins.callEvent(new org.bukkit.event.world.WorldInitEvent(made.api));
            plugins.callEvent(new org.bukkit.event.world.WorldLoadEvent(made.api));
        }
        return made;
    }

    /** Unloads an extra world plugins made; Titan's three dimensions stay loaded. */
    static boolean unloadExtraWorld(World world) {
        for (java.util.Map.Entry<String, TitanWorld> entry : extraWorlds.entrySet()) {
            if (entry.getValue().api == world) {
                if (plugins != null) {
                    org.bukkit.event.world.WorldUnloadEvent event = new org.bukkit.event.world.WorldUnloadEvent(world);
                    plugins.callEvent(event);
                    if (event.isCancelled()) {
                        return false;
                    }
                }
                return extraWorlds.remove(entry.getKey()) != null;
            }
        }
        return false;
    }

    private static TitanBlock blockOf(TitanWorld in, String[] w, int i) { return new TitanBlock(in, Integer.parseInt(w[i]), Integer.parseInt(w[i + 1]), Integer.parseInt(w[i + 2])); }

    /** An entity from its number, kind (a player's own id, or "-" for none) and place, from word `i` on. */
    private static org.bukkit.entity.Entity entityOf(TitanWorld in, String[] w, int i) {
        if (w[i + 1].equals("-")) {
            return null;
        }
        if (w[i + 1].length() == 36) {
            return server.getPlayer(UUID.fromString(w[i + 1]));
        }
        return creatureOf(in, w, i).api;
    }

    private static Creature creatureOf(TitanWorld in, String[] w, int i) {
        Creature it = new Creature(Integer.parseInt(w[i]), w[i + 1], Double.parseDouble(w[i + 2]), Double.parseDouble(w[i + 3]), Double.parseDouble(w[i + 4]));
        it.in = in;
        return it;
    }

    /** Lets plugins hear of it. "no" if one would have it not happen. */
    private static String heardOut(org.bukkit.event.Event event) {
        plugins.callEvent(event);
        return ((org.bukkit.event.Cancellable) event).isCancelled() ? "no" : null;
    }

    private static String happened(String what, String about) {
        if (what.startsWith("+")) {
            return More.of(what.substring(1), about.split("\t", -1));
        }
        String[] w = about.split("\n", 2)[0].split(" ");
        switch (what) {
            case "piston_out", "piston_in" -> {
                TitanWorld in = worldOf(w[0]);
                TitanBlock piston = blockOf(in, w, 1);
                org.bukkit.block.BlockFace way = FACES[Integer.parseInt(w[4])];
                java.util.List<org.bukkit.block.Block> moved = new java.util.ArrayList<>();
                for (int i = 5; i + 2 < w.length; i += 3) {
                    moved.add(blockOf(in, w, i).api);
                }
                return heardOut(what.equals("piston_out") ? new org.bukkit.event.block.BlockPistonExtendEvent(piston.api, moved, way) : new org.bukkit.event.block.BlockPistonRetractEvent(piston.api, moved, way));
            }
            case "flow" -> {
                TitanWorld in = worldOf(w[0]);
                return heardOut(new org.bukkit.event.block.BlockFromToEvent(blockOf(in, w, 1).api, blockOf(in, w, 4).api));
            }
            case "change" -> {
                TitanWorld in = worldOf(w[0]);
                Creature it = creatureOf(in, w, 1);
                if (!w[6].equals("-")) {
                    it.shooter = server.getPlayer(UUID.fromString(w[6]));
                }
                return heardOut(new org.bukkit.event.entity.EntityChangeBlockEvent(it.api, blockOf(in, w, 7).api, new TitanBlockData(w[10]).api));
            }
            case "held", "sneak", "sprint", "mode", "eat", "food", "swap", "kick", "to_bed", "got_up", "stop_using_item", "launch_projectile", "fail_move", "velocity" -> {
                TitanPlayer player = players.get(UUID.fromString(w[0]));
                return player == null ? null : News.of(player, what, w, about);
            }
            case "shear_block", "anvil_damaged" -> {
                TitanPlayer player = players.get(UUID.fromString(w[1]));
                return player == null ? null : News.of(player, what, w, about);
            }
            case "console", "ping", "sky", "born", "launch", "land", "decay", "form", "grow", "spread", "fade", "chunks_in", "chunks_out", "knockback", "entity_move", "air_change", "broadcast" -> {
                return News.of(what, w, about);
            }
            case "trod" -> {
                TitanPlayer player = players.get(UUID.fromString(w[0]));
                if (player == null) {
                    return null;
                }
                org.bukkit.event.player.PlayerInteractEvent event = new org.bukkit.event.player.PlayerInteractEvent(player.api, org.bukkit.event.block.Action.PHYSICAL, null, blockOf(player.world(), w, 1).api, org.bukkit.block.BlockFace.SELF, null);
                plugins.callEvent(event);
                return event.useInteractedBlock() == org.bukkit.event.Event.Result.DENY ? "no" : null;
            }
            case "sign" -> {
                TitanPlayer player = players.get(UUID.fromString(w[0]));
                if (player == null) {
                    return null;
                }
                var words = net.kyori.adventure.text.serializer.legacy.LegacyComponentSerializer.legacySection();
                String[] given = about.split("\n", -1);
                java.util.List<net.kyori.adventure.text.Component> lines = new java.util.ArrayList<>();
                for (int i = 1; i <= 4; i++) {
                    lines.add(words.deserialize(i < given.length ? given[i] : ""));
                }
                org.bukkit.block.sign.Side side = w[4].equals("true") ? org.bukkit.block.sign.Side.FRONT : org.bukkit.block.sign.Side.BACK;
                org.bukkit.event.block.SignChangeEvent event = new org.bukkit.event.block.SignChangeEvent(blockOf(player.world(), w, 1).api, player.api, lines, side);
                plugins.callEvent(event);
                if (event.isCancelled()) {
                    return "no";
                }
                StringBuilder now = new StringBuilder();
                for (int i = 0; i < 4; i++) {
                    net.kyori.adventure.text.Component line = i < event.lines().size() ? event.line(i) : null;
                    now.append(i == 0 ? "=" : "\n=").append(line == null ? "" : words.serialize(line).replace("\n", " "));
                }
                return now.toString();
            }
            case "pickup" -> {
                TitanPlayer player = players.get(UUID.fromString(w[0]));
                if (player == null) {
                    return null;
                }
                Creature.Dropped lying = new Creature.Dropped(Items.stack(TitanBlock.material(w[2]), Integer.parseInt(w[3])), player);
                lying.id = Integer.parseInt(w[1]);
                lying.at = new org.bukkit.Location(player.world().api, Double.parseDouble(w[4]), Double.parseDouble(w[5]), Double.parseDouble(w[6]));
                org.bukkit.entity.Item item = Stub.of(org.bukkit.entity.Item.class, lying);
                if (!w[7].equals("-")) {
                    Creature arrow = new Creature(lying.id, w[7], lying.at.getX(), lying.at.getY(), lying.at.getZ());
                    arrow.in = player.world();
                    return arrow.api instanceof org.bukkit.entity.AbstractArrow one ? heardOut(new org.bukkit.event.player.PlayerPickupArrowEvent(player.api, item, one)) : null;
                }
                // (There are three of these, from three ages of Bukkit; each may stop it.)
                for (org.bukkit.event.Event event : new org.bukkit.event.Event[] {
                    new org.bukkit.event.player.PlayerAttemptPickupItemEvent(player.api, item, 0),
                    new org.bukkit.event.player.PlayerPickupItemEvent(player.api, item, 0),
                    new org.bukkit.event.entity.EntityPickupItemEvent(player.api, item, 0)}) {
                    if (heardOut(event) != null) {
                        return "no";
                    }
                }
                return null;
            }
            case "shot" -> {
                TitanWorld in = worldOf(w[0]);
                Creature arrow = creatureOf(in, w, 1);
                org.bukkit.entity.Entity by = entityOf(in, w, 6);
                org.bukkit.entity.Entity victim = entityOf(in, w, 11);
                if (victim == null) {
                    return null;
                }
                arrow.shooter = by instanceof org.bukkit.projectiles.ProjectileSource one ? one : null;
                double damage = Double.parseDouble(w[16]);
                org.bukkit.damage.DamageSource source = new TitanServer.Damage(null).build();
                if (victim instanceof org.bukkit.entity.Hanging hanging) {
                    return heardOut(new org.bukkit.event.hanging.HangingBreakByEntityEvent(hanging, by == null ? arrow.api : by, source));
                }
                if (victim instanceof org.bukkit.entity.Vehicle vehicle && !(victim instanceof org.bukkit.entity.LivingEntity)) {
                    return heardOut(new org.bukkit.event.vehicle.VehicleDamageEvent(vehicle, source, by == null ? arrow.api : by, damage));
                }
                return heardOut(new org.bukkit.event.entity.EntityDamageByEntityEvent(arrow.api, victim, org.bukkit.event.entity.EntityDamageEvent.DamageCause.PROJECTILE, source, damage));
            }
            default -> { return null; }
        }
    }

    /** Whether a plugin wants to be told of connections. */
    public static void wired(boolean wanted) { backend.ask("wired", wanted ? "1" : "0", ""); }

    static int port() { return server.getPort(); }

    public static void wireOpened(int id, String address, int port) { Wire.opened(id, address, port); }
    public static void wireRead(int id, byte[] packet) { Wire.read(id, packet); }
    public static void wireWrite(int id, byte[] packet) { Wire.write(id, packet); }
    public static void wireOver(int id) { Wire.over(id); }

    /** Fire is about to be lit in a block, to spread to it, or to eat it ("BURN"). True if a plugin would have it not happen. */
    public static boolean ignited(String cause, String uuid, int dim, int x, int y, int z, int fromX, int fromY, int fromZ) {
        synchronized (TURN) {
            holder = Thread.currentThread();
            try {
                TitanWorld in = worlds[Math.max(0, Math.min(2, dim))];
                org.bukkit.block.Block block = new TitanBlock(in, x, y, z).api;
                org.bukkit.block.Block from = x == fromX && y == fromY && z == fromZ ? null : new TitanBlock(in, fromX, fromY, fromZ).api;
                if (cause.equals("BURN")) {
                    org.bukkit.event.block.BlockBurnEvent event = new org.bukkit.event.block.BlockBurnEvent(block, from);
                    plugins.callEvent(event);
                    return event.isCancelled();
                }
                org.bukkit.entity.Player who = uuid.isEmpty() ? null : server.getPlayer(UUID.fromString(uuid));
                org.bukkit.event.block.BlockIgniteEvent event = new org.bukkit.event.block.BlockIgniteEvent(block, org.bukkit.event.block.BlockIgniteEvent.IgniteCause.valueOf(cause), who, from);
                plugins.callEvent(event);
                if (event.isCancelled() || !cause.equals("SPREAD")) {
                    return event.isCancelled();
                }
                org.bukkit.block.BlockState after = TitanBlock.placed(in, x, y, z, "fire").getState();
                org.bukkit.event.block.BlockSpreadEvent spread = new org.bukkit.event.block.BlockSpreadEvent(block, from, after);
                plugins.callEvent(spread);
                return spread.isCancelled();
            } catch (Throwable t) {
                failed("a plugin", "being told of fire", t);
                return false;
            } finally {
                holder = null;
            }
        }
    }

    /**
     * Something is going off and would break these blocks (x, y and z of each in a row): those
     * plugins let it break, as places in that row. `kind` is what goes off, or nothing for a block.
     */
    public static int[] exploding(String kind, int dim, double x, double y, double z, float yield, int[] cells) {
        synchronized (TURN) {
            holder = Thread.currentThread();
            try {
                TitanWorld in = worlds[Math.max(0, Math.min(2, dim))];
                java.util.List<org.bukkit.block.Block> list = new java.util.ArrayList<>();
                Map<TitanBlock, Integer> places = new java.util.HashMap<>();
                for (int i = 0; i + 2 < cells.length; i += 3) {
                    TitanBlock one = new TitanBlock(in, cells[i], cells[i + 1], cells[i + 2]);
                    places.put(one, i / 3);
                    list.add(one.api);
                }
                org.bukkit.event.Event event;
                if (kind.isEmpty()) {
                    TitanBlock middle = new TitanBlock(in, (int) Math.floor(x), (int) Math.floor(y), (int) Math.floor(z));
                    event = new org.bukkit.event.block.BlockExplodeEvent(middle.api, middle.getState(), list, yield, org.bukkit.ExplosionResult.DESTROY);
                } else {
                    Creature it = new Creature(-1, kind, x, y, z);
                    it.in = in;
                    event = new org.bukkit.event.entity.EntityExplodeEvent(it.api, new org.bukkit.Location(in.api, x, y, z), list, yield, org.bukkit.ExplosionResult.DESTROY);
                }
                plugins.callEvent(event);
                if (((org.bukkit.event.Cancellable) event).isCancelled()) {
                    return new int[0];
                }
                return list.stream().map(one -> places.get(Stub.behind(one))).filter(java.util.Objects::nonNull).mapToInt(Integer::intValue).toArray();
            } catch (Throwable t) {
                failed("a plugin", "being told of an explosion", t);
                return null;
            } finally {
                holder = null;
            }
        }
    }

    /** Bytes came from a player's game on a named channel: the plugins that listen on it are told. */
    public static void pluginMessage(String uuid, String channel, byte[] data) {
        tell(uuid, player -> {
            if (channel.equals("minecraft:register") || channel.equals("minecraft:unregister")) {
                // (The game saying which channels it listens on: names with a zero byte between.)
                for (String one : new String(data, java.nio.charset.StandardCharsets.UTF_8).split("\u0000")) {
                    if (one.isEmpty()) {
                        continue;
                    }
                    if (channel.endsWith(":register")) {
                        if (player.channels.add(one)) {
                            plugins.callEvent(new org.bukkit.event.player.PlayerRegisterChannelEvent(player.api, one));
                        }
                    } else if (player.channels.remove(one)) {
                        plugins.callEvent(new org.bukkit.event.player.PlayerUnregisterChannelEvent(player.api, one));
                    }
                }
            } else {
                server.getMessenger().dispatchIncomingMessage(player.api, channel, data);
            }
            return false;
        });
    }

    /** A player stepped into another block. */
    public static void moved(String uuid, int x, int y, int z) {
        // (A step is not worth waiting for a busy plugin to hear of.)
        Thread busy = holder;
        if (busy != null && busy != Thread.currentThread()) {
            return;
        }
        tell(uuid, player -> {
            org.bukkit.Location to = player.getLocation();
            org.bukkit.Location from = player.last == null ? to : player.last;
            player.last = to;
            plugins.callEvent(new org.bukkit.event.player.PlayerMoveEvent(player.api, from, to));
            return false;
        });
    }

    public static void died(String uuid) {
        tell(uuid, player -> {
            plugins.callEvent(new org.bukkit.event.entity.PlayerDeathEvent(player.api, null, new java.util.ArrayList<>(), 0, net.kyori.adventure.text.Component.text(player.name + " died"), false));
            return false;
        });
    }

    public static void respawned(String uuid) {
        tell(uuid, player -> {
            plugins.callEvent(new org.bukkit.event.player.PlayerRespawnEvent(player.api, player.getLocation(), false));
            return false;
        });
    }

    /**
     * A command somebody typed (without its slash). True if a plugin took it, or stopped it; false
     * for the server to carry on with it as its own. An empty uuid is the console.
     */
    public static boolean command(String uuid, String line) {
        synchronized (TURN) {
            holder = Thread.currentThread();
            try {
                CommandSender sender = console.api;
                if (!uuid.isEmpty()) {
                    TitanPlayer player = players.get(UUID.fromString(uuid));
                    if (player == null) {
                        return false;
                    }
                    PlayerCommandPreprocessEvent event = new PlayerCommandPreprocessEvent(player.api, "/" + line);
                    plugins.callEvent(event);
                    if (event.isCancelled()) {
                        return true;
                    }
                    line = event.getMessage().startsWith("/") ? event.getMessage().substring(1) : event.getMessage();
                    sender = player.api;
                }
                String word = line.split(" ", 2)[0];
                Command known = commands.getCommand(word);
                if (known == null || !Plugins.ours(known)) {
                    return false;
                }
                // (A plugin that would not start has no say: the server's own command of that name, if any, is run.)
                if (known instanceof org.bukkit.command.PluginIdentifiableCommand pc && !pc.getPlugin().isEnabled()) {
                    return false;
                }
                try {
                    commands.dispatch(sender, line);
                } catch (Throwable t) {
                    failed(known instanceof org.bukkit.command.PluginIdentifiableCommand pc ? pc.getPlugin() : word, "running /" + word, t.getCause() != null ? t.getCause() : t);
                    sender.sendMessage("\u00a7cThat command failed; the server's log says why.");
                }
                return true;
            } finally {
                holder = null;
            }
        }
    }

    /** The words that would finish what somebody has typed of a plugin's command. */
    public static String[] complete(String uuid, String line) {
        synchronized (TURN) {
            holder = Thread.currentThread();
            try {
                CommandSender sender = console.api;
                if (!uuid.isEmpty()) {
                    TitanPlayer player = players.get(UUID.fromString(uuid));
                    if (player == null) {
                        return new String[0];
                    }
                    sender = player.api;
                }
                if (heard(com.destroystokyo.paper.event.server.AsyncTabCompleteEvent.class)) {
                    var event = new com.destroystokyo.paper.event.server.AsyncTabCompleteEvent(sender, "/" + line, true, null);
                    plugins.callEvent(event);
                    if (event.isCancelled() || event.isHandled()) {
                        return event.isCancelled() ? new String[0] : event.getCompletions().toArray(new String[0]);
                    }
                }
                java.util.List<String> found = commands.tabComplete(sender, line);
                return found == null ? new String[0] : found.toArray(new String[0]);
            } catch (Throwable t) {
                return new String[0];
            } finally {
                holder = null;
            }
        }
    }
}
