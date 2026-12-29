package titan.bridge;

import java.util.Arrays;
import java.util.concurrent.ConcurrentHashMap;
import org.bukkit.Material;

/**
 * The states blocks can be in, by the game's number for each: what a state is called and is made
 * of is asked of the server once, not each time a plugin looks at a block.
 */
final class States {
    private static String[] texts = new String[256];
    private static Material[] kinds = new Material[256];
    private static final ConcurrentHashMap<String, Material> NAMED = new ConcurrentHashMap<>();

    private States() { }

    /** A state in full ("minecraft:oak_log[axis=y]"); null for none (-1). */
    static synchronized String text(int state) {
        if (state < 0) {
            return null;
        }
        if (state >= texts.length) {
            texts = Arrays.copyOf(texts, Math.max(state + 1, texts.length * 2));
            kinds = Arrays.copyOf(kinds, texts.length);
        }
        String text = texts[state];
        if (text == null) {
            text = texts[state] = Host.backend.stateText(state).intern();
        }
        return text;
    }

    static synchronized Material kind(int state) {
        if (state < 0) {
            return Material.AIR;
        }
        Material kind = state < kinds.length ? kinds[state] : null;
        if (kind == null) {
            String text = text(state);
            int end = text.indexOf('[');
            kind = kinds[state] = named(end < 0 ? text : text.substring(0, end));
        }
        return kind;
    }

    /** A block or item by name; air for one there is none of. */
    static Material named(String name) {
        if (name == null) {
            return Material.AIR;
        }
        Material known = NAMED.get(name);
        if (known != null) {
            return known;
        }
        Material found = Material.matchMaterial(name);
        if (found == null) {
            return Material.AIR;
        }
        NAMED.put(name, found);
        return found;
    }
}
