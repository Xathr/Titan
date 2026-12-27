package titan.bridge;

import com.mojang.brigadier.CommandDispatcher;
import com.mojang.brigadier.exceptions.CommandSyntaxException;
import com.mojang.brigadier.suggestion.Suggestion;
import com.mojang.brigadier.tree.LiteralCommandNode;
import io.papermc.paper.command.brigadier.BasicCommand;
import io.papermc.paper.command.brigadier.CommandSourceStack;
import io.papermc.paper.command.brigadier.Commands;
import io.papermc.paper.plugin.configuration.PluginMeta;
import io.papermc.paper.plugin.lifecycle.event.LifecycleEventManager;
import io.papermc.paper.plugin.lifecycle.event.handler.LifecycleEventHandler;
import io.papermc.paper.plugin.lifecycle.event.handler.configuration.PrioritizedLifecycleEventHandlerConfiguration;
import io.papermc.paper.plugin.lifecycle.event.registrar.ReloadableRegistrarEvent;
import io.papermc.paper.plugin.lifecycle.event.types.LifecycleEventType;
import io.papermc.paper.plugin.lifecycle.event.types.TagEventTypeProvider;
import java.util.ArrayList;
import java.util.Collection;
import java.util.LinkedHashSet;
import java.util.List;
import java.util.Set;
import org.bukkit.Location;
import org.bukkit.command.Command;
import org.bukkit.command.CommandSender;
import org.bukkit.entity.Entity;
import org.bukkit.entity.Player;
import org.bukkit.plugin.Plugin;

/**
 * The newer way Paper has for plugins to add commands: a plugin says it wants to hear when
 * commands are gathered, and is then handed something to register them with, each a tree of
 * words and arguments (Brigadier's). Titan gathers them when the plugin has started, and runs
 * and completes them through that same tree.
 */
public final class Lifecycle {
    private Lifecycle() { }

    /** The trees of every command added this way. */
    static final CommandDispatcher<CommandSourceStack> DISPATCHER = new CommandDispatcher<>();
    /** What plugins asked to be told of and have not been yet. */
    private static final List<Wanted> WAITING = new ArrayList<>();

    /** A kind of thing to be told of ("commands"), by name. */
    public static final class Type {
        final String name;
        Type(String name) { this.name = name; }
        public String name() { return name; }
        public Object newHandler(LifecycleEventHandler<?> handler) { return new Wanted(this, handler).api; }
    }

    /** One plugin's wish to be told of one kind of thing. */
    public static final class Wanted {
        final Type type;
        final LifecycleEventHandler<?> handler;
        java.util.function.Supplier<? extends Plugin> plugin;
        final PrioritizedLifecycleEventHandlerConfiguration<?> api = Stub.of(PrioritizedLifecycleEventHandlerConfiguration.class, this);

        Wanted(Type type, LifecycleEventHandler<?> handler) {
            this.type = type;
            this.handler = handler;
        }

        public Object priority(int priority) { return api; }
        public Object monitor() { return api; }
    }

    /** A kind of thing to be told of, for the API to hand to plugins. */
    public static Object type(String name, boolean prioritized) {
        Type type = new Type(name);
        return prioritized ? Stub.of(LifecycleEventType.Prioritizable.class, type) : Stub.of(LifecycleEventType.Monitorable.class, type);
    }

    public static TagEventTypeProvider tags() {
        return Stub.of(TagEventTypeProvider.class, new Object());
    }

    /** What a plugin registers its wishes with. */
    public static final class Manager {
        final java.util.function.Supplier<? extends Plugin> plugin;
        Manager(java.util.function.Supplier<? extends Plugin> plugin) { this.plugin = plugin; }

        public void registerEventHandler(io.papermc.paper.plugin.lifecycle.event.handler.configuration.LifecycleEventHandlerConfiguration<?> wish) {
            if (Stub.behind(wish) instanceof Wanted wanted) {
                wanted.plugin = plugin;
                Plugin now = plugin.get();
                synchronized (WAITING) {
                    WAITING.add(wanted);
                }
                // A plugin already running is told at once; one still starting, when it has started.
                if (now != null && now.isEnabled()) {
                    tell();
                }
            }
        }
    }

    @SuppressWarnings("unchecked")
    static LifecycleEventManager<Plugin> manager(java.util.function.Supplier<? extends Plugin> plugin) {
        return Stub.of(LifecycleEventManager.class, new Manager(plugin));
    }

    /** Tells every plugin that is waiting of what it asked for (its commands are gathered). */
    @SuppressWarnings({"unchecked", "rawtypes"})
    static void tell() {
        List<Wanted> now;
        synchronized (WAITING) {
            now = new ArrayList<>(WAITING);
            WAITING.clear();
        }
        for (Wanted wanted : now) {
            Plugin plugin = wanted.plugin.get();
            if (!wanted.type.name.equals("commands") || plugin == null) {
                continue;
            }
            try {
                ((LifecycleEventHandler) wanted.handler).run(Stub.of(ReloadableRegistrarEvent.class, new Gathering(plugin)));
            } catch (Throwable t) {
                Host.failed(plugin, "adding its commands", t);
            }
        }
    }

    /** The gathering of one plugin's commands. */
    public static final class Gathering {
        final Commands registrar;
        Gathering(Plugin plugin) { this.registrar = Stub.of(Commands.class, new Registrar(plugin)); }
        public Commands registrar() { return registrar; }
        public ReloadableRegistrarEvent.Cause cause() { return ReloadableRegistrarEvent.Cause.INITIAL; }
    }

