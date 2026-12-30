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

    private static Object get(Map<String, Object> from, String... keys) {
        for (String key : keys) if (from.get(key) != null) return from.get(key);
        return null;
    }

    public static ItemMeta deserialize(Map<String, Object> from) {
        ItemMeta out = Items.FACTORY.getItemMeta(org.bukkit.Material.STONE);
        Object display = get(from, "display-name", "displayName", "Display-Name");
        if (display != null) out.customName(words(display));
        Object named = get(from, "item-name", "itemName");
        if (named != null) out.itemName(words(named));
        if (get(from, "lore", "Lore", "LORE") instanceof List<?> all) { List<Component> lines = new ArrayList<>(); all.forEach(l -> lines.add(words(l))); out.lore(lines); }
        if (get(from, "enchants", "Enchantments", "Enchantment") instanceof Map<?, ?> all) {
            all.forEach((name, level) -> { Enchantment one = Enchantment.getByName(String.valueOf(name)); if (one == null) one = Items.enchantment(String.valueOf(name).toLowerCase(java.util.Locale.ROOT)); if (one != null) out.addEnchant(one, (int) Nbt.number(level, 1), true); });
        }
        if (get(from, "ItemFlags", "item-flags") instanceof Iterable<?> all) for (Object one : all) try { out.addItemFlags(ItemFlag.valueOf(String.valueOf(one))); } catch (IllegalArgumentException e) { /* one there is no more */ }
        if (Boolean.TRUE.equals(get(from, "Unbreakable", "unbreakable"))) out.setUnbreakable(true);
        if (get(from, "custom-model-data", "CustomModelData") instanceof Number n) out.setCustomModelData(n.intValue());
        if (get(from, "Damage", "damage") instanceof Number n && Stub.behind(out) instanceof Meta m) m.parts.put("minecraft:damage", n.intValue());
        if (get(from, "skull-owner", "SkullOwner") instanceof ConfigurationSerializable owner && Stub.behind(owner) instanceof Profile p && Stub.behind(out) instanceof Meta m) m.parts.put("minecraft:profile", p.write());
        return out;
    }

    /** The old config form of today's item meta, the inverse of deserialize. */
    public static Map<String, Object> serialize(ItemMeta from) {
        Map<String, Object> out = new LinkedHashMap<>();
        if (from.hasCustomName()) out.put("display-name", Meta.legacy(from.customName()));
        if (from.hasItemName()) out.put("item-name", Meta.legacy(from.itemName()));
        if (from.hasLore()) {
            List<String> lines = new ArrayList<>();
            for (Component line : from.lore()) lines.add(Meta.legacy(line));
            out.put("lore", lines);
        }
        if (from.hasEnchants()) {
            Map<String, Object> enchants = new LinkedHashMap<>();
            from.getEnchants().forEach((one, level) -> enchants.put(one.getKey().getKey(), level));
            out.put("enchants", enchants);
        }
        if (!from.getItemFlags().isEmpty()) {
            List<String> flags = new ArrayList<>();
            for (ItemFlag flag : from.getItemFlags()) flags.add(flag.name());
            out.put("ItemFlags", flags);
        }
        if (from.isUnbreakable()) out.put("Unbreakable", true);
        if (from.hasCustomModelData()) out.put("custom-model-data", from.getCustomModelData());
        if (Stub.behind(from) instanceof Meta m) {
            if (m.parts.get(Items.GAME + "damage") instanceof Number n) out.put("Damage", n.intValue());
            if (m.parts.get(Items.GAME + "profile") != null) out.put("skull-owner", Profile.read(m.parts.get(Items.GAME + "profile")).api);
        }
        return out;
    }

    @Override public Map<String, Object> serialize() { return new LinkedHashMap<>(); }
}
