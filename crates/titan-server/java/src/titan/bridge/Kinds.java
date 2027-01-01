package titan.bridge;

import org.bukkit.inventory.meta.*;

/** What an item's data is held as, by the kind of item: every one of them wears and can be mended, as on Paper. */
public final class Kinds {
    private Kinds() { }

    public interface Any extends Damageable, Repairable { @Override Any clone(); }
    public interface Skull extends Any, SkullMeta { @Override Skull clone(); }
    public interface Book extends Any, BookMeta { @Override Book clone(); }
    public interface Stored extends Any, EnchantmentStorageMeta { @Override Stored clone(); }
    public interface Potion extends Any, PotionMeta { @Override Potion clone(); }
    public interface Armor extends Any, ArmorMeta { @Override Armor clone(); }
    public interface Leather extends Armor, ColorableArmorMeta { @Override Leather clone(); }
    public interface Firework extends Any, FireworkMeta { @Override Firework clone(); }
    public interface Star extends Any, FireworkEffectMeta { @Override Star clone(); }
    public interface Banner extends Any, BannerMeta { @Override Banner clone(); }
    public interface Map extends Any, MapMeta { @Override Map clone(); }
    public interface Compass extends Any, CompassMeta { @Override Compass clone(); }
    public interface Crossbow extends Any, CrossbowMeta { @Override Crossbow clone(); }
    public interface Bundle extends Any, BundleMeta { @Override Bundle clone(); }
    public interface Block extends Any, BlockStateMeta, BlockDataMeta { @Override Block clone(); }
    public interface Egg extends Any, SpawnEggMeta { @Override Egg clone(); }
    public interface Stew extends Any, SuspiciousStewMeta { @Override Stew clone(); }

    /** The meta kind for a stack, or the plain kind when there is no stack. */
    public static Class<? extends Any> of(org.bukkit.inventory.ItemStack stack) {
        return stack == null ? Any.class : of(stack.getType());
    }

    /** The meta kind for Paper's item and block types. */
    public static Class<? extends Any> of(org.bukkit.inventory.ItemType type) { return type == null ? Any.class : of(type.asMaterial()); }
    public static Class<? extends Any> of(org.bukkit.block.BlockType type) { return type == null ? Any.class : of(type.asMaterial()); }

    /** The meta kind for a material by name, or the plain kind when it is not known. */
    public static Class<? extends Any> of(String material) {
        org.bukkit.Material type = Registries.matchMaterial(material);
        return type == null ? Any.class : of(type);
    }

    public static boolean isArmor(org.bukkit.Material type) { return type != null && Armor.class.isAssignableFrom(of(type)); }
    public static boolean isArmor(String material) { return isArmor(Registries.matchMaterial(material)); }
    public static boolean isArmor(org.bukkit.inventory.ItemStack stack) { return stack != null && isArmor(stack.getType()); }
    public static boolean isArmor(org.bukkit.inventory.ItemType type) { return type != null && isArmor(type.asMaterial()); }
    public static boolean isBlockItem(org.bukkit.Material type) { return type != null && Block.class.isAssignableFrom(of(type)); }
    public static boolean isBlockItem(String material) { return isBlockItem(Registries.matchMaterial(material)); }
    public static boolean isBlockItem(org.bukkit.inventory.ItemStack stack) { return stack != null && isBlockItem(stack.getType()); }
    public static boolean isBlockItem(org.bukkit.block.BlockType type) { return type != null && isBlockItem(type.asMaterial()); }

    /** The kind of thing a material is, by the meta it wears. */
    public static boolean isLeatherArmor(org.bukkit.Material type) { return type != null && Leather.class.isAssignableFrom(of(type)); }
    public static boolean isBanner(org.bukkit.Material type) { return type != null && Banner.class.isAssignableFrom(of(type)); }
    public static boolean isSpawnEgg(org.bukkit.Material type) { return type != null && Egg.class.isAssignableFrom(of(type)); }
    public static boolean isBundle(org.bukkit.Material type) { return type != null && Bundle.class.isAssignableFrom(of(type)); }
    public static boolean isHelmet(org.bukkit.Material type) { return type != null && type.name().endsWith("_HELMET"); }
    public static boolean isChestplate(org.bukkit.Material type) { return type != null && type.name().endsWith("_CHESTPLATE"); }
    public static boolean isLeggings(org.bukkit.Material type) { return type != null && type.name().endsWith("_LEGGINGS"); }
    public static boolean isBoots(org.bukkit.Material type) { return type != null && type.name().endsWith("_BOOTS"); }

