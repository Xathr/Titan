package io.papermc.paper.command.brigadier.argument;

import com.mojang.brigadier.LiteralMessage;
import com.mojang.brigadier.StringReader;
import com.mojang.brigadier.arguments.ArgumentType;
import com.mojang.brigadier.exceptions.CommandSyntaxException;
import com.mojang.brigadier.exceptions.SimpleCommandExceptionType;
import io.papermc.paper.command.brigadier.CommandSourceStack;
import io.papermc.paper.command.brigadier.argument.resolvers.selector.EntitySelectorArgumentResolver;
import io.papermc.paper.command.brigadier.argument.resolvers.selector.PlayerSelectorArgumentResolver;
import java.util.ArrayList;
import java.util.List;
import org.bukkit.Location;
import org.bukkit.entity.Entity;
import org.bukkit.entity.Player;

/**
 * The game's own kinds of command argument (a position, a player, a colour), for plugins that
 * build their commands as trees. Each reads its words here; the kinds Titan cannot read yet
 * say so when a command using one is typed, and not when the plugin starts.
 */
public final class TitanArguments implements VanillaArgumentProvider {
    private static CommandSyntaxException wrong(String why) {
        return new SimpleCommandExceptionType(new LiteralMessage(why)).create();
    }

    /** A kind this cannot read. */
    private static <T> ArgumentType<T> none(String what) {
        return reader -> { throw wrong("Titan cannot read " + what + " in a plugin's command yet"); };
    }

    /** The next word, up to a space. */
    private static String word(StringReader reader) {
        int from = reader.getCursor();
        while (reader.canRead() && reader.peek() != ' ') {
            reader.skip();
        }
        return reader.getString().substring(from, reader.getCursor());
    }

    /** One number of a position: as written, or `~` and a number for so far from where the command is run. */
    private record Coordinate(boolean relative, double value) {
        static Coordinate read(StringReader reader, boolean whole) throws CommandSyntaxException {
            String text = word(reader);
            if (text.startsWith("^")) {
                throw wrong("Titan cannot read ^ positions in a plugin's command yet");
            }
            boolean relative = text.startsWith("~");
            String number = relative ? text.substring(1) : text;
            try {
                double value = number.isEmpty() ? 0 : Double.parseDouble(number);
                // (A whole number of a block means its middle, where a position is not of blocks.)
                return new Coordinate(relative, !relative && !whole && !number.contains(".") ? value + 0.5 : value);
            } catch (NumberFormatException e) {
                throw wrong("Expected a coordinate, not '" + text + "'");
            }
        }

        double at(double from) { return relative ? from + value : value; }
    }

    /** So many numbers with spaces between; `whole` says of each whether it is kept as written. */
    private static Coordinate[] coordinates(StringReader reader, boolean[] whole) throws CommandSyntaxException {
        Coordinate[] out = new Coordinate[whole.length];
        for (int i = 0; i < whole.length; i++) {
            if (i > 0) {
                reader.expect(' ');
            }
            out[i] = Coordinate.read(reader, whole[i]);
        }
        return out;
    }

    @Override
    public ArgumentType<io.papermc.paper.command.brigadier.argument.resolvers.BlockPositionResolver> blockPosition() {
        return reader -> {
            Coordinate[] c = coordinates(reader, new boolean[] {true, true, true});
            return source -> {
                Location at = source.getLocation();
                return io.papermc.paper.math.Position.block((int) Math.floor(c[0].at(at.getX())), (int) Math.floor(c[1].at(at.getY())), (int) Math.floor(c[2].at(at.getZ())));
            };
        };
    }

    @Override
    public ArgumentType<io.papermc.paper.command.brigadier.argument.resolvers.FinePositionResolver> finePosition(boolean centre) {
        return reader -> {
            // (Only across is a whole number the middle of its block; up is as written.)
            Coordinate[] c = coordinates(reader, new boolean[] {!centre, true, !centre});
            return source -> {
                Location at = source.getLocation();
                return io.papermc.paper.math.Position.fine(c[0].at(at.getX()), c[1].at(at.getY()), c[2].at(at.getZ()));
            };
        };
    }

