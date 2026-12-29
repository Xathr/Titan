package titan.bridge;

import java.util.Map;
import org.bukkit.Location;
import org.bukkit.World;

/** Asking the server things in the game's own terms: its commands and its data. */
final class Game {
    private Game() { }

    /** What came of a command: whether it worked, its number, and what it said. */
    record Done(boolean worked, int value, String said) { }

    static Done run(int dim, String line) {
        String got = Host.backend.ask("run", String.valueOf(dim), line);
        if (got == null || got.isEmpty()) {
            return new Done(false, 0, "");
        }
        int end = got.indexOf('\n');
        String[] first = got.substring(0, end).split(" ");
        return new Done(first[0].equals("1"), Integer.parseInt(first[1]), got.substring(end + 1));
    }

    static boolean run(String line) { return run(0, line).worked(); }

    static String ask(String what, String a, String b) { String got = Host.backend.ask(what, a, b); return got == null ? "" : got; }

    /** What an entity (by its id) has at a path of its data. */
    static Object look(String who, String path) { return Nbt.read(ask("look", who, path)); }
    static void put(String who, String path, Object value) { run("data modify entity " + who + " " + path + " set value " + Nbt.write(value)); }
    static void drop(String who, String path) { run("data remove entity " + who + " " + path); }

    static String storage(String path) { return ask("kept", path, ""); }

    static void storage(String path, Map<String, Object> value) { run(value.isEmpty() ? "data remove storage titan:plugins " + path : "data modify storage titan:plugins " + path + " set value " + Nbt.write(value)); }

    static String place(int dim, int x, int y, int z) { return dim + " " + x + " " + y + " " + z; }

    /** A number as a command takes it: never in powers of ten. */
    static String n(double value) { return Double.isFinite(value) ? new java.math.BigDecimal(value).setScale(5, java.math.RoundingMode.HALF_EVEN).stripTrailingZeros().toPlainString() : "0"; }
    static String at(Location at) { return n(at.getX()) + " " + n(at.getY()) + " " + n(at.getZ()); }

    static TitanWorld world(World world) { return world != null && Stub.behind(world) instanceof TitanWorld w ? w : Host.world; }
}
