package titan.bridge;

import java.lang.reflect.Constructor;
import java.lang.reflect.Method;
import java.util.ArrayList;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import java.util.Set;
import org.bukkit.Location;
import org.bukkit.Material;
import org.bukkit.inventory.ItemStack;

/**
 * What WorldEdit calls its adapter: the part of it that knows the server's insides. On Paper it
 * brings one of its own for each version of the game, which reaches into the game's code; Titan
 * has no such code to reach into, and without an adapter WorldEdit knows no block's properties
 * and will not start. It does look for one by a name it is given, so Titan makes one under that
 * name, answering from what Titan itself knows: each block's properties, and reading and setting
 * blocks the plain way.
 *
 * WorldEdit's own classes are reached by name, since they are the plugin's and not here to be
 * written against.
 */
public final class WorldEditShim {
    static final String NAME = "com.sk89q.worldedit.bukkit.adapter.impl.TitanAdapter";
    static final String ACCESS = "com.sk89q.worldedit.bukkit.adapter.impl.TitanAccess";
    private final ClassLoader plugin;

    WorldEditShim(ClassLoader plugin) {
        this.plugin = plugin;
    }

    private Class<?> type(String name) throws ClassNotFoundException {
        return Class.forName("com.sk89q.worldedit." + name, true, plugin);
    }

    private Object text(String words) throws ReflectiveOperationException {
        return type("util.formatting.text.TextComponent").getMethod("of", String.class).invoke(null, words);
    }

    private static String id(Object keyed) throws ReflectiveOperationException {
        Method id = keyed.getClass().getMethod("id");
        return (String) id.invoke(keyed);
    }

    private static String shown(String id) {
        return id.substring(id.indexOf(':') + 1).replace('_', ' ');
    }

    public Object getDataFixer() { return null; }
    /** The way WorldEdit writes blocks when it trusts the server: without it, it will not edit at all. */
    public Object createWorldNativeAccess(org.bukkit.World world) throws ReflectiveOperationException {
        return Class.forName(ACCESS, true, plugin).getDeclaredConstructor().newInstance();
    }
    public Object getEntity(org.bukkit.entity.Entity entity) { return null; }
    public Set<Object> getSupportedSideEffects() { return Set.of(); }

    /** The block at a place, as WorldEdit holds one. */
    public Object getBlock(Location at) throws ReflectiveOperationException {
        return type("bukkit.BukkitAdapter").getMethod("adapt", org.bukkit.block.data.BlockData.class).invoke(null, at.getBlock().getBlockData());
    }

    public Object getFullBlock(Location at) throws ReflectiveOperationException {
        Object state = getBlock(at);
        return state.getClass().getMethod("toBaseBlock").invoke(state);
    }

    public Object getRichBlockName(Object blockType) throws ReflectiveOperationException { return text(shown(id(blockType))); }

    /** An item's name, for a kind of item or a stack of one. */
    public Object getRichItemName(Object item) throws ReflectiveOperationException {
        Object kind = item;
        try {
            kind = item.getClass().getMethod("getType").invoke(item);
        } catch (NoSuchMethodException e) {
            // a kind of item already
        }
        return text(shown(id(kind)));
    }

    /** What a block is like to WorldEdit (solid, burnable and so on): its own table's word, or stone's for one it lacks. */
    public Object getBlockMaterial(Object blockType) throws ReflectiveOperationException {
        Class<?> data = type("world.registry.BundledBlockData");
        Object table = data.getMethod("getInstance").invoke(null);
        Method find = data.getMethod("getMaterialById", String.class);
        Object found = find.invoke(table, id(blockType));
        return found != null ? found : find.invoke(table, "minecraft:stone");
    }

    /** A block's properties, each with the values it can take. */
    public Map<String, Object> getProperties(Object blockType) throws ReflectiveOperationException {
        Map<String, Object> out = new LinkedHashMap<>();
        for (String line : Host.backend.blockProperties(id(blockType))) {
            int cut = line.indexOf('=');
            String name = line.substring(0, cut);
            List<String> values = List.of(line.substring(cut + 1).split(","));
            out.put(name, property(name, values));
        }
        return out;
    }

    // Many blocks have the same few properties: each is made once and shared.
    private final Map<String, Object> properties = new java.util.concurrent.ConcurrentHashMap<>();

    private Object property(String name, List<String> values) throws ReflectiveOperationException {
        String key = name + "=" + values;
        Object known = properties.get(key);
        if (known == null) {
            known = made(name, values);
            properties.put(key, known);
        }
        return known;
    }

