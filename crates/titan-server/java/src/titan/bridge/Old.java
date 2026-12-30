package titan.bridge;

import java.lang.classfile.ClassFile;
import java.lang.classfile.ClassHierarchyResolver;
import java.lang.classfile.ClassTransform;
import java.lang.classfile.Opcode;
import java.lang.classfile.instruction.FieldInstruction;
import java.lang.classfile.instruction.InvokeInstruction;
import java.lang.constant.ClassDesc;
import java.lang.constant.ConstantDescs;
import java.lang.constant.MethodTypeDesc;
import java.nio.charset.StandardCharsets;
import java.util.HashMap;
import java.util.Map;
import java.util.concurrent.ConcurrentHashMap;
import org.bukkit.Material;
import org.bukkit.entity.EntityType;

/**
 * Plugins made for an older API: what was renamed since goes by its new name, and what has become
 * an interface (sounds, attributes, a menu's view) is called as one. A class that has none of that
 * is left as it is, which its table of names tells without taking it apart.
 */
public final class Old {
    /** By class, the old names and the new. */
    private static final Map<String, Map<String, String>> NAMES = new HashMap<>();

    private static void names(String of, String... pairs) {
        Map<String, String> into = new HashMap<>();
        for (int i = 0; i < pairs.length; i += 2) {
            into.put(pairs[i], pairs[i + 1]);
        }
        NAMES.put("org/bukkit/" + of, into);
    }

