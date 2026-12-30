package titan.proxy;

import com.mojang.brigadier.CommandDispatcher;
import com.mojang.brigadier.exceptions.CommandSyntaxException;
import com.mojang.brigadier.suggestion.Suggestion;
import com.mojang.brigadier.suggestion.Suggestions;
import com.mojang.brigadier.tree.CommandNode;
import com.velocitypowered.api.command.BrigadierCommand;
import com.velocitypowered.api.command.Command;
import com.velocitypowered.api.command.CommandMeta;
import com.velocitypowered.api.command.CommandSource;
import com.velocitypowered.api.command.RawCommand;
import com.velocitypowered.api.command.SimpleCommand;
import java.util.ArrayList;
import java.util.Collection;
import java.util.LinkedHashSet;
import java.util.List;
import java.util.Locale;
import java.util.Map;
import java.util.Set;
import java.util.concurrent.CompletableFuture;
import java.util.concurrent.ConcurrentHashMap;

/** The commands plugins add to the proxy: of the three kinds Velocity has, each under one or more names. */
public final class Commands {
    private final Map<String, Command> byName = new ConcurrentHashMap<>();
    private final Map<String, Meta> metas = new ConcurrentHashMap<>();
    private final CommandDispatcher<CommandSource> trees = new CommandDispatcher<>();

    /** The names a command goes by, and whose it is. */
    public static final class Meta {
        final Set<String> names = new LinkedHashSet<>();
        final List<CommandNode<CommandSource>> hints = new ArrayList<>();
        Object plugin;
        final CommandMeta api = Stub.of(CommandMeta.class, this);
        final CommandMeta.Builder builder = Stub.of(CommandMeta.Builder.class, this);

        Meta(String first) { names.add(first.toLowerCase(Locale.ROOT)); }
        public CommandMeta.Builder aliases(String... more) { for (String one : more) names.add(one.toLowerCase(Locale.ROOT)); return builder; }
        public CommandMeta.Builder hint(CommandNode<CommandSource> node) { hints.add(node); return builder; }
        public CommandMeta.Builder plugin(Object owner) { plugin = owner; return builder; }
        public CommandMeta build() { return api; }
        public Collection<String> getAliases() { return names; }
        public Collection<CommandNode<CommandSource>> getHints() { return hints; }
        public Object getPlugin() { return plugin; }
    }

    public CommandMeta.Builder metaBuilder(String alias) { return new Meta(alias).builder; }
    public CommandMeta.Builder metaBuilder(BrigadierCommand command) { return new Meta(command.getNode().getName()).builder; }

    public void register(CommandMeta meta, Command command) {
        Meta mine = (Meta) Stub.behind(meta);
        if (command instanceof BrigadierCommand tree) {
            trees.getRoot().addChild(tree.getNode());
        }
        for (String name : mine.names) {
            byName.put(name, command);
            metas.put(name, mine);
            Host.backend.registerCommand(name, mine.plugin == null ? "" : Host.plugins.nameOf(mine.plugin));
        }
    }

    public void register(String alias, Command command, String... more) { register(new Meta(alias).aliases(more).build(), command); }
    public void register(BrigadierCommand command) { register(new Meta(command.getNode().getName()).build(), command); }
    public void unregister(String alias) { byName.remove(alias.toLowerCase(Locale.ROOT)); metas.remove(alias.toLowerCase(Locale.ROOT)); }
    public void unregister(CommandMeta meta) { meta.getAliases().forEach(this::unregister); }
    public CommandMeta getCommandMeta(String alias) { Meta one = metas.get(alias.toLowerCase(Locale.ROOT)); return one == null ? null : one.api; }
    public Collection<String> getAliases() { return new ArrayList<>(byName.keySet()); }
    public boolean hasCommand(String alias) { return byName.containsKey(alias.toLowerCase(Locale.ROOT)); }
    public boolean hasCommand(String alias, CommandSource source) { return hasCommand(alias); }

