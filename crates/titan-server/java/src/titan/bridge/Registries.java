package titan.bridge;

import io.papermc.paper.registry.RegistryAccess;
import io.papermc.paper.registry.RegistryKey;
import java.lang.reflect.Field;
import java.lang.reflect.Modifier;
import java.lang.reflect.ParameterizedType;
import java.lang.reflect.Type;
import java.util.ArrayList;
import java.util.Iterator;
import java.util.List;
import java.util.Map;
import java.util.concurrent.ConcurrentHashMap;
import java.util.concurrent.atomic.AtomicInteger;
import java.util.stream.Stream;
import org.bukkit.Keyed;
import org.bukkit.NamespacedKey;
import org.bukkit.Registry;

/**
 * The game's registries (sounds, enchantments, biomes and the rest), which its API looks things up
 * in by name. Titan knows these by their names too, so an entry here is its name and little else:
 * enough for a plugin to name one, compare two, and hand one back to the server.
 */
public final class Registries implements RegistryAccess {
    private static final Map<Object, Class<?>> KINDS = new ConcurrentHashMap<>();
    private static final Map<Object, Reg> BY_KEY = new ConcurrentHashMap<>();
    private static final Map<Class<?>, Reg> BY_KIND = new ConcurrentHashMap<>();

    static {
        // What each registry holds is written in the type of the field that names it.
        for (Field f : RegistryKey.class.getDeclaredFields()) {
            if (!Modifier.isStatic(f.getModifiers()) || !(f.getGenericType() instanceof ParameterizedType generic)) {
                continue;
            }
            Type held = generic.getActualTypeArguments()[0];
            Class<?> kind = held instanceof Class<?> c ? c : held instanceof ParameterizedType p ? (Class<?>) p.getRawType() : null;
            try {
                if (kind != null) {
                    KINDS.put(f.get(null), kind);
                }
            } catch (IllegalAccessException e) {
                // one registry the less
            }
        }
    }

    @Override
    @SuppressWarnings("unchecked")
    public <T extends Keyed> Registry<T> getRegistry(Class<T> kind) {
        return (Registry<T>) BY_KIND.computeIfAbsent(kind, k -> new Reg(k)).api;
    }

    @Override
    @SuppressWarnings("unchecked")
    public <T extends Keyed> Registry<T> getRegistry(RegistryKey<T> key) {
        Class<?> kind = KINDS.getOrDefault(key, Keyed.class);
        return (Registry<T>) BY_KEY.computeIfAbsent(key, k -> BY_KIND.computeIfAbsent(kind, Reg::new)).api;
    }

    /** One registry: its entries are made as they are first asked for. */
    public static final class Reg {
        final Class<?> kind;
        final Map<NamespacedKey, Object> entries = new ConcurrentHashMap<>();
        final AtomicInteger made = new AtomicInteger();
        @SuppressWarnings("rawtypes")
        final Registry api = Stub.of(Registry.class, this);

        /** For the kinds Titan has a list of (blocks and items): the names there are, and no others. */
        private volatile java.util.Set<String> known;

        Reg(Class<?> kind) {
            this.kind = kind;
        }

        private java.util.Set<String> known() {
            if (known == null) {
                String which = kind == org.bukkit.block.BlockType.class ? "block" : kind == org.bukkit.inventory.ItemType.class ? "item" : null;
                known = which == null ? java.util.Set.of() : new java.util.LinkedHashSet<>(java.util.Arrays.asList(Host.backend.names(which)));
            }
            return known;
        }

        /** Makes every entry of a kind Titan has a list of, for a plugin that goes through them all. */
        private void all() {
            for (String name : known()) {
                get(NamespacedKey.fromString(name));
            }
        }

        public Object get(NamespacedKey key) {
            if (key == null) {
                return null;
            }
            if (!known().isEmpty() && !known.contains(key.toString())) {
                return null;
            }
            return entries.computeIfAbsent(key, k -> {
                if (kind.isEnum() || (!kind.isInterface() && !Modifier.isAbstract(kind.getModifiers()))) {
                    return constant(k);
                }
                Entry entry = new Entry(k, kind, made.getAndIncrement());
                // (A kind of menu is asked for as the fuller thing it is.)
                if (kind == org.bukkit.inventory.MenuType.class) {
                    return Stub.of(org.bukkit.inventory.MenuType.Typed.class, entry);
                }
                return kind.isInterface() ? Stub.of(kind, entry) : Subclass.of(kind, entry);
            });
        }