    /** Who a word means: a name, or one of @s @p @a @r @e (without conditions in brackets). */
    private static List<Entity> chosen(String word, CommandSourceStack source, boolean playersOnly) throws CommandSyntaxException {
        List<Entity> out = new ArrayList<>();
        List<Player> online = new ArrayList<>(org.bukkit.Bukkit.getOnlinePlayers());
        switch (word) {
            case "@s" -> { if (source.getExecutor() != null) out.add(source.getExecutor()); else if (source.getSender() instanceof Entity me) out.add(me); }
            case "@a" -> out.addAll(online);
            case "@r" -> { if (!online.isEmpty()) out.add(online.get(java.util.concurrent.ThreadLocalRandom.current().nextInt(online.size()))); }
            case "@p" -> {
                Location at = source.getLocation();
                Player nearest = null;
                for (Player one : online) {
                    if (one.getWorld().equals(at.getWorld()) && (nearest == null || one.getLocation().distanceSquared(at) < nearest.getLocation().distanceSquared(at))) {
                        nearest = one;
                    }
                }
                if (nearest != null) out.add(nearest);
            }
            case "@e" -> {
                if (playersOnly) throw wrong("Only players may be affected by this command, but the provided selector includes entities");
                out.addAll(source.getLocation().getWorld().getEntities());
            }
            default -> {
                if (word.startsWith("@")) throw wrong("Titan cannot read the selector '" + word + "' in a plugin's command yet");
                Player named = org.bukkit.Bukkit.getPlayerExact(word);
                if (named != null) out.add(named);
            }
        }
        if (playersOnly) {
            out.removeIf(one -> !(one instanceof Player));
        }
        return out;
    }

    private static ArgumentType<PlayerSelectorArgumentResolver> players(boolean one) {
        return reader -> {
            String word = word(reader);
            return source -> {
                List<Player> out = new ArrayList<>();
                for (Entity found : chosen(word, source, true)) out.add((Player) found);
                if (out.isEmpty()) throw wrong("No player was found");
                if (one && out.size() > 1) throw wrong("Only one player is allowed, but the provided selector allows more than one");
                return out;
            };
        };
    }

    private static ArgumentType<EntitySelectorArgumentResolver> entities(boolean one) {
        return reader -> {
            String word = word(reader);
            return source -> {
                List<Entity> out = chosen(word, source, false);
                if (out.isEmpty()) throw wrong("No entity was found");
                if (one && out.size() > 1) throw wrong("Only one entity is allowed, but the provided selector allows more than one");
                return out;
            };
        };
    }

    @Override public ArgumentType<EntitySelectorArgumentResolver> entity() { return entities(true); }
    @Override public ArgumentType<PlayerSelectorArgumentResolver> player() { return players(true); }
    @Override public ArgumentType<EntitySelectorArgumentResolver> entities() { return entities(false); }
    @Override public ArgumentType<PlayerSelectorArgumentResolver> players() { return players(false); }

    @Override
    public ArgumentType<io.papermc.paper.command.brigadier.argument.resolvers.PlayerProfileListResolver> playerProfiles() {
        return reader -> {
            String word = word(reader);
            return source -> {
                List<com.destroystokyo.paper.profile.PlayerProfile> out = new ArrayList<>();
                if (word.startsWith("@")) {
                    for (Entity found : chosen(word, source, true)) out.add(((Player) found).getPlayerProfile());
                } else {
                    out.add(org.bukkit.Bukkit.createProfile(word));
                }
                return out;
            };
        };
    }