    private record Simple(CommandSource source, String alias, String[] arguments) implements SimpleCommand.Invocation { }

    private record Raw(CommandSource source, String alias, String arguments) implements RawCommand.Invocation { }

    private static String[] words(String rest, boolean typing) {
        if (rest.isEmpty()) {
            return new String[0];
        }
        return rest.split(" ", typing ? -1 : 0);
    }

    /** Runs a line (without its slash) for somebody; false if no plugin has a command of that name. */
    boolean run(CommandSource source, String line) {
        String alias = line.split(" ", 2)[0].toLowerCase(Locale.ROOT);
        String rest = line.contains(" ") ? line.substring(line.indexOf(' ') + 1) : "";
        Command command = byName.get(alias);
        if (command == null) {
            return false;
        }
        try {
            if (command instanceof SimpleCommand simple) {
                Simple how = new Simple(source, alias, words(rest.trim(), false));
                if (simple.hasPermission(how)) {
                    simple.execute(how);
                } else {
                    People.tell(source, "§cYou may not use that command.");
                }
            } else if (command instanceof RawCommand raw) {
                Raw how = new Raw(source, alias, rest);
                if (raw.hasPermission(how)) {
                    raw.execute(how);
                } else {
                    People.tell(source, "§cYou may not use that command.");
                }
            } else if (command instanceof BrigadierCommand tree) {
                try {
                    trees.execute(tree.getNode().getName() + (rest.isEmpty() ? "" : " " + rest), source);
                } catch (CommandSyntaxException e) {
                    People.tell(source, "§c" + e.getMessage());
                }
            }
        } catch (Throwable t) {
            Object owner = metas.get(alias) == null ? null : metas.get(alias).plugin;
            Host.failed(owner, "running /" + alias, t);
            People.tell(source, "§cThat command failed; the proxy's log says why.");
        }
        return true;
    }

    /** What a plugin offers for the word being typed of one of its commands. */
    List<String> complete(CommandSource source, String line) {
        String alias = line.split(" ", 2)[0].toLowerCase(Locale.ROOT);
        String rest = line.contains(" ") ? line.substring(line.indexOf(' ') + 1) : "";
        Command command = byName.get(alias);
        try {
            if (command instanceof SimpleCommand simple) {
                return simple.suggest(new Simple(source, alias, words(rest, true)));
            }
            if (command instanceof RawCommand raw) {
                return raw.suggest(new Raw(source, alias, rest));
            }
            if (command instanceof BrigadierCommand tree) {
                List<String> out = new ArrayList<>();
                Suggestions found = trees.getCompletionSuggestions(trees.parse(tree.getNode().getName() + " " + rest, source)).get();
                for (Suggestion one : found.getList()) {
                    out.add(one.getText());
                }
                return out;
            }
        } catch (Throwable t) {
            // nothing to offer
        }
        return List.of();
    }

    public CompletableFuture<Boolean> executeAsync(CommandSource source, String line) { return CompletableFuture.completedFuture(Host.runLine(source, line)); }
    public CompletableFuture<Boolean> executeImmediatelyAsync(CommandSource source, String line) { return CompletableFuture.completedFuture(run(source, line)); }
    public CompletableFuture<List<String>> offerSuggestions(CommandSource source, String line) { return CompletableFuture.completedFuture(complete(source, line)); }

    public CompletableFuture<Suggestions> offerBrigadierSuggestions(CommandSource source, String line) {
        String alias = line.split(" ", 2)[0].toLowerCase(Locale.ROOT);
        String rest = line.contains(" ") ? line.substring(line.indexOf(' ') + 1) : "";
        if (!(byName.get(alias) instanceof BrigadierCommand tree)) {
            return CompletableFuture.completedFuture(Suggestions.empty());
        }
        try {
            return trees.getCompletionSuggestions(trees.parse(tree.getNode().getName() + " " + rest, source));
        } catch (Throwable t) {
            return CompletableFuture.completedFuture(Suggestions.empty());
        }
    }
}