    static {
        names("enchantments/Enchantment", "PROTECTION_ENVIRONMENTAL", "PROTECTION", "PROTECTION_FIRE", "FIRE_PROTECTION", "PROTECTION_FALL", "FEATHER_FALLING", "PROTECTION_EXPLOSIONS", "BLAST_PROTECTION",
                "PROTECTION_PROJECTILE", "PROJECTILE_PROTECTION", "OXYGEN", "RESPIRATION", "WATER_WORKER", "AQUA_AFFINITY", "DAMAGE_ALL", "SHARPNESS", "DAMAGE_UNDEAD", "SMITE", "DAMAGE_ARTHROPODS", "BANE_OF_ARTHROPODS",
                "LOOT_BONUS_MOBS", "LOOTING", "DIG_SPEED", "EFFICIENCY", "DURABILITY", "UNBREAKING", "LOOT_BONUS_BLOCKS", "FORTUNE", "ARROW_DAMAGE", "POWER", "ARROW_KNOCKBACK", "PUNCH", "ARROW_FIRE", "FLAME",
                "ARROW_INFINITE", "INFINITY", "LUCK", "LUCK_OF_THE_SEA");
        names("potion/PotionEffectType", "SLOW", "SLOWNESS", "FAST_DIGGING", "HASTE", "SLOW_DIGGING", "MINING_FATIGUE", "INCREASE_DAMAGE", "STRENGTH", "HEAL", "INSTANT_HEALTH", "HARM", "INSTANT_DAMAGE",
                "JUMP", "JUMP_BOOST", "CONFUSION", "NAUSEA", "DAMAGE_RESISTANCE", "RESISTANCE");
        names("potion/PotionType", "JUMP", "LEAPING", "SPEED", "SWIFTNESS", "INSTANT_HEAL", "HEALING", "INSTANT_DAMAGE", "HARMING", "REGEN", "REGENERATION", "UNCRAFTABLE", "MUNDANE");
        names("entity/EntityType", "DROPPED_ITEM", "ITEM", "LEASH_HITCH", "LEASH_KNOT", "ENDER_SIGNAL", "EYE_OF_ENDER", "THROWN_EXP_BOTTLE", "EXPERIENCE_BOTTLE", "PRIMED_TNT", "TNT", "FIREWORK", "FIREWORK_ROCKET",
                "MINECART_COMMAND", "COMMAND_BLOCK_MINECART", "MINECART_CHEST", "CHEST_MINECART", "MINECART_FURNACE", "FURNACE_MINECART", "MINECART_TNT", "TNT_MINECART", "MINECART_HOPPER", "HOPPER_MINECART",
                "MINECART_MOB_SPAWNER", "SPAWNER_MINECART", "MUSHROOM_COW", "MOOSHROOM", "SNOWMAN", "SNOW_GOLEM", "ENDER_CRYSTAL", "END_CRYSTAL", "FISHING_HOOK", "FISHING_BOBBER", "LIGHTNING", "LIGHTNING_BOLT");
        names("Particle", "EXPLOSION_NORMAL", "POOF", "EXPLOSION_LARGE", "EXPLOSION", "EXPLOSION_HUGE", "EXPLOSION_EMITTER", "FIREWORKS_SPARK", "FIREWORK", "WATER_BUBBLE", "BUBBLE", "WATER_SPLASH", "SPLASH",
                "WATER_WAKE", "FISHING", "SUSPENDED", "UNDERWATER", "SUSPENDED_DEPTH", "UNDERWATER", "CRIT_MAGIC", "ENCHANTED_HIT", "SMOKE_NORMAL", "SMOKE", "SMOKE_LARGE", "LARGE_SMOKE", "SPELL", "EFFECT",
                "SPELL_INSTANT", "INSTANT_EFFECT", "SPELL_MOB", "ENTITY_EFFECT", "SPELL_MOB_AMBIENT", "ENTITY_EFFECT", "SPELL_WITCH", "WITCH", "DRIP_WATER", "DRIPPING_WATER", "DRIP_LAVA", "DRIPPING_LAVA",
                "VILLAGER_ANGRY", "ANGRY_VILLAGER", "VILLAGER_HAPPY", "HAPPY_VILLAGER", "TOWN_AURA", "MYCELIUM", "ENCHANTMENT_TABLE", "ENCHANT", "REDSTONE", "DUST", "SNOWBALL", "ITEM_SNOWBALL",
                "SNOW_SHOVEL", "ITEM_SNOWBALL", "SLIME", "ITEM_SLIME", "ITEM_CRACK", "ITEM", "BLOCK_CRACK", "BLOCK", "BLOCK_DUST", "BLOCK", "WATER_DROP", "RAIN", "MOB_APPEARANCE", "ELDER_GUARDIAN", "TOTEM", "TOTEM_OF_UNDYING");
        names("attribute/Attribute", "HORSE_JUMP_STRENGTH", "JUMP_STRENGTH", "ZOMBIE_SPAWN_REINFORCEMENTS", "SPAWN_REINFORCEMENTS");
        names("inventory/ItemFlag", "HIDE_POTION_EFFECTS", "HIDE_ADDITIONAL_TOOLTIP");
        names("Material", "GRASS", "SHORT_GRASS", "SCUTE", "TURTLE_SCUTE", "CHAIN", "IRON_CHAIN",
                "WOOD", "OAK_PLANKS", "WOODEN_DOOR", "OAK_DOOR", "WOOD_DOOR", "OAK_DOOR", "WOODEN_TRAPDOOR", "OAK_TRAPDOOR", "TRAP_DOOR", "OAK_TRAPDOOR",
                "WOOD_STAIRS", "OAK_STAIRS", "WOOD_SLAB", "OAK_SLAB", "WOOD_STEP", "OAK_SLAB", "WOOD_DOUBLE_STEP", "OAK_SLAB", "WOOD_PLATE", "OAK_PRESSURE_PLATE",
                "WOOD_BUTTON", "OAK_BUTTON", "WOODEN_FENCE", "OAK_FENCE", "FENCE", "OAK_FENCE", "WOODEN_FENCE_GATE", "OAK_FENCE_GATE", "FENCE_GATE", "OAK_FENCE_GATE",
                "BIRCH_WOOD_STAIRS", "BIRCH_STAIRS", "SPRUCE_WOOD_STAIRS", "SPRUCE_STAIRS", "JUNGLE_WOOD_STAIRS", "JUNGLE_STAIRS",
                "ACACIA_WOOD_STAIRS", "ACACIA_STAIRS", "DARK_OAK_WOOD_STAIRS", "DARK_OAK_STAIRS",
                "LOG", "OAK_LOG", "LOG_2", "ACACIA_LOG", "LEAVES", "OAK_LEAVES", "LEAVES_2", "ACACIA_LEAVES",
                "RED_FLOWER", "POPPY", "YELLOW_FLOWER", "DANDELION", "LONG_GRASS", "SHORT_GRASS", "WATER_LILY", "LILY_PAD",
                "SUGAR_CANE_BLOCK", "SUGAR_CANE", "CACAO", "COCOA", "MELON_BLOCK", "MELON", "CAKE_BLOCK", "CAKE", "BED_BLOCK", "RED_BED",
                "SKULL", "SKELETON_SKULL", "SKULL_ITEM", "SKELETON_SKULL", "MOB_SPAWNER", "SPAWNER",
                "ENDER_STONE", "END_STONE", "ENDER_PORTAL", "END_PORTAL", "ENDER_PORTAL_FRAME", "END_PORTAL_FRAME",
                "COMMAND", "COMMAND_BLOCK", "PISTON_BASE", "PISTON", "PISTON_STICKY_BASE", "STICKY_PISTON",
                "DIODE", "REPEATER", "DIODE_BLOCK_ON", "REPEATER", "DIODE_BLOCK_OFF", "REPEATER",
                "REDSTONE_COMPARATOR", "COMPARATOR", "REDSTONE_COMPARATOR_ON", "COMPARATOR", "REDSTONE_COMPARATOR_OFF", "COMPARATOR",
                "REDSTONE_LAMP_ON", "REDSTONE_LAMP", "DAYLIGHT_DETECTOR_INVERTED", "DAYLIGHT_DETECTOR", "GOLDEN_RAIL", "POWERED_RAIL",
                "HARD_CLAY", "TERRACOTTA", "STAINED_CLAY", "TERRACOTTA", "CLAY_BLOCK", "CLAY", "STONE_SLAB2", "DEEPSLATE_SLAB",
                "NETHER_STALK", "NETHER_WART", "NETHER_WARTS", "NETHER_WART", "SEEDS", "WHEAT_SEEDS",
                "RAW_FISH", "COD", "COOKED_FISH", "COOKED_COD", "EXP_BOTTLE", "EXPERIENCE_BOTTLE");
    }

