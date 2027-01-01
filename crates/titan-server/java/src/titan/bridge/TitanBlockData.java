package titan.bridge;

import java.lang.reflect.Method;
import java.util.Arrays;
import java.util.LinkedHashMap;
import java.util.LinkedHashSet;
import java.util.List;
import java.util.Locale;
import java.util.Map;
import java.util.Set;
import java.util.concurrent.ConcurrentHashMap;
import org.bukkit.Axis;
import org.bukkit.Material;
import org.bukkit.block.BlockFace;
import org.bukkit.block.data.BlockData;

/**
 * A block with its properties ("minecraft:oak_log[axis=y]"), held as the kind of block it is: a
 * stair faces somewhere, a door opens. Each of those is the game's property of the same name, so
 * what a plugin asks is looked for by the name of what it calls (see {@link #any}).
 */
public final class TitanBlockData implements Stub.Any {
    final String name;
    /** The text it was made from, and its properties once anybody asks for one. */
    private String text;
    private Map<String, String> values;
    final BlockData api;

    TitanBlockData(String state) {
        String all = state == null || state.isEmpty() ? "minecraft:air" : state.contains(":") ? state : "minecraft:" + state;
        int cut = all.indexOf('[');
        this.text = all;
        this.name = cut < 0 ? all : all.substring(0, cut);
        this.api = Stub.of(held(getMaterial()), this);
    }

    /** What the block is asked for as: its own kind, where the API has one. */
    @SuppressWarnings("unchecked")
    private static Class<BlockData> held(Material type) { return type.data != null && type.data.isInterface() && BlockData.class.isAssignableFrom(type.data) ? (Class<BlockData>) type.data : BlockData.class; }

    Map<String, String> values() {
        if (values == null) {
            values = new LinkedHashMap<>();
            int cut = text.indexOf('[');
            if (cut >= 0) {
                for (String pair : text.substring(cut + 1, text.length() - 1).split(",")) {
                    int is = pair.indexOf('=');
                    if (is > 0) values.put(pair.substring(0, is), pair.substring(is + 1));
                }
            }
        }
        return values;
    }

    private void set(String key, String to) {
        if (!values().containsKey(key)) {
            throw new IllegalArgumentException(name + " has no " + key);
        }
        List<String> may = can(key);
        if (!may.isEmpty() && !may.contains(to)) {
            throw new IllegalArgumentException(key + " of " + name + " cannot be " + to);
        }
        values.put(key, to);
        StringBuilder out = new StringBuilder(name);
        char gap = '[';
        for (Map.Entry<String, String> e : values.entrySet()) {
            out.append(gap).append(e.getKey()).append('=').append(e.getValue());
            gap = ',';
        }
        text = out.append(']').toString();
    }

    private static final Map<String, Map<String, List<String>>> CAN = new ConcurrentHashMap<>();

    /** What a property of this block can be. */
    private List<String> can(String key) {
        return CAN.computeIfAbsent(name, n -> {
            Map<String, List<String>> out = new LinkedHashMap<>();
            for (String line : Game.ask("properties", n, "").split("\n")) {
                int is = line.indexOf('=');
                if (is > 0) out.put(line.substring(0, is), List.of(line.substring(is + 1).split(",")));
            }
            return out;
        }).getOrDefault(key, List.of());
    }

