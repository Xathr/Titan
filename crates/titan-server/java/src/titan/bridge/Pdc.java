package titan.bridge;

import java.io.IOException;
import java.util.ArrayList;
import java.util.LinkedHashSet;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import java.util.Set;
import java.util.function.Consumer;
import java.util.function.Function;
import io.papermc.paper.persistence.PersistentDataKey;
import org.bukkit.NamespacedKey;
import org.bukkit.persistence.ListPersistentDataType;
import org.bukkit.persistence.PersistentDataAdapterContext;
import org.bukkit.persistence.PersistentDataContainer;
import org.bukkit.persistence.PersistentDataType;

/** What plugins keep on a thing for good: saved with it, by a plugin's own names. */
public final class Pdc {
    private Map<String, Object> kept;
    /** Told of what is kept, each time it changes. */
    private final Consumer<Map<String, Object>> save;
    final PersistentDataContainer api = Stub.of(PersistentDataContainer.class, this);

    private static final PersistentDataAdapterContext MAKER = () -> new Pdc(new LinkedHashMap<>(), null).api;

    Pdc(Map<String, Object> kept, Consumer<Map<String, Object>> save) {
        this.kept = kept;
        this.save = save;
    }

    static PersistentDataContainer empty() { return MAKER.newPersistentDataContainer(); }

    /** Kept in the world's own store of such things ({@code /data get storage titan:plugins}). */
    static PersistentDataContainer stored(String of) {
        String path = "\"" + of + "\"";
        return new Pdc(Nbt.readMap(Game.storage(path)), now -> Game.storage(path, now)).api;
    }

    private void changed() {
        if (save != null) {
            save.accept(kept);
        }
    }

    // Containers within containers, and lists of any of it, are put in as what they hold.
    private static Object in(Object value) {
        if (value instanceof PersistentDataContainer one) {
            return Stub.behind(one) instanceof Pdc p ? Nbt.copy(p.kept) : new LinkedHashMap<>();
        }
        if (value instanceof PersistentDataContainer[] many) {
            List<Object> out = new ArrayList<>();
            for (PersistentDataContainer one : many) out.add(in(one));
            return out;
        }
        if (value instanceof List<?> many) {
            List<Object> out = new ArrayList<>();
            many.forEach(one -> out.add(in(one)));
            return out;
        }
        return Nbt.copy(value);
    }

    private static Object out(Object value, PersistentDataType<?, ?> type) {
        Class<?> wanted = type.getPrimitiveType();
        if (type instanceof ListPersistentDataType<?, ?> list) {
            if (!(value instanceof List<?> many)) {
                return null;
            }
            List<Object> out = new ArrayList<>();
            for (Object one : many) {
                Object got = out(one, list.elementType());
                if (got == null) {
                    return null;
                }
                out.add(got);
            }
            return out;
        }
        if (wanted == PersistentDataContainer.class) {
            return value instanceof Map<?, ?> ? new Pdc(Nbt.map(Nbt.copy(value)), null).api : null;
        }
        if (wanted == PersistentDataContainer[].class) {
            if (!(value instanceof List<?> many)) {
                return null;
            }
            return many.stream().map(one -> new Pdc(Nbt.map(Nbt.copy(one)), null).api).toArray(PersistentDataContainer[]::new);
        }
        if (wanted == Set.class && value instanceof List<?> many) {
            return new LinkedHashSet<>(many);
        }
        if (wanted == Map.class && value instanceof Map<?, ?>) {
            return value;
        }
        return wanted.isInstance(value) ? value : null;
    }

    /** A custom type for primitives, arrays, lists, maps and sets kept by their primitive shape. */
    public static <P, C> PersistentDataType<P, C> type(Class<P> primitive, Class<C> complex,
            Function<C, P> to, Function<P, C> from) {
        return new PersistentDataType<>() {
            @Override public Class<P> getPrimitiveType() { return primitive; }
            @Override public Class<C> getComplexType() { return complex; }
            @Override public P toPrimitive(C value, PersistentDataAdapterContext context) { return to.apply(value); }
            @Override public C fromPrimitive(P value, PersistentDataAdapterContext context) { return from.apply(value); }
        };
    }

    public <P, C> void set(NamespacedKey key, PersistentDataType<P, C> type, C value) {
        kept.put(key.toString(), in(type.toPrimitive(value, MAKER)));
        changed();
    }

    public void remove(NamespacedKey key) {
        if (kept.remove(key.toString()) != null) {
            changed();
        }
    }