    // ---- Entity kinds ----

    /** All of the game's entity types. */
    public static org.bukkit.entity.EntityType[] values() {
        return org.bukkit.Registry.ENTITY_TYPE.stream().toArray(org.bukkit.entity.EntityType[]::new);
    }

    /** The entity type of an enum name, with or without its namespace. */
    public static org.bukkit.entity.EntityType valueOf(String name) {
        if (name == null) {
            return null;
        }
        String trimmed = name.trim();
        String plain = trimmed.startsWith("minecraft:") ? trimmed.substring("minecraft:".length()) : trimmed;
        try {
            return org.bukkit.entity.EntityType.valueOf(plain.toUpperCase(java.util.Locale.ROOT).replace(' ', '_'));
        } catch (IllegalArgumentException | NullPointerException e) {
            return fromName(trimmed);
        }
    }

    /** The entity type of a game name, or null if there is none. */
    public static org.bukkit.entity.EntityType fromName(String name) { return Registries.getEntityType(name); }

    /** The entity type of a legacy numeric id, or null if there is none. */
    @SuppressWarnings("deprecation")
    public static org.bukkit.entity.EntityType fromId(int id) { return org.bukkit.entity.EntityType.fromId(id); }

    @SuppressWarnings("deprecation")
    public static String getName(org.bukkit.entity.EntityType type) { return type == null ? null : type.getName(); }

    public static org.bukkit.NamespacedKey getKey(org.bukkit.entity.EntityType type) {
        if (type == null) {
            return null;
        }
        try {
            return type.getKey();
        } catch (IllegalArgumentException e) {
            return null;
        }
    }

    @SuppressWarnings("deprecation")
    public static Class<? extends org.bukkit.entity.Entity> getEntityClass(org.bukkit.entity.EntityType type) {
        if (type == null) {
            return null;
        }
        Class<? extends org.bukkit.entity.Entity> found = type.getEntityClass();
        return found != null ? found : entityClass(type.getName());
    }

    @SuppressWarnings("deprecation")
    public static short getTypeId(org.bukkit.entity.EntityType type) {
        if (type == null) {
            return -1;
        }
        short found = type.getTypeId();
        return found >= 0 ? found : (short) type.ordinal();
    }

    /** The entity interface an entity type stands for, when the API has no class of its own. */
    public static Class<? extends org.bukkit.entity.Entity> entityClass(String name) {
        return switch (name == null ? "" : name) {
            case "player" -> org.bukkit.entity.Player.class;
            case "zombie", "husk", "drowned", "zombie_villager", "zombified_piglin" -> org.bukkit.entity.Zombie.class;
            case "creeper" -> org.bukkit.entity.Creeper.class;
            case "skeleton", "stray", "bogged", "wither_skeleton" -> org.bukkit.entity.Skeleton.class;
            case "spider", "cave_spider" -> org.bukkit.entity.Spider.class;
            case "enderman" -> org.bukkit.entity.Enderman.class;
            case "cow", "mooshroom" -> org.bukkit.entity.Cow.class;
            case "pig" -> org.bukkit.entity.Pig.class;
            case "chicken" -> org.bukkit.entity.Chicken.class;
            case "sheep" -> org.bukkit.entity.Sheep.class;
            case "wolf" -> org.bukkit.entity.Wolf.class;
            case "horse", "donkey", "mule", "skeleton_horse", "zombie_horse" -> org.bukkit.entity.Horse.class;
            case "villager" -> org.bukkit.entity.Villager.class;
            case "bat" -> org.bukkit.entity.Bat.class;
            case "arrow", "spectral_arrow", "trident" -> org.bukkit.entity.Arrow.class;
            case "item" -> org.bukkit.entity.Item.class;
            case "armor_stand" -> org.bukkit.entity.ArmorStand.class;
            case "falling_block" -> org.bukkit.entity.FallingBlock.class;
            case "experience_orb" -> org.bukkit.entity.ExperienceOrb.class;
            default -> name.endsWith("minecart") ? org.bukkit.entity.Minecart.class
                : name.endsWith("boat") || name.endsWith("raft") ? org.bukkit.entity.Boat.class
                : name.endsWith("projectile") || name.endsWith("arrow") || name.endsWith("fireball") || name.endsWith("pearl") ? org.bukkit.entity.Projectile.class
                : org.bukkit.entity.Entity.class;
        };
    }