    private Old() {}

    /** Today's name of one of a class's constants; the same where it has not changed. */
    public static String name(String owner, String name) {
        Map<String, String> of = NAMES.get(owner);
        if (of == null) {
            return name;
        }
        String now = of.get(name);
        if (now == null && owner.endsWith("/Attribute")) {
            for (String before : new String[] {"GENERIC_", "PLAYER_"}) {
                if (name.startsWith(before)) return name.substring(before.length());
            }
        }
        return now == null ? name : now;
    }

    /** For a plugin that has the name from its settings: called before it is looked up. */
    public static String now(String name, String owner) {
        if (name == null) {
            return null;
        }
        String loud = name.toUpperCase(java.util.Locale.ROOT), now = name(owner, loud);
        return now.equals(loud) ? name : now;
    }

    /** A material named the way an older plugin knew it, or null if there is none. */
    public static Material material(String name) {
        return name == null ? null : Material.matchMaterial(now(name, "org/bukkit/Material"));
    }

    /** An entity type named the way an older plugin knew it, or null if there is none. */
    public static EntityType entity(String name) {
        if (name == null) return null;
        String now = now(name, "org/bukkit/entity/EntityType");
        EntityType found = EntityType.fromName(now);
        if (found != null) return found;
        try { return EntityType.valueOf(now.toUpperCase(java.util.Locale.ROOT)); } catch (IllegalArgumentException e) { return null; }
    }

    /** Whether a plugin that says it is made for this version of the API may hold any of it. */
    static boolean before(String version) {
        if (version == null) {
            return true;
        }
        String[] parts = version.split("\\.");
        try {
            int major = Integer.parseInt(parts[0]), minor = parts.length > 1 ? Integer.parseInt(parts[1]) : 0, patch = parts.length > 2 ? Integer.parseInt(parts[2]) : 0;
            return major == 1 && (minor < 21 || minor == 21 && patch < 9);
        } catch (NumberFormatException e) {
            return true;
        }
    }

    private static final Map<String, Boolean> INTERFACES = new ConcurrentHashMap<>();

    private static boolean api(String owner) {
        return owner.startsWith("org/bukkit/") && !owner.startsWith("org/bukkit/craftbukkit/") || owner.startsWith("io/papermc/paper/") || owner.startsWith("com/destroystokyo/paper/");
    }

    /** Whether a class of the API is an interface now; null for one there is no more. */
    private static Boolean isInterface(String owner) {
        Boolean known = INTERFACES.get(owner);
        if (known == null) {
            try {
                known = Class.forName(owner.replace('/', '.'), false, Old.class.getClassLoader()).isInterface();
            } catch (ClassNotFoundException | LinkageError e) {
                return null;
            }
            INTERFACES.put(owner, known);
        }
        return known;
    }