    public <P, C> boolean has(NamespacedKey key, PersistentDataType<P, C> type) { Object value = kept.get(key.toString()); return value != null && out(value, type) != null; }
    public boolean has(NamespacedKey key) { return kept.containsKey(key.toString()); }

    @SuppressWarnings("unchecked")
    public <P, C> C get(NamespacedKey key, PersistentDataType<P, C> type) {
        Object value = kept.get(key.toString());
        if (value == null) {
            return null;
        }
        P found = (P) out(value, type);
        if (found == null) {
            throw new IllegalArgumentException("The value kept as " + key + " is not a " + type.getPrimitiveType().getSimpleName());
        }
        return type.fromPrimitive(found, MAKER);
    }

    public <P, C> C getOrDefault(NamespacedKey key, PersistentDataType<P, C> type, C otherwise) { C found = has(key) ? get(key, type) : null; return found == null ? otherwise : found; }

    public Set<NamespacedKey> getKeys() {
        Set<NamespacedKey> out = new LinkedHashSet<>();
        for (String key : kept.keySet()) {
            NamespacedKey one = NamespacedKey.fromString(key);
            if (one != null) out.add(one);
        }
        return out;
    }

    public boolean isEmpty() { return kept.isEmpty(); }
    public int getSize() { return kept.size(); }

    public void copyTo(PersistentDataContainer other, boolean replace) {
        if (Stub.behind(other) instanceof Pdc to) {
            Nbt.map(Nbt.copy(kept)).forEach((k, v) -> { if (replace) to.kept.put(k, v); else to.kept.putIfAbsent(k, v); });
            to.changed();
        }
    }

    public <C> void set(PersistentDataKey<C> key, C value) {
        if (key != null) set(key.key(), key.dataType(), value);
    }

    public void remove(PersistentDataKey<?> key) {
        if (key != null) remove(key.key());
    }

    public boolean has(PersistentDataKey<?> key) {
        return key != null && has(key.key(), key.dataType());
    }

    public <C> C get(PersistentDataKey<C> key) {
        return key == null ? null : get(key.key(), key.dataType());
    }

    public <C> C getOrDefault(PersistentDataKey<C> key, C otherwise) {
        C found = key == null ? null : get(key.key(), key.dataType());
        return found == null ? otherwise : found;
    }

    /** How the value at a key is kept in the game's data, or null when there is none. */
    public PersistentDataType<?, ?> getPrimitiveStorageType(net.kyori.adventure.key.Key key) {
        Object value = key == null ? null : kept.get(key.asString());
        return value == null ? null : primitiveTypeOf(value);
    }

    private static PersistentDataType<?, ?> primitiveTypeOf(Object value) {
        return switch (value) {
            case Byte b -> PersistentDataType.BYTE;
            case Short s -> PersistentDataType.SHORT;
            case Integer i -> PersistentDataType.INTEGER;
            case Long l -> PersistentDataType.LONG;
            case Float f -> PersistentDataType.FLOAT;
            case Double d -> PersistentDataType.DOUBLE;
            case String s -> PersistentDataType.STRING;
            case byte[] a -> PersistentDataType.BYTE_ARRAY;
            case int[] a -> PersistentDataType.INTEGER_ARRAY;
            case long[] a -> PersistentDataType.LONG_ARRAY;
            case Map<?, ?> m -> PersistentDataType.TAG_CONTAINER;
            case List<?> l -> {
                if (l.isEmpty()) yield PersistentDataType.TAG_CONTAINER_ARRAY;
                PersistentDataType<?, ?> element = primitiveTypeOf(l.get(0));
                yield element == null ? null : PersistentDataType.LIST.listTypeFrom(element);
            }
            case null, default -> null;
        };
    }

    public PersistentDataAdapterContext getAdapterContext() { return MAKER; }
    public PersistentDataAdapterContext getAdapter() { return MAKER; }
    public byte[] serializeToBytes() throws IOException { return Nbt.pack(kept); }
    public void readFromBytes(byte[] bytes) throws IOException { readFromBytes(bytes, true); }
    public void readFromBytes(byte[] bytes, boolean clear) throws IOException {
        if (clear) kept.clear();
        kept.putAll(Nbt.unpack(bytes));
        changed();
    }

    @Override public boolean equals(Object other) { return other instanceof Pdc p && Nbt.write(p.kept).equals(Nbt.write(kept)); }
    @Override public int hashCode() { return kept.keySet().hashCode(); }
    @Override public String toString() { return Nbt.write(kept); }
}