    /** The methods of {@link org.bukkit.entity.EntityType} as static calls. */
    public static final class EntityTypes {
        private EntityTypes() { }
        public static org.bukkit.entity.EntityType[] values() { return Kinds.values(); }
        public static org.bukkit.entity.EntityType valueOf(String name) { return Kinds.valueOf(name); }
        public static org.bukkit.entity.EntityType fromName(String name) { return Kinds.fromName(name); }
        @SuppressWarnings("deprecation")
        public static org.bukkit.entity.EntityType fromId(int id) { return Kinds.fromId(id); }
        public static String getName(org.bukkit.entity.EntityType type) { return Kinds.getName(type); }
        public static org.bukkit.NamespacedKey getKey(org.bukkit.entity.EntityType type) { return Kinds.getKey(type); }
        public static Class<? extends org.bukkit.entity.Entity> getEntityClass(org.bukkit.entity.EntityType type) { return Kinds.getEntityClass(type); }
        @SuppressWarnings("deprecation")
        public static short getTypeId(org.bukkit.entity.EntityType type) { return Kinds.getTypeId(type); }
        public static Class<? extends org.bukkit.entity.Entity> entityClass(String name) { return Kinds.entityClass(name); }
    }

    static Class<? extends Any> of(org.bukkit.Material type) {
        String name = type.name();
        return switch (type) {
            case PLAYER_HEAD, PLAYER_WALL_HEAD -> Skull.class;
            case WRITTEN_BOOK, WRITABLE_BOOK -> Book.class;
            case ENCHANTED_BOOK -> Stored.class;
            case POTION, SPLASH_POTION, LINGERING_POTION, TIPPED_ARROW -> Potion.class;
            case LEATHER_HELMET, LEATHER_CHESTPLATE, LEATHER_LEGGINGS, LEATHER_BOOTS, LEATHER_HORSE_ARMOR, WOLF_ARMOR -> Leather.class;
            case FIREWORK_ROCKET -> Firework.class;
            case FIREWORK_STAR -> Star.class;
            case FILLED_MAP -> Map.class;
            case COMPASS -> Compass.class;
            case CROSSBOW -> Crossbow.class;
            case SUSPICIOUS_STEW -> Stew.class;
            case CHEST, TRAPPED_CHEST, BARREL, SHULKER_BOX, FURNACE, BLAST_FURNACE, SMOKER, HOPPER, DROPPER, DISPENSER, BREWING_STAND, SPAWNER, SHIELD, COMMAND_BLOCK, BEEHIVE, BEE_NEST, LECTERN, JUKEBOX, CRAFTER, DECORATED_POT -> Block.class;
            default -> name.endsWith("_SHULKER_BOX") || name.endsWith("_SIGN") ? Block.class
                : name.endsWith("_BANNER") ? Banner.class
                : name.endsWith("BUNDLE") ? Bundle.class
                : name.endsWith("_SPAWN_EGG") ? Egg.class
                : name.endsWith("_HELMET") || name.endsWith("_CHESTPLATE") || name.endsWith("_LEGGINGS") || name.endsWith("_BOOTS") ? Armor.class : Any.class;
        };
    }
}
