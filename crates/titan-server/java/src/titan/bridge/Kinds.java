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

    /** The meta kind for a material by name, or the plain kind when it is not known. */
    public static Class<? extends Any> of(String material) {
        org.bukkit.Material type = Registries.matchMaterial(material);
        return type == null ? Any.class : of(type);
    }

    public static boolean isArmor(org.bukkit.Material type) { return type != null && Armor.class.isAssignableFrom(of(type)); }
    public static boolean isArmor(String material) { return isArmor(Registries.matchMaterial(material)); }
    public static boolean isArmor(org.bukkit.inventory.ItemStack stack) { return stack != null && isArmor(stack.getType()); }
    public static boolean isBlockItem(org.bukkit.Material type) { return type != null && Block.class.isAssignableFrom(of(type)); }
    public static boolean isBlockItem(String material) { return isBlockItem(Registries.matchMaterial(material)); }
    public static boolean isBlockItem(org.bukkit.inventory.ItemStack stack) { return stack != null && isBlockItem(stack.getType()); }

    /** The kind of thing a material is, by the meta it wears. */
    public static boolean isLeatherArmor(org.bukkit.Material type) { return type != null && Leather.class.isAssignableFrom(of(type)); }
    public static boolean isBanner(org.bukkit.Material type) { return type != null && Banner.class.isAssignableFrom(of(type)); }
    public static boolean isSpawnEgg(org.bukkit.Material type) { return type != null && Egg.class.isAssignableFrom(of(type)); }
    public static boolean isBundle(org.bukkit.Material type) { return type != null && Bundle.class.isAssignableFrom(of(type)); }
    public static boolean isHelmet(org.bukkit.Material type) { return type != null && type.name().endsWith("_HELMET"); }
    public static boolean isChestplate(org.bukkit.Material type) { return type != null && type.name().endsWith("_CHESTPLATE"); }
    public static boolean isLeggings(org.bukkit.Material type) { return type != null && type.name().endsWith("_LEGGINGS"); }
    public static boolean isBoots(org.bukkit.Material type) { return type != null && type.name().endsWith("_BOOTS"); }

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