    @Override public ArgumentType<io.papermc.paper.command.brigadier.argument.resolvers.ColumnBlockPositionResolver> columnBlockPosition() { return none("a column position"); }
    @Override public ArgumentType<io.papermc.paper.command.brigadier.argument.resolvers.ColumnFinePositionResolver> columnFinePosition(boolean centre) { return none("a column position"); }
    @Override public ArgumentType<io.papermc.paper.command.brigadier.argument.resolvers.RotationResolver> rotation() { return none("a rotation"); }
    @Override public ArgumentType<io.papermc.paper.command.brigadier.argument.resolvers.AngleResolver> angle() { return none("an angle"); }
    @Override public ArgumentType<io.papermc.paper.command.brigadier.argument.AxisSet> axes() { return none("axes"); }
    @Override public ArgumentType<org.bukkit.block.BlockState> blockState() { return none("a block"); }
    @Override public ArgumentType<io.papermc.paper.command.brigadier.argument.predicate.BlockInWorldPredicate> blockInWorldPredicate() { return none("a block test"); }
    @Override public ArgumentType<io.papermc.paper.command.brigadier.argument.predicate.ItemStackPredicate> itemStackPredicate() { return none("an item test"); }
    @Override public ArgumentType<net.kyori.adventure.text.format.Style> style() { return none("a text style"); }
    @Override public ArgumentType<io.papermc.paper.command.brigadier.argument.SignedMessageResolver> signedMessage() { return none("a signed message"); }
    @Override public ArgumentType<org.bukkit.scoreboard.Criteria> objectiveCriteria() { return none("a scoreboard criterion"); }
    @Override public <T> ArgumentType<io.papermc.paper.registry.TypedKey<T>> resourceKey(io.papermc.paper.registry.RegistryKey<T> registry) { return reader -> io.papermc.paper.registry.TypedKey.create(registry, key().parse(reader)); }

    @Override
    public <T> ArgumentType<T> resource(io.papermc.paper.registry.RegistryKey<T> registry) {
        return reader -> {
            net.kyori.adventure.key.Key key = key().parse(reader);
            @SuppressWarnings({"unchecked", "rawtypes"})
            T found = (T) io.papermc.paper.registry.RegistryAccess.registryAccess().getRegistry((io.papermc.paper.registry.RegistryKey) registry).get(key);
            if (found == null) {
                throw wrong("Nothing is called '" + key.asString() + "'");
            }
            return found;
        };
    }

    @Override
    public ArgumentType<org.bukkit.inventory.ItemStack> itemStack() {
        return reader -> {
            String word = word(reader);
            if (word.contains("[") || word.contains("{")) {
                throw wrong("Titan cannot read an item's components in a plugin's command yet");
            }
            org.bukkit.Material found = org.bukkit.Material.matchMaterial(word);
            if (found == null || !found.isItem()) {
                throw wrong("Unknown item '" + word + "'");
            }
            return new org.bukkit.inventory.ItemStack(found);
        };
    }

    /** One of a few named things, by its name in small letters. */
    private static <T> ArgumentType<T> named(String what, java.util.function.Function<String, T> find) {
        return reader -> {
            String word = word(reader);
            T found = null;
            try {
                found = find.apply(word);
            } catch (RuntimeException e) {
                // not one of them
            }
            if (found == null) {
                throw wrong("Unknown " + what + " '" + word + "'");
            }
            return found;
        };
    }

    private static <E extends Enum<E>> ArgumentType<E> named(String what, Class<E> kind) {
        return named(what, word -> Enum.valueOf(kind, word.toUpperCase(java.util.Locale.ROOT)));
    }

    @Override public ArgumentType<net.kyori.adventure.text.format.NamedTextColor> namedColor() { return named("colour", net.kyori.adventure.text.format.NamedTextColor.NAMES::value); }
    @Override public ArgumentType<net.kyori.adventure.text.format.TextColor> hexColor() { return named("colour", word -> net.kyori.adventure.text.format.TextColor.fromHexString(word.startsWith("#") ? word : "#" + word)); }
    @Override public ArgumentType<org.bukkit.GameMode> gameMode() { return named("game mode", org.bukkit.GameMode.class); }
    @Override public ArgumentType<org.bukkit.HeightMap> heightMap() { return named("height map", org.bukkit.HeightMap.class); }
    @Override public ArgumentType<io.papermc.paper.entity.LookAnchor> entityAnchor() { return named("anchor", io.papermc.paper.entity.LookAnchor.class); }
    @Override public ArgumentType<org.bukkit.block.structure.Mirror> templateMirror() { return named("mirror", org.bukkit.block.structure.Mirror.class); }
    @Override public ArgumentType<org.bukkit.block.structure.StructureRotation> templateRotation() { return named("rotation", org.bukkit.block.structure.StructureRotation.class); }
    @Override public ArgumentType<org.bukkit.scoreboard.DisplaySlot> scoreboardDisplaySlot() { return named("display slot", org.bukkit.scoreboard.DisplaySlot.class); }
    @Override public ArgumentType<java.util.UUID> uuid() { return named("UUID", java.util.UUID::fromString); }
    @Override public ArgumentType<org.bukkit.NamespacedKey> namespacedKey() { return named("name", word -> org.bukkit.NamespacedKey.fromString(word.toLowerCase(java.util.Locale.ROOT))); }
    @Override public ArgumentType<net.kyori.adventure.key.Key> key() { return named("name", word -> org.bukkit.NamespacedKey.fromString(word.toLowerCase(java.util.Locale.ROOT))); }