    public Material getMaterial() { return TitanBlock.material(name); }
    public Material getPlacementMaterial() { Material m = Material.matchMaterial(name.replace("wall_", "")); return m != null && m.isItem() ? m : getMaterial(); }
    public String getAsString() { return text; }
    public String getAsString(boolean hideUnspecified) { return text; }
    public BlockData merge(BlockData other) {
        TitanBlockData out = new TitanBlockData(text);
        if (Stub.behind(other) instanceof TitanBlockData d && d.name.equals(name)) d.values().forEach((k, v) -> { if (out.values().containsKey(k)) out.set(k, v); });
        return out.api;
    }
    public void copyTo(BlockData other) { if (Stub.behind(other) instanceof TitanBlockData d) values().forEach((k, v) -> { if (d.values().containsKey(k)) d.set(k, v); }); }
    public boolean matches(BlockData other) {
        return other != null && Stub.behind(other) instanceof TitanBlockData d && d.name.equals(name) && d.values().entrySet().stream().allMatch(e -> e.getValue().equals(values().get(e.getKey())));
    }
    public org.bukkit.block.BlockState createBlockState() { return new Snapshot(this).api; }
    public boolean isOccluding() { return getMaterial().isOccluding(); }
    public boolean isReplaceable() { return Host.backend.ask("block_is", name, "").endsWith("1"); }
    public org.bukkit.util.VoxelShape getCollisionShape(org.bukkit.Location at) {
        java.util.Collection<org.bukkit.util.BoundingBox> boxes = Host.backend.ask("block_is", name, "").startsWith("1")
            ? List.of(new org.bukkit.util.BoundingBox(0, 0, 0, 1, 1, 1)) : List.of();
        return new org.bukkit.util.VoxelShape() {
            public java.util.Collection<org.bukkit.util.BoundingBox> getBoundingBoxes() { return boxes; }
            public boolean overlaps(org.bukkit.util.BoundingBox other) { return boxes.stream().anyMatch(b -> b.overlaps(other)); }
        };
    }

    public org.bukkit.SoundGroup getSoundGroup() { return Stub.of(org.bukkit.SoundGroup.class, this); }
    public int getLightEmission() { return 0; }
    public boolean requiresCorrectToolForDrops() { return false; }
    public boolean isPreferredTool(org.bukkit.inventory.ItemStack tool) { return false; }
    public boolean isSupported(org.bukkit.block.Block at) { return at != null && isSupported(at.getLocation()); }
    public boolean isSupported(org.bukkit.Location at) { return at != null && at.getBlock().getRelative(BlockFace.DOWN).getType().isSolid(); }
    public boolean isFaceSturdy(org.bukkit.block.BlockFace face, org.bukkit.block.BlockSupport support) { return getMaterial().isSolid(); }
    public org.bukkit.Color getMapColor() { return org.bukkit.Color.WHITE; }
    public float getDestroySpeed(org.bukkit.inventory.ItemStack tool, boolean considerHardness) { return 1.0f; }
    public boolean isRandomlyTicked() { return false; }

    private static final List<BlockFace> ROUND = List.of(BlockFace.NORTH, BlockFace.EAST, BlockFace.SOUTH, BlockFace.WEST);
    private static BlockFace turned(BlockFace face, int quarters) { int at = ROUND.indexOf(face); return at < 0 ? face : ROUND.get((at + quarters) & 3); }

    public void rotate(org.bukkit.block.structure.StructureRotation by) {
        int quarters = switch (by) { case CLOCKWISE_90 -> 1; case CLOCKWISE_180 -> 2; case COUNTERCLOCKWISE_90 -> 3; default -> 0; };
        turn(face -> turned(face, quarters), quarters);
    }

    public void mirror(org.bukkit.block.structure.Mirror by) {
        if (by == org.bukkit.block.structure.Mirror.NONE) return;
        boolean ends = by == org.bukkit.block.structure.Mirror.LEFT_RIGHT;
        turn(face -> ends == (face == BlockFace.NORTH || face == BlockFace.SOUTH) && ROUND.contains(face) ? face.getOppositeFace() : face, 0);
    }

    private void turn(java.util.function.UnaryOperator<BlockFace> way, int quarters) {
        Map<String, String> was = new LinkedHashMap<>(values());
        if (was.get("facing") != null) set("facing", word(way.apply(BlockFace.valueOf(was.get("facing").toUpperCase(Locale.ROOT)))));
        for (BlockFace side : ROUND) if (was.containsKey(word(side))) set(word(way.apply(side)), was.get(word(side)));
        if (was.get("rotation") != null && quarters != 0) set("rotation", String.valueOf((Integer.parseInt(was.get("rotation")) + quarters * 4) & 15));
        if ((quarters & 1) == 1 && was.get("axis") != null && !was.get("axis").equals("y")) set("axis", was.get("axis").equals("x") ? "z" : "x");
    }

