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

    /** A name as a key of the game: "stone" means "minecraft:stone". */
    public static NamespacedKey key(String name) {
        if (name == null) {
            return null;
        }
        String trimmed = name.trim();
        return trimmed.isEmpty() ? null : NamespacedKey.fromString(trimmed.indexOf(':') < 0 ? "minecraft:" + trimmed.toLowerCase(java.util.Locale.ROOT) : trimmed);
    }

    /** Looks one thing up in a registry by name, with or without its namespace. */
    public static <T extends Keyed> T lookup(Registry<T> registry, String name) {
        NamespacedKey key = key(name);
        T found = registry == null || key == null ? null : registry.get(key);
        return found != null ? found : registry == null || name == null ? null : registry.match(name);
    }

    /** The material of a name, legacy and numbered names included. */
    public static org.bukkit.Material matchMaterial(String name) {
        NamespacedKey key = key(name);
        org.bukkit.Material found = name == null ? null : org.bukkit.Material.matchMaterial(name);
        if (found == null && key != null) {
            found = org.bukkit.Material.matchMaterial(key.getKey());
        }
        return found != null ? found : lookup(org.bukkit.Registry.MATERIAL, name);
    }

    /** The material of an enum name, or null if there is none. */
    public static org.bukkit.Material getMaterial(String name) {
        org.bukkit.Material found = name == null ? null : org.bukkit.Material.getMaterial(name);
        return found != null ? found : matchMaterial(name);
    }

    public static org.bukkit.entity.EntityType getEntityType(String name) {
        NamespacedKey key = key(name);
        org.bukkit.entity.EntityType found = key == null ? null : org.bukkit.entity.EntityType.fromName(key.getKey());
        return found != null ? found : lookup(org.bukkit.Registry.ENTITY_TYPE, name);
    }

    public static org.bukkit.enchantments.Enchantment getEnchantment(NamespacedKey key) {
        return key == null ? null : org.bukkit.enchantments.Enchantment.getByKey(key);
    }

    public static org.bukkit.potion.PotionEffectType getPotionEffectType(String name) {
        NamespacedKey key = key(name);
        org.bukkit.potion.PotionEffectType found = key == null ? null : org.bukkit.potion.PotionEffectType.getByKey(key);
        if (found == null && name != null) {
            found = org.bukkit.potion.PotionEffectType.getByName(name);
        }
        return found != null ? found : lookup(org.bukkit.Registry.EFFECT, name);
    }

    public static org.bukkit.attribute.Attribute getAttribute(String name) { return lookup(org.bukkit.Registry.ATTRIBUTE, name); }
    public static org.bukkit.inventory.ItemType getItemType(String name) { return lookup(org.bukkit.Registry.ITEM, name); }
    public static org.bukkit.Sound getSound(String name) { return lookup(org.bukkit.Registry.SOUND_EVENT, name); }
    public static org.bukkit.block.Biome getBiome(String name) { return lookup(org.bukkit.Registry.BIOME, name); }
    public static org.bukkit.damage.DamageType getDamageType(String name) { return lookup(org.bukkit.Registry.DAMAGE_TYPE, name); }
    public static org.bukkit.inventory.meta.trim.TrimPattern getTrimPattern(String name) { return lookup(org.bukkit.Registry.TRIM_PATTERN, name); }
    public static org.bukkit.inventory.meta.trim.TrimMaterial getTrimMaterial(String name) { return lookup(org.bukkit.Registry.TRIM_MATERIAL, name); }
    public static org.bukkit.GameMode getGameMode(int value) { return org.bukkit.GameMode.getByValue(value); }
    public static org.bukkit.Difficulty getDifficulty(String name) {
        if (name == null) {
            return null;
        }
        try {
            return org.bukkit.Difficulty.valueOf(name.trim().toUpperCase(java.util.Locale.ROOT));
        } catch (IllegalArgumentException e) {
            return null;
        }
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
            if (!kind.isEnum()) {
                whole();
            }
        }

        /** The constants the API has of this kind, which are all of the game's own; null until they are all made. */
        private java.util.Set<NamespacedKey> constants;
        private List<Field> fields;

        /** Has the constants made, all of them. False while that is still going on (and it is one of them that is asked for). */
        private boolean whole() {
            if (constants != null) {
                return true;
            }
            try {
                Class.forName(kind.getName(), true, kind.getClassLoader());
                if (fields == null) {
                    List<Field> found = new ArrayList<>();
                    for (Field f : kind.getDeclaredFields()) {
                        if (Modifier.isStatic(f.getModifiers()) && Modifier.isPublic(f.getModifiers()) && kind.isAssignableFrom(f.getType())) found.add(f);
                    }
                    fields = found;
                }
                // (They are made in order: while the last is not there, each of them comes by here, and there are 1,900 sounds.)
                if (!fields.isEmpty() && fields.get(fields.size() - 1).get(null) == null) {
                    return false;
                }
                java.util.Set<NamespacedKey> all = new java.util.HashSet<>();
                for (Field f : fields) {
                    Object one = f.get(null);
                    if (one == null) {
                        return false;
                    }
                    all.add(((Keyed) one).getKey());
                }
                fields = null;
                constants = all;
                return true;
            } catch (ReflectiveOperationException | LinkageError e) {
                constants = java.util.Set.of();
                return true;
            }
        }

        /** Whether there is one of this name. (A data pack may add enchantments and biomes.) */
        private boolean may(NamespacedKey key) {
            if (kind.isEnum() || kind == org.bukkit.block.BlockType.class || kind == org.bukkit.inventory.ItemType.class || entries.containsKey(key) || !whole() || constants.isEmpty() || constants.contains(key)) {
                return true;
            }
            return kind == org.bukkit.block.Biome.class || kind == org.bukkit.enchantments.Enchantment.class && !Game.ask("enchantment", key.toString(), "").isEmpty();
        }

        public Object get(NamespacedKey key) {
            if (key == null || !may(key)) {
                return null;
            }
            if (!known().isEmpty() && !known.contains(key.toString())) {
                return null;
            }
            return entries.computeIfAbsent(key, k -> {
                if (kind.isEnum() || (!kind.isInterface() && !Modifier.isAbstract(kind.getModifiers()))) {
                    return constant(k);
                }
                // (A kind of menu is asked for as the fuller thing it is.)
                if (kind == org.bukkit.inventory.MenuType.class) {
                    return new Windows.MenuKind(k, kind, made.getAndIncrement()).api;
                }
                Entry entry = new Entry(k, kind, made.getAndIncrement());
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

        public Object get(io.papermc.paper.registry.TypedKey<?> key) {
            return key == null ? null : get(key.key());
        }

        public Object getOrThrow(io.papermc.paper.registry.TypedKey<?> key) {
            if (key == null) {
                throw new java.util.NoSuchElementException("No " + kind.getSimpleName());
            }
            return getOrThrow(key.key());
        }

        /** By a plain name, a namespaced name, or a string with spaces instead of underscores. */
        public Object match(String input) {
            if (input == null) {
                return null;
            }
            NamespacedKey key = Registries.key(input.toLowerCase(java.util.Locale.ROOT).replaceAll("\\s+", "_"));
            return key == null ? null : get(key);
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

        /** The names of the game's tags of this kind (the backend knows block and item tags). */
        private java.util.Set<String> tagNames() {
            String which = kind == org.bukkit.block.BlockType.class ? "block" : kind == org.bukkit.inventory.ItemType.class ? "item" : null;
            return which == null ? java.util.Set.of() : java.util.Set.of(Host.backend.tagNames(which));
        }

        private io.papermc.paper.registry.RegistryKey<?> registryKey() {
            for (Map.Entry<Object, Class<?>> e : KINDS.entrySet()) {
                if (e.getValue() == kind && e.getKey() instanceof io.papermc.paper.registry.RegistryKey<?> found) {
                    return found;
                }
            }
            return null;
        }

        public boolean hasTag(io.papermc.paper.registry.tag.TagKey<?> tag) {
            return tag != null && tagNames().contains(tag.key().asString());
        }

        @SuppressWarnings("unchecked")
        public io.papermc.paper.registry.tag.Tag<org.bukkit.Keyed> getTag(io.papermc.paper.registry.tag.TagKey<?> tag) {
            if (tag == null || !hasTag(tag)) {
                return null;
            }
            String which = kind == org.bukkit.block.BlockType.class ? "block" : "item";
            return Stub.of(io.papermc.paper.registry.tag.Tag.class, new TagOf(tag, which));
        }

        public java.util.Collection<org.bukkit.Keyed> getTagValues(io.papermc.paper.registry.tag.TagKey<?> tag) {
            io.papermc.paper.registry.tag.Tag<org.bukkit.Keyed> found = getTag(tag);
            return found == null ? List.of() : found.resolve();
        }

        @SuppressWarnings({"unchecked", "rawtypes"})
        public java.util.Collection<Object> getTags() {
            io.papermc.paper.registry.RegistryKey rk = (io.papermc.paper.registry.RegistryKey) registryKey();
            List<Object> out = new ArrayList<>();
            if (rk != null) {
                for (String name : tagNames()) {
                    NamespacedKey key = NamespacedKey.fromString(name);
                    if (key != null) {
                        out.add(getTag(io.papermc.paper.registry.tag.TagKey.create(rk, key)));
                    }
                }
            }
            return out;
        }

        /** One tag of the game's: its name and the entries the backend says are in it. */
        public final class TagOf {
            final io.papermc.paper.registry.tag.TagKey<?> tag;
            final String which;
            private java.util.List<String> names;
            private java.util.Collection<Object> values;

            TagOf(io.papermc.paper.registry.tag.TagKey<?> tag, String which) {
                this.tag = tag;
                this.which = which;
            }

            private java.util.List<String> names() {
                if (names == null) {
                    names = java.util.List.of(Host.backend.tag(which, tag.key().asString()));
                }
                return names;
            }

            public io.papermc.paper.registry.tag.TagKey<?> tagKey() { return tag; }
            public io.papermc.paper.registry.RegistryKey<?> registryKey() { return tag.registryKey(); }
            public NamespacedKey getKey() { return new NamespacedKey(tag.key().namespace(), tag.key().value()); }
            public net.kyori.adventure.key.Key key() { return tag.key(); }

            public java.util.Collection<Object> values() {
                List<Object> out = new ArrayList<>();
                for (String name : names()) {
                    NamespacedKey one = NamespacedKey.fromString(name);
                    if (one != null) {
                        out.add(tag.registryKey().typedKey(one));
                    }
                }
                return out;
            }

            public boolean contains(io.papermc.paper.registry.TypedKey<?> one) {
                return one != null && names().contains(one.key().asString());
            }

            public java.util.Collection<Object> resolve() {
                if (values == null) {
                    List<Object> found = new ArrayList<>();
                    for (String name : names()) {
                        NamespacedKey one = NamespacedKey.fromString(name);
                        Object entry = one == null ? null : get(one);
                        if (entry != null) {
                            found.add(entry);
                        }
                    }
                    values = found;
                }
                return values;
            }

            public int size() { return values().size(); }
            public Iterator<Object> iterator() { return values().iterator(); }
            @Override public boolean equals(Object other) { return Stub.behind(Subclass.behind(other)) instanceof TagOf t && t.tag.equals(tag); }
            @Override public int hashCode() { return tag.hashCode(); }
            @Override public String toString() { return tag.key().asString(); }
        }
    }

    /** One thing in a registry: its name. */
    public static class Entry implements Comparable<Object> {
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
        public String translationKey() { return (kind == org.bukkit.potion.PotionEffectType.class ? "effect" : kind == org.bukkit.attribute.Attribute.class ? "attribute.name" : kind == org.bukkit.inventory.ItemType.class ? "item" : kind == org.bukkit.block.BlockType.class ? "block" : kind.getSimpleName().toLowerCase(java.util.Locale.ROOT)) + "." + key.getNamespace() + "." + key.getKey().replace('/', '.'); }
        public String getTranslationKey() { return translationKey(); }
        // An item's kind makes stacks of itself; a block's or item's kind knows its old name.
        public org.bukkit.inventory.ItemStack createItemStack() { return Items.stack(asMaterial(), 1); }
        public org.bukkit.inventory.ItemStack createItemStack(int amount) { return Items.stack(asMaterial(), amount); }
        public org.bukkit.Material asMaterial() { return org.bukkit.Material.matchMaterial(key.toString()); }
        private int fact(int which) { return Items.facts(asMaterial())[which]; }
        public int getMaxStackSize() { return Math.max(1, fact(0)); }
        public short getMaxDurability() { return (short) fact(1); }
        public boolean isEdible() { return fact(2) > 0; }
        public boolean isFuel() { return fact(3) > 0; }
        public int getBurnDuration() { return fact(3); }
        public boolean isRecord() { return key.getKey().startsWith("music_disc_"); }
        public org.bukkit.inventory.ItemType getCraftingRemainingItem() {
            String left = switch (key.getKey()) { case "water_bucket", "lava_bucket", "milk_bucket" -> "bucket"; case "dragon_breath", "honey_bottle" -> "glass_bottle"; default -> null; };
            return left == null ? null : org.bukkit.Registry.ITEM.get(org.bukkit.NamespacedKey.minecraft(left));
        }
        public boolean isBurnable() { return false; }

        // ---- Enchantments ----

        private String[] enchantment;
        /** Its highest level, what it costs an anvil, how often it comes, and what it does not go with. */
        private String[] enchantment() {
            if (enchantment == null) {
                String[] got = Game.ask("enchantment", key.toString(), "").split(" ");
                enchantment = got.length >= 3 ? got : new String[] {"1", "1", "1"};
            }
            return enchantment;
        }
        private static final java.util.Set<String> TREASURE = java.util.Set.of("binding_curse", "vanishing_curse", "frost_walker", "mending", "soul_speed", "swift_sneak", "wind_burst");
        public int getMaxLevel() { return Integer.parseInt(enchantment()[0]); }
        public int getStartLevel() { return 1; }
        public int getAnvilCost() { return Integer.parseInt(enchantment()[1]); }
        public int getWeight() { return Integer.parseInt(enchantment()[2]); }
        public boolean isTreasure() { return TREASURE.contains(key.getKey()); }
        public boolean isCursed() { return key.getKey().endsWith("_curse"); }
        public boolean isTradeable() { return !java.util.Set.of("soul_speed", "swift_sneak", "wind_burst").contains(key.getKey()); }
        public boolean isDiscoverable() { return !isTreasure() || isTradeable(); }
        public boolean conflictsWith(org.bukkit.enchantments.Enchantment other) { return other.getKey().equals(key) || enchantment().length > 3 && java.util.Arrays.asList(enchantment()[3].split(",")).contains(other.getKey().getKey()); }
        public boolean canEnchantItem(org.bukkit.inventory.ItemStack stack) { return stack != null && Game.ask("enchants", key.toString(), stack.getType().getKey().toString()).equals("1"); }
        public net.kyori.adventure.text.Component description() { return net.kyori.adventure.text.Component.translatable(translationKey()); }
        public net.kyori.adventure.text.Component displayName(int level) {
            net.kyori.adventure.text.Component name = description().color(isCursed() ? net.kyori.adventure.text.format.NamedTextColor.RED : net.kyori.adventure.text.format.NamedTextColor.GRAY);
            return level == 1 && getMaxLevel() == 1 ? name : name.append(net.kyori.adventure.text.Component.text(" ")).append(net.kyori.adventure.text.Component.translatable("enchantment.level." + level));
        }
        public org.bukkit.enchantments.EnchantmentTarget getItemTarget() { return org.bukkit.enchantments.EnchantmentTarget.ALL; }

        // ---- Effects ----

        private static final java.util.Set<String> INSTANT = java.util.Set.of("instant_health", "instant_damage", "saturation");
        private static final java.util.Set<String> HARMFUL = java.util.Set.of("slowness", "mining_fatigue", "instant_damage", "nausea", "blindness", "hunger", "weakness", "poison", "wither", "levitation", "unluck", "darkness", "wind_charged", "weaving", "oozing", "infested");
        private static final java.util.Set<String> NEITHER = java.util.Set.of("glowing", "bad_omen", "trial_omen", "raid_omen");
        public boolean isInstant() { return INSTANT.contains(key.getKey()); }
        public double getDurationModifier() { return 1; }
        public int getId() { return order + 1; }
        public org.bukkit.potion.PotionEffect createEffect(int ticks, int level) { return new org.bukkit.potion.PotionEffect(org.bukkit.potion.PotionEffectType.getByKey(key), isInstant() ? 1 : ticks, level); }
        public org.bukkit.potion.PotionEffectTypeCategory getCategory() { return HARMFUL.contains(key.getKey()) ? org.bukkit.potion.PotionEffectTypeCategory.HARMFUL : NEITHER.contains(key.getKey()) ? org.bukkit.potion.PotionEffectTypeCategory.NEUTRAL : org.bukkit.potion.PotionEffectTypeCategory.BENEFICIAL; }
        public org.bukkit.potion.PotionEffectType.Category getEffectCategory() { return org.bukkit.potion.PotionEffectType.Category.valueOf(getCategory().name()); }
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