    @Override
    public ArgumentType<org.bukkit.World> world() {
        return named("world", word -> {
            org.bukkit.NamespacedKey key = org.bukkit.NamespacedKey.fromString(word);
            org.bukkit.World found = key == null ? null : org.bukkit.Bukkit.getWorld(key);
            return found != null ? found : org.bukkit.Bukkit.getWorld(word);
        });
    }

    /** Text: as JSON, or between quotes, or the plain word. */
    @Override
    public ArgumentType<net.kyori.adventure.text.Component> component() {
        return reader -> {
            String rest = reader.getRemaining();
            if (rest.startsWith("{") || rest.startsWith("[")) {
                reader.setCursor(reader.getTotalLength());
                try {
                    return net.kyori.adventure.text.serializer.gson.GsonComponentSerializer.gson().deserialize(rest);
                } catch (RuntimeException e) {
                    throw wrong("Invalid chat component: " + e.getMessage());
                }
            }
            return net.kyori.adventure.text.Component.text(reader.readString());
        };
    }

    /** A length of time in ticks: a number, with `t`, `s` or `d` after it for ticks, seconds or days. */
    @Override
    public ArgumentType<Integer> time(int least) {
        return reader -> {
            String word = word(reader);
            int each = word.endsWith("d") ? 24000 : word.endsWith("s") ? 20 : 1;
            String number = word.endsWith("d") || word.endsWith("s") || word.endsWith("t") ? word.substring(0, word.length() - 1) : word;
            try {
                int ticks = Math.round(Float.parseFloat(number) * each);
                if (ticks < least) {
                    throw wrong("The tick count must not be less than " + least + ", found " + ticks);
                }
                return ticks;
            } catch (NumberFormatException e) {
                throw wrong("Invalid time '" + word + "'");
            }
        };
    }

    /** A range of numbers: `5`, `1..5`, `..5` or `1..`. */
    private static <T extends Comparable<T>> com.google.common.collect.Range<T> range(String word, java.util.function.Function<String, T> number) throws CommandSyntaxException {
        try {
            int dots = word.indexOf("..");
            if (dots < 0) {
                return com.google.common.collect.Range.singleton(number.apply(word));
            }
            String low = word.substring(0, dots), high = word.substring(dots + 2);
            if (low.isEmpty() && high.isEmpty()) {
                throw wrong("Expected a value or range of values");
            }
            if (low.isEmpty()) return com.google.common.collect.Range.atMost(number.apply(high));
            if (high.isEmpty()) return com.google.common.collect.Range.atLeast(number.apply(low));
            return com.google.common.collect.Range.closed(number.apply(low), number.apply(high));
        } catch (IllegalArgumentException e) {
            throw wrong("Invalid range '" + word + "'");
        }
    }

    @Override
    public ArgumentType<io.papermc.paper.command.brigadier.argument.range.IntegerRangeProvider> integerRange() {
        return reader -> { com.google.common.collect.Range<Integer> found = range(word(reader), Integer::valueOf); return () -> found; };
    }

    @Override
    public ArgumentType<io.papermc.paper.command.brigadier.argument.range.DoubleRangeProvider> doubleRange() {
        return reader -> { com.google.common.collect.Range<Double> found = range(word(reader), Double::valueOf); return () -> found; };
    }

    @Override
    public ArgumentType<String> pattern(java.util.regex.Pattern pattern, net.kyori.adventure.text.Component otherwise) {
        return reader -> {
            String word = word(reader);
            if (!pattern.matcher(word).matches()) {
                throw wrong(net.kyori.adventure.text.serializer.plain.PlainTextComponentSerializer.plainText().serialize(otherwise));
            }
            return word;
        };
    }
}