    private static String word(Enum<?> of) { return of.name().toLowerCase(Locale.ROOT); }

    /** The game's name for what a call is about: "AttachedFace" is `face`. */
    private String key(String about) {
        String key = about.replaceAll("([a-z0-9])([A-Z])", "$1_$2").toLowerCase(Locale.ROOT);
        for (String tried : new String[] {key, "has_" + key, switch (key) {
            case "attached_face" -> "face";
            case "segment_amount" -> "flower_amount";
            case "bottles" -> "has_bottle_0";
            case "active" -> "creaking_heart_state";
            default -> key;
        }}) {
            if (values().containsKey(tried)) return tried;
        }
        return null;
    }

    private static final BlockFace[] SIXTEEN = {BlockFace.SOUTH, BlockFace.SOUTH_SOUTH_WEST, BlockFace.SOUTH_WEST, BlockFace.WEST_SOUTH_WEST, BlockFace.WEST, BlockFace.WEST_NORTH_WEST, BlockFace.NORTH_WEST, BlockFace.NORTH_NORTH_WEST, BlockFace.NORTH, BlockFace.NORTH_NORTH_EAST, BlockFace.NORTH_EAST, BlockFace.EAST_NORTH_EAST, BlockFace.EAST, BlockFace.EAST_SOUTH_EAST, BlockFace.SOUTH_EAST, BlockFace.SOUTH_SOUTH_EAST};
    // (What a note block plays, in the game's words, where they are not the API's.)
    private static final Map<String, String> PLAYS = Map.ofEntries(Map.entry("harp", "PIANO"), Map.entry("basedrum", "BASS_DRUM"), Map.entry("snare", "SNARE_DRUM"), Map.entry("hat", "STICKS"), Map.entry("bass", "BASS_GUITAR"));

    /** A property as what is wanted of it: a number, a yes or no, a face, one of a list. */
    @SuppressWarnings({"unchecked", "rawtypes"})
    private static Object as(Class<?> type, String key, String value) {
        if (type == int.class) return Integer.parseInt(value);
        if (type == boolean.class) return value.equals("true") || value.equals("awake");
        if (type == org.bukkit.Note.class) return new org.bukkit.Note(Integer.parseInt(value));
        if (type == BlockFace.class && key.equals("rotation")) return SIXTEEN[Integer.parseInt(value) & 15];
        if (type == org.bukkit.Instrument.class && PLAYS.containsKey(value)) return org.bukkit.Instrument.valueOf(PLAYS.get(value));
        if (!type.isEnum()) return null;
        for (Object one : type.getEnumConstants()) if (((Enum) one).name().equalsIgnoreCase(value)) return one;
        return switch (value) { case "upper" -> Enum.valueOf((Class) type, "TOP"); case "lower" -> Enum.valueOf((Class) type, "BOTTOM"); default -> null; };
    }

    private String from(String key, Object value) {
        if (value instanceof org.bukkit.Note note) return String.valueOf(note.getId());
        if (value instanceof BlockFace face && key.equals("rotation")) return String.valueOf(Arrays.asList(SIXTEEN).indexOf(face));
        if (value instanceof Boolean on && key.equals("creaking_heart_state")) return on ? "awake" : "dormant";
        if (value instanceof org.bukkit.Instrument plays) for (Map.Entry<String, String> e : PLAYS.entrySet()) if (e.getValue().equals(plays.name())) return e.getKey();
        if (value instanceof Enum<?> one) {
            String word = word(one);
            return !can(key).contains(word) && word.equals("top") ? "upper" : !can(key).contains(word) && word.equals("bottom") ? "lower" : word;
        }
        return String.valueOf(value);
    }

    private Set<BlockFace> faces(java.util.function.Predicate<BlockFace> which) { Set<BlockFace> out = new LinkedHashSet<>(); for (BlockFace f : new BlockFace[] {BlockFace.NORTH, BlockFace.EAST, BlockFace.SOUTH, BlockFace.WEST, BlockFace.UP, BlockFace.DOWN}) if (values().containsKey(word(f)) && which.test(f)) out.add(f); return out; }

