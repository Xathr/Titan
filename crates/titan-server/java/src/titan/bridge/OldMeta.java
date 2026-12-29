package titan.bridge;

import java.util.ArrayList;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import net.kyori.adventure.text.Component;
import org.bukkit.configuration.serialization.ConfigurationSerializable;
import org.bukkit.configuration.serialization.SerializableAs;
import org.bukkit.enchantments.Enchantment;
import org.bukkit.inventory.ItemFlag;
import org.bukkit.inventory.meta.ItemMeta;

/** What stacks have of their own, as config files kept it before they kept the game's own parts of an item. */
@SerializableAs("ItemMeta")
public final class OldMeta implements ConfigurationSerializable {
    private OldMeta() { }

    private static Component words(Object text) {
        String said = String.valueOf(text);
        if (said.startsWith("{") || said.startsWith("[") || said.startsWith("\"")) {
            try {
                return net.kyori.adventure.text.serializer.gson.GsonComponentSerializer.gson().deserialize(said);
            } catch (RuntimeException e) {
                // as it stands, then
            }
        }
        return Meta.words(said);
    }

    public static ItemMeta deserialize(Map<String, Object> from) {
        ItemMeta out = Items.FACTORY.getItemMeta(org.bukkit.Material.STONE);
        if (from.get("display-name") != null) out.customName(words(from.get("display-name")));
        if (from.get("item-name") != null) out.itemName(words(from.get("item-name")));
        if (from.get("lore") instanceof List<?> all) { List<Component> lines = new ArrayList<>(); all.forEach(l -> lines.add(words(l))); out.lore(lines); }
        if (from.get("enchants") instanceof Map<?, ?> all) {
            all.forEach((name, level) -> { Enchantment one = Enchantment.getByName(String.valueOf(name)); if (one == null) one = Items.enchantment(String.valueOf(name).toLowerCase(java.util.Locale.ROOT)); if (one != null) out.addEnchant(one, (int) Nbt.number(level, 1), true); });
        }
        if (from.get("ItemFlags") instanceof Iterable<?> all) for (Object one : all) try { out.addItemFlags(ItemFlag.valueOf(String.valueOf(one))); } catch (IllegalArgumentException e) { /* one there is no more */ }
        if (Boolean.TRUE.equals(from.get("Unbreakable"))) out.setUnbreakable(true);
        if (from.get("custom-model-data") instanceof Number n) out.setCustomModelData(n.intValue());
        if (from.get("Damage") instanceof Number n && Stub.behind(out) instanceof Meta m) m.parts.put("minecraft:damage", n.intValue());
        if (from.get("skull-owner") instanceof ConfigurationSerializable owner && Stub.behind(owner) instanceof Profile p && Stub.behind(out) instanceof Meta m) m.parts.put("minecraft:profile", p.write());
        return out;
    }

    @Override public Map<String, Object> serialize() { return new LinkedHashMap<>(); }
}
