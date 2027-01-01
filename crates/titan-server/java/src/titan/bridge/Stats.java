package titan.bridge;

import java.util.LinkedHashMap;
import java.util.Map;
import java.util.UUID;
import org.bukkit.Keyed;
import org.bukkit.Statistic;

/** The numbers the game keeps of what players do, under the names its scoreboards count them by. */
final class Stats {
    private Stats() { }

    /** The static lookups of {@link org.bukkit.Statistic}. */
    static org.bukkit.Statistic[] values() { return Statistic.values(); }

    static org.bukkit.Statistic valueOf(String name) {
        if (name == null) {
            return null;
        }
        try {
            return Statistic.valueOf(name.trim().toUpperCase(java.util.Locale.ROOT));
        } catch (IllegalArgumentException e) {
            return null;
        }
    }

    static String criterion(Statistic what, Keyed of) {
        String kind = switch (what) {
            case MINE_BLOCK -> "mined";
            case USE_ITEM -> "used";
            case BREAK_ITEM -> "broken";
            case CRAFT_ITEM -> "crafted";
            case PICKUP -> "picked_up";
            case DROP -> "dropped";
            case KILL_ENTITY -> "killed";
            case ENTITY_KILLED_BY -> "killed_by";
            default -> null;
        };
        if (kind == null) {
            return "minecraft.custom:minecraft." + plain(what);
        }
        if (of == null) {
            throw new IllegalArgumentException("Must supply additional parameter for this statistic");
        }
        return "minecraft." + kind + ":minecraft." + of.getKey().getKey();
    }

    /** The game's name of a plain one, where the API has another. */
    private static String plain(Statistic what) {
        return switch (what) {
            case ARMOR_CLEANED -> "clean_armor";
            case BANNER_CLEANED -> "clean_banner";
            case DROP_COUNT -> "drop";
            case CAKE_SLICES_EATEN -> "eat_cake_slice";
            case ITEM_ENCHANTED -> "enchant_item";
            case CAULDRON_FILLED -> "fill_cauldron";
            case CAULDRON_USED -> "use_cauldron";
            case DISPENSER_INSPECTED -> "inspect_dispenser";
            case DROPPER_INSPECTED -> "inspect_dropper";
            case HOPPER_INSPECTED -> "inspect_hopper";
            case BEACON_INTERACTION -> "interact_with_beacon";
            case BREWINGSTAND_INTERACTION -> "interact_with_brewingstand";
            case CRAFTING_TABLE_INTERACTION -> "interact_with_crafting_table";
            case FURNACE_INTERACTION -> "interact_with_furnace";
            case CHEST_OPENED -> "open_chest";
            case ENDERCHEST_OPENED -> "open_enderchest";
            case SHULKER_BOX_OPENED -> "open_shulker_box";
            case NOTEBLOCK_PLAYED -> "play_noteblock";
            case NOTEBLOCK_TUNED -> "tune_noteblock";
            case RECORD_PLAYED -> "play_record";
            case PLAY_ONE_MINUTE -> "play_time";
            case FLOWER_POTTED -> "pot_flower";
            case TRAPPED_CHEST_TRIGGERED -> "trigger_trapped_chest";
            default -> what.name().toLowerCase(java.util.Locale.ROOT);
        };
    }

    static int get(UUID who, Statistic what) { return get(who, what, null); }

    static int get(UUID who, Statistic what, Keyed of) {
        String got = Game.ask("statistic", who.toString(), criterion(what, of));
        return got.isEmpty() ? 0 : Integer.parseInt(got);
    }

    static void set(UUID who, Statistic what, int to) { set(who, what, null, to); }

    static void set(UUID who, Statistic what, Keyed of, int to) {
        if (to < 0) {
            throw new IllegalArgumentException("Value must be greater than or equal to 0");
        }
        Game.ask("statistic", who.toString(), criterion(what, of) + " " + to);
    }

    /** Adds to what is already counted, without letting it fall below zero. */
    static void increment(UUID who, Statistic what, int by) { increment(who, what, null, by); }

    static void increment(UUID who, Statistic what, Keyed of, int by) {
        set(who, what, of, Math.max(0, get(who, what, of) + by));
    }

    /** All plain statistics somebody has counted, by their API name. */
    static Map<Statistic, Integer> all(UUID who) {
        Map<Statistic, Integer> out = new LinkedHashMap<>();
        for (Statistic one : Statistic.values()) {
            if (one.isSubstatistic()) {
                continue;
            }
            int value = get(who, one, null);
            if (value > 0) out.put(one, value);
        }
        return out;
    }

    /** Everybody who has counted a statistic, by their id. */
    static Map<UUID, Integer> players(Statistic what, Keyed of) {
        Map<UUID, Integer> out = new LinkedHashMap<>();
        for (UUID one : Known.all()) {
            int value = get(one, what, of);
            if (value > 0) out.put(one, value);
        }
        return out;
    }
}
