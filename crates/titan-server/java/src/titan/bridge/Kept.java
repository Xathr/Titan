package titan.bridge;

import java.util.ArrayList;
import java.util.HashMap;
import java.util.List;
import java.util.Map;
import org.bukkit.metadata.MetadataValue;
import org.bukkit.plugin.Plugin;

/** What plugins have pinned to something (its "metadata"): by name, one value a plugin. Gone when the server stops. */
final class Kept {
    private final Map<String, Map<Plugin, MetadataValue>> kept = new HashMap<>();

    synchronized void set(String key, MetadataValue value) {
        kept.computeIfAbsent(key, k -> new HashMap<>()).put(value.getOwningPlugin(), value);
    }

    synchronized List<MetadataValue> get(String key) {
        Map<Plugin, MetadataValue> found = kept.get(key);
        return found == null ? new ArrayList<>() : new ArrayList<>(found.values());
    }

    synchronized boolean has(String key) {
        Map<Plugin, MetadataValue> found = kept.get(key);
        return found != null && !found.isEmpty();
    }

    /** What is pinned to blocks, by where they are. */
    static final class Places {
        private final Map<String, Kept> at = new HashMap<>();

        synchronized Kept at(int dim, int x, int y, int z, boolean make) {
            String where = dim + " " + x + " " + y + " " + z;
            return make ? at.computeIfAbsent(where, w -> new Kept()) : at.get(where);
        }
    }

    synchronized void remove(String key, Plugin plugin) {
        Map<Plugin, MetadataValue> found = kept.get(key);
        if (found != null) {
            found.remove(plugin);
        }
    }
}
