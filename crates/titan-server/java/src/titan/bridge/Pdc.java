package titan.bridge;

import java.io.IOException;
import java.util.ArrayList;
import java.util.LinkedHashSet;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import java.util.Set;
import java.util.function.Consumer;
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
        return wanted.isInstance(value) ? value : null;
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

    public PersistentDataAdapterContext getAdapterContext() { return MAKER; }
    public byte[] serializeToBytes() throws IOException { return Nbt.pack(kept); }
    public void readFromBytes(byte[] bytes, boolean clear) throws IOException {
        if (clear) kept.clear();
        kept.putAll(Nbt.unpack(bytes));
        changed();
    }

    @Override public boolean equals(Object other) { return other instanceof Pdc p && Nbt.write(p.kept).equals(Nbt.write(kept)); }
    @Override public int hashCode() { return kept.keySet().hashCode(); }
    @Override public String toString() { return Nbt.write(kept); }
}