    /** What a plugin registers its commands with. */
    public static final class Registrar {
        final Plugin plugin;
        Registrar(Plugin plugin) { this.plugin = plugin; }

        public CommandDispatcher<CommandSourceStack> getDispatcher() { return DISPATCHER; }

        public Set<String> register(LiteralCommandNode<CommandSourceStack> node, String description, Collection<String> aliases) {
            Set<String> names = new LinkedHashSet<>();
            DISPATCHER.getRoot().addChild(node);
            names.add(node.getLiteral());
            for (String alias : aliases) {
                DISPATCHER.getRoot().addChild(io.papermc.paper.command.brigadier.Commands.literal(alias).requires(node.getRequirement()).executes(node.getCommand()).redirect(node).build());
                names.add(alias);
            }
            for (String name : names) {
                Host.commands.register(name, plugin.getName(), new Tree(name, description == null ? "" : description, plugin));
            }
            return names;
        }

        public Set<String> register(PluginMeta meta, LiteralCommandNode<CommandSourceStack> node, String description, Collection<String> aliases) { return register(node, description, aliases); }
        public Set<String> registerWithFlags(PluginMeta meta, LiteralCommandNode<CommandSourceStack> node, String description, Collection<String> aliases, Set<?> flags) { return register(node, description, aliases); }

        /** A plain command: a name, and something that takes whatever words follow it. */
        public Set<String> register(String name, String description, Collection<String> aliases, BasicCommand command) {
            Set<String> names = new LinkedHashSet<>();
            names.add(name);
            names.addAll(aliases);
            for (String one : names) {
                Host.commands.register(one, plugin.getName(), new Plain(one, description == null ? "" : description, plugin, command));
            }
            return names;
        }

        public Set<String> register(PluginMeta meta, String name, String description, Collection<String> aliases, BasicCommand command) { return register(name, description, aliases, command); }
    }

    /** Whoever runs a command, as its tree is handed them. */
    public static final class Source {
        final CommandSender sender;
        final CommandSourceStack api = Stub.of(CommandSourceStack.class, this);
        Source(CommandSender sender) { this.sender = sender; }
        public CommandSender getSender() { return sender; }
        public Entity getExecutor() { return sender instanceof Entity entity ? entity : null; }
        public Location getLocation() { return sender instanceof Entity entity ? entity.getLocation() : new Location(Host.world.api, 0, 0, 0); }
        public CommandSourceStack withLocation(Location at) { return api; }
        public CommandSourceStack withExecutor(Entity entity) { return api; }
        public void sendReply(net.kyori.adventure.text.ComponentLike text) { sender.sendMessage(text.asComponent()); }
        public void sendSuccess(net.kyori.adventure.text.ComponentLike text, boolean tellOthers) { sender.sendMessage(text.asComponent()); }
        public void sendFailure(net.kyori.adventure.text.ComponentLike text) { sender.sendMessage(text.asComponent().colorIfAbsent(net.kyori.adventure.text.format.NamedTextColor.RED)); }

        public Player getPlayerOrThrow() throws CommandSyntaxException {
            if (sender instanceof Player player) {
                return player;
            }
            throw new com.mojang.brigadier.exceptions.SimpleCommandExceptionType(new com.mojang.brigadier.LiteralMessage("A player is required to run this command here")).create();
        }

        public Entity getEntityOrThrow() throws CommandSyntaxException { return getPlayerOrThrow(); }
    }

    /** A command added this way, as the server's list of commands holds it. */
    private abstract static class Added extends Command implements org.bukkit.command.PluginIdentifiableCommand {
        final Plugin plugin;

        Added(String name, String description, Plugin plugin) {
            super(name, description, "/" + name, new ArrayList<>());
            this.plugin = plugin;
        }

        @Override public Plugin getPlugin() { return plugin; }
    }

    /** One run through its tree. */
    static final class Tree extends Added {
        Tree(String name, String description, Plugin plugin) { super(name, description, plugin); }

        private static String line(String label, String[] args) {
            return args.length == 0 ? label : label + " " + String.join(" ", args);
        }

        @Override
        public boolean execute(CommandSender sender, String label, String[] args) {
            try {
                DISPATCHER.execute(line(getName(), args), new Source(sender).api);
            } catch (CommandSyntaxException e) {
                sender.sendMessage("§c" + e.getMessage());
            }
            return true;
        }

        @Override
        public List<String> tabComplete(CommandSender sender, String alias, String[] args) {
            List<String> out = new ArrayList<>();
            try {
                for (Suggestion one : DISPATCHER.getCompletionSuggestions(DISPATCHER.parse(line(getName(), args), new Source(sender).api)).get().getList()) {
                    out.add(one.getText());
                }
            } catch (Exception e) {
                // nothing to offer
            }
            return out;
        }
    }

    /** One that takes its words as they come. */
    static final class Plain extends Added {
        final BasicCommand command;

        Plain(String name, String description, Plugin plugin, BasicCommand command) {
            super(name, description, plugin);
            this.command = command;
        }

        @Override
        public boolean execute(CommandSender sender, String label, String[] args) {
            if (!command.canUse(sender)) {
                sender.sendMessage("§cYou may not use that command.");
                return true;
            }
            try {
                command.execute(new Source(sender).api, args);
            } catch (CommandSyntaxException e) {
                sender.sendMessage("§c" + e.getMessage());
            }
            return true;
        }

        @Override
        public List<String> tabComplete(CommandSender sender, String alias, String[] args) {
            return new ArrayList<>(command.suggest(new Source(sender).api, args));
        }
    }
}
