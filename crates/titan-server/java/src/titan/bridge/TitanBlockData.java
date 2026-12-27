package titan.bridge;

import org.bukkit.Material;
import org.bukkit.block.data.BlockData;

/** A block with its properties, as text: "minecraft:oak_log[axis=y]". */
public final class TitanBlockData {
    final String state;
    final BlockData api = Stub.of(BlockData.class, this);

    TitanBlockData(String state) {
        this.state = state == null || state.isEmpty() ? "minecraft:air" : state.contains(":") ? state : "minecraft:" + state;
    }

    private String name() {
        int cut = state.indexOf('[');
        return cut < 0 ? state : state.substring(0, cut);
    }

    public Material getMaterial() { return TitanBlock.material(name()); }
    public String getAsString() { return state; }
    public String getAsString(boolean hideUnspecified) { return state; }
    public BlockData merge(BlockData other) { return other; }
    public boolean matches(BlockData other) { return other != null && Stub.behind(other) instanceof TitanBlockData d && (d.state.equals(state) || (!d.state.contains("[") && d.name().equals(name()))); }
    public BlockData clone() { return new TitanBlockData(state).api; }
    @Override public boolean equals(Object other) { return other instanceof TitanBlockData d && d.state.equals(state); }
    @Override public int hashCode() { return state.hashCode(); }
    @Override public String toString() { return "BlockData{" + state + "}"; }
}
