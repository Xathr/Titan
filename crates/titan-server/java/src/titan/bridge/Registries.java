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
    private static final Registries ACCESS = new Registries();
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

    /** The registry keys plugins reach for most often. */
    public static final RegistryKey<org.bukkit.entity.EntityType> ENTITY_TYPE = RegistryKey.ENTITY_TYPE;
    public static final RegistryKey<org.bukkit.enchantments.Enchantment> ENCHANTMENT = RegistryKey.ENCHANTMENT;
    public static final RegistryKey<org.bukkit.attribute.Attribute> ATTRIBUTE = RegistryKey.ATTRIBUTE;
    public static final RegistryKey<org.bukkit.potion.PotionEffectType> MOB_EFFECT = RegistryKey.MOB_EFFECT;
    public static final RegistryKey<org.bukkit.block.BlockType> BLOCK = RegistryKey.BLOCK;
    public static final RegistryKey<org.bukkit.inventory.ItemType> ITEM = RegistryKey.ITEM;
    public static final RegistryKey<org.bukkit.block.Biome> BIOME = RegistryKey.BIOME;
    public static final RegistryKey<org.bukkit.Sound> SOUND_EVENT = RegistryKey.SOUND_EVENT;
    public static final RegistryKey<org.bukkit.Fluid> FLUID = RegistryKey.FLUID;
    public static final RegistryKey<org.bukkit.GameEvent> GAME_EVENT = RegistryKey.GAME_EVENT;
    public static final RegistryKey<org.bukkit.Particle> PARTICLE_TYPE = RegistryKey.PARTICLE_TYPE;
    public static final RegistryKey<org.bukkit.damage.DamageType> DAMAGE_TYPE = RegistryKey.DAMAGE_TYPE;
    public static final RegistryKey<org.bukkit.inventory.MenuType> MENU = RegistryKey.MENU;
    public static final RegistryKey<org.bukkit.potion.PotionType> POTION = RegistryKey.POTION;
    public static final RegistryKey<org.bukkit.GameRule<?>> GAME_RULE = RegistryKey.GAME_RULE;

    /** The access every Paper static lookup goes through. */
    public static RegistryAccess access() { return ACCESS; }

    /** Every registry key the API declares. */
    public static java.util.Collection<RegistryKey<?>> registryKeys() {
        List<RegistryKey<?>> out = new ArrayList<>();
        for (Object one : KINDS.keySet()) {
            if (one instanceof RegistryKey<?> key) {
                out.add(key);
            }
        }
        return java.util.List.copyOf(out);
    }

    /** A registry key by its name or key string, e.g. "ENTITY_TYPE" or "minecraft:entity_type". */
    public static RegistryKey<?> registryKey(String name) {
        if (name == null) {
            return null;
        }
        String wanted = name.trim();
        for (Object one : KINDS.keySet()) {
            if (one instanceof RegistryKey<?> key && (key.key().asString().equalsIgnoreCase(wanted) || key.key().value().equalsIgnoreCase(wanted))) {
                return key;
            }
        }
        try {
            Object found = RegistryKey.class.getField(wanted.toUpperCase(java.util.Locale.ROOT).replace(' ', '_')).get(null);
            return found instanceof RegistryKey<?> one ? one : null;
        } catch (ReflectiveOperationException e) {
            return null;
        }
    }

    /** All of the entries of a registry. */
    public static <T extends Keyed> java.util.List<T> values(RegistryKey<T> registry) {
        Registry<T> found = of(registry);
        return found == null ? java.util.List.of() : java.util.List.copyOf(found.stream().toList());
    }

    /** A stream of the entries of a registry. */
    public static <T extends Keyed> Stream<T> stream(RegistryKey<T> registry) {
        Registry<T> found = of(registry);
        return found == null ? Stream.empty() : found.stream();
    }

    /** Whether a registry has an entry of this name. */
    public static <T extends Keyed> boolean has(RegistryKey<T> registry, NamespacedKey name) { return get(registry, name) != null; }
    public static <T extends Keyed> boolean has(RegistryKey<T> registry, String name) { return get(registry, name) != null; }

    /** The key of a registry entry, or null if it has none. */
    public static NamespacedKey keyOf(Keyed entry) {
        if (entry == null) {
            return null;
        }
        try {
            return entry.getKey();
        } catch (IllegalArgumentException e) {
            return null;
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

    /** The Bukkit registry behind a Paper registry key. */
    public static <T extends org.bukkit.Keyed> org.bukkit.Registry<T> of(io.papermc.paper.registry.RegistryKey<T> registry) {
        return registry == null ? null : ACCESS.getRegistry(registry);
    }

    /** One thing of a Paper registry key by name, with or without its namespace. */
    public static <T extends org.bukkit.Keyed> T get(io.papermc.paper.registry.RegistryKey<T> registry, String name) {
        return lookup(of(registry), name);
    }

    /** One thing of a Paper registry key by its key. */
    public static <T extends org.bukkit.Keyed> T get(io.papermc.paper.registry.RegistryKey<T> registry, NamespacedKey name) {
        return registry == null || name == null ? null : of(registry).get(name);
    }

    /** One thing of a Paper registry key by its key, or an exception if there is none. */
    public static <T extends org.bukkit.Keyed> T getOrThrow(io.papermc.paper.registry.RegistryKey<T> registry, NamespacedKey name) {
        T found = get(registry, name);
        if (found == null) {
            throw new java.util.NoSuchElementException("No " + (registry == null ? "registry" : registry.key().asString()) + " named " + name);
        }
        return found;
    }

    /** One thing of a Paper registry key by name, or an exception if there is none. */
    public static <T extends org.bukkit.Keyed> T getOrThrow(io.papermc.paper.registry.RegistryKey<T> registry, String name) {
        T found = get(registry, name);
        if (found == null) {
            throw new java.util.NoSuchElementException("No " + (registry == null ? "registry" : registry.key().asString()) + " named " + name);
        }
        return found;
    }

    /** A tag of a Paper registry key by name. */
    public static <T extends org.bukkit.Keyed> io.papermc.paper.registry.tag.Tag<T> tag(io.papermc.paper.registry.RegistryKey<T> registry, String name) {
        NamespacedKey found = key(name);
        return registry == null || found == null ? null : of(registry).getTag(io.papermc.paper.registry.tag.TagKey.create(registry, found));
    }

    /** The names in a tag of a Paper registry key, by tag name. */
    public static <T extends org.bukkit.Keyed> java.util.Collection<T> tagValues(io.papermc.paper.registry.RegistryKey<T> registry, String name) {
        io.papermc.paper.registry.tag.Tag<T> found = tag(registry, name);
        return found == null ? List.of() : found.resolve();
    }

    /** A tag key of a Paper registry by its name. */
    public static <T extends Keyed> io.papermc.paper.registry.tag.TagKey<T> tagKey(RegistryKey<T> registry, String name) {
        NamespacedKey found = key(name);
        return registry == null || found == null ? null : io.papermc.paper.registry.tag.TagKey.create(registry, found);
    }

    /** A tag of a Paper registry by its key. */
    public static <T extends Keyed> io.papermc.paper.registry.tag.Tag<T> tag(RegistryKey<T> registry, NamespacedKey name) {
        return tag(tagKey(registry, name == null ? null : name.toString()));
    }

    /** A tag of a Paper registry by its tag key. */
    @SuppressWarnings("unchecked")
    public static <T extends Keyed> io.papermc.paper.registry.tag.Tag<T> tag(io.papermc.paper.registry.tag.TagKey<T> tagKey) {
        if (tagKey == null) {
            return null;
        }
        Registry<T> found = of(tagKey.registryKey());
        return found == null ? null : (io.papermc.paper.registry.tag.Tag<T>) found.getTag(tagKey);
    }

    /** Whether a Paper registry knows a tag of this key. */
    public static <T extends Keyed> boolean hasTag(io.papermc.paper.registry.tag.TagKey<T> tagKey) {
        if (tagKey == null) {
            return false;
        }
        Registry<T> found = of(tagKey.registryKey());
        return found != null && found.hasTag(tagKey);
    }

    /** Whether a Paper registry knows a tag of this name. */
    public static <T extends Keyed> boolean hasTag(RegistryKey<T> registry, String name) { return tag(registry, name) != null; }

    /** The resolved entries in a Paper tag key. */
    public static <T extends Keyed> java.util.Collection<T> tagValues(io.papermc.paper.registry.tag.TagKey<T> tagKey) {
        io.papermc.paper.registry.tag.Tag<T> found = tag(tagKey);
        return found == null ? List.of() : found.resolve();
    }

    /** All of the tags a Paper registry knows. */
    public static <T extends Keyed> java.util.Collection<io.papermc.paper.registry.tag.Tag<T>> tags(RegistryKey<T> registry) {
        Registry<T> found = of(registry);
        return found == null ? List.of() : found.getTags();
    }

    /** Whether an entry is in a named tag of a Paper registry. */
    public static <T extends Keyed> boolean isTagged(RegistryKey<T> registry, String tagName, Keyed entry) {
        NamespacedKey one = keyOf(entry);
        return one != null && tagValues(registry, tagName).stream().anyMatch(found -> one.equals(keyOf(found)));
    }

    /** A Bukkit tag by its registry ("blocks", "items", ...) and tag name. */
    public static org.bukkit.Tag<org.bukkit.Material> bukkitTag(String registry, String name) {
        String lower = registry == null ? "" : registry.toLowerCase(java.util.Locale.ROOT);
        String which = lower.equals(org.bukkit.Tag.REGISTRY_ITEMS) || lower.equals("item") ? "item" : "block";
        NamespacedKey found = key(name);
        String[] known = Host.backend.tagNames(which);
        return found == null || known == null || !java.util.Arrays.asList(known).contains(found.toString())
            ? null : new BukkitTag<>(found, which, org.bukkit.Material.class);
    }

    /** A Bukkit block tag by name, e.g. "stone" or "minecraft:stone". */
    public static org.bukkit.Tag<org.bukkit.Material> blockTag(String name) { return bukkitTag(org.bukkit.Tag.REGISTRY_BLOCKS, name); }

    /** A Bukkit item tag by name, e.g. "planks" or "minecraft:planks". */
    public static org.bukkit.Tag<org.bukkit.Material> itemTag(String name) { return bukkitTag(org.bukkit.Tag.REGISTRY_ITEMS, name); }

    /** Whether an entry is in a Bukkit tag. */
    public static <T extends Keyed> boolean isTagged(org.bukkit.Tag<T> tag, T entry) {
        return tag != null && entry != null && tag.isTagged(entry);
    }

    /** A Bukkit tag backed by the tag names Titan's backend knows. */
    public static final class BukkitTag<T extends Keyed> implements org.bukkit.Tag<T> {
        private final NamespacedKey key;
        private final String which;
        private final Class<T> kind;
        private volatile String[] names;

        BukkitTag(NamespacedKey key, String which, Class<T> kind) {
            this.key = key;
            this.which = which;
            this.kind = kind;
        }

        private String[] names() {
            if (names == null) {
                String[] found = Host.backend.tag(which, key.toString());
                names = found == null ? new String[0] : found;
            }
            return names;
        }

        @Override public NamespacedKey getKey() { return key; }

        @Override public boolean isTagged(T entry) {
            NamespacedKey one = keyOf(entry);
            return one != null && java.util.Arrays.asList(names()).contains(one.toString());
        }

        @Override @SuppressWarnings("unchecked")
        public java.util.Set<T> getValues() {
            java.util.Set<T> out = new java.util.LinkedHashSet<>();
            for (String name : names()) {
                NamespacedKey one = NamespacedKey.fromString(name);
                T found = one == null ? null : (T) resolve(one);
                if (found != null) {
                    out.add(found);
                }
            }
            return out;
        }

        private Keyed resolve(NamespacedKey one) {
            if ("block".equals(which) || "item".equals(which)) {
                org.bukkit.Material found = matchMaterial(one.toString());
                return found != null ? found : matchMaterial(one.getKey());
            }
            Registry<?> registry = switch (which) {
                case "entity_type", "entity" -> org.bukkit.Registry.ENTITY_TYPE;
                case "fluid" -> org.bukkit.Registry.FLUID;
                case "game_event" -> org.bukkit.Registry.GAME_EVENT;
                default -> kind == null ? null : ACCESS.getRegistry(kind);
            };
            return registry == null ? null : registry.get(one);
        }

        @Override public boolean equals(Object other) {
            return other instanceof BukkitTag<?> tag && tag.key.equals(key) && tag.which.equals(which);
        }
        @Override public int hashCode() { return key.hashCode(); }
        @Override public String toString() { return key.toString(); }
    }

    /** The static lookups of {@link org.bukkit.enchantments.Enchantment}. */
    public static final class Enchantments {
        private Enchantments() { }
        public static org.bukkit.enchantments.Enchantment getByKey(NamespacedKey key) { return getEnchantment(key); }
        public static org.bukkit.enchantments.Enchantment getByName(String name) { return getEnchantment(name); }
        public static org.bukkit.enchantments.Enchantment[] values() {
            return Registries.values(RegistryKey.ENCHANTMENT).toArray(new org.bukkit.enchantments.Enchantment[0]);
        }
        public static org.bukkit.enchantments.Enchantment valueOf(String name) { return getEnchantment(name); }
    }

    /** The static lookups of {@link org.bukkit.potion.PotionEffectType}. */
    public static final class PotionEffects {
        private PotionEffects() { }
        public static org.bukkit.potion.PotionEffectType getByKey(NamespacedKey key) { return getPotionEffectType(key); }
        public static org.bukkit.potion.PotionEffectType getById(int id) {
            org.bukkit.potion.PotionEffectType found = org.bukkit.potion.PotionEffectType.getById(id);
            if (found != null) {
                return found;
            }
            for (org.bukkit.potion.PotionEffectType one : org.bukkit.Registry.EFFECT) {
                if (one.getId() == id) {
                    return one;
                }
            }
            return null;
        }
        public static org.bukkit.potion.PotionEffectType getByName(String name) { return getPotionEffectType(name); }
        public static org.bukkit.potion.PotionEffectType[] values() {
            return Registries.values(RegistryKey.MOB_EFFECT).toArray(new org.bukkit.potion.PotionEffectType[0]);
        }
    }

    /** The static lookups of {@link org.bukkit.attribute.Attribute}. */
    public static final class Attributes {
        private Attributes() { }
        public static org.bukkit.attribute.Attribute valueOf(String name) { return getAttribute(name); }
        public static org.bukkit.attribute.Attribute get(String name) { return getAttribute(name); }
        public static org.bukkit.attribute.Attribute[] values() {
            return Registries.values(RegistryKey.ATTRIBUTE).toArray(new org.bukkit.attribute.Attribute[0]);
        }
    }

    /** The static arrays the API offers on its registry kinds. */
    public static org.bukkit.enchantments.Enchantment[] enchantments() { return Enchantments.values(); }
    public static org.bukkit.potion.PotionEffectType[] effects() { return PotionEffects.values(); }
    public static org.bukkit.attribute.Attribute[] attributes() { return Attributes.values(); }
    public static org.bukkit.Statistic[] statistics() { return Stats.values(); }

    /** An attribute by name, matching Paper's {@code Attribute.valueOf}. */
    public static org.bukkit.attribute.Attribute valueOf(String name) { return getAttribute(name); }

    /** A key from an Adventure key. */
    public static NamespacedKey key(net.kyori.adventure.key.Key key) {
        return key == null ? null : new NamespacedKey(key.namespace(), key.value());
    }

    /** The rest of the game's registries, by name. */
    public static org.bukkit.advancement.Advancement getAdvancement(String name) { return lookup(org.bukkit.Registry.ADVANCEMENT, name); }
    public static org.bukkit.Art getArt(String name) { return lookup(org.bukkit.Registry.ART, name); }
    public static org.bukkit.Art getArt(int id) { return org.bukkit.Art.getById(id); }
    public static org.bukkit.block.banner.PatternType getBannerPattern(String name) { return lookup(org.bukkit.Registry.BANNER_PATTERN, name); }
    public static org.bukkit.block.BlockType getBlockType(String name) { return lookup(org.bukkit.Registry.BLOCK, name); }
    public static org.bukkit.entity.Cat.Type getCatVariant(String name) { return lookup(org.bukkit.Registry.CAT_VARIANT, name); }
    public static io.papermc.paper.datacomponent.DataComponentType getDataComponentType(String name) { return lookup(org.bukkit.Registry.DATA_COMPONENT_TYPE, name); }
    public static org.bukkit.Fluid getFluid(String name) { return lookup(org.bukkit.Registry.FLUID, name); }
    public static org.bukkit.GameEvent getGameEvent(String name) { return lookup(org.bukkit.Registry.GAME_EVENT, name); }
    public static org.bukkit.GameRule<?> getGameRule(String name) { return lookup(org.bukkit.Registry.GAME_RULE, name); }
    public static org.bukkit.MusicInstrument getInstrument(String name) { return lookup(org.bukkit.Registry.INSTRUMENT, name); }
    public static org.bukkit.JukeboxSong getJukeboxSong(String name) { return lookup(org.bukkit.Registry.JUKEBOX_SONG, name); }
    public static org.bukkit.loot.LootTables getLootTable(String name) { return lookup(org.bukkit.Registry.LOOT_TABLES, name); }
    public static org.bukkit.map.MapCursor.Type getMapDecorationType(String name) { return lookup(org.bukkit.Registry.MAP_DECORATION_TYPE, name); }
    public static org.bukkit.entity.memory.MemoryKey<?> getMemoryModuleType(String name) { return lookup(org.bukkit.Registry.MEMORY_MODULE_TYPE, name); }
    public static org.bukkit.inventory.MenuType getMenuType(String name) { return lookup(org.bukkit.Registry.MENU, name); }
    public static org.bukkit.potion.PotionEffectType getMobEffect(String name) { return lookup(org.bukkit.Registry.MOB_EFFECT, name); }
    public static org.bukkit.Particle getParticle(String name) { return lookup(org.bukkit.Registry.PARTICLE_TYPE, name); }
    public static org.bukkit.potion.PotionType getPotion(String name) { return lookup(org.bukkit.Registry.POTION, name); }
    public static io.papermc.paper.entity.poi.PoiType getPointOfInterestType(String name) { return lookup(org.bukkit.Registry.POINT_OF_INTEREST_TYPE, name); }
    public static org.bukkit.Statistic getStatistic(String name) { return lookup(org.bukkit.Registry.STATISTIC, name); }
    public static org.bukkit.generator.structure.Structure getStructure(String name) { return lookup(org.bukkit.Registry.STRUCTURE, name); }
    public static org.bukkit.generator.structure.StructureType getStructureType(String name) { return lookup(org.bukkit.Registry.STRUCTURE_TYPE, name); }
    public static org.bukkit.entity.Villager.Profession getVillagerProfession(String name) { return lookup(org.bukkit.Registry.VILLAGER_PROFESSION, name); }
    public static org.bukkit.entity.Villager.Type getVillagerType(String name) { return lookup(org.bukkit.Registry.VILLAGER_TYPE, name); }
    public static org.bukkit.entity.Frog.Variant getFrogVariant(String name) { return lookup(org.bukkit.Registry.FROG_VARIANT, name); }
    public static org.bukkit.entity.Wolf.Variant getWolfVariant(String name) { return lookup(org.bukkit.Registry.WOLF_VARIANT, name); }

    /** The older ways of looking up a thing, by name. */
    public static org.bukkit.Material matchMaterial(String name, boolean strict) { return org.bukkit.Material.matchMaterial(name, strict); }
    public static org.bukkit.Material getMaterial(String name, boolean legacy) { return org.bukkit.Material.getMaterial(name, legacy); }
    public static org.bukkit.enchantments.Enchantment getEnchantment(String name) {
        NamespacedKey found = key(name);
        org.bukkit.enchantments.Enchantment one = found == null ? null : getEnchantment(found);
        return one != null ? one : lookup(org.bukkit.Registry.ENCHANTMENT, name);
    }
    public static org.bukkit.potion.PotionEffectType getPotionEffectType(int id) { return org.bukkit.potion.PotionEffectType.getById(id); }
    public static org.bukkit.potion.PotionEffectType getPotionEffectType(NamespacedKey key) { return getPotionEffectType(key == null ? null : key.toString()); }
    public static org.bukkit.entity.EntityType getEntityType(int id) { return org.bukkit.entity.EntityType.fromId(id); }
    public static org.bukkit.entity.EntityType getEntityType(NamespacedKey key) { return getEntityType(key == null ? null : key.getKey()); }
    public static org.bukkit.GameMode getGameMode(String name) {
        if (name == null) {
            return null;
        }
        try {
            return org.bukkit.GameMode.valueOf(name.trim().toUpperCase(java.util.Locale.ROOT));
        } catch (IllegalArgumentException e) {
            return null;
        }
    }
    public static org.bukkit.Difficulty getDifficulty(int value) { return org.bukkit.Difficulty.getByValue(value); }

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

        public Object getOrThrow(String name) { return getOrThrow(key(name)); }

        /** Whether an entry of this name is in the registry. */
        public boolean has(NamespacedKey key) { return get(key) != null; }

        /** A typed key of this registry, for asking a tag or handing back to the game. */
        public io.papermc.paper.registry.TypedKey<?> typedKey(NamespacedKey key) {
            io.papermc.paper.registry.RegistryKey<?> own = registryKey();
            return key == null || own == null ? null : own.typedKey(key);
        }

        /** A tag key of this registry, for asking whether an entry is in a tag. */
        public io.papermc.paper.registry.tag.TagKey<?> tagKey(NamespacedKey key) {
            io.papermc.paper.registry.RegistryKey<?> own = registryKey();
            return key == null || own == null ? null : own.tagKey(key);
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

            public boolean contains(NamespacedKey one) { return one != null && names().contains(one.toString()); }
            public boolean contains(net.kyori.adventure.key.Key one) { return one != null && names().contains(one.asString()); }
            public boolean contains(String one) {
                NamespacedKey found = Registries.key(one);
                return found != null && contains(found);
            }
            public boolean contains(org.bukkit.Keyed one) { return one != null && contains(one.getKey()); }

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

            /** The entries of this tag in the given registry (the game's own by default). */
            public java.util.Collection<Object> resolve(org.bukkit.Registry<?> registry) {
                org.bukkit.Registry<?> use = registry == null ? Reg.this.api : registry;
                List<Object> found = new ArrayList<>();
                for (String name : names()) {
                    NamespacedKey one = NamespacedKey.fromString(name);
                    Object entry = one == null ? null : use.get(one);
                    if (entry != null) {
                        found.add(entry);
                    }
                }
                return found;
            }

            public int size() { return values().size(); }
            public boolean isEmpty() { return names().isEmpty(); }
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
        public Class<? extends org.bukkit.entity.Entity> getEntityClass() { return Kinds.entityClass(key.getKey()); }
        public short getTypeId() { return (short) order; }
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

        // ---- Registry elements ----

        /** What this entry is, to the game's own keys and tags. */
        public boolean is(io.papermc.paper.registry.TypedKey<?> one) { return one != null && key.equals(one.key()); }
        public boolean is(net.kyori.adventure.key.Key one) { return one != null && key.getNamespace().equals(one.namespace()) && key.getKey().equals(one.value()); }
        public boolean is(io.papermc.paper.registry.tag.TagKey<?> tag) {
            if (tag == null) {
                return false;
            }
            String which = kind == org.bukkit.block.BlockType.class ? "block" : kind == org.bukkit.inventory.ItemType.class ? "item" : null;
            if (which != null) {
                String[] names = Host.backend.tag(which, tag.key().asString());
                return names != null && java.util.Arrays.asList(names).contains(key.toString());
            }
            Reg reg = BY_KIND.get(kind);
            return reg != null && reg.getTagValues(tag).contains(this);
        }
        public java.util.Set<org.bukkit.FeatureFlag> requiredFeatures() { return java.util.Set.of(); }
        public boolean isEnabledByFeature(org.bukkit.World world) { return true; }

        // ---- Enchantments: the rest of what the API asks of one ----

        public io.papermc.paper.enchantments.EnchantmentRarity getRarity() {
            int weight = getWeight();
            return weight >= 10 ? io.papermc.paper.enchantments.EnchantmentRarity.COMMON
                : weight >= 5 ? io.papermc.paper.enchantments.EnchantmentRarity.UNCOMMON
                : weight >= 2 ? io.papermc.paper.enchantments.EnchantmentRarity.RARE
                : io.papermc.paper.enchantments.EnchantmentRarity.VERY_RARE;
        }
        public int getMinModifiedCost(int level) { return 1 + (level - 1) * (getMaxLevel() > 1 ? 5 : 10); }
        public int getMaxModifiedCost(int level) { return getMinModifiedCost(level) + getAnvilCost(); }
        public float getDamageIncrease(int level, org.bukkit.entity.EntityCategory category) {
            return switch (key.getKey()) {
                case "sharpness" -> 1 + 0.5f * (level - 1);
                case "smite" -> category == org.bukkit.entity.EntityCategory.UNDEAD ? 2.5f * level : 0f;
                case "bane_of_arthropods" -> category == org.bukkit.entity.EntityCategory.ARTHROPOD ? 2.5f * level : 0f;
                default -> 0f;
            };
        }
        public float getDamageIncrease(int level, org.bukkit.entity.EntityType type) {
            if (type == null) {
                return 0f;
            }
            String name = type.key().value();
            boolean undead = name.contains("zombie") || name.contains("skeleton") || name.contains("wither") || name.contains("phantom") || name.contains("drowned") || name.contains("husk") || name.contains("stray") || name.contains("bogged") || name.equals("giant");
            boolean arthropod = name.contains("spider") || name.contains("silverfish") || name.contains("endermite") || name.contains("bee") || name.contains("beetle");
            return switch (key.getKey()) {
                case "sharpness" -> 1 + 0.5f * (level - 1);
                case "smite" -> undead ? 2.5f * level : 0f;
                case "bane_of_arthropods" -> arthropod ? 2.5f * level : 0f;
                default -> 0f;
            };
        }
        public java.util.Set<org.bukkit.inventory.EquipmentSlot> getActiveSlots() {
            return switch (getItemTarget().name()) {
                case "ARMOR_HEAD" -> java.util.Set.of(org.bukkit.inventory.EquipmentSlot.HEAD);
                case "ARMOR_TORSO" -> java.util.Set.of(org.bukkit.inventory.EquipmentSlot.CHEST);
                case "ARMOR_LEGS" -> java.util.Set.of(org.bukkit.inventory.EquipmentSlot.LEGS);
                case "ARMOR_FEET" -> java.util.Set.of(org.bukkit.inventory.EquipmentSlot.FEET);
                case "ARMOR", "WEARABLE" -> java.util.Set.of(org.bukkit.inventory.EquipmentSlot.HEAD, org.bukkit.inventory.EquipmentSlot.CHEST, org.bukkit.inventory.EquipmentSlot.LEGS, org.bukkit.inventory.EquipmentSlot.FEET);
                default -> java.util.Set.of(org.bukkit.inventory.EquipmentSlot.HAND, org.bukkit.inventory.EquipmentSlot.OFF_HAND);
            };
        }
        public java.util.Set<org.bukkit.inventory.EquipmentSlotGroup> getActiveSlotGroups() {
            java.util.Set<org.bukkit.inventory.EquipmentSlotGroup> out = new java.util.LinkedHashSet<>();
            for (org.bukkit.inventory.EquipmentSlot slot : getActiveSlots()) {
                out.add(slot.getGroup());
            }
            return out;
        }
        public io.papermc.paper.registry.set.RegistryKeySet<org.bukkit.enchantments.Enchantment> getExclusiveWith() {
            List<org.bukkit.enchantments.Enchantment> out = new ArrayList<>();
            if (enchantment().length > 3) {
                for (String one : enchantment()[3].split(",")) {
                    org.bukkit.enchantments.Enchantment found = Registries.lookup(org.bukkit.Registry.ENCHANTMENT, one);
                    if (found != null) {
                        out.add(found);
                    }
                }
            }
            return io.papermc.paper.registry.set.RegistrySet.keySetFromValues(io.papermc.paper.registry.RegistryKey.ENCHANTMENT, out);
        }
        private volatile io.papermc.paper.registry.set.RegistryKeySet<org.bukkit.inventory.ItemType> supported;
        public io.papermc.paper.registry.set.RegistryKeySet<org.bukkit.inventory.ItemType> getSupportedItems() {
            if (supported == null) {
                List<org.bukkit.inventory.ItemType> out = new ArrayList<>();
                for (org.bukkit.inventory.ItemType one : org.bukkit.Registry.ITEM) {
                    if (canEnchantItem(one.createItemStack())) {
                        out.add(one);
                    }
                }
                supported = io.papermc.paper.registry.set.RegistrySet.keySetFromValues(io.papermc.paper.registry.RegistryKey.ITEM, out);
            }
            return supported;
        }
        public io.papermc.paper.registry.set.RegistryKeySet<org.bukkit.inventory.ItemType> getPrimaryItems() { return getSupportedItems(); }

        // ---- Effects, attributes and damage ----

        public org.bukkit.Color getColor() { return org.bukkit.Color.fromRGB(getEffectCategory().getColor().value()); }
        public java.util.Map<org.bukkit.attribute.Attribute, org.bukkit.attribute.AttributeModifier> getEffectAttributes() { return java.util.Map.of(); }
        public double getAttributeModifierAmount(org.bukkit.attribute.Attribute attribute, int level) { return 0; }
        public org.bukkit.attribute.Attribute.Sentiment getSentiment() {
            String n = key.getKey();
            return n.contains("attack_damage") || n.contains("max_health") || n.contains("movement_speed") || n.contains("armor") || n.contains("luck") || n.contains("attack_speed") ? org.bukkit.attribute.Attribute.Sentiment.POSITIVE : org.bukkit.attribute.Attribute.Sentiment.NEUTRAL;
        }
        public double getDefaultValue() {
            return switch (key.getKey()) {
                case "generic.max_health", "generic.max_absorption" -> 20;
                case "generic.movement_speed" -> 0.1;
                case "generic.attack_speed" -> 4;
                case "generic.armor_toughness" -> 2;
                default -> 0;
            };
        }
        public org.bukkit.damage.DamageScaling getDamageScaling() { return org.bukkit.damage.DamageScaling.ALWAYS; }
        public org.bukkit.damage.DamageEffect getDamageEffect() { return org.bukkit.damage.DamageEffect.HURT; }
        public org.bukkit.damage.DeathMessageType getDeathMessageType() { return org.bukkit.damage.DeathMessageType.DEFAULT; }
        public float getExhaustion() { return 0.1f; }

        // ---- Items and blocks ----

        public org.bukkit.block.BlockType getBlockType() { return org.bukkit.Registry.BLOCK.get(key); }
        public org.bukkit.inventory.ItemType getItemType() { return org.bukkit.Registry.ITEM.get(key); }
        public java.lang.Class<? extends org.bukkit.inventory.meta.ItemMeta> getItemMetaClass() { return Kinds.of(key.getKey()); }
        public java.lang.Class<? extends org.bukkit.block.data.BlockData> getBlockDataClass() { return org.bukkit.block.data.BlockData.class; }
        public java.util.Collection<? extends org.bukkit.block.data.BlockData> createBlockDataStates() { return List.of(createBlockData()); }
        public boolean isFlammable() { return false; }
        public boolean isOccluding() { return is(0); }
        public boolean hasGravity() { return java.util.Set.of("minecraft:sand", "minecraft:red_sand", "minecraft:gravel", "minecraft:white_concrete_powder", "minecraft:orange_concrete_powder", "minecraft:yellow_concrete_powder", "minecraft:green_concrete_powder", "minecraft:blue_concrete_powder", "minecraft:red_concrete_powder", "minecraft:black_concrete_powder").contains(key.toString()); }
        public boolean isInteractable() { return false; }
        public float getHardness() { return 0; }
        public float getBlastResistance() { return 0; }
        public float getSlipperiness() { return 0.6f; }
        public org.bukkit.Instrument getInstrument() { return org.bukkit.Instrument.PIANO; }
        public boolean isCompostable() { return false; }
        public float getCompostChance() { return 0; }
        public org.bukkit.inventory.CreativeCategory getCreativeCategory() {
            String n = key.getKey();
            return n.endsWith("_block") || n.endsWith("_planks") || n.endsWith("_log") || n.endsWith("_stone") ? org.bukkit.inventory.CreativeCategory.BUILDING_BLOCKS
                : asMaterial() != null && fact(2) > 0 ? org.bukkit.inventory.CreativeCategory.FOOD
                : n.endsWith("_sword") || n.endsWith("_axe") || n.endsWith("_pickaxe") || n.endsWith("_shovel") || n.endsWith("_hoe") || n.endsWith("_helmet") || n.endsWith("_chestplate") || n.endsWith("_leggings") || n.endsWith("_boots") ? org.bukkit.inventory.CreativeCategory.COMBAT
                : org.bukkit.inventory.CreativeCategory.MISC;
        }
        public org.bukkit.inventory.ItemRarity getItemRarity() {
            String n = key.getKey();
            return java.util.Set.of("elytra", "trident", "netherite_sword", "netherite_pickaxe", "netherite_axe", "netherite_shovel", "netherite_hoe", "netherite_helmet", "netherite_chestplate", "netherite_leggings", "netherite_boots", "enchanted_golden_apple", "totem_of_undying", "dragon_egg", "beacon", "nether_star", "heart_of_the_sea", "netherite_ingot").contains(n) ? org.bukkit.inventory.ItemRarity.EPIC
                : n.equals("enchanted_book") || n.startsWith("music_disc_") ? org.bukkit.inventory.ItemRarity.UNCOMMON
                : org.bukkit.inventory.ItemRarity.COMMON;
        }
        public com.google.common.collect.Multimap<org.bukkit.attribute.Attribute, org.bukkit.attribute.AttributeModifier> getDefaultAttributeModifiers() { return com.google.common.collect.ImmutableMultimap.of(); }
        public com.google.common.collect.Multimap<org.bukkit.attribute.Attribute, org.bukkit.attribute.AttributeModifier> getDefaultAttributeModifiers(org.bukkit.inventory.EquipmentSlot slot) { return com.google.common.collect.ImmutableMultimap.of(); }
        public <T> T getDefaultData(io.papermc.paper.datacomponent.DataComponentType.Valued<T> type) { return null; }
        public boolean hasDefaultData(io.papermc.paper.datacomponent.DataComponentType type) { return false; }
        public java.util.Set<io.papermc.paper.datacomponent.DataComponentType> getDefaultDataTypes() { return java.util.Set.of(); }

        // ---- Sounds, art, instruments, game events, songs ----

        public net.kyori.adventure.key.Key location() { return key; }
        public java.lang.Float getFixedRange() { return null; }
        public int getBlockWidth() { return 1; }
        public int getBlockHeight() { return 1; }
        public net.kyori.adventure.text.Component title() { return description(); }
        public net.kyori.adventure.text.Component author() { return net.kyori.adventure.text.Component.empty(); }
        public net.kyori.adventure.key.Key assetId() { return key; }
        public int getVibrationLevel() { return 0; }
        public float getDuration() { return 1f; }
        public org.bukkit.Sound getSound() { return Registries.getSound(key.getKey()); }
        public net.kyori.adventure.text.Component getDescription() { return description(); }
        public float getLengthInSeconds() { return 0f; }
        public int getComparatorOutput() { return 0; }

        @Override public int compareTo(Object other) { return Integer.compare(order, Stub.behind(Subclass.behind(other)) instanceof Entry e ? e.order : 0); }
        @Override public boolean equals(Object other) { return Stub.behind(Subclass.behind(other)) instanceof Entry e && e.kind == kind && e.key.equals(key); }
        @Override public int hashCode() { return key.hashCode(); }
        @Override public String toString() { return key.toString(); }
    }
}