        /** An entry of a kind the API holds itself (an enum, mostly): the one of that name. */
        private Object constant(NamespacedKey key) {
            try {
                for (Field f : kind.getDeclaredFields()) {
                    if (Modifier.isStatic(f.getModifiers()) && kind.isAssignableFrom(f.getType()) && f.getName().equalsIgnoreCase(key.getKey().replace('.', '_').replace('/', '_'))) {
                        f.setAccessible(true);
                        return f.get(null);
                    }
                }
            } catch (Throwable t) {
                // no such one
            }
            return null;
        }

        public Object getOrThrow(NamespacedKey key) {
            Object found = get(key);
            if (found == null) {
                throw new java.util.NoSuchElementException("No " + kind.getSimpleName() + " named " + key);
            }
            return found;
        }

        public Object get(net.kyori.adventure.key.Key key) {
            return get(new NamespacedKey(key.namespace(), key.value()));
        }

        public Object getOrThrow(net.kyori.adventure.key.Key key) {
            return getOrThrow(new NamespacedKey(key.namespace(), key.value()));
        }

        public NamespacedKey getKey(Keyed entry) {
            return entry == null ? null : entry.getKey();
        }

        public NamespacedKey getKeyOrThrow(Keyed entry) {
            return entry.getKey();
        }

        public int size() {
            all();
            return entries.size();
        }

        public Iterator<Object> iterator() {
            all();
            return new ArrayList<>(entries.values()).iterator();
        }

        public Stream<Object> stream() {
            all();
            return new ArrayList<>(entries.values()).stream();
        }

        public Stream<NamespacedKey> keyStream() {
            all();
            return new ArrayList<>(entries.keySet()).stream();
        }

        public boolean hasTag(io.papermc.paper.registry.tag.TagKey<?> tag) {
            return false;
        }

        public java.util.Collection<Object> getTags() {
            return List.of();
        }
    }

    /** One thing in a registry: its name. */
    public static final class Entry implements Comparable<Object> {
        final NamespacedKey key;
        final Class<?> kind;
        final int order;

        Entry(NamespacedKey key, Class<?> kind, int order) {
            this.key = key;
            this.kind = kind;
            this.order = order;
        }

        public NamespacedKey getKey() { return key; }
        public NamespacedKey getKeyOrThrow() { return key; }
        public NamespacedKey getKeyOrNull() { return key; }
        public boolean isRegistered() { return true; }
        public net.kyori.adventure.key.Key key() { return key; }
        public String name() { return key.getKey().toUpperCase(java.util.Locale.ROOT).replace('.', '_').replace('/', '_'); }
        public String getName() { return name(); }
        public int ordinal() { return order; }
        public String translationKey() { return kind.getSimpleName().toLowerCase(java.util.Locale.ROOT) + "." + key.getNamespace() + "." + key.getKey().replace('/', '.'); }
        public String getTranslationKey() { return translationKey(); }
        // An item's kind makes stacks of itself; a block's or item's kind knows its old name.
        public org.bukkit.inventory.ItemStack createItemStack() { return Items.stack(asMaterial(), 1); }
        public org.bukkit.inventory.ItemStack createItemStack(int amount) { return Items.stack(asMaterial(), amount); }
        public org.bukkit.Material asMaterial() { return org.bukkit.Material.matchMaterial(key.toString()); }
        public int getMaxStackSize() { return 64; }
        /** What the kind of block is like, from the server: solid, air, replaceable (see `block_is` on the other side). */
        private boolean is(int which) {
            String got = Host.backend.ask("block_is", key.toString(), "");
            String[] all = got == null ? new String[0] : got.split(" ");
            return all.length > which && all[which].equals("1");
        }
        public boolean isSolid() { return is(0); }
        public boolean hasCollision() { return is(0); }
        public boolean isAir() { return is(1); }
        public boolean isReplaceable() { return is(2); }
        public boolean hasItemType() { return org.bukkit.Registry.ITEM.get(key) != null; }
        public boolean hasBlockType() { return org.bukkit.Registry.BLOCK.get(key) != null; }
        public org.bukkit.block.data.BlockData createBlockData() { return new TitanBlockData(Host.backend.defaultState(key.toString())).api; }
        public org.bukkit.block.data.BlockData createBlockData(String properties) { return new TitanBlockData(key + (properties == null ? "" : properties)).api; }
        @Override public int compareTo(Object other) { return Integer.compare(order, Stub.behind(Subclass.behind(other)) instanceof Entry e ? e.order : 0); }
        @Override public boolean equals(Object other) { return Stub.behind(Subclass.behind(other)) instanceof Entry e && e.kind == kind && e.key.equals(key); }
        @Override public int hashCode() { return key.hashCode(); }
        @Override public String toString() { return key.toString(); }
    }
}