    private static boolean looksUp(String owner, String name, String type) {
        return NAMES.containsKey(owner) && (name.equals("valueOf") || name.equals("getByName") || name.equals("matchMaterial") || name.equals("getMaterial")) && type.startsWith("(Ljava/lang/String;)");
    }

    /** Goes through a class's table of names: whether anything in it is of the old API. */
    static boolean holds(byte[] b) {
        int count = u2(b, 8);
        int[] at = new int[count];
        int p = 10;
        boolean any = false;
        for (int i = 1; i < count; i++) {
            at[i] = p;
            int tag = b[p];
            switch (tag) {
                case 1 -> p += 3 + u2(b, p + 1);
                case 3, 4, 9, 10, 11, 12, 17, 18 -> { p += 5; any |= tag == 9 || tag == 10 || tag == 11; }
                case 5, 6 -> { p += 9; i++; }
                case 15 -> p += 4;
                default -> p += 3;
            }
        }
        if (!any) {
            return false;
        }
        for (int i = 1; i < count; i++) {
            int tag = at[i] == 0 ? 0 : b[at[i]];
            if (tag < 9 || tag > 11) {
                continue;
            }
            int owner = at[u2(b, at[u2(b, at[i] + 1)] + 1)];
            // (Only the API's: "org/bukkit", "io/papermc", "com/destroystokyo".)
            int size = u2(b, owner + 1);
            if (size < 12 || b[owner + 3] != 'o' && b[owner + 3] != 'i' && b[owner + 3] != 'c') {
                continue;
            }
            String of = new String(b, owner + 3, size, StandardCharsets.UTF_8);
            if (!api(of)) {
                continue;
            }
            int both = at[u2(b, at[i] + 3)];
            if (tag == 9) {
                if (NAMES.containsKey(of)) {
                    String name = text(b, at[u2(b, both + 1)]);
                    if (!name(of, name).equals(name)) return true;
                }
                continue;
            }
            Boolean now = isInterface(of);
            if (now != null && now != (tag == 11) || looksUp(of, text(b, at[u2(b, both + 1)]), text(b, at[u2(b, both + 3)]))) {
                return true;
            }
        }
        return false;
    }

    private static int u2(byte[] b, int at) { return (b[at] & 255) << 8 | b[at + 1] & 255; }
    private static String text(byte[] b, int at) { return new String(b, at + 3, u2(b, at + 1), StandardCharsets.UTF_8); }

    private static final ClassDesc MINE = ClassDesc.of("titan.bridge.Old");
    private static final MethodTypeDesc NOW = MethodTypeDesc.of(ConstantDescs.CD_String, ConstantDescs.CD_String, ConstantDescs.CD_String);

    /** The class as it would be if it were made today. */
    static byte[] renewed(byte[] was, ClassLoader loader) {
        ClassHierarchyResolver kin = ClassHierarchyResolver.ofResourceParsing(d -> loader.getResourceAsStream(d.descriptorString().substring(1, d.descriptorString().length() - 1) + ".class")).cached();
        ClassFile file = ClassFile.of(ClassFile.ClassHierarchyResolverOption.of(kin));
        return file.transformClass(file.parse(was), ClassTransform.transformingMethodBodies((code, e) -> {
            if (e instanceof FieldInstruction f && NAMES.containsKey(f.owner().asInternalName())) {
                String name = f.name().stringValue();
                code.fieldAccess(f.opcode(), f.owner().asSymbol(), name(f.owner().asInternalName(), name), f.typeSymbol());
                return;
            }
            if (e instanceof InvokeInstruction m && api(m.owner().asInternalName())) {
                String owner = m.owner().asInternalName();
                if (looksUp(owner, m.name().stringValue(), m.type().stringValue()) && m.typeSymbol().parameterCount() == 1) {
                    code.ldc(owner).invokestatic(MINE, "now", NOW);
                }
                Boolean now = isInterface(owner);
                if (now != null && now != m.isInterface() && !m.name().equalsString("<init>")) {
                    Opcode op = m.opcode() == Opcode.INVOKEVIRTUAL ? Opcode.INVOKEINTERFACE : m.opcode() == Opcode.INVOKEINTERFACE ? Opcode.INVOKEVIRTUAL : m.opcode();
                    code.invoke(op, m.owner().asSymbol(), m.name().stringValue(), m.typeSymbol(), now);
                    return;
                }
            }
            code.with(e);
        }));
    }
}