    /** Whatever a kind of block has of its own: read or set by the name of the call. */
    @Override public Object any(Method call, Object[] args) {
        String said = call.getName();
        Class<?> back = call.getReturnType();
        int n = call.getParameterCount();
        // One of several: a side of a fence, a bottle of a stand.
        if (n >= 1 && args[0] instanceof BlockFace face && (said.endsWith("Face") || said.endsWith("Height"))) {
            String key = word(face);
            if (n == 2) { set(key, from(key, args[1])); return null; }
            if (said.startsWith("has") || said.startsWith("get")) { String v = values().get(key); return v == null ? Stub.nothing(back) : as(back, key, v); }
        }
        if (n >= 1 && args[0] instanceof Integer which && (said.endsWith("Bottle") || said.endsWith("SlotOccupied"))) {
            String key = said.endsWith("Bottle") ? "has_bottle_" + which : "slot_" + which + "_occupied";
            if (n == 2) { set(key, String.valueOf(args[1])); return null; }
            return "true".equals(values().get(key));
        }
        if (n == 0 && back == Set.class) {
            switch (said) {
                case "getFaces": case "getVerticalDirections":
                    if (values().containsKey("facing") || said.startsWith("getV")) { Set<BlockFace> out = new LinkedHashSet<>(); String key = said.startsWith("getV") ? "vertical_direction" : "facing"; can(key).forEach(v -> out.add((BlockFace) as(BlockFace.class, key, v))); return out; }
                    return faces(f -> "true".equals(values.get(word(f))));
                case "getAllowedFaces": return faces(f -> true);
                case "getAxes": { Set<Axis> out = new LinkedHashSet<>(); can("axis").forEach(v -> out.add(Axis.valueOf(v.toUpperCase(Locale.ROOT)))); return out; }
                case "getShapes": { Set<Object> out = new LinkedHashSet<>(); can("shape").forEach(v -> out.add(as(org.bukkit.block.data.Rail.Shape.class, "shape", v))); return out; }
                case "getBottles": case "getOccupiedSlots": { Set<Integer> out = new LinkedHashSet<>(); for (int i = 0; i < 6; i++) if ("true".equals(values().get(said.equals("getBottles") ? "has_bottle_" + i : "slot_" + i + "_occupied"))) out.add(i); return out; }
                default: return Stub.NONE;
            }
        }
        if (n == 0 && (said.startsWith("getMaximum") || said.startsWith("getMinimum"))) {
            if (said.endsWith("Bottles")) return 3;
            if (said.endsWith("OccupiedSlots")) return 6;
            String key = key(said.substring(10));
            java.util.stream.IntStream all = key == null ? java.util.stream.IntStream.empty() : can(key).stream().mapToInt(Integer::parseInt);
            return (said.startsWith("getMax") ? all.max() : all.min()).orElse(0);
        }
        int cut = said.startsWith("is") ? 2 : said.startsWith("get") || said.startsWith("set") || said.startsWith("has") ? 3 : 0;
        if (cut == 0 || said.length() == cut || !call.getDeclaringClass().getName().startsWith("org.bukkit.block.data.") || call.getDeclaringClass() == BlockData.class) {
            return Stub.NONE;
        }
        String key = key(said.substring(cut));
        if (n == 1 && said.startsWith("set")) {
            if (key != null) set(key, from(key, args[0]));
            return null;
        }
        return n != 0 ? Stub.NONE : key == null ? Stub.nothing(back) : as(back, key, values().get(key));
    }

    public BlockData clone() { return new TitanBlockData(text).api; }
    @Override public boolean equals(Object other) { return other instanceof TitanBlockData d && d.name.equals(name) && (d.text.equals(text) || d.values().equals(values())); }
    @Override public int hashCode() { return name.hashCode() * 31 + values().hashCode(); }
    @Override public String toString() { return "BlockData{" + text + "}"; }
}