    private Object made(String name, List<String> values) throws ReflectiveOperationException {
        if (values.stream().allMatch(v -> v.equals("true") || v.equals("false"))) {
            List<Boolean> flags = new ArrayList<>();
            values.forEach(v -> flags.add(Boolean.valueOf(v)));
            return make("registry.state.BooleanProperty", name, flags);
        }
        if (values.stream().allMatch(v -> v.matches("-?\\d+"))) {
            List<Integer> numbers = new ArrayList<>();
            values.forEach(v -> numbers.add(Integer.valueOf(v)));
            return make("registry.state.IntegerProperty", name, numbers);
        }
        if (name.equals("facing") && Set.of("north", "south", "east", "west", "up", "down").containsAll(values)) {
            Class<?> direction = type("util.Direction");
            List<Object> ways = new ArrayList<>();
            for (String v : values) {
                ways.add(direction.getMethod("valueOf", String.class).invoke(null, v.toUpperCase(java.util.Locale.ROOT)));
            }
            return make("registry.state.DirectionalProperty", name, ways);
        }
        return make("registry.state.EnumProperty", name, new ArrayList<>(values));
    }

    private Object make(String kind, String name, List<?> values) throws ReflectiveOperationException {
        Constructor<?> c = type(kind).getConstructor(String.class, List.class);
        return c.newInstance(name, values);
    }

    public boolean canPlaceAt(org.bukkit.World world, Object position, Object blockState) { return true; }
    public void sendFakeOP(org.bukkit.entity.Player player) { }

    /** A stack of WorldEdit's as the game's, and the other way. */
    public ItemStack adapt(Object stack) throws ReflectiveOperationException {
        Object kind = stack.getClass().getMethod("getType").invoke(stack);
        int amount = (Integer) stack.getClass().getMethod("getAmount").invoke(stack);
        return Items.stack(Material.matchMaterial(id(kind)), amount);
    }

    public Object adapt(ItemStack stack) throws ReflectiveOperationException {
        Object kind = type("world.item.ItemTypes").getMethod("get", String.class).invoke(null, stack.getType().getKey().toString());
        Class<?> itemType = type("world.item.ItemType");
        return type("blocks.BaseItemStack").getConstructor(itemType, int.class).newInstance(kind, stack.getAmount());
    }

    /**
     * Blocks read and written for WorldEdit, one at a time. A block is its text here
     * ("minecraft:oak_log[axis=y]"), a place three numbers, and a chunk nothing at all: Titan
     * sees to lighting, neighbours and telling players itself when a block is set.
     */
    public static final class Access {
        private final ClassLoader plugin;

        Access(ClassLoader plugin) {
            this.plugin = plugin;
        }

        public Object getChunk(int x, int z) { return Boolean.TRUE; }
        public Object getPosition(int x, int y, int z) { return new int[] {x, y, z}; }

        // (There is one of each state in WorldEdit, and a large edit asks for the same few over and over.)
        private final Map<Object, Object> natives = new java.util.concurrent.ConcurrentHashMap<>();

        public Object toNative(Object blockState) throws ReflectiveOperationException {
            Object known = natives.get(blockState);
            if (known == null) {
                known = made(blockState);
                if (natives.size() < 4096) {
                    natives.put(blockState, known);
                }
            }
            return known;
        }

        private Object made(Object blockState) throws ReflectiveOperationException {
            Class<?> holder = Class.forName("com.sk89q.worldedit.world.block.BlockStateHolder", true, plugin);
            Object data = Class.forName("com.sk89q.worldedit.bukkit.BukkitAdapter", true, plugin).getMethod("adapt", holder).invoke(null, blockState);
            return ((org.bukkit.block.data.BlockData) data).getAsString().intern();
        }

        public Object getBlockState(Object chunk, Object position) {
            int[] at = (int[]) position;
            String now = States.text(Host.backend.stateAt(0, at[0], at[1], at[2]));
            return now == null ? "minecraft:air" : now;
        }

        public Object setBlockState(Object chunk, Object position, Object state) {
            int[] at = (int[]) position;
            Object before = getBlockState(chunk, position);
            Host.backend.setBlock(0, at[0], at[1], at[2], (String) state);
            return before;
        }

        public Object getValidBlockForPosition(Object state, Object position) { return state; }
        public void updateLightingForBlock(Object position) { }
        public boolean updateTileEntity(Object position, Object tag) { return false; }
        public void notifyBlockUpdate(Object chunk, Object position, Object before, Object after) { }
        public boolean isChunkTicking(Object chunk) { return true; }
        public void markBlockChanged(Object chunk, Object position) { }
        public void notifyNeighbors(Object position, Object before, Object after) { }
        public void updateNeighbors(Object position, Object before, Object after, int depth) { }
        public void onBlockStateChange(Object position, Object before, Object after) { }
    }
}
