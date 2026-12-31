package titan.bridge;

import java.io.File;
import java.io.IOException;
import java.nio.file.Files;
import java.nio.file.StandardOpenOption;
import java.util.HashMap;
import java.util.LinkedHashSet;
import java.util.Map;
import java.util.Set;
import java.util.UUID;

/**
 * Everybody who has ever been here: their name, and when they first and last were. A line is added
 * to a file for each coming and going, and nothing of it is read before a plugin asks.
 */
final class Known {
    private Known() { }

    /** (`before`: they had been here before this time.) */
    static final class One {
        String name;
        long first, last;
        boolean before;
    }

    private static Map<UUID, One> all;

    private static File file() { return new File(Host.folder, ".known-players"); }
    private static File data(UUID id) { return new File(Host.backend.setting("world_dir"), "players/data" + (id == null ? "" : "/" + id + ".dat")); }

    private static Map<UUID, One> read() {
        if (all == null) {
            Map<UUID, One> out = new HashMap<>();
            int lines = 0;
            if (file().exists()) {
                try {
                    for (String line : Files.readAllLines(file().toPath())) {
                        String[] w = line.split(" ");
                        if (w.length >= 3) {
                            lines++;
                            One one = out.computeIfAbsent(UUID.fromString(w[0]), u -> new One());
                            one.name = w[1];
                            one.first = one.first == 0 ? Long.parseLong(w[2]) : one.first;
                            one.last = Long.parseLong(w[w.length - 1]);
                            one.before = true;
                        }
                    }
                } catch (IOException | IllegalArgumentException e) {
                    Host.backend.log(1, "The list of players who have been here could not be read whole: " + e);
                }
            }
            all = out;
            // (Written afresh when most of it is comings and goings long past.)
            if (lines > 200 && lines > out.size() * 4) {
                try {
                    Files.write(file().toPath(), out.entrySet().stream().map(e -> e.getKey() + " " + e.getValue().name + " " + e.getValue().first + " " + e.getValue().last).toList());
                } catch (IOException e) {
                    // It stays as long as it is.
                }
            }
        }
        return all;
    }

    /** Somebody came in, or left. */
    static synchronized void seen(TitanPlayer who, boolean left) {
        long now = System.currentTimeMillis();
        if (all != null) {
            One one = all.computeIfAbsent(who.uuid, u -> new One());
            one.before = true;
            one.name = who.name;
            one.first = one.first == 0 ? now : one.first;
            one.last = now;
        }
        try {
            Files.writeString(file().toPath(), who.uuid + " " + who.name + " " + now + "\n", StandardOpenOption.CREATE, StandardOpenOption.APPEND);
        } catch (IOException e) {
            // Not remembered, then.
        }
    }

    /** Whether somebody has been here, by whether the game has a file of them. */
    static boolean here(UUID id) { return id != null && data(id).exists(); }
    static boolean here(String name) { UUID id = id(name); return id != null && here(id); }

    static synchronized One of(UUID id) {
        One one = read().get(id);
        if (one == null) {
            one = new One();
            // (Here before this was kept: the game's own file of them tells.)
            if (data(id).exists()) {
                one.before = true;
                one.first = one.last = data(id).lastModified();
            }
        }
        return one;
    }

    static synchronized UUID id(String name) {
        for (Map.Entry<UUID, One> one : read().entrySet()) {
            if (one.getValue().name.equalsIgnoreCase(name)) {
                return one.getKey();
            }
        }
        return null;
    }

    /** The name they were last here by, or null if nothing is remembered. */
    static synchronized String name(UUID id) { return id == null ? null : of(id).name; }
    static synchronized String nameOr(UUID id, String or) { String found = name(id); return found != null ? found : or; }
    static synchronized UUID idOr(String name, UUID or) { UUID found = id(name); return found != null ? found : or; }
    static synchronized One of(String name) { UUID id = id(name); return id == null ? new One() : of(id); }
    static synchronized boolean before(UUID id) { return id != null && of(id).before; }

    /** Every name remembered, as last spelt. */
    static synchronized Set<String> names() {
        Set<String> out = new LinkedHashSet<>();
        for (One one : read().values()) if (one.name != null) out.add(one.name);
        return out;
    }

    static synchronized long first(UUID id) { return id == null ? 0 : of(id).first; }
    static synchronized long last(UUID id) { return id == null ? 0 : of(id).last; }
    static synchronized long first(String name) { return first(id(name)); }
    static synchronized long last(String name) { return last(id(name)); }

    static synchronized Set<UUID> all() {
        Set<UUID> out = new LinkedHashSet<>(read().keySet());
        String[] files = data(null).list((dir, n) -> n.endsWith(".dat") && n.length() == 40);
        for (String one : files == null ? new String[0] : files) {
            try {
                out.add(UUID.fromString(one.substring(0, 36)));
            } catch (IllegalArgumentException e) {
                // Some other file.
            }
        }
        return out;
    }
}
